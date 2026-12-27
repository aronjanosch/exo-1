//! Merging beats GPU instancing here: it needs no custom pipeline, culls per cell, and the cost
//! moves off the main thread. The prop vertex data is read once from the loaded GLB meshes. The
//! cell walk runs only after the camera moved a few metres, at most `MAX_TASKS` cells build at
//! once, nearest first.
use crate::env::PlanetRes;
use crate::origin::{RenderOrigin, WorldPos};
use crate::terrain::PlanetScene;
use crate::terrain_material::{is_rock, new_rock, RockMaterial};
use bevy::asset::RenderAssetUsages;
use bevy::camera::primitives::Aabb;
use bevy::camera::visibility::{RenderLayers, VisibilityRange};
use bevy::math::DVec3;
use bevy::mesh::{Indices, PrimitiveTopology, VertexAttributeValues};
use bevy::prelude::*;
use bevy::tasks::{block_on, futures_lite::future, Task};
use crate::stream;
use planet_core::{cube_to_sphere, Instance};
use std::collections::HashMap;
use std::sync::Arc;

const MAX_UPLOADS_PER_FRAME: usize = 8;
const MAX_TASKS: usize = 8;
/// The storey of the trees.
const TREES: usize = 2;
/// At 60 triangles the far crown casts its own shadow, including its range fade.
const SHADOW_THIN: usize = 1;
/// The sun draws this layer into its shadow maps, no camera sees it.
pub const SHADOW_ONLY_LAYER: usize = 29;
/// A cell fades in (dithered, by the camera's distance to its centre) over the outer share of its
/// storey's range, so a cell that appears at the edge does not pop. TODO(initiator): value.
const FADE_FROM: f32 = 0.9;
/// With the `regions` piece the outer third thins out cell by cell, so there is no ring where
/// the forest stops. TODO(initiator): value.
pub(crate) const FADE_FROM_REGIONS: f32 = 0.65;
const WALK_MOVE_M: f64 = 6.0;
/// A cell is dropped only beyond this share of its range (no flicker at the edge).
const KEEP_FACTOR: f64 = 1.15;
/// Cells are no smaller than this (m): ground cover would otherwise get tiny cells.
const MIN_CELL_M: f64 = 25.0;
const ELEVATED_AT_M: f64 = 200.0;

type Key = (u8, u8, u32, u32, bool); // storey, face, ix, iy, far version
/// Props with a `<id>_far` model, drawn beyond `near_m`.
const FAR_MODELS: [&str; 8] = ["rock_round", "rock_slab", "tree_lolly", "tree_stack", "tree_crooked", "tree_round", "shrub_blob", "shrub_spiky"];
/// Full models are drawn up to this share of the storey's range on the ground. TODO(initiator): value.
const NEAR_SHARE: f64 = 0.24;
/// A cell goes back to the far models only this much further out (no flipping at the edge).
const NEAR_KEEP: f64 = 1.2;
type CellSpec = (usize, f64, f64, f64); // face, a0, b0, size

pub struct PropGeom {
    positions: Vec<[f32; 3]>,
    normals: Vec<[f32; 3]>,
    colors: Vec<[f32; 4]>,
    canopy: Option<Vec<[f32; 2]>>,
    indices: Vec<u32>,
    /// Rock takes the cliffs' relief: marked by vertex alpha 0 (`rock.wesl`).
    rock: bool,
    loose_stone: bool,
    /// Has leaves (vertex alpha under 0.9), so the rest of it is wood.
    leafy: bool,
}

impl PropGeom {
    fn from_mesh(mesh: &Mesh) -> Option<PropGeom> {
        let Some(VertexAttributeValues::Float32x3(pos)) = mesh.attribute(Mesh::ATTRIBUTE_POSITION) else { return None };
        let normals = match mesh.attribute(Mesh::ATTRIBUTE_NORMAL) {
            Some(VertexAttributeValues::Float32x3(n)) => n.clone(),
            _ => vec![[0.0, 1.0, 0.0]; pos.len()],
        };
        let colors = match mesh.attribute(Mesh::ATTRIBUTE_COLOR) {
            Some(VertexAttributeValues::Float32x4(c)) => c.clone(),
            // Blender writes byte colours (already linear) for the plants.
            Some(VertexAttributeValues::Unorm8x4(c)) => c.iter().map(|c| c.map(|v| v as f32 / 255.0)).collect(),
            Some(VertexAttributeValues::Unorm16x4(c)) => c.iter().map(|c| c.map(|v| v as f32 / 65535.0)).collect(),
            _ => vec![[1.0; 4]; pos.len()],
        };
        let indices = match mesh.indices()? {
            Indices::U16(i) => i.iter().map(|&v| v as u32).collect(),
            Indices::U32(i) => i.clone(),
        };
        Some(PropGeom { canopy: None, positions: pos.clone(), normals, leafy: colors.iter().any(|c| c[3] < 0.9), colors, indices, rock: false, loose_stone: false })
    }

