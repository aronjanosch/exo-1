//! Floating islands (terrain piece `islands`): static colliders from the island's collision mesh
//! and the solid parts of its props, in every build like the ground ring; the model and the
//! props to look at where there is a view. The model is rock and soil only. It is drawn with the
//! planet's own terrain and rock materials, its colours taken from the ground below.
use crate::Layer;
use crate::env::{PlanetRes, from_v3};
use crate::origin::WorldPos;
use crate::scatter::{ScatterView, build_cell};
use crate::terrain::{PlanetScene, Terrain};
use crate::terrain_material::{ATTRIBUTE_MORPH_DELTA, ATTRIBUTE_MORPH_NORMAL, ATTRIBUTE_SURFACE, TerrainMaterial, srgb_to_linear};
use avian3d::prelude::*;
use bevy::asset::RenderAssetUsages;
use bevy::camera::primitives::Aabb;
use bevy::camera::visibility::VisibilityRange;
use bevy::math::{DMat3, DQuat, DVec3};
use bevy::mesh::{Indices, PrimitiveTopology, VertexAttributeValues};
use bevy::prelude::*;
use planet_core::islands::{Island, prop_solids};

/// The model changes to its far mesh over this range of the camera's distance (m).
const FAR_FROM_M: [f32; 2] = [1400.0, 1600.0];
/// Props are merged per tile of this width (m), so near ones can be drawn alone; ground cover,
/// which is many and only near, in smaller ones.
const TILE_M: f64 = 80.0;
const GROUND_TILE_M: f64 = 40.0;
/// Ground cover ends here, bushes here, and trees change to their far models here (m, from a
/// tile's middle: about the planet's own ranges).
const GROUND_END_M: f32 = 70.0;
const SHRUB_END_M: f32 = 300.0;
const TREE_FAR_M: f32 = 130.0;
/// The soil under the turf, and how much a crack darkens the rock.
const SOIL: [f32; 3] = [0.36, 0.27, 0.18];
const CRACK_DARK: f32 = 0.55;

#[derive(Component)]
pub struct IslandBody(warp_core::PlanetId);

fn pose(planet: &PlanetRes, island: &Island) -> (DVec3, DQuat) {
    let [x, y, z] = island.axes.map(from_v3);
    (planet.centre + from_v3(island.origin), DQuat::from_mat3(&DMat3::from_cols(x, y, z)))
}

/// The capsules of every prop on the island, relative to its origin.
fn prop_shapes(planet: &PlanetRes, island: &Island) -> Vec<(Position, Rotation, Collider)> {
    let entries = planet.pgen.scatter_entries();
    let mut out = Vec::new();
    for storey in 0..planet.pgen.storeys().len() {
        for inst in planet.pgen.island_scatter(island, storey).instances {
            let [x, y, z] = inst.basis.map(|a| Vec3::from_array(a).as_dvec3());
            let at = Vec3::from_array(inst.pos).as_dvec3();
            let scale = f64::from(inst.scale);
            let place = |p: [f64; 3]| at + (x * p[0] + y * p[1] + z * p[2]) * scale;
            for s in prop_solids(&entries[inst.entry as usize].prop) {
                let (a, b, r) = (place(s.a), place(s.b), s.r * scale);
                let (pos, shape) = if s.a == s.b { (a, Collider::sphere(r as f32)) } else { (DVec3::ZERO, Collider::capsule_endpoints(r as f32, a.as_vec3(), b.as_vec3())) };
                out.push((Position(pos), Rotation::default(), shape));
            }
        }
    }
    out
}

