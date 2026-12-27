//! Spike 17, piece 3: the dune sea (the `dunes` switch). The bake picks one or two connected
//! patches of dry, low, gentle ground away from water (a coarse grid of metres inside the edge,
//! one wind per sea); the dunes themselves are a closed form of the point, laid on the finished
//! ground. So mesh, collision and far map read one function.

use std::cmp::Reverse;
use std::collections::BinaryHeap;

use crate::drainage::{MacroGrid, Mesh};
use crate::math::*;
use crate::noise::Noise;
use crate::recipe::Fractal;

/// Cells per face edge of the outline grid (about 370 m at Hearth's radius).
pub const GRID_N: usize = 128;
/// The sand's own colour, paler than the desert round it: from outside a sea is a light line.
pub const SAND: [f32; 3] = [0.86, 0.74, 0.52];
const SEAS: usize = 2;
const AREA_KM2: [f64; 2] = [60.0, 200.0];

/// One sea: its middle, the direction the wind blows to there, and its size.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct DuneSea {
    pub centre: V3,
    pub wind: V3,
    pub area_km2: f64,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct DuneGrid {
    pub n: usize,
    /// Per vertex: metres inside the sea's edge, 0 outside.
    pub depth: Vec<u16>,
    /// Per vertex: which of `seas`, plus 1; 0 outside.
    pub sea: Vec<u8>,
    pub seas: Vec<DuneSea>,
}

/// Metres from each node of `inside` to the nearest node out of it.
fn inside_distance(grid: &MacroGrid, inside: &[bool]) -> Vec<f64> {
    let mut d: Vec<f64> = inside.iter().map(|&x| if x { f64::MAX } else { 0.0 }).collect();
    let mut heap: BinaryHeap<Reverse<(u64, usize)>> = (0..grid.len()).filter(|&v| grid.is_node(v) && !inside[v]).map(|v| Reverse((0, v))).collect();
    let mut near = Vec::new();
    while let Some(Reverse((key, v))) = heap.pop() {
        if f64::from_bits(key) > d[v] {
            continue;
        }
        grid.neighbours(v, &mut near);
        for &u in &near {
            let to = d[v] + grid.dist_m(v, u);
            if to < d[u] {
                d[u] = to;
                heap.push(Reverse((to.to_bits(), u)));
            }
        }
    }
    d
}

fn components(grid: &MacroGrid, inside: &[bool]) -> Vec<Vec<usize>> {
    let mut seen = vec![false; grid.len()];
    let (mut out, mut near) = (Vec::new(), Vec::new());
    for v in 0..grid.len() {
        if !inside[v] || seen[v] || !grid.is_node(v) {
            continue;
        }
        seen[v] = true;
        let (mut list, mut next) = (vec![v], 0);
        while next < list.len() {
            grid.neighbours(list[next], &mut near);
            next += 1;
            for &u in &near {
                if inside[u] && !seen[u] {
                    seen[u] = true;
                    list.push(u);
                }
            }
        }
        out.push(list);
    }
    out
}