    /// Stand-in where no glTF loader runs (headless scenarios): about the size of a tree prop.
    fn placeholder() -> PropGeom {
        let m: Mesh = Sphere::new(1.0).mesh().ico(3).unwrap();
        PropGeom::from_mesh(&m).expect("ico sphere")
    }
}

struct CellOut {
    center: [f64; 3],
    instances: usize,
    /// The cell's merged mesh (none when empty), with its bounds.
    parts: Vec<(Mesh, Aabb)>,
    /// What casts the sun shadow instead of the first part (`shadow_stand_in`).
    shadow: Option<Mesh>,
}

/// A cell of an island's plants: its centre (planet space) and its instances about it. Cells
/// have the storey's size on the planet, and from here on are treated as the planet's own.
struct IslandCell {
    centre: DVec3,
    edge: f64,
    instances: Arc<Vec<Instance>>,
}

/// Cube faces are 0 to 5; a key's face from here on is an island.
const ISLAND_FACE: u8 = 6;

enum Cell {
    Building(Task<CellOut>),
    Shown { entities: Vec<Entity>, instances: usize },
}

#[derive(Resource, Default)]
pub struct ScatterView {
    for_planet: Option<warp_core::PlanetId>,
    cells: HashMap<Key, Cell>,
    /// Wanted cells without a task yet, nearest first (rebuilt by each walk).
    todo: Vec<(Key, CellSpec)>,
    /// Camera position (planet space) and height of the last walk.
    walked: Option<(DVec3, f64)>,
    /// Per storey: quadtree depth of its cells and its ranges (m).
    storeys: Vec<(u32, f64, f64)>,
    /// Per storey: the camera's distance to a cell at the edge of its range at the last walk (m;
    /// the range lifted with the camera's height, and that height counted in).
    range_now: Vec<f64>,
    sources: HashMap<String, Handle<Mesh>>,
    geoms: Option<Arc<HashMap<String, PropGeom>>>,
    material: Option<Handle<RockMaterial>>,
    /// Entry index -> (plain, rare) prop.
    props: Arc<Vec<(String, Option<String>)>>,
    placeholder: bool,
    fade_from: f32,
    island_cells: HashMap<Key, IslandCell>,
    /// Per storey the range of the island cells at the last walk (m).
    island_range: Vec<f64>,
    pub instances: usize,
    pub shown_cells: usize,
    pub entities: usize,
    pub pending: usize,
}

fn srgb_to_linear(c: f32) -> f32 {
    if c <= 0.04045 { c / 12.92 } else { ((c + 0.055) / 1.055).powf(2.4) }
}

fn edge_at(radius: f64, depth: u32) -> f64 {
    radius * std::f64::consts::FRAC_PI_2 / (1u32 << depth) as f64
}

fn cell_centre(radius: f64, face: usize, a0: f64, b0: f64, size: f64) -> DVec3 {
    let v = cube_to_sphere(face, a0 + size * 0.5, b0 + size * 0.5);
    DVec3::new(v.x, v.y, v.z) * radius
}

impl ScatterView {
    fn reset(&mut self, commands: &mut Commands, planet: &PlanetRes, assets: &AssetServer) {
        for (_, c) in self.cells.drain() {
            if let Cell::Shown { entities, .. } = c {
                for e in entities {
                    commands.entity(e).try_despawn();
                }
            }
        }
        self.todo.clear();
        self.walked = None;
        self.geoms = None;
        self.sources.clear();
        self.for_planet = Some(planet.id);
        self.fade_from = if planet.pgen.recipe.pieces.regions { FADE_FROM_REGIONS } else { FADE_FROM };
        self.storeys = planet
            .pgen
            .storeys()
            .iter()
            .map(|(_, s)| {
                let want = (s.range_m / 4.0).max(MIN_CELL_M);
                let mut d = 1;
                while d < 12 && edge_at(planet.radius, d) > want {
                    d += 1;
                }
                (d, s.range_m, s.elevated_range_m.max(s.range_m))
            })
            .collect();
        let props: Vec<(String, Option<String>)> = planet.pgen.scatter_entries().into_iter().map(|e| (e.prop, e.rare_prop)).collect();
        if !self.placeholder {
            let far = props.iter().filter(|(p, _)| FAR_MODELS.contains(&p.as_str())).map(|(p, _)| format!("{p}_far"));
            for id in props.iter().flat_map(|(p, r)| std::iter::once(p).chain(r.iter())).cloned().chain(far) {
                self.sources
                    .entry(id.clone())
                    .or_insert_with(|| assets.load(GltfAssetLabel::Primitive { mesh: 0, primitive: 0 }.from_asset(format!("props/{id}.glb"))));
            }
        }
        self.props = Arc::new(props);
        self.island_cells = island_cells(planet, &self.storeys);
    }