fn spawn_bodies(mut commands: Commands, planet: Res<PlanetRes>, standing: Query<(Entity, &IslandBody)>) {
    if standing.iter().any(|(_, b)| b.0 == planet.id) {
        return;
    }
    for (e, _) in &standing {
        commands.entity(e).despawn();
    }
    for island in &planet.pgen.islands {
        let (at, rot) = pose(&planet, island);
        let verts: Vec<DVec3> = island.mesh.verts.iter().map(|&v| DVec3::from_array(v)).collect();
        let layers = CollisionLayers::new(Layer::World, LayerMask::ALL);
        commands.spawn((IslandBody(planet.id), RigidBody::Static, Collider::trimesh(verts, island.mesh.tris.clone()), Position(at), Rotation(rot.as_quat()), layers));
        let props = prop_shapes(&planet, island);
        if !props.is_empty() {
            commands.spawn((IslandBody(planet.id), RigidBody::Static, Collider::compound(props), Position(at), layers));
        }
    }
}

/// A model waiting for its mesh, and the material both of them share.
#[derive(Component)]
struct IslandModel {
    island: usize,
    far: bool,
    source: Handle<Mesh>,
}

#[derive(Resource, Default)]
struct IslandView {
    material: Option<Handle<TerrainMaterial>>,
    /// Which planet's props are spawned.
    props_of: Option<warp_core::PlanetId>,
}

/// What the terrain's vertices carry, read off the ground under the island.
struct Ground {
    colour: [f32; 4],
    rock: [f32; 4],
    surface: [u32; 4],
}

fn ground_below(planet: &PlanetRes, island: &Island) -> Ground {
    let dir = island.origin.normalized();
    let face = planet_core::face_of(dir);
    let (a, b) = planet_core::sphere_to_face_ab(face, dir);
    // A chunk some 90 m wide: its middle vertex.
    let size = 2.0 / 512.0;
    let out = planet.pgen.build_chunk(face, ((a + 1.0) / size).floor() * size - 1.0, ((b + 1.0) / size).floor() * size - 1.0, size);
    let k = out.colors.len() / 2;
    let lin = |c: [f32; 4]| [srgb_to_linear(c[0]), srgb_to_linear(c[1]), srgb_to_linear(c[2]), c[3]];
    Ground { colour: lin(out.colors[k]), rock: lin(out.rock[k]), surface: out.surface[k] }
}

