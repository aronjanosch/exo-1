//! Floating islands (spike 17, piece 5): placed models above the ground. The model's collision
//! mesh is the one source of its shape here: the game builds its collider from it, and the
//! height of the ground on top is read off the same triangles.
use crate::look::{tangent_frame, walk};
use crate::math::*;
use crate::layout::Code;
use crate::planet::Planet;
use crate::scatter::{Instance, ScatterCell};

/// A point this far under the top still counts as standing on it (m): a foot or a skid sinks a
/// little into the contact.
const SINK_M: f64 = 3.0;
/// Width of a cell of the grid over the top's triangles (m).
const CELL_M: f64 = 12.0;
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

/// One of the four models of `art/islands/island.py`.
struct Model {
    name: &'static str,
    col: &'static [u8],
    /// Half width of the level place in the model (m).
    level_m: f64,
    /// The range it is scaled by: 0.8 to 1.25, narrowed to the sizes the design asks for.
    scale: [f64; 2],
}

macro_rules! model {
    ($name:literal, $level:expr, $scale:expr) => {
        Model { name: $name, col: include_bytes!(concat!("../../../content/islands/", $name, ".col")), level_m: $level, scale: $scale }
    };
}

/// One large, two middle, one small.
const MODELS: [Model; 4] = [model!("island_main", 38.0, [0.8, 1.0]), model!("island_mid_a", 26.0, [0.8, 1.18]), model!("island_mid_b", 26.0, [0.85, 1.25]), model!("island_small", 6.0, [0.8, 1.15])];

/// At least this far between any two islands, and this far off the line through the middle (m).
const BETWEEN_M: f64 = 90.0;
const LINE_M: f64 = 110.0;
/// What the outline's straight pieces may cut off the true one (m).
const OUTLINE_M: f64 = 3.0;
const SECTORS: usize = 72;
/// The lowest and highest an underside stands over the ground under it (m).
const UNDER_M: [f64; 2] = [250.0, 670.0];
/// How far the group's middle keeps from the massif and the badlands (and the dune seas from
/// it), and what it settles for where a planet has no such spot (m).
pub const APART_M: [f64; 4] = [6000.0, 4000.0, 2000.0, 0.0];
/// The group's middle keeps this far from a hand-placed place beyond that place's own reach,
/// and from the pole where the game starts (m).
const PLACE_M: f64 = 1500.0;
const START_M: f64 = 2500.0;

/// The basin the group was torn out of: its mean radius and how deep it is cut (m, the depth by
/// seed within this range, and nowhere outside `CUT_M`).
const BASIN_M: f64 = 950.0;
const DEPTH_M: [f64; 2] = [90.0, 125.0];
const CUT_M: [f64; 2] = [60.0, 150.0];
/// How wide its wall is, and how wide the one open side slopes down (m).
const WALL_M: f64 = 80.0;
const WAY_IN_M: f64 = 550.0;

/// A collision mesh in the model's axes (glTF: +y up). The first `top` triangles are the ground
/// on top.
#[derive(Debug, Clone)]
pub struct Mesh {
    pub verts: Vec<[f64; 3]>,
    pub tris: Vec<[u32; 3]>,
    pub top: usize,
}

/// The four meshes as written: counts of vertices, triangles and ground triangles, then three
/// `f32` per vertex and three `u32` per triangle, little endian.
fn meshes() -> &'static [Mesh; 4] {
    static MESHES: std::sync::OnceLock<[Mesh; 4]> = std::sync::OnceLock::new();
    MESHES.get_or_init(|| {
        MODELS.each_ref().map(|m| {
            let word = |k: usize| <[u8; 4]>::try_from(&m.col[4 * k..4 * k + 4]).expect("an island's collision mesh");
            let [nv, nt, top] = [0, 1, 2].map(|k| u32::from_le_bytes(word(k)) as usize);
            let verts = (0..nv).map(|v| [0, 1, 2].map(|c| f64::from(f32::from_le_bytes(word(3 + 3 * v + c))))).collect();
            let tris = (0..nt).map(|t| [0, 1, 2].map(|c| u32::from_le_bytes(word(3 + 3 * nv + 3 * t + c)))).collect();
            Mesh { verts, tris, top }
        })
    })
}