    // Island crowns may arrive before the first scatter cell. Both need the same alpha mask.
    fn shared_material(&mut self, mats: &mut Assets<RockMaterial>, images: Option<&mut Assets<Image>>) -> Handle<RockMaterial> {
        self
            .material
            .get_or_insert_with(|| {
                let mut material = new_rock(Color::WHITE, 0.92, false);
                if let Some(images) = images {
                    material.base.base_color_texture = Some(images.add(crate::terrain_material::canopy_image()));
                    material.base.alpha_mode = AlphaMode::Mask(0.40);
                }
                mats.add(material)
            })
            .clone()
    }

    /// The shared material of the merged props, once this planet's meshes are read.
    pub(crate) fn material(&mut self, planet: warp_core::PlanetId, mats: &mut Assets<RockMaterial>, images: Option<&mut Assets<Image>>) -> Option<Handle<RockMaterial>> {
        if self.for_planet != Some(planet) || self.geoms.is_none() {
            return None;
        }
        Some(self.shared_material(mats, images))
    }

    /// Reads the vertex data of every prop once all their meshes are loaded.
    fn collect_geoms(&mut self, meshes: &Assets<Mesh>, assets: &AssetServer) {
        if self.geoms.is_some() {
            return;
        }
        let mut out = HashMap::new();
        if self.placeholder {
            for id in self.props.iter().flat_map(|(p, r)| std::iter::once(p).chain(r.iter())) {
                out.entry(id.clone()).or_insert_with(PropGeom::placeholder);
            }
        } else {
            for (id, h) in &self.sources {
                let Some(mesh) = meshes.get(h) else {
                    if assets.load_state(h).is_failed() {
                        warn!("scatter: prop {id} did not load");
                        continue;
                    }
                    return;
                };
                let Some(mut g) = PropGeom::from_mesh(mesh) else { return };
                g.rock = is_rock(id);
                g.loose_stone = matches!(id.trim_end_matches("_far"), "rock_slab" | "rock_round");
                if matches!(id.trim_end_matches("_far"), "tree_lolly" | "tree_stack" | "shrub_blob")
                    && let Some(VertexAttributeValues::Float32x2(uv)) = mesh.attribute(Mesh::ATTRIBUTE_UV_0)
                {
                    g.canopy = Some(uv.clone());
                }
                out.insert(id.clone(), g);
            }
        }
        self.geoms = Some(Arc::new(out));
        self.sources.clear();
    }
}

/// A plant's own shade of its biome's colour (linear): lighter or darker, drier or fresher.
fn plant_tint(inst: &Instance) -> [f32; 3] {
    let hash = |s: f32| (inst.pos[0] * 12.9898 + inst.pos[1] * 78.233 + inst.pos[2] * 37.719 + s).sin().mul_add(43_758.547, 0.0).rem_euclid(1.0);
    let (light, dry) = (0.72 + 0.5 * hash(1.0), hash(2.0) - 0.5);
    let t = inst.tint.map(srgb_to_linear);
    [t[0] * light * (1.0 + 0.5 * dry), t[1] * light, t[2] * light * (1.0 - 0.3 * dry)]
}