/// The model as a terrain mesh: turf and rock in the ground's colours, soil under the turf, the
/// rock cut as the mountains' slate is, darker in the cracks.
fn terrain_mesh(model: &Mesh, ground: &Ground) -> Option<Mesh> {
    let Some(VertexAttributeValues::Float32x3(pos)) = model.attribute(Mesh::ATTRIBUTE_POSITION) else { return None };
    let Some(VertexAttributeValues::Float32x3(normals)) = model.attribute(Mesh::ATTRIBUTE_NORMAL) else { return None };
    let marks: Vec<[f32; 4]> = match model.attribute(Mesh::ATTRIBUTE_COLOR)? {
        VertexAttributeValues::Float32x4(c) => c.clone(),
        VertexAttributeValues::Unorm8x4(c) => c.iter().map(|c| c.map(|v| v as f32 / 255.0)).collect(),
        VertexAttributeValues::Unorm16x4(c) => c.iter().map(|c| c.map(|v| v as f32 / 65535.0)).collect(),
        _ => return None,
    };
    let soil = SOIL.map(srgb_to_linear);
    let n = pos.len();
    let (mut colour, mut uv0, mut uv1, mut ground_b, mut surface) = (Vec::with_capacity(n), Vec::with_capacity(n), Vec::with_capacity(n), Vec::with_capacity(n), Vec::with_capacity(n));
    for mark in &marks {
        let [is_soil, crack] = [mark[0], mark[1]];
        let mix = |a: f32, b: f32, t: f32| a + (b - a) * t;
        let turf = [0, 1, 2].map(|k| mix(ground.colour[k], soil[k], is_soil));
        let dark = 1.0 - CRACK_DARK * crack;
        let rock = [0, 1, 2].map(|k| mix(ground.rock[k], soil[k], is_soil) * dark);
        // Alpha 0: no snow cap up here.
        colour.push([turf[0], turf[1], turf[2], 0.0]);
        ground_b.push([turf[0], turf[1], turf[2], 0.0]);
        uv0.push([rock[0], rock[1]]);
        // Banded as the cliffs' beds (the strata share).
        uv1.push([rock[2], 1.0 - is_soil]);
        // Word 0 is the rock kinds' weights: sediment, granite, basalt, slate (`surface.rs`).
        // Half sediment (the beds), half slate (the mountains' cut faces).
        let slate = ((1.0 - is_soil) * (1.0 - 0.6 * crack) * 128.0).round() as u32;
        let mut s = ground.surface;
        s[0] = (255 - slate) | slate << 24;
        surface.push(s);
    }
    let morph: Vec<[i8; 4]> = normals.iter().map(|n| [(n[0] * 127.0) as i8, (n[1] * 127.0) as i8, (n[2] * 127.0) as i8, 0]).collect();
    let indices: Vec<u32> = match model.indices()? {
        Indices::U16(i) => i.iter().map(|&v| u32::from(v)).collect(),
        Indices::U32(i) => i.clone(),
    };
    Some(
        Mesh::new(PrimitiveTopology::TriangleList, RenderAssetUsages::RENDER_WORLD)
            .with_inserted_attribute(Mesh::ATTRIBUTE_POSITION, pos.clone())
            .with_inserted_attribute(Mesh::ATTRIBUTE_NORMAL, normals.clone())
            .with_inserted_attribute(Mesh::ATTRIBUTE_COLOR, colour)
            .with_inserted_attribute(Mesh::ATTRIBUTE_UV_0, uv0)
            .with_inserted_attribute(Mesh::ATTRIBUTE_UV_1, uv1)
            .with_inserted_attribute(Mesh::ATTRIBUTE_TANGENT, ground_b)
            .with_inserted_attribute(ATTRIBUTE_SURFACE, VertexAttributeValues::Uint32x4(surface))
            .with_inserted_attribute(ATTRIBUTE_MORPH_DELTA, vec![[0.0f32; 3]; n])
            .with_inserted_attribute(ATTRIBUTE_MORPH_NORMAL, VertexAttributeValues::Snorm8x4(morph))
            .with_inserted_indices(Indices::U32(indices)),
    )
}

/// The terrain's material without its far maps (they are pictures of the ground below) and
/// without morphing; kept in step with the terrain's centre and light.
fn follow_material(mut view: ResMut<IslandView>, terrain: Option<Res<Terrain>>, mut mats: ResMut<Assets<TerrainMaterial>>) {
    let Some(source) = terrain.as_ref().and_then(|t| mats.get(&t.material)) else { return };
    let mine = view.material.as_ref().and_then(|h| mats.get(h));
    if mine.is_some_and(|m| m.extension.look.centre == source.extension.look.centre && m.extension.sky == source.extension.sky && m.extension.basalt == source.extension.basalt) {
        return;
    }
    let mut copy = source.clone();
    copy.extension.far = default();
    copy.extension.far_color = None;
    copy.extension.far_normal = None;
    copy.extension.morph.on.x = 0.0;
    match &view.material {
        Some(h) => {
            let _ = mats.insert(h.id(), copy);
        }
        None => view.material = Some(mats.add(copy)),
    }
}