/// Each model seen from above: per sector round its origin the farthest vertex's distance, in
/// the model's x and -z.
fn outlines() -> &'static [[f64; SECTORS]; 4] {
    static OUTLINES: std::sync::OnceLock<[[f64; SECTORS]; 4]> = std::sync::OnceLock::new();
    OUTLINES.get_or_init(|| {
        meshes().each_ref().map(|mesh| {
            let mut out = [0.0f64; SECTORS];
            for v in &mesh.verts {
                let turn = (-v[2]).atan2(v[0]) / std::f64::consts::TAU;
                let k = (turn.rem_euclid(1.0) * SECTORS as f64) as usize % SECTORS;
                out[k] = out[k].max(v[0].hypot(v[2]));
            }
            out
        })
    })
}

/// An island of the group before there is ground under it.
#[derive(Debug, Clone, PartialEq)]
pub struct Spec {
    /// Index of the model: 0 the large one, 1 and 2 the middle ones, 3 the small one.
    pub model: usize,
    pub scale: f64,
    pub yaw: f64,
    /// Metres from the group's middle (east, north).
    pub at: [f64; 2],
    /// The underside's lowest point over the highest ground under it (m).
    pub under_m: f64,
}

impl Spec {
    /// The outline round the island, metres from the group's middle.
    pub fn outline(&self) -> Vec<[f64; 2]> {
        let radii = &outlines()[self.model];
        (0..SECTORS)
            .map(|k| {
                let a = (k as f64 + 0.5) / SECTORS as f64 * std::f64::consts::TAU + self.yaw;
                let r = radii[k] * self.scale;
                [self.at[0] + r * a.cos(), self.at[1] + r * a.sin()]
            })
            .collect()
    }
}

/// The least distance between two outlines that do not overlap (m).
fn apart(a: &[[f64; 2]], b: &[[f64; 2]]) -> f64 {
    let to_edges = |points: &[[f64; 2]], edges: &[[f64; 2]]| {
        let mut least = f64::MAX;
        for k in 0..edges.len() {
            let (p, q) = (edges[k], edges[(k + 1) % edges.len()]);
            let e = [q[0] - p[0], q[1] - p[1]];
            let len = (e[0] * e[0] + e[1] * e[1]).max(1e-9);
            for x in points {
                let t = (((x[0] - p[0]) * e[0] + (x[1] - p[1]) * e[1]) / len).clamp(0.0, 1.0);
                least = least.min((x[0] - p[0] - e[0] * t).hypot(x[1] - p[1] - e[1] * t));
            }
        }
        least
    };
    to_edges(a, b).min(to_edges(b, a))
}

/// The group of a seed: five to nine islands, the large one first, beside a straight line
/// through the middle that stays clear at every height. Returns that line's direction too.
pub fn arrange(seed: u64) -> (Vec<Spec>, [f64; 2]) {
    let key = hash(seed as u32, 9, 0x6973, 0x6c65, 0);
    let pick = |i: u32, salt: u32| f64::from(hash01(key, 2, i, 0, salt));
    let count = 5 + (pick(0, 1) * 5.0) as usize;
    let middles = 2 + (pick(0, 2) * 2.0) as usize;
    let bearing = pick(0, 3) * std::f64::consts::TAU;
    let line = [bearing.cos(), bearing.sin()];
    let cross = [-line[1], line[0]];
    let first_side = if pick(0, 4) < 0.5 { 1.0 } else { -1.0 };
    let mut group: Vec<(Spec, Vec<[f64; 2]>, f64)> = Vec::new();
    for i in 0..count {
        let model = match i {
            0 => 0,
            i if i <= middles => 1 + i % 2,
            _ => 3,
        };
        let [lo, hi] = MODELS[model].scale;
        let n = i as u32;
        let mut spec = Spec { model, scale: lo + (hi - lo) * pick(n, 5), yaw: pick(n, 6) * std::f64::consts::TAU, at: [0.0; 2], under_m: 0.0 };
        // How far it reaches towards the line, from its own outline.
        let around = spec.outline();
        let reach = around.iter().map(|p| (p[0] * cross[0] + p[1] * cross[1]).abs()).fold(0.0, f64::max);
        for attempt in 0..4000u32 {
            let h = |salt: u32| f64::from(hash01(key, 3, n, attempt, salt));
            // Room grows when it runs out; the large one and the first middle one face each
            // other across the line.
            let wide = 1.0 + f64::from(attempt / 500) * 0.25;
            let side = match i {
                0 => first_side,
                1 => -first_side,
                _ if h(0) < 0.5 => 1.0,
                _ => -1.0,
            };
            let along = (h(1) - 0.5) * if i == 0 { 200.0 } else { 900.0 * wide };
            let off = reach + LINE_M + OUTLINE_M + h(2) * if i == 0 { 40.0 } else { 260.0 * wide };
            spec.at = [line[0] * along + cross[0] * side * off, line[1] * along + cross[1] * side * off];
            let mine = spec.outline();
            let clear = group.iter().all(|(other, theirs, _)| (spec.at[0] - other.at[0]).hypot(spec.at[1] - other.at[1]) > 150.0 && apart(&mine, theirs) >= BETWEEN_M + OUTLINE_M);
            if clear {
                group.push((spec.clone(), mine, along));
                break;
            }
        }
    }
    // Heights in even steps, rising along the line, so that one is flown to from the next; the
    // large one a third up.
    let n = group.len();
    let step = |k: usize| UNDER_M[0] + (UNDER_M[1] - UNDER_M[0]) * k as f64 / (n - 1).max(1) as f64;
    let mut order: Vec<usize> = (1..n).collect();
    order.sort_by(|&a, &b| group[a].2.total_cmp(&group[b].2));
    order.insert(n / 3, 0);
    for (k, i) in order.into_iter().enumerate() {
        group[i].0.under_m = step(k);
    }
    (group.into_iter().map(|g| g.0).collect(), line)
}