/// Stands in for a far tree cell in the shadow maps: one triangle of `SHADOW_THIN`, grown about its
/// middle so that the crowns shade as much ground as before. A shadow texel there spans over a
/// metre, so only the density shows, and the trees were half of all shadow triangles.
fn shadow_stand_in(pos: &[[f32; 3]], uv: &[[f32; 2]], idx: &[u32]) -> Mesh {
    let grow = (SHADOW_THIN as f32).sqrt();
    let n = idx.len() / 3 / SHADOW_THIN * 3;
    let (mut p, mut t) = (Vec::with_capacity(n), Vec::with_capacity(n));
    for tri in idx.chunks_exact(3).step_by(SHADOW_THIN) {
        let v = [tri[0], tri[1], tri[2]].map(|i| Vec3::from_array(pos[i as usize]));
        let mid = (v[0] + v[1] + v[2]) / 3.0;
        for (v, &i) in v.iter().zip(tri) {
            p.push((mid + (*v - mid) * grow).to_array());
            t.push(uv[i as usize]);
        }
    }
    let count = p.len() as u32;
    Mesh::new(PrimitiveTopology::TriangleList, RenderAssetUsages::RENDER_WORLD)
        .with_inserted_attribute(Mesh::ATTRIBUTE_POSITION, p)
        .with_inserted_attribute(Mesh::ATTRIBUTE_UV_0, t)
        .with_inserted_indices(Indices::U32((0..count).collect()))
}

/// Merges the instances of a cell into one mesh: every prop shares the white vertex-colour
/// material, so one entity per cell is enough (every mesh entity is reprocessed by the
/// renderer on an origin shift, so fewer entities mean shorter shift frames).
fn build_cell(geoms: &HashMap<String, PropGeom>, props: &[(String, Option<String>)], center: [f64; 3], instances: &[Instance], far: bool, far_trees: bool) -> CellOut {
    let geom = |inst: &Instance| {
        let (plain, rare) = &props[inst.entry as usize];
        let prop = if inst.rare { rare.as_ref().unwrap_or(plain) } else { plain };
        far.then(|| geoms.get(&format!("{prop}_far"))).flatten().or_else(|| geoms.get(prop.as_str()))
    };
    let (nv, ni) = instances.iter().filter_map(|i| geom(i)).fold((0, 0), |(v, i), g| (v + g.positions.len(), i + g.indices.len()));
    let mut pos: Vec<[f32; 3]> = Vec::with_capacity(nv);
    let mut nrm: Vec<[f32; 3]> = Vec::with_capacity(nv);
    let mut uv = Vec::with_capacity(nv);
    let mut offsets = far_trees.then(|| Vec::with_capacity(nv));
    let mut col: Vec<[f32; 4]> = Vec::with_capacity(nv);
    let mut idx: Vec<u32> = Vec::with_capacity(ni);
    let (mut lo, mut hi) = (Vec3::splat(f32::MAX), Vec3::splat(f32::MIN));
    for inst in instances {
        let Some(g) = geom(inst) else { continue };
        let base = pos.len() as u32;
        let [x, u, z] = inst.basis.map(Vec3::from_array);
        let at = Vec3::from_array(inst.pos);
        let mut tint = plant_tint(inst);
        let mut spread = 1.0;
        let mut width = 1.0;
        let mut lean = 0.0;
        if let Some(coords) = &g.canopy {
            uv.extend_from_slice(coords);
            // Small crowns have more fresh growth. Retain the local biome colour.
            let young = (1.8 - inst.scale).clamp(0.0, 1.0);
            // The same size and orientation drive both detail levels.
            spread = 1.07 - 0.21 * young + 0.24 * x.x;
            width = spread * (0.96 + 0.24 * z.z);
            lean = 0.16 * x.z;
            tint[0] *= 1.24 + young * 0.26;
            tint[1] *= 1.18 + young * 0.12;
        } else {
            // Vary only loose stones. Keep arches and landmark silhouettes intact.
            if g.loose_stone {
                width = 0.94 + 0.21 * x.x;
                spread = 1.0 + 0.17 * x.z;
                lean = 0.32 * (x.x - z.x);
            }
            // A constant sample of the white swatch leaves untextured props intact.
            uv.resize(uv.len() + g.positions.len(), [0.75, 0.06]);
        }
        // Wood takes only a little of the leaves' colour.
        let grey = (tint[0] + tint[1] + tint[2]) / 3.0;
        let wood = tint.map(|t| 0.3 * t + 0.35 * grey + 0.12);
        for ((p, nm), c) in g.positions.iter().zip(&g.normals).zip(&g.colors) {
            let height = p[1];
            let p = Vec3::from_array(*p) * inst.scale;
            let w = at + x * (p.x * width + p.y * lean) + u * p.y + z * (p.z * spread);
            lo = lo.min(w);
            hi = hi.max(w);
            pos.push(w.to_array());
            if let Some(offsets) = &mut offsets {
                // UV1 holds the vector from the root. Two 12-bit coordinates
                // share one exact f32 integer (1/32 m resolution within 64 m).
                let d = w - at;
                let encode = |v: f32| (v * 32.0).round().clamp(-2048.0, 2047.0) + 2048.0;
                offsets.push([encode(d.x) * 4096.0 + encode(d.z), d.y]);
            }
            let mut n = Vec3::from_array(*nm);
            if g.canopy.is_some() || g.loose_stone {
                // Inverse transpose of the stretch and lean.
                n.x /= width;
                n.y -= lean * n.x;
                n.z /= spread;
                n = n.normalize_or_zero();
            }
            nrm.push((x * n.x + u * n.y + z * n.z).to_array());
            let t = if g.rock { inst.tint.map(srgb_to_linear) } else if g.leafy && c[3] > 0.9 { wood } else { tint };
            // Bake shelter at the base in model space so it follows the prop at either LOD.
            let shelter = if g.rock || g.leafy { 0.55 + 0.45 * (height * 2.8).clamp(0.0, 1.0) } else { 1.0 };
            col.push([c[0] * t[0] * shelter, c[1] * t[1] * shelter, c[2] * t[2] * shelter, if g.rock { 0.0 } else { c[3] }]);
        }
        idx.extend(g.indices.iter().map(|i| i + base));
    }
    let mut parts = Vec::with_capacity(1);
    let mut shadow = None;
    let mut center = center;
    if !pos.is_empty() {
        // The mesh's origin in the middle of its bounds, on the ground: the cell's centre is on
        // the base sphere, and the distance fade measures from the origin on the GPU.
        let mid = (lo + hi) * 0.5;
        for p in &mut pos {
            *p = (Vec3::from_array(*p) - mid).to_array();
        }
        (lo, hi) = (lo - mid, hi - mid);
        center = [center[0] + mid.x as f64, center[1] + mid.y as f64, center[2] + mid.z as f64];
        shadow = (far_trees && SHADOW_THIN > 1).then(|| shadow_stand_in(&pos, &uv, &idx));
        let mut mesh = Mesh::new(PrimitiveTopology::TriangleList, RenderAssetUsages::RENDER_WORLD)
            .with_inserted_attribute(Mesh::ATTRIBUTE_POSITION, pos)
            .with_inserted_attribute(Mesh::ATTRIBUTE_NORMAL, nrm)
            .with_inserted_attribute(Mesh::ATTRIBUTE_COLOR, col)
            .with_inserted_attribute(Mesh::ATTRIBUTE_UV_0, uv)
            .with_inserted_indices(Indices::U32(idx));
        if let Some(offsets) = offsets {
            mesh.insert_attribute(Mesh::ATTRIBUTE_UV_1, offsets);
        }
        parts.push((mesh, Aabb::from_min_max(lo, hi)));
    }
    CellOut { center, instances: instances.len(), parts, shadow }
}

