//! Floating islands (spike 17, piece 5): placed models above the ground. The model's collision
//! mesh is the one source of its shape here: the game builds its collider from it, and the
//! height of the ground on top is read off the same triangles.
use crate::look::{tangent_frame, walk};
use crate::math::*;
use crate::planet::Planet;
use crate::scatter::{Instance, ScatterCell};

/// The underside's lowest point stands this high over the highest ground under the island (m).
const CLEAR_M: f64 = 400.0;
/// A point this far under the top still counts as standing on it (m): a foot or a skid sinks a
/// little into the contact.
const SINK_M: f64 = 3.0;
/// Width of a cell of the grid over the top's triangles (m).
const CELL_M: f64 = 12.0;
/// Where the main island stands, from the pole where the game starts (m east, m north).
/// Placed by hand; TODO: by seed (piece 5, step 4).
const MAIN_AT_M: [f64; 2] = [-1100.0, 1300.0];

/// Half width of the level landing place kept clear of trees, bushes and rocks (m).
const LANDING_HALF_M: f64 = 34.0;
/// Trees, bushes and rocks stand at least this far inside the break (m).
const BRINK_M: f64 = 3.0;
/// Loose rock on an island: smallest and largest (m).
const ROCK_M: [f64; 2] = [0.5, 4.0];

/// A solid part of a prop, for collision: a capsule from `a` to `b` (a ball when they are one
/// point) in the prop's own units (y up).
pub struct Solid {
    pub a: [f64; 3],
    pub b: [f64; 3],
    pub r: f64,
}

/// What of a prop can be bumped into: trunks and crowns, bushes, rocks. Ground cover nothing.
/// Read off the vertices of `content/props/<id>.glb`.
pub fn prop_solids(prop: &str) -> &'static [Solid] {
    const fn s(a: [f64; 3], b: [f64; 3], r: f64) -> Solid {
        Solid { a, b, r }
    }
    match prop {
        "tree_lolly" => &const { [s([0.15, 0.0, 0.05], [1.0, 3.6, 0.85], 0.22), s([1.0, 3.45, 0.85], [1.0, 3.85, 0.85], 1.8)] },
        "tree_stack" => &const { [s([0.14, 0.0, 0.0], [0.5, 5.0, 0.1], 0.14), s([0.64, 2.0, 0.0], [0.64, 4.4, 0.0], 1.35)] },
        "tree_crooked" => &const { [s([0.2, 0.0, 0.0], [0.43, 5.0, -1.0], 0.3), s([0.43, 4.6, -1.0], [0.43, 5.8, -1.0], 1.6)] },
        "tree_round" => &const { [s([0.0, 0.0, 0.39], [0.49, 4.6, 0.0], 0.28), s([0.49, 4.45, 0.0], [0.49, 4.95, 0.0], 2.5)] },
        "shrub_blob" => &const { [s([0.0, 0.4, 0.0], [0.0, 0.4, 0.0], 0.5)] },
        "shrub_spiky" => &const { [s([0.0, 0.3, 0.0], [0.0, 0.3, 0.0], 0.55)] },
        "rock_round" => &const { [s([-0.55, 0.35, 0.0], [0.55, 0.35, 0.0], 0.65)] },
        "rock_slab" => &const { [s([-0.4, 0.3, 0.0], [0.4, 0.3, 0.0], 0.42)] },
        _ => &[],
    }
}

const MAIN_MESH: &str = include_str!("../../../content/islands/island_main.col.json");

/// A collision mesh in the model's axes (glTF: +y up). The first `top` triangles are the ground
/// on top.
#[derive(serde::Deserialize, Debug)]
pub struct Mesh {
    pub verts: Vec<[f64; 3]>,
    pub tris: Vec<[u32; 3]>,
    pub top: usize,
}

#[derive(Debug)]
pub struct Island {
    /// The model's file under `content/islands/`, without ending.
    pub model: &'static str,
    /// The model's origin (planet space), on the level landing place.
    pub origin: V3,
    /// The model's x, y and z axes in planet space.
    pub axes: [V3; 3],
    pub mesh: Mesh,
    half_m: f64,
    cells: Vec<Vec<u32>>,
    side: usize,
}