/// The direction of the line through the group's middle (planet space).
pub fn line_of(seed: u64, site: V3) -> V3 {
    let [x, y] = arrange(seed).1;
    let (east, north) = tangent_frame(site);
    east * x + north * y
}

/// Where the group stands.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct IslandSite {
    pub dir: V3,
    /// The distance from the massif and the badlands it keeps (`APART_M`).
    pub apart_m: f64,
    /// The ground at the middle before the basin was cut (m over the base radius).
    pub base_m: f64,
    /// The side the basin is open to (east, north).
    pub open: [f64; 2],
}

#[derive(Debug)]
pub struct Island {
    /// The model's file under `content/islands/`, without ending.
    pub model: &'static str,
    /// Its place in the group, and how much the model is scaled.
    pub index: usize,
    pub scale: f64,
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
    fn new(spec: &Spec, index: usize, origin: V3, axes: [V3; 3]) -> Island {
        let (model, scale) = (MODELS[spec.model].name, spec.scale);
        let mut mesh = meshes()[spec.model].clone();
        for v in &mut mesh.verts {
            *v = v.map(|c| c * scale);
        }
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
        Island { model, index, scale, origin, axes, mesh, half_m, cells, side }
    }

    /// Half width of the level place about the origin (m).
    pub fn level_m(&self) -> f64 {
        MODELS.iter().find(|m| m.name == self.model).map_or(0.0, |m| m.level_m * self.scale)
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
    /// The group's middle (switch `islands`), chosen on the ground as it is before the
    /// drainage: dry or mixed land, a level horizon, far from the massif and the badlands, and
    /// never over a hand-placed place. The dune seas keep away from it in turn.
    pub(crate) fn choose_island_site(&self) -> Option<IslandSite> {
        if !self.recipe.pieces.islands {
            return None;
        }
        let this = self;
        let key = hash(this.recipe.seed as u32, 9, 0x7369, 0x7465, 0);
        let pole = v3(0.0, 1.0, 0.0);
        let ground = |d: V3| {
            let face = face_of(d);
            let (a, b) = sphere_to_face_ab(face, d);
            let (h, f) = this.noise_height_ab(face, a, b);
            (this.regional(this.regions.locate(d), h) - this.sea, f.moist)
        };
        let radius = this.radius;
        let ring = move |d: V3, m: f64, points: usize| {
            let (e, n) = tangent_frame(d);
            (0..points).map(move |k| {
                let a = k as f64 / points as f64 * std::f64::consts::TAU;
                walk(d, e * a.cos() + n * a.sin(), m, radius)
            })
        };
        let within = |d: V3, code: Code| this.regions.locate(d).is_some_and(|l| this.regions.weight_of(Some(l), code) > 0.0);
        // Nothing of these codes within `m` of the middle.
        let free = |d: V3, codes: &[Code], m: f64| {
            let steps = (m / 500.0).ceil() as usize;
            (0..=steps).all(|k| {
                let r = m * k as f64 / steps.max(1) as f64;
                ring(d, r, 1 + (r / 80.0).min(96.0) as usize).all(|p| codes.iter().all(|&c| !within(p, c)))
            })
        };
        let candidates: Vec<V3> = (0..20_000u32)
            .map(|i| {
                let h = |salt: u32| f64::from(hash01(key, 4, i, 0, salt));
                let (y, a) = (2.0 * h(0) - 1.0, h(1) * std::f64::consts::TAU);
                let r = (1.0 - y * y).sqrt();
                v3(r * a.cos(), y, r * a.sin())
            })
            .collect();
        for apart_m in APART_M {
            let mut best: Option<(f64, V3)> = None;
            let mut found = 0;
            for &d in &candidates {
                if found == 24 {
                    break;
                }
                if this.radius * d.dot(pole).clamp(-1.0, 1.0).acos() < START_M
                    || this.places.iter().any(|p| (p.dir() - d).length() * this.radius < p.site(0.0, this.radius).reach_m + PLACE_M)
                {
                    continue;
                }
                let (over, moist) = ground(d);
                if !(150.0..450.0).contains(&over) || moist > 0.15 {
                    continue;
                }
                if !free(d, &[Code::Needles, Code::Basalt, Code::Mountains, Code::Badlands], 1200.0) || !free(d, &[Code::Mountains, Code::Badlands], apart_m) {
                    continue;
                }
                // The horizon: how far the country round about rises over the middle.
                let (mut rise, mut fall) = (0.0f64, 0.0f64);
                for m in [700.0, 1500.0, 3000.0] {
                    for p in ring(d, m, 12) {
                        let h = ground(p).0;
                        rise = rise.max(h - over);
                        fall = fall.max(over - h);
                    }
                }
                if rise > 150.0 {
                    continue;
                }
                found += 1;
                let score = -rise - 0.3 * fall;
                if best.is_none_or(|b| score > b.0) {
                    best = Some((score, d));
                }
            }
            if let Some((_, dir)) = best {
                // The basin opens towards the lowest country round it.
                let bearing = |k: usize| k as f64 / 16.0 * std::f64::consts::TAU;
                let (east, north) = tangent_frame(dir);
                let out = |k: usize| {
                    let towards = east * bearing(k).cos() + north * bearing(k).sin();
                    [1.2, 1.7, 2.3].iter().map(|m| ground(walk(dir, towards, m * BASIN_M, radius)).0).sum::<f64>()
                };
                let lowest = (0..16).map(|k| (out(k), k)).min_by(|a, b| a.0.total_cmp(&b.0)).map_or(0, |v| v.1);
                return Some(IslandSite { dir, apart_m, base_m: ground(dir).0 + this.sea, open: [bearing(lowest).cos(), bearing(lowest).sin()] });
            }
        }
        None
    }

    /// Where `dir` lies in the basin: the metres inside its torn outline (negative outside),
    /// the wall's width there, how far into the open side it is (0..1) and the distance from
    /// the middle. `None` far from it.
    fn basin_at(&self, dir: V3) -> Option<(f64, f64, f64, f64)> {
        let site = self.island_site?;
        if dir.dot(site.dir) < (2.2 * BASIN_M / self.radius).cos() {
            return None;
        }
        let (east, north) = tangent_frame(site.dir);
        let (x, y) = (dir.dot(east) * self.radius, dir.dot(north) * self.radius);
        let salt = f64::from(self.recipe.seed % 1000) * 17.31;
        let noise = |x: f64, y: f64, wave: f64, k: f64| crate::rivers::vnoise(v3(x / wave + salt + k, y / wave - k, k * 1.7));
        // Bent before it is measured, so that the outline doubles back in places.
        let (wx, wy) = (x + 90.0 * noise(x, y, 260.0, 1.0) + 22.0 * noise(x, y, 60.0, 2.0), y + 90.0 * noise(x, y, 260.0, 5.0) + 22.0 * noise(x, y, 60.0, 6.0));
        let r = wx.hypot(wy);
        let (c, s) = (wx / r.max(1e-6), wy / r.max(1e-6));
        let edge = BASIN_M * (1.0 + 0.24 * crate::rivers::vnoise(v3(c * 1.6 + salt, s * 1.6, 3.1)) + 0.11 * crate::rivers::vnoise(v3(c * 4.5, s * 4.5 + salt, 9.2)));
        let open = smoothstep(0.64, 0.97, c * site.open[0] + s * site.open[1]);
        let inside = edge - r + 30.0 * noise(x, y, 90.0, 3.0) + 11.0 * noise(x, y, 28.0, 4.0) + 250.0 * open;
        Some((inside, WALL_M + (WAY_IN_M - WALL_M) * open, open, r))
    }

    /// The ground `g` with the basin cut into it: a torn hole with ledges in its walls, thrown
    /// up edges on the rim, one side open. Part of the ground before the drainage.
    pub(crate) fn basin(&self, dir: V3, g: f64) -> f64 {
        let (Some(site), Some((inside, wall, open, r))) = (self.island_site, self.basin_at(dir)) else { return g };
        let p = dir * self.radius;
        let noise = |wave: f64| crate::rivers::vnoise(p * (1.0 / wave));
        // Upthrown slabs just outside the break.
        let lip = 16.0 * smoothstep(-80.0, -35.0, inside) * (1.0 - smoothstep(-35.0, 0.0, inside)) * noise(65.0).max(0.0) * (1.0 - open);
        if inside <= 0.0 {
            return g + lip;
        }
        let t = (inside / wall).min(1.0);
        // Three ledges down the wall.
        let ledged = t - 0.8 * (t * 6.0 * std::f64::consts::PI).sin() / (6.0 * std::f64::consts::PI);
        let mask = ledged + (t - ledged) * open;
        let depth = DEPTH_M[0] + (DEPTH_M[1] - DEPTH_M[0]) * f64::from(hash01(self.recipe.seed as u32, 9, 0x6465, 0, 0));
        // Partly level and partly as the ground lay, so the floor is no copy of it.
        let cut = (depth + 0.6 * (g - site.base_m)).clamp(CUT_M[0], CUT_M[1]) + mask * (7.0 * noise(150.0) + 3.0 * noise(45.0) + 9.0 * smoothstep(0.5 * BASIN_M, 0.1 * BASIN_M, r));
        (g - cut * mask).max(g.min(self.sea + 6.0))
    }

    /// How much `dir` lies in the basin, its rim included (0..1).
    pub(crate) fn basin_floor(&self, dir: V3) -> f64 {
        self.basin_at(dir).map_or(0.0, |(inside, ..)| smoothstep(-200.0, -60.0, inside))
    }

    /// How much `dir` lies on the basin's wall (0..1): there the islands' rock shows.
    pub(crate) fn basin_wall(&self, dir: V3) -> f64 {
        let Some((inside, wall, open, _)) = self.basin_at(dir) else { return 0.0 };
        smoothstep(-40.0, 0.0, inside) * (1.0 - smoothstep(wall, wall + 60.0, inside)) * (1.0 - 0.7 * open)
    }

    /// Places the islands over the finished ground.
    pub(crate) fn lay_islands(&self) -> Vec<Island> {
        let Some(site) = self.island_site else { return Vec::new() };
        let (east0, north0) = tangent_frame(site.dir);
        let (group, _) = arrange(self.recipe.seed as u64);
        group
            .iter()
            .enumerate()
            .map(|(index, spec)| {
                let [x, y] = spec.at;
                let m = x.hypot(y);
                let up = walk(site.dir, (east0 * x + north0 * y) * (1.0 / m.max(1e-9)), m, self.radius);
                let (east, north) = tangent_frame(up);
                let x_axis = east * spec.yaw.cos() + north * spec.yaw.sin();
                let mut island = Island::new(spec, index, up * self.radius, [x_axis, up, x_axis.cross(up)]);
                // Over the highest ground under it, the sea included.
                let mut ground = self.sea;
                for i in -8..=8 {
                    for j in -8..=8 {
                        let d = (up + (east * f64::from(i) + north * f64::from(j)) * (island.half_m / 8.0 / self.radius)).normalized();
                        ground = ground.max(self.height_at(d));
                    }
                }
                island.origin = up * (self.radius + ground + spec.under_m - island.lowest_m());
                island
            })
            .collect()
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
        let key = hash(self.recipe.seed as u32 ^ (storey as u32).wrapping_mul(0x632BE5AB), 6, island.index as u32, 0, 0);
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
                let level = island.level_m();
                if !low && level > 15.0 && x.abs().max(z.abs()) < level + 2.0 {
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