fn island_cells(planet: &PlanetRes, storeys: &[(u32, f64, f64)]) -> HashMap<Key, IslandCell> {
    let mut out = HashMap::new();
    for (i, island) in planet.pgen.islands.iter().enumerate() {
        for (storey, &(depth, ..)) in storeys.iter().enumerate() {
            let edge = edge_at(planet.radius, depth);
            let mut cells: HashMap<(i32, i32), Vec<Instance>> = HashMap::new();
            for inst in planet.pgen.island_scatter(island, storey).instances {
                let l = island.local(island.origin + planet_core::v3(f64::from(inst.pos[0]), f64::from(inst.pos[1]), f64::from(inst.pos[2])));
                cells.entry(((l[0] / edge).floor() as i32, (l[2] / edge).floor() as i32)).or_default().push(inst);
            }
            for ((x, z), mut instances) in cells {
                let centre = island.point([(f64::from(x) + 0.5) * edge, 0.0, (f64::from(z) + 0.5) * edge]);
                for inst in &mut instances {
                    let p = island.origin - centre;
                    inst.pos = [inst.pos[0] + p.x as f32, inst.pos[1] + p.y as f32, inst.pos[2] + p.z as f32];
                }
                let key = (storey as u8, ISLAND_FACE + i as u8, (x + 512) as u32, (z + 512) as u32, false);
                out.insert(key, IslandCell { centre: DVec3::new(centre.x, centre.y, centre.z), edge, instances: Arc::new(instances) });
            }
        }
    }
    out
}