fn spawn_models(mut commands: Commands, planet: Res<PlanetRes>, assets: Res<AssetServer>, standing: Query<&PlanetScene, With<IslandModel>>) {
    // The terrain despawns a planet's scene, these with it: spawn whenever this planet's are
    // not standing.
    if standing.iter().any(|s| s.0 == planet.id) {
        return;
    }
    for (index, island) in planet.pgen.islands.iter().enumerate() {
        let (at, rot) = pose(&planet, island);
        for far in [false, true] {
            let name = format!("islands/{}{}.glb", island.model, if far { "_far" } else { "" });
            let source: Handle<Mesh> = assets.load(GltfAssetLabel::Primitive { mesh: 0, primitive: 0 }.from_asset(name));
            let [a, b] = FAR_FROM_M;
            let range = if far {
                VisibilityRange { start_margin: a..b, end_margin: 1.0e7..1.1e7, use_aabb: false }
            } else {
                VisibilityRange { start_margin: 0.0..0.0, end_margin: a..b, use_aabb: false }
            };
            commands.spawn((IslandModel { island: index, far, source }, range, Transform::from_rotation(rot.as_quat()), Visibility::default(), WorldPos(at), PlanetScene(planet.id)));
        }
    }
}

/// Gives a model its mesh and material once both are there.
fn dress_models(
    mut commands: Commands,
    planet: Res<PlanetRes>,
    view: Res<IslandView>,
    mut meshes: ResMut<Assets<Mesh>>,
    bare: Query<(Entity, &IslandModel), Without<Mesh3d>>,
) {
    let Some(material) = view.material.clone() else { return };
    for (e, model) in &bare {
        let Some(island) = planet.pgen.islands.get(model.island) else { continue };
        let Some(mesh) = meshes.get(&model.source).and_then(|m| terrain_mesh(m, &ground_below(&planet, island))) else { continue };
        commands.entity(e).insert((Mesh3d(meshes.add(mesh)), MeshMaterial3d(material.clone())));
        debug!("island model {} (far {}) is up", island.model, model.far);
    }
}

/// The islands' props, once the scatter has its meshes: per storey and tile one merged mesh.
fn spawn_props(mut commands: Commands, planet: Res<PlanetRes>, mut view: ResMut<IslandView>, mut scatter: ResMut<ScatterView>, mut meshes: ResMut<Assets<Mesh>>, mut rocks: ResMut<Assets<crate::terrain_material::RockMaterial>>) {
    if view.props_of == Some(planet.id) {
        return;
    }
    let Some((geoms, props, material)) = scatter.kit(planet.id, &mut rocks) else { return };
    view.props_of = Some(planet.id);
    for island in &planet.pgen.islands {
        let origin = planet.centre + from_v3(island.origin);
        for (storey, (name, _)) in planet.pgen.storeys().iter().enumerate() {
            let cell = planet.pgen.island_scatter(island, storey);
            let mut tiles: std::collections::BTreeMap<(i32, i32), Vec<planet_core::Instance>> = Default::default();
            let width = if name == "ground" { GROUND_TILE_M } else { TILE_M };
            for inst in cell.instances {
                let l = island.local(island.origin + planet_core::v3(f64::from(inst.pos[0]), f64::from(inst.pos[1]), f64::from(inst.pos[2])));
                tiles.entry(((l[0] / width).floor() as i32, (l[2] / width).floor() as i32)).or_default().push(inst);
            }
            let tree = name == "tree";
            if tree {
                let all: Vec<planet_core::Instance> = tiles.values().flatten().cloned().collect();
                if let Some((mesh, aabb)) = far_crowns(&all) {
                    let [a, b] = FAR_FROM_M;
                    let range = VisibilityRange { start_margin: a..b, end_margin: 1.0e7..1.1e7, use_aabb: false };
                    commands.spawn((Mesh3d(meshes.add(mesh)), MeshMaterial3d(material.clone()), aabb, range, Transform::default(), WorldPos(origin), PlanetScene(planet.id)));
                }
            }
            // (The ranges of VisibilityRange are from the camera to the mesh's origin.)
            let near = |end: f32| VisibilityRange { start_margin: 0.0..0.0, end_margin: end * 0.85..end, use_aabb: false };
            let ranges: Vec<(bool, VisibilityRange)> = match name.as_str() {
                "ground" => vec![(false, near(GROUND_END_M))],
                "shrub" => vec![(false, near(SHRUB_END_M))],
                _ if tree => vec![
                    (false, near(TREE_FAR_M)),
                    (true, VisibilityRange { start_margin: TREE_FAR_M * 0.85..TREE_FAR_M, end_margin: FAR_FROM_M[0]..FAR_FROM_M[1], use_aabb: false }),
                ],
                _ => vec![(false, near(SHRUB_END_M))],
            };
            for instances in tiles.values() {
                for (far, range) in &ranges {
                    let out = build_cell(&geoms, &props, cell.center, instances, *far);
                    let at = planet.centre + DVec3::from_array(out.center);
                    for (mesh, aabb) in out.parts {
                        commands.spawn((Mesh3d(meshes.add(mesh)), MeshMaterial3d(material.clone()), aabb, range.clone(), Transform::default(), WorldPos(at), PlanetScene(planet.id)));
                    }
                }
            }
            info!("island props on {}: {} of storey {name} in {} tiles (biome {}), around {origin:.0?}", island.model, tiles.values().map(Vec::len).sum::<usize>(), tiles.len(), planet.pgen.island_biome(island));
        }
    }
}