/// The seas among the nodes that may carry sand. `wind` gives the wind at a direction.
pub fn select(grid: &MacroGrid, may: &[bool], seed: i32, wind: impl Fn(V3) -> V3) -> DuneGrid {
    let w = GRID_N + 1;
    let area = |list: &[usize]| list.iter().filter(|&&v| may[v]).map(|&v| grid.area_m2(v)).sum::<f64>() * 1e-6;
    let depth = inside_distance(grid, may);
    // A sea is crossed by valleys: patches less than two steps of the grid apart from each
    // other are one.
    let mut near = Vec::new();
    let mut joined: Vec<bool> = may.to_vec();
    for _ in 0..2 {
        let before = joined.clone();
        for v in (0..grid.len()).filter(|&v| grid.is_node(v) && before[v]) {
            grid.neighbours(v, &mut near);
            for &u in &near {
                joined[u] = true;
            }
        }
    }
    // The widest ground first: a finger between two rivers holds no sea.
    let core = |list: &[usize]| list.iter().map(|&v| depth[v].min(1500.0) * grid.area_m2(v)).sum::<f64>();
    let mut found: Vec<(f64, Vec<usize>)> = components(grid, &joined).into_iter().filter(|c| area(c) >= AREA_KM2[0]).map(|c| (core(&c), c)).collect();
    found.sort_by(|a, b| b.0.total_cmp(&a.0));
    found.truncate(SEAS);
    let ragged = Noise::new(seed.wrapping_add(911), 1.0, Fractal::Fbm, 2);
    let mut inside = vec![false; grid.len()];
    let mut sea = vec![0u8; grid.len()];
    let mut seas = Vec::new();
    for (k, (_, list)) in found.into_iter().enumerate() {
        // Too large: grown again from its widest point, unevenly, so the edge is no circle.
        let start = *list.iter().max_by(|&&a, &&b| depth[a].total_cmp(&depth[b]).then(b.cmp(&a))).unwrap();
        let from = grid.dir(start);
        let radius = (grid.area_m2(start).sqrt() / (std::f64::consts::FRAC_PI_2 / GRID_N as f64)).max(1.0);
        let cost = |v: usize| {
            let p = grid.dir(v) * (radius / 2500.0);
            ((grid.dir(v) - from).length() * radius * (1.0 + 0.7 * f64::from(ragged.get_noise_3d(p.x as f32, p.y as f32, p.z as f32)))).to_bits()
        };
        let mut heap = BinaryHeap::from([Reverse((0u64, start))]);
        let mut queued = vec![false; grid.len()];
        queued[start] = true;
        let (mut taken, mut size) = (Vec::new(), 0.0);
        while let Some(Reverse((_, v))) = heap.pop() {
            if size >= AREA_KM2[1] {
                break;
            }
            if may[v] {
                size += grid.area_m2(v) * 1e-6;
                taken.push(v);
            }
            grid.neighbours(v, &mut near);
            for &u in &near {
                if joined[u] && !queued[u] {
                    queued[u] = true;
                    heap.push(Reverse((cost(u), u)));
                }
            }
        }
        let mut mid = v3(0.0, 0.0, 0.0);
        for &v in &taken {
            inside[v] = true;
            sea[v] = k as u8 + 1;
            mid = mid + grid.dir(v) * grid.area_m2(v);
        }
        let centre = mid.normalized();
        seas.push(DuneSea { centre, wind: wind(centre), area_km2: size });
    }
    // (Copies of a node on the other faces of an edge get the node's values.)
    let depth = inside_distance(grid, &inside);
    let mut out = DuneGrid { n: GRID_N, depth: vec![0; grid.len()], sea: vec![0; grid.len()], seas };
    let mut at = std::collections::HashMap::new();
    let key = |d: V3| [d.x, d.y, d.z].map(|x| (x * 1e5).round() as i64);
    for v in (0..grid.len()).filter(|&v| grid.is_node(v) && inside[v]) {
        at.insert(key(grid.dir(v)), (depth[v].min(f64::from(u16::MAX)) as u16, sea[v]));
    }
    for v in 0..6 * w * w {
        if let Some(&(d, s)) = at.get(&key(grid.dir(v))) {
            (out.depth[v], out.sea[v]) = (d, s);
        }
    }
    out
}

/// What the sand does at a point.
#[derive(Clone, Copy, Default, Debug)]
pub struct Sand {
    /// 0 off the sea, 1 where the sand covers everything.
    pub cover: f64,
    /// The large dunes' height over the ground (m).
    pub dune_m: f64,
    /// The small dunes on top, at the two vertex spacings asked (m).
    pub ripple_m: [f64; 2],
}

/// The dunes' noise, one per planet.
#[derive(Clone, Copy)]
pub struct Shape {
    noise: Noise,
}

/// Large dunes per crest system: spacing and tallest height (m), and the turn against the wind.
const SYSTEMS: [(f64, f64, f64); 2] = [(820.0, 90.0, -0.11), (640.0, 62.0, 0.14)];
/// Length per metre of height: the windward side (mean 10 degrees, 12.4 at the crest) and the
/// lee (31 degrees).
const WINDWARD: f64 = 5.7;
const LEE: f64 = 1.66;
/// Where in a period the crest stands.
const CREST: f64 = 0.72;

/// A crest is rounded over this much to either side (m), the small dunes' over `RIPPLE_ROUND_M`: a
/// sharp one that the mesh's grid crosses at a slant comes out as saw teeth.
const ROUND_M: f64 = 9.0;
const RIPPLE_ROUND_M: f64 = 2.5;
/// The vertex spacings (m) between which the small dunes fade out: their steep side is about 6 m
/// long, and a mesh no finer than that draws it as short dark dashes.
const RIPPLE_SPACING_M: [f64; 2] = [3.0, 6.0];

/// A dune's cross-section `x` metres into its period: the height, and how far up the windward
/// side the point lies (0 off it).
fn section(x: f64, period: f64, height: f64, round: f64) -> (f64, f64) {
    if height <= 0.0 {
        return (0.0, 0.0);
    }
    let crest = CREST * period;
    // The two sides' slopes meet in a parabola.
    let round = round.min(height);
    let blunt = (round - (x - crest).abs()).max(0.0);
    let off = (1.25 / WINDWARD + 1.0 / LEE) * blunt * blunt / (4.0 * round);
    if x < crest {
        let s = (1.0 - (crest - x) / (height * WINDWARD)).max(0.0);
        (height * s * s.sqrt().sqrt() - off, s)
    } else {
        ((height * (1.0 - (x - crest) / (height * LEE)) - off).max(0.0), 0.0)
    }
}

impl Shape {
    pub fn new(seed: i32) -> Shape {
        Shape { noise: Noise::new(seed.wrapping_add(912), 1.0, Fractal::None, 1) }
    }

    fn n(&self, x: f64, y: f64, z: f64) -> f64 {
        f64::from(self.noise.get_noise_3d(x as f32, y as f32, z as f32))
    }