fn visit(planet: &PlanetRes, cam: DVec3, face: usize, a0: f64, b0: f64, size: f64, depth: u32, target: u32, range: f64, out: &mut Vec<(usize, f64, f64, f64)>) {
    let r = planet.radius;
    let c = |a: f64, b: f64| {
        let v = cube_to_sphere(face, a, b);
        DVec3::new(v.x, v.y, v.z) * r
    };
    let centre = c(a0 + size * 0.5, b0 + size * 0.5);
    let mut bound: f64 = 0.0;
    for (a, b) in [(a0, b0), (a0 + size, b0), (a0, b0 + size), (a0 + size, b0 + size)] {
        bound = bound.max(centre.distance(c(a, b)));
    }
    // `cam` is the point under the camera on the base sphere: the height is the caller's
    // (a planet-wide relief here would make every storey walk and keep cells a kilometre out).
    if cam.distance(centre) - bound > range {
        return;
    }
    if depth == target {
        out.push((face, a0, b0, size));
        return;
    }
    let h = size * 0.5;
    for j in 0..2 {
        for k in 0..2 {
            visit(planet, cam, face, a0 + k as f64 * h, b0 + j as f64 * h, h, depth + 1, target, range, out);
        }
    }
}

#[allow(clippy::too_many_arguments)]
pub fn update_scatter(
    mut commands: Commands,
    planet: Res<PlanetRes>,
    origin: Res<RenderOrigin>,
    assets: Res<AssetServer>,
    mut view: ResMut<ScatterView>,
    mut meshes: ResMut<Assets<Mesh>>,
    mut mats: ResMut<Assets<RockMaterial>>,
    mut images: Option<ResMut<Assets<Image>>>,
    mut cost: ResMut<crate::frame_cost::FrameCost>,
) {
    let t_sys = std::time::Instant::now();
    let view = view.as_mut();
    if view.for_planet != Some(planet.id) {
        view.reset(&mut commands, &planet, &assets);
    }
    view.collect_geoms(&meshes, &assets);
    let cam = origin.view - planet.centre;
    // Over the planet's own ground, not an island's top: its plants are the ground's.
    let agl = (cam.length() - planet.radius - planet.pgen.height_at(crate::env::to_v3(cam.normalize_or_zero()))).max(0.0);
    let walk = view.walked.is_none_or(|(p, h)| p.distance(cam) > WALK_MOVE_M || (h - agl).abs() > WALK_MOVE_M);
    if walk {
        view.walked = Some((cam, agl));
        walk_cells(&mut commands, view, &planet, cam, agl, planet.above_ground(origin.view).max(0.0));
    }
    if let Some(geoms) = view.geoms.clone() {
        let mut building = view.cells.values().filter(|c| matches!(c, Cell::Building(_))).count();
        let mut started = 0;
        while building < MAX_TASKS && started < view.todo.len() {
            let (key, (face, a0, b0, size)) = view.todo[started];
            started += 1;
            let pgen = planet.pgen.clone();
            let props = view.props.clone();
            let geoms = geoms.clone();
            let (storey, far) = (key.0 as usize, key.4);
            let island = view.island_cells.get(&(key.0, key.1, key.2, key.3, false)).map(|c| (c.centre.to_array(), c.instances.clone()));
            let task = stream::spawn(stream::Kind::Plants, async move {
                let far_trees = far && storey == TREES;
                match island {
                    Some((centre, instances)) => build_cell(&geoms, &props, centre, &instances, far, far_trees),
                    None => {
                        let out = pgen.build_scatter(face, a0, b0, size, storey);
                        build_cell(&geoms, &props, out.center, &out.instances, far, far_trees)
                    }
                }
            });
            view.cells.insert(key, Cell::Building(task));
            building += 1;
        }
        view.todo.drain(..started);
    }
    let t_up = std::time::Instant::now();
    let mut uploads = 0;
    let mut building = 0;
    let keys: Vec<Key> = view.cells.iter().filter(|(_, c)| matches!(c, Cell::Building(_))).map(|(k, _)| *k).collect();
    for key in keys {
        let Some(Cell::Building(task)) = view.cells.get_mut(&key) else { continue };
        if uploads >= MAX_UPLOADS_PER_FRAME || !task.is_finished() {
            building += 1;
            continue;
        }
        let out = block_on(future::poll_once(task)).unwrap();
        let mat = view.shared_material(&mut mats, images.as_deref_mut());
        // The range it was asked for, measured to the mesh's origin (the middle of its bounds).
        let ranges = if key.1 >= ISLAND_FACE { &view.island_range } else { &view.range_now };
        let range = ranges.get(key.0 as usize).copied().unwrap_or(f64::MAX) as f32;
        let fade = VisibilityRange { start_margin: 0.0..0.0, end_margin: range * view.fade_from..range, use_aabb: false };
        let mut entities = Vec::with_capacity(out.parts.len());
        let aabbs: Vec<Aabb> = out.parts.iter().map(|p| p.1).collect();
        for (mesh, aabb) in out.parts {
            entities.push(
                commands
                    .spawn((
                        Mesh3d(meshes.add(mesh)),
                        MeshMaterial3d(mat.clone()),
                        aabb,
                        fade.clone(),
                        Transform::default(),
                        WorldPos(planet.centre + DVec3::from_array(out.center)),
                        PlanetScene(planet.id),
                        Storey(key.0),
                    ))
                    .id(),
            );
        }
        if let (Some(mesh), Some(&whole)) = (out.shadow, entities.first()) {
            let aabb = aabbs[0];
            commands.entity(whole).insert(bevy::light::NotShadowCaster);
            entities.push(
                commands
                    .spawn((
                        Mesh3d(meshes.add(mesh)),
                        MeshMaterial3d(mat.clone()),
                        aabb,
                        fade.clone(),
                        Transform::default(),
                        WorldPos(planet.centre + DVec3::from_array(out.center)),
                        PlanetScene(planet.id),
                        Storey(key.0),
                        RenderLayers::layer(SHADOW_ONLY_LAYER),
                    ))
                    .id(),
            );
        }
        cost.scatter_inst += out.instances as u32;
        cost.scatter_ents += entities.len() as u32;
        // The other version of this cell stays on screen until this one is here.
        if let Some(Cell::Shown { entities, .. }) = view.cells.remove(&twin(key)) {
            for e in entities {
                commands.entity(e).try_despawn();
            }
        }
        view.cells.insert(key, Cell::Shown { entities, instances: out.instances });
        uploads += 1;
    }
    cost.scatter_up.add(uploads as u32, t_up);
    view.pending = building + view.todo.len();
    cost.scatter_sys.add(0, t_sys);
}