/// The groves from far off: for every second tree a crown of four triangles in its colour, so
/// that the whole island stays within 5,000.
fn far_crowns(trees: &[planet_core::Instance]) -> Option<(Mesh, Aabb)> {
    // A tetrahedron's corners and faces, wound outwards.
    const CORNERS: [[f32; 3]; 4] = [[0.0, 1.0, 0.0], [0.94, -0.33, 0.0], [-0.47, -0.33, 0.82], [-0.47, -0.33, -0.82]];
    const FACES: [[usize; 3]; 4] = [[0, 2, 1], [0, 3, 2], [0, 1, 3], [1, 2, 3]];
    let (mut pos, mut normals, mut colours) = (Vec::new(), Vec::new(), Vec::new());
    for tree in trees.iter().step_by(2) {
        let [x, up, z] = tree.basis.map(Vec3::from_array);
        // The tree models are some 6 m high at scale 1, their crowns in the upper half.
        let height = 6.0 * tree.scale;
        let middle = Vec3::from_array(tree.pos) + up * (0.65 * height);
        let corner = |k: usize| middle + (x * CORNERS[k][0] + up * CORNERS[k][1] + z * CORNERS[k][2]) * (0.45 * height);
        let tint = tree.tint.map(srgb_to_linear);
        for face in FACES {
            let p = face.map(corner);
            let n = (p[1] - p[0]).cross(p[2] - p[0]).normalize_or_zero();
            for v in p {
                pos.push(v.to_array());
                normals.push(n.to_array());
                colours.push([tint[0] * 0.55, tint[1] * 0.55, tint[2] * 0.55, 1.0]);
            }
        }
    }
    let lo = pos.iter().fold(Vec3::MAX, |a, &p| a.min(Vec3::from_array(p)));
    let hi = pos.iter().fold(Vec3::MIN, |a, &p| a.max(Vec3::from_array(p)));
    (!pos.is_empty()).then(|| {
        let mesh = Mesh::new(PrimitiveTopology::TriangleList, RenderAssetUsages::RENDER_WORLD)
            .with_inserted_attribute(Mesh::ATTRIBUTE_POSITION, pos)
            .with_inserted_attribute(Mesh::ATTRIBUTE_NORMAL, normals)
            .with_inserted_attribute(Mesh::ATTRIBUTE_COLOR, colours);
        (mesh, Aabb::from_min_max(lo, hi))
    })
}

/// The colliders: every build.
pub fn plugin(app: &mut App) {
    app.add_systems(Update, spawn_bodies.in_set(crate::phases::Frame::Sync));
}

/// The models and props: where scenery is drawn.
pub fn view_plugin(app: &mut App) {
    app.init_resource::<IslandView>();
    app.add_systems(Update, (follow_material, spawn_models, dress_models, spawn_props).chain().after(crate::terrain::update_terrain).in_set(crate::phases::Frame::World));
}