    /// The sand at `dir`, `inside` metres into `sea` by the grid.
    pub fn sand(&self, sea: &DuneSea, inside: f64, dir: V3, radius: f64, spacing: [f64; 2]) -> Sand {
        let p = dir * radius;
        // The grid's edge is straight from vertex to vertex: the sand's edge lies inside it,
        // ragged at two sizes.
        // Deep inside, the edge changes nothing (cover, height and crescents are all at their
        // end by 650 m): its two noises are not asked.
        let deep_m = if inside >= 940.0 { inside } else { inside - 220.0 * (0.5 + 0.5 * self.n(p.x / 800.0, p.y / 800.0, p.z / 800.0)) - 70.0 * (0.5 + 0.5 * self.n(p.x / 230.0, p.y / 230.0, p.z / 230.0)) };
        if deep_m <= 0.0 {
            return Sand::default();
        }
        let cover = smoothstep(0.0, 450.0, deep_m);
        let side = sea.centre.cross(sea.wind).normalized();
        let from = p - sea.centre * radius;
        let (u, v) = (from.dot(sea.wind), from.dot(side));
        let warp = 150.0 * self.n(u / 1700.0, v / 1700.0, 1.5) + 55.0 * self.n(v / 430.0, u / 1100.0, 4.5);
        // Highest in the middle; towards the edge the crests break into single crescents, then
        // a flat sheet.
        let heart = smoothstep(150.0, 650.0, deep_m);
        let rise = smoothstep(30.0, 260.0, deep_m) * (0.5 + 0.5 * heart);
        let (mut dune, mut windward) = (0.0f64, 0.0);
        if rise > 0.0 {
            let swap = self.n(v / 1300.0, u / 2300.0, 8.5);
            for (k, &(period, tall, turn)) in SYSTEMS.iter().enumerate() {
                let (s, c) = f64::sin_cos(turn);
                let (uk, vk) = (u * c + v * s, v * c - u * s);
                // The two systems trade heights, so crests end, and join where both stand.
                let here = smoothstep(-0.45, 0.08, if k == 0 { swap } else { -swap });
                if here <= 0.0 {
                    continue;
                }
                let blob = if heart < 1.0 { smoothstep(-0.05, 0.4, self.n(uk / 380.0, vk / 380.0, 13.5 + k as f64)) } else { 1.0 };
                let full = here * (blob + (1.0 - blob) * heart);
                if full <= 0.0 {
                    continue;
                }
                let height = tall * rise * full * (0.85 + 0.3 * self.n(vk / 520.0, uk / 900.0, 17.5 + k as f64));
                // Where a crest gets low its end runs ahead downwind: horns.
                let x = (uk + warp - 160.0 * (1.0 - full)).rem_euclid(period);
                let (h, up) = section(x, period, height, ROUND_M);
                if h > dune {
                    (dune, windward) = (h, up);
                }
            }
        }
        // Small dunes, on the windward sides only.
        let on = smoothstep(0.1, 0.3, windward) * (1.0 - smoothstep(0.75, 0.95, windward));
        let mut ripple = [0.0; 2];
        if on > 0.0 && spacing[0].min(spacing[1]) < RIPPLE_SPACING_M[1] {
            let x = (u + warp + 11.0 * self.n(v / 55.0, u / 90.0, 23.5)).rem_euclid(46.0);
            let tall = 3.4 * (1.0 + 0.6 * self.n(v / 140.0, u / 140.0, 29.5));
            let h = on * section(x, 46.0, tall, RIPPLE_ROUND_M).0;
            ripple = spacing.map(|s| h * (1.0 - smoothstep(RIPPLE_SPACING_M[0], RIPPLE_SPACING_M[1], s)));
        }
        Sand { cover, dune_m: dune, ripple_m: ripple }
    }
}

impl DuneGrid {
    pub fn is_empty(&self) -> bool {
        self.depth.is_empty()
    }

    pub fn bytes(&self) -> usize {
        self.depth.len() * 3 + self.seas.len() * std::mem::size_of::<DuneSea>()
    }

    /// Metres inside a sea's edge at face coordinates, and the sea. `None` off every sea, which
    /// is what almost every point pays: four lookups.
    pub fn at(&self, face: usize, a: f64, b: f64) -> Option<(f64, &DuneSea)> {
        if self.depth.is_empty() {
            return None;
        }
        let (n, w) = (self.n, self.n + 1);
        let u = ((a + 1.0) * 0.5 * n as f64).clamp(0.0, n as f64);
        let v = ((b + 1.0) * 0.5 * n as f64).clamp(0.0, n as f64);
        let (i, j) = ((u as usize).min(n - 1), (v as usize).min(n - 1));
        let (fu, fv) = (u - i as f64, v - j as f64);
        let k = (face * w + j) * w + i;
        let c = [k, k + 1, k + w, k + w + 1];
        let most = c.into_iter().max_by_key(|&k| self.depth[k]).unwrap();
        if self.depth[most] == 0 {
            return None;
        }
        let d = c.map(|k| f64::from(self.depth[k]));
        let (x0, x1) = (d[0] + (d[1] - d[0]) * fu, d[2] + (d[3] - d[2]) * fu);
        Some((x0 + (x1 - x0) * fv, &self.seas[usize::from(self.sea[most]) - 1]))
    }
}