fn twin(k: Key) -> Key {
    (k.0, k.1, k.2, k.3, !k.4)
}

/// `island_agl` is the height over whatever is under the camera, an island's top included: it
/// lifts the islands' ranges as `agl` lifts the planet's.
fn walk_cells(commands: &mut Commands, view: &mut ScatterView, planet: &PlanetRes, cam: DVec3, agl: f64, island_agl: f64) {
    let eye = cam;
    // Distances on the base sphere, from the point under the camera; its height over the ground
    // is `agl`, which lifts the ranges and switches storeys off.
    let cam = cam.normalize_or_zero() * planet.radius;
    let lift = (agl / ELEVATED_AT_M).clamp(0.0, 1.0);
    let mut wanted: HashMap<Key, CellSpec> = HashMap::new();
    let mut keep_range = Vec::new();
    view.range_now.clear();
    for (si, &(depth, near, far)) in view.storeys.iter().enumerate() {
        let range = near + (far - near) * lift;
        keep_range.push(range * KEEP_FACTOR);
        view.range_now.push(range.hypot(agl));
        if agl > range * 2.0 {
            continue;
        }
        let mut cells = Vec::new();
        for face in 0..6 {
            visit(planet, cam, face, -1.0, -1.0, 2.0, 0, depth, range, &mut cells);
        }
        for c in cells {
            let size = c.3;
            let mut key = (si as u8, c.0 as u8, ((c.1 + 1.0) / size).round() as u32, ((c.2 + 1.0) / size).round() as u32, false);
            // Ground cover is only ever near. A cell reaches about 0.7 of its edge from its centre.
            let near_m = (NEAR_SHARE * near).max(0.7 * edge_at(planet.radius, depth) + 30.0) * if view.cells.contains_key(&key) { NEAR_KEEP } else { 1.0 };
            key.4 = near > 100.0 && cam.distance(cell_centre(planet.radius, c.0, c.1, c.2, size)).hypot(agl) > near_m;
            wanted.insert(key, c);
        }
    }
    // Islands: the same ranges and the same change to far models, by the distance in space.
    let island_lift = (island_agl / ELEVATED_AT_M).clamp(0.0, 1.0);
    view.island_range = view.storeys.iter().map(|&(_, near, far)| near + (far - near) * island_lift).collect();
    for (&base, cell) in &view.island_cells {
        let (_, near, _) = view.storeys[base.0 as usize];
        let (range, d) = (view.island_range[base.0 as usize], eye.distance(cell.centre));
        if d - 0.71 * cell.edge > range {
            continue;
        }
        let mut key = base;
        let near_m = (NEAR_SHARE * near).max(0.7 * cell.edge + 30.0) * if view.cells.contains_key(&key) { NEAR_KEEP } else { 1.0 };
        key.4 = near > 100.0 && d > near_m;
        wanted.insert(key, (key.1 as usize, 0.0, 0.0, 0.0));
    }
    let mut drop = Vec::new();
    for key in view.cells.keys() {
        if wanted.contains_key(key) {
            continue;
        }
        if wanted.contains_key(&twin(*key)) {
            // Replaced when the wanted version is up; a build that came too late goes.
            if matches!(view.cells.get(key), Some(Cell::Building(_))) || matches!(view.cells.get(&twin(*key)), Some(Cell::Shown { .. })) {
                drop.push(*key);
            }
            continue;
        }
        if key.1 >= ISLAND_FACE {
            let cell = view.island_cells.get(&(key.0, key.1, key.2, key.3, false));
            if cell.is_none_or(|c| eye.distance(c.centre) - c.edge > view.island_range[key.0 as usize] * KEEP_FACTOR) {
                drop.push(*key);
            }
            continue;
        }
        let (depth, ..) = view.storeys[key.0 as usize];
        let size = 2.0 / (1u32 << depth) as f64;
        let (a, b) = (-1.0 + (key.2 as f64 + 0.5) * size, -1.0 + (key.3 as f64 + 0.5) * size);
        let v = cube_to_sphere(key.1 as usize, a, b);
        let centre = DVec3::new(v.x, v.y, v.z) * planet.radius;
        if cam.distance(centre) - edge_at(planet.radius, depth) > keep_range[key.0 as usize] || agl > keep_range[key.0 as usize] * 2.0 {
            drop.push(*key);
        }
    }
    for key in drop {
        if let Some(Cell::Shown { entities, .. }) = view.cells.remove(&key) {
            for e in entities {
                commands.entity(e).try_despawn();
            }
        }
    }
    let mut todo: Vec<(f64, Key, CellSpec)> = wanted
        .into_iter()
        .filter(|(k, _)| !view.cells.contains_key(k))
        .map(|(k, c)| {
            let d = match view.island_cells.get(&(k.0, k.1, k.2, k.3, false)) {
                Some(cell) => eye.distance(cell.centre),
                None => cam.distance(cell_centre(planet.radius, c.0, c.1, c.2, c.3)),
            };
            (d, k, c)
        })
        .collect();
    todo.sort_by(|a, b| a.0.total_cmp(&b.0));
    view.todo = todo.into_iter().map(|(_, k, c)| (k, c)).collect();
}