impl Island {
    fn new(model: &'static str, mesh: &str, origin: V3, axes: [V3; 3]) -> Island {
        let mesh: Mesh = serde_json::from_str(mesh).expect("an island's collision mesh");
        let half_m = mesh.verts.iter().map(|v| v[0].abs().max(v[2].abs())).fold(0.0, f64::max) + 1.0;
        let side = (2.0 * half_m / CELL_M).ceil() as usize;
        let mut cells = vec![Vec::new(); side * side];
        let cell = |x: f64| (((x + half_m) / CELL_M) as usize).min(side - 1);
        for (i, t) in mesh.tris.iter().take(mesh.top).enumerate() {
            let p = t.map(|k| mesh.verts[k as usize]);
            let span = |a: usize| (cell(p.iter().map(|v| v[a]).fold(f64::MAX, f64::min)), cell(p.iter().map(|v| v[a]).fold(f64::MIN, f64::max)));
            let ((x0, x1), (z0, z1)) = (span(0), span(2));
            for z in z0..=z1 {
                for x in x0..=x1 {
                    cells[z * side + x].push(i as u32);
                }
            }
        }
        Island { model, origin, axes, mesh, half_m, cells, side }
    }

    /// The model's lowest point under its origin (m, negative).
    pub fn lowest_m(&self) -> f64 {
        self.mesh.verts.iter().map(|v| v[1]).fold(0.0, f64::min)
    }

    /// Model coordinates of a planet-space point.
    pub fn local(&self, p: V3) -> [f64; 3] {
        let q = p - self.origin;
        self.axes.map(|a| q.dot(a))
    }

    pub fn point(&self, l: [f64; 3]) -> V3 {
        self.origin + self.axes[0] * l[0] + self.axes[1] * l[1] + self.axes[2] * l[2]
    }

    /// The break: every outer edge of the ground, as its two ends and the third corner of its
    /// triangle (model coordinates).
    pub fn brink(&self) -> Vec<([f64; 3], [f64; 3], [f64; 3])> {
        let mut edges = std::collections::BTreeMap::new();
        for t in self.mesh.tris.iter().take(self.mesh.top) {
            for k in 0..3 {
                let (a, b, c) = (t[k], t[(k + 1) % 3], t[(k + 2) % 3]);
                edges.entry((a.min(b), a.max(b))).and_modify(|e: &mut (u32, u32)| e.1 += 1).or_insert((c, 1));
            }
        }
        let v = |k: u32| self.mesh.verts[k as usize];
        edges.into_iter().filter(|(_, (_, n))| *n == 1).map(|((a, b), (c, _))| (v(a), v(b), v(c))).collect()
    }

    /// The top's height (model y) over model (x, z); `None` past the edge.
    pub fn top_at(&self, x: f64, z: f64) -> Option<f64> {
        if x.abs() >= self.half_m || z.abs() >= self.half_m {
            return None;
        }
        let cell = |x: f64| (((x + self.half_m) / CELL_M) as usize).min(self.side - 1);
        self.cells[cell(z) * self.side + cell(x)]
            .iter()
            .filter_map(|&i| {
                let [a, b, c] = self.mesh.tris[i as usize].map(|k| self.mesh.verts[k as usize]);
                let d = (b[2] - c[2]) * (a[0] - c[0]) + (c[0] - b[0]) * (a[2] - c[2]);
                if d.abs() < 1e-9 {
                    return None;
                }
                let u = ((b[2] - c[2]) * (x - c[0]) + (c[0] - b[0]) * (z - c[2])) / d;
                let v = ((c[2] - a[2]) * (x - c[0]) + (a[0] - c[0]) * (z - c[2])) / d;
                let w = 1.0 - u - v;
                (u >= -1e-9 && v >= -1e-9 && w >= -1e-9).then(|| u * a[1] + v * b[1] + w * c[1])
            })
            .reduce(f64::max)
    }
}

impl Planet {
    /// Places the islands over the finished ground (switch `islands`).
    pub(crate) fn lay_islands(&self) -> Vec<Island> {
        if !self.recipe.pieces.islands {
            return Vec::new();
        }
        let pole = v3(0.0, 1.0, 0.0);
        let (e0, n0) = tangent_frame(pole);
        let [east_m, north_m] = MAIN_AT_M;
        let m = (east_m * east_m + north_m * north_m).sqrt();
        let up = walk(pole, (e0 * east_m + n0 * north_m) * (1.0 / m), m, self.radius);
        let (east, north) = tangent_frame(up);
        let mut island = Island::new("island_main", MAIN_MESH, up * self.radius, [east, up, -north]);
        // Over the highest ground under it, the sea included.
        let mut ground = self.sea;
        for i in -10..=10 {
            for j in -10..=10 {
                let d = (up + (east * f64::from(i) + north * f64::from(j)) * (island.half_m / 10.0 / self.radius)).normalized();
                ground = ground.max(self.height_at(d));
            }
        }
        island.origin = up * (self.radius + ground + CLEAR_M - island.lowest_m());
        vec![island]
    }