pub fn count_instances(mut view: ResMut<ScatterView>) {
    let (mut n, mut cells, mut ents) = (0, 0, 0);
    for c in view.cells.values() {
        if let Cell::Shown { entities, instances } = c {
            n += instances;
            cells += 1;
            ents += entities.len();
        }
    }
    view.instances = n;
    view.shown_cells = cells;
    view.entities = ents;
}

/// The scatter storey a cell's mesh belongs to: 0 ground cover, 1 shrubs, 2 trees.
#[derive(Component)]
struct Storey(u8);

/// The widest sun shadow cascade that draws each storey. A texel of the cascades spans about 0.04,
/// 0.24, 1.4 and 8.3 m (`look_light`): a plant smaller than a few texels leaves no shape there, yet
/// every one of its triangles is drawn again. TODO(initiator): value.
const LAST_CASCADE: [usize; 3] = [0, 1, 2];

fn thin_far_shadows(mut lights: Query<&mut bevy::camera::visibility::CascadesVisibleEntities>, plants: Query<&Storey>) {
    for mut light in &mut lights {
        for cascades in light.entities.values_mut() {
            for (i, cascade) in cascades.iter_mut().enumerate().skip(1) {
                cascade.entities.retain(|&e| plants.get(e).map_or(true, |s| i <= LAST_CASCADE[(s.0 as usize).min(2)]));
            }
        }
    }
}

pub fn plugin(app: &mut App) {
    use bevy::{camera::visibility::VisibilitySystems, light::SimulationLightSystems};
    app.add_systems(
        PostUpdate,
        thin_far_shadows.after(SimulationLightSystems::CheckLightVisibility).before(VisibilitySystems::MarkNewlyHiddenEntitiesInvisible),
    );
    app.insert_resource(ScatterView { placeholder: !app.is_plugin_added::<bevy::gltf::GltfPlugin>(), ..default() });
    app.add_systems(Update, (update_scatter, count_instances).chain().after(crate::terrain::update_terrain).in_set(crate::phases::Frame::World));
}