    /// The biome row of the ground under an island: its top takes its colours and plants.
    pub fn island_biome(&self, island: &Island) -> u8 {
        let dir = island.origin.normalized();
        let face = face_of(dir);
        let (a, b) = sphere_to_face_ab(face, dir);
        let (h, fields) = self.height_ab(face, a, b, dir);
        self.biome_for(h - self.sea, &fields, self.stamp_height(dir).1)
    }

    /// The props of one storey on an island's top: the planet's own scatter, with the tables of
    /// the biome below. Positions are relative to the island's origin, which is the centre.
    pub fn island_scatter(&self, island: &Island, storey: usize) -> ScatterCell {
        let mut out = ScatterCell { center: island.origin.arr(), instances: Vec::new() };
        let Some((name, st)) = self.scatter.storeys.get(storey) else { return out };
        let biome = self.island_biome(island);
        let row = self.recipe.biomes.iter().find(|b| b.id == biome);
        let mults = self.scatter.mult.iter().find(|(id, _)| *id == biome).map(|(_, m)| m.as_slice()).unwrap_or(&[]);
        let specs: Vec<_> = self.recipe.scatter.groups.iter().flat_map(|g| g.entries.iter()).collect();
        // Plants of the shore alone have nothing to do up here.
        let mine: Vec<usize> = (0..self.scatter.entries.len()).filter(|&i| self.scatter.entries[i].storey == storey && specs[i].height_above_sea_m[1] > 100.0).collect();
        if mine.is_empty() {
            return out;
        }
        let below = island.origin.normalized();
        let place = self.regions.place_at(below, self.height_at(below));
        let key = hash(self.recipe.seed as u32 ^ (storey as u32).wrapping_mul(0x632BE5AB), 6, 0, 0, 0);
        let n = (2.0 * island.half_m / st.spacing_m).ceil() as u32;
        let cell = 2.0 * island.half_m / f64::from(n);
        let up = island.axes[1];
        let mut w = vec![0.0f32; mine.len()];
        for ci in 0..n {
            for cj in 0..n {
                let h = |salt: u32| hash01(key, 0, ci, cj, salt);
                let x = -island.half_m + (f64::from(ci) + f64::from(h(0))) * cell;
                let z = -island.half_m + (f64::from(cj) + f64::from(h(1))) * cell;
                let Some(y) = island.top_at(x, z) else { continue };
                let p = self.p32(island.point([x, y, z]).normalized());
                // Trees stand in groves, whatever the planet's forest mask says at this spot.
                let grove = (name == "tree").then(|| smoothstep(-0.15, 0.3, crate::rivers::vnoise(island.point([x, 0.0, z]) * (1.0 / 48.0))) as f32);
                let mut total = 0.0;
                for (k, &i) in mine.iter().enumerate() {
                    let e = &self.scatter.entries[i];
                    w[k] = e.weight * mults.get(i).copied().unwrap_or(1.0) * grove.unwrap_or_else(|| self.mask_weight(e.mask, p));
                    total += w[k];
                }
                let u = h(2) * total.max(1.0);
                if u >= total {
                    continue;
                }
                let (mut acc, mut k) = (0.0, 0);
                while k + 1 < mine.len() && acc + w[k] <= u {
                    acc += w[k];
                    k += 1;
                }
                let i = mine[k];
                let (e, spec) = (&self.scatter.entries[i], specs[i]);
                let low = name == "ground";
                if !low && x.abs().max(z.abs()) < LANDING_HALF_M {
                    continue;
                }
                let edge = if low { 0.6 } else { BRINK_M };
                if [(edge, 0.0), (-edge, 0.0), (0.0, edge), (0.0, -edge)].iter().any(|&(dx, dz)| island.top_at(x + dx, z + dz).is_none()) {
                    continue;
                }
                let slope = |dx: f64, dz: f64| (island.top_at(x + dx, z + dz).unwrap_or(y) - island.top_at(x - dx, z - dz).unwrap_or(y)) / (2.0 * dx.max(dz));
                let (gx, gz) = (slope(0.5, 0.0), slope(0.0, 0.5));
                let cos = 1.0 / (1.0 + gx * gx + gz * gz).sqrt();
                if cos < e.cos_slope[0] - 1e-9 || cos > e.cos_slope[1] + 1e-9 {
                    continue;
                }
                let mut scale = spec.scale[0] + (spec.scale[1] - spec.scale[0]) * h(3);
                if let Some(sizes) = self.recipe.piece_data.regions.as_ref().filter(|_| self.recipe.pieces.regions).map(|s| &s.trees)
                    && let Some(&model) = sizes.model_m.get(&spec.mesh)
                {
                    scale = ((sizes.normal_m[0] + (sizes.normal_m[1] - sizes.normal_m[0]) * f64::from(h(3))) / model) as f32;
                }
                let rock = ["boulder", "slab"].contains(&spec.mesh.as_str());
                if rock {
                    let size = ROCK_M[0] * (ROCK_M[1] / ROCK_M[0]).powf(f64::from(h(3)).powf(2.5));
                    scale = (size / if spec.mesh == "slab" { 1.7 } else { 2.4 }) as f32;
                }
                let mut tint = row.map(|b| b.tints.get(&spec.tint).copied().unwrap_or(b.color)).unwrap_or([1.0; 3]);
                if (rock || spec.tint == "foliage")
                    && let (Some(spec_r), Some(place)) = (&self.recipe.piece_data.regions, place)
                {
                    let own = spec_r.rock(place.kind);
                    if let Some(own) = if rock { Some(own.color) } else { own.foliage } {
                        tint = crate::look::lerp3(tint, own, place.weight as f32);
                    }
                }
                let v = 0.88 + 0.24 * h(4);
                // The axes with a turn about up.
                let yaw = f64::from(h(5)) * std::f64::consts::TAU;
                let bx = island.axes[0] * yaw.cos() + island.axes[2] * yaw.sin();
                let bz = bx.cross(up);
                let o = island.point([x, y - spec.sink_m * f64::from(scale), z]) - island.origin;
                let f = |v: V3| [v.x as f32, v.y as f32, v.z as f32];
                out.instances.push(Instance { entry: i as u16, rare: false, pos: f(o), basis: [f(bx), f(up), f(bz)], scale, tint: tint.map(|t| t * v) });
            }
        }
        // Loose rock along the break, so that the edge is no clean line.
        if name == "shrub"
            && let Some(&i) = mine.iter().find(|&&i| specs[i].mesh == "boulder")
        {
            let spec = specs[i];
            for (k, (a, b, inner)) in island.brink().into_iter().enumerate() {
                let h = |salt: u32| hash01(key, 1, k as u32, 0, salt);
                // One to about every ten metres of the break, however finely it is cut.
                let length = (0..3).map(|c| (b[c] - a[c]).powi(2)).sum::<f64>().sqrt();
                if f64::from(h(0)) > length / 10.0 {
                    continue;
                }
                // Between the break's two points, a step inwards.
                let t = f64::from(h(1));
                let edge: [f64; 3] = std::array::from_fn(|c| a[c] + (b[c] - a[c]) * t);
                let inward: [f64; 3] = std::array::from_fn(|c| inner[c] - edge[c]);
                let far = inward.iter().map(|v| v * v).sum::<f64>().sqrt().max(1e-6);
                let size = 0.3 + 0.8 * f64::from(h(2)).powi(2);
                let back = (0.8 + 1.5 * f64::from(h(3))) / far.max(1.0);
                let at: [f64; 3] = std::array::from_fn(|c| edge[c] + inward[c] * back);
                let yaw = f64::from(h(4)) * std::f64::consts::TAU;
                let bx = island.axes[0] * yaw.cos() + island.axes[2] * yaw.sin();
                let o = island.point([at[0], at[1] - 0.12 * size, at[2]]) - island.origin;
                let f = |v: V3| [v.x as f32, v.y as f32, v.z as f32];
                let tint = row.map(|r| r.tints.get(&spec.tint).copied().unwrap_or(r.color)).unwrap_or([1.0; 3]);
                let tint = match (&self.recipe.piece_data.regions, place) {
                    (Some(spec_r), Some(p)) => crate::look::lerp3(tint, spec_r.rock(p.kind).color, p.weight as f32),
                    _ => tint,
                };
                let v = 0.8 + 0.3 * h(5);
                out.instances.push(Instance { entry: i as u16, rare: false, pos: f(o), basis: [f(bx), f(up), f(bx.cross(up))], scale: (size / 2.4) as f32, tint: tint.map(|t| t * v) });
            }
        }
        out
    }

    /// The ground under a planet-space point, as a height over the base radius: an island's top
    /// when the point is over one, else the terrain.
    pub fn ground_under(&self, p: V3) -> f64 {
        for i in &self.islands {
            let l = i.local(p);
            if let Some(top) = i.top_at(l[0], l[2])
                && l[1] > top - SINK_M
            {
                return i.point([l[0], top, l[2]]).length() - self.radius;
            }
        }
        self.height_at(p.normalized())
    }
}
