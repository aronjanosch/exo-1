//! What `cinder` lays on the finished ground at the bake, since it has to know it: salt pans in
//! the lowest closed ground, dry valleys that end in them, and dune seas in the lee of high
//! ground. A closed form of the point afterwards, as the large forms are (`cinder.rs`).

use std::cmp::Reverse;
use std::collections::BinaryHeap;

use serde::Deserialize;

use crate::cinder::Cinder;
use crate::drainage::{MacroGrid, Mesh};
use crate::dunes::{DuneSea, Sand, Shape};
use crate::look::{tangent_frame, walk};
use crate::math::{smoothstep, V3};
use crate::rivers::vnoise;

/// Cells per face edge of the grid the ground is looked over (about 250 m at 30 km).
pub const GRID_N: usize = 192;
/// A pan's shore is rounded over this much height, and the pan is level within it (m).
const SHORE_M: f64 = 0.8;
/// Metres a pan's effect fades over beyond its reach.
const RIM_M: f64 = 300.0;

#[derive(Deserialize, Clone, Copy, Debug)]
#[serde(deny_unknown_fields)]
pub struct PanSpec {
    pub count: usize,
    pub area_km2: [f64; 2],
    /// Sediment fills a closed hollow at most this deep (m).
    pub fill_m: f64,
}

#[derive(Deserialize, Clone, Copy, Debug)]
#[serde(deny_unknown_fields)]
pub struct ValleySpec {
    pub per_pan: usize,
    pub length_m: [f64; 2],
    /// At the mouth; nothing at the head.
    pub depth_m: f64,
    pub floor_m: f64,
    pub wall_m: f64,
}

#[derive(Deserialize, Clone, Copy, Debug)]
#[serde(deny_unknown_fields)]
pub struct SeaSpec {
    pub count: usize,
    pub radius_m: [f64; 2],
    /// The dunes of the sea piece, this much larger in every direction.
    pub size: f64,
}

#[derive(Clone, Copy, Debug)]
pub struct Pan {
    pub centre: V3,
    /// Its height above the base radius (m), the same everywhere.
    pub level_m: f64,
    pub reach_m: f64,
    pub area_km2: f64,
}

#[derive(Clone, Debug)]
pub struct Valley {
    /// From the mouth in the pan up to the head.
    pub line: Vec<V3>,
    mid: V3,
    reach_m: f64,
}

#[derive(Clone, Copy, Debug)]
pub struct Sea {
    pub sea: DuneSea,
    pub radius_m: f64,
}

#[derive(Clone, Debug, Default)]
pub struct Laid {
    pub pans: Vec<Pan>,
    pub valleys: Vec<Valley>,
    pub seas: Vec<Sea>,
}

fn arc(a: V3, b: V3, radius: f64) -> f64 {
    (a - b).length() * radius
}

/// Lays everything, reading the ground by `ground` (which must not yet hold any of it).
pub fn lay(c: &Cinder, seed: u64, radius: f64, threads: usize, ground: impl Fn(V3) -> f64 + Sync) -> Laid {
    let grid = MacroGrid::new(GRID_N, radius, threads);
    let h: Vec<f64> = crate::planet::par_map(grid.len(), |k| if grid.is_node(k) { ground(grid.dir(k)) } else { f64::NAN });
    let pans = pans(c, &grid, &h, radius);
    let mut laid = Laid { pans, ..Default::default() };
    laid.valleys = valleys(c, seed, radius, &laid.pans, &ground);
    laid.seas = seas(c, seed, radius, &grid, &h, &laid.pans, &ground);
    laid
}

/// The lowest closed hollows: from each low point the ground is flooded until the water would
/// run off somewhere lower, is as deep as sediment fills, or is as large as a pan may be.
fn pans(c: &Cinder, grid: &MacroGrid, h: &[f64], radius: f64) -> Vec<Pan> {
    let spec = c.spec().pans;
    let mut near = Vec::new();
    let mut lows: Vec<usize> = (0..grid.len())
        .filter(|&v| {
            if !grid.is_node(v) {
                return false;
            }
            grid.neighbours(v, &mut near);
            near.iter().all(|&u| h[u] >= h[v])
        })
        .collect();
    lows.sort_by(|&a, &b| h[a].total_cmp(&h[b]).then(a.cmp(&b)));
    let mut out: Vec<Pan> = Vec::new();
    let mut in_rift = 0;
    for &low in &lows {
        if out.len() >= spec.count {
            break;
        }
        let from = grid.dir(low);
        if out.iter().any(|p| arc(p.centre, from, radius) < p.reach_m + 4000.0) {
            continue;
        }
        let rift = c.rift_distance(from) < 3000.0;
        // (One in the rift; the others lie where a ship comes down from anywhere.)
        if rift && in_rift > 0 {
            continue;
        }
        // (The rift's floor is heaped with fallen slabs: it takes more to bury them.)
        let top = h[low] + spec.fill_m * if rift { 4.0 } else { 1.0 };
        let mut heap = BinaryHeap::from([Reverse((h[low].to_bits() ^ sign(h[low]), low))]);
        let mut queued = std::collections::HashSet::from([low]);
        let (mut level, mut area, mut region) = (h[low], 0.0, Vec::new());
        while let Some(Reverse((_, v))) = heap.pop() {
            // Lower than what is already full: it runs off here.
            if h[v] < level - 0.5 || h[v] > top || area > spec.area_km2[1] {
                break;
            }
            level = level.max(h[v]);
            area += grid.area_m2(v) * 1e-6;
            region.push(v);
            grid.neighbours(v, &mut near);
            for &u in &near {
                if queued.insert(u) {
                    heap.push(Reverse((h[u].to_bits() ^ sign(h[u]), u)));
                }
            }
        }
        if area < spec.area_km2[0] || level - h[low] < 2.0 {
            continue;
        }
        // Wide enough to land on: somewhere all the ground round a point lies in the hollow.
        let inside: std::collections::HashSet<usize> = region.iter().copied().collect();
        let wide = region.iter().any(|&v| {
            grid.neighbours(v, &mut near);
            near.iter().all(|u| inside.contains(u))
        });
        if !wide {
            continue;
        }
        let mut mid = crate::math::v3(0.0, 0.0, 0.0);
        for &v in &region {
            mid = mid + grid.dir(v) * grid.area_m2(v);
        }
        let centre = mid.normalized();
        let reach_m = region.iter().map(|&v| arc(grid.dir(v), centre, radius)).fold(0.0, f64::max) + 150.0;
        in_rift += usize::from(rift);
        out.push(Pan { centre, level_m: level - 0.3, reach_m, area_km2: area });
    }
    out
}

/// Makes the bits of an `f64` sort as its value does.
fn sign(x: f64) -> u64 {
    if x.is_sign_negative() { u64::MAX } else { 1 << 63 }
}

/// From each pan's shore up the steepest way, winding, until a wall or a top.
fn valleys(c: &Cinder, seed: u64, radius: f64, pans: &[Pan], ground: &impl Fn(V3) -> f64) -> Vec<Valley> {
    let spec = c.spec().valleys;
    let k = c.scale();
    const STEP_M: f64 = 150.0;
    let mut out = Vec::new();
    for (n, pan) in pans.iter().enumerate() {
        let (e, nn) = tangent_frame(pan.centre);
        let heading = |th: f64| e * th.cos() + nn * th.sin();
        // The sides that rise furthest, well apart.
        let mut sides: Vec<(f64, f64)> = (0..16)
            .map(|i| {
                let th = f64::from(i) * std::f64::consts::TAU / 16.0;
                (ground(walk(pan.centre, heading(th) * (pan.reach_m + 1200.0), 1.0, radius)), th)
            })
            .collect();
        sides.sort_by(|a, b| b.0.total_cmp(&a.0));
        let mut taken: Vec<f64> = Vec::new();
        for (_, th) in sides {
            if taken.len() >= spec.per_pan {
                break;
            }
            if taken.iter().any(|&t| (th - t).cos() > 0.0) {
                continue;
            }
            // The shore on that side.
            let Some(mut at) = (0..60).map(|i| walk(pan.centre, heading(th) * (f64::from(i) * 100.0), 1.0, radius)).find(|&d| ground(d) > pan.level_m + 1.0) else { continue };
            let mut way = heading(th);
            let t = (vnoise(at * (radius / 900.0)) + 0.5).clamp(0.0, 1.0);
            let len = k * (spec.length_m[0] + (spec.length_m[1] - spec.length_m[0]) * t);
            let mouth = walk(at, way * -300.0, 1.0, radius);
            let mut line = vec![mouth, at];
            let mut h = ground(at);
            let mut falls = 0;
            while (line.len() as f64) * STEP_M < len {
                way = (way - at * way.dot(at)).normalized();
                let side = at.cross(way).normalized();
                let bend = 0.55 * vnoise(at * (radius / 420.0) + crate::math::v3(seed as f64 % 64.0, n as f64, 0.0));
                let best = [-0.6, -0.3, 0.0, 0.3, 0.6]
                    .map(|a: f64| {
                        let a = a + bend;
                        let w = way * a.cos() + side * a.sin();
                        let next = walk(at, w * STEP_M, 1.0, radius);
                        (ground(next), w, next)
                    })
                    .into_iter()
                    .max_by(|a, b| a.0.total_cmp(&b.0))
                    .expect("five ways");
                // A wall ends it; so does ground that only falls.
                if best.0 - h > 45.0 {
                    break;
                }
                falls = if best.0 < h { falls + 1 } else { 0 };
                if falls > 3 {
                    break;
                }
                (h, way, at) = (best.0, best.1, best.2);
                line.push(at);
            }
            if line.len() as f64 * STEP_M < 0.4 * len {
                continue;
            }
            taken.push(th);
            let mid = line.iter().fold(crate::math::v3(0.0, 0.0, 0.0), |a, &b| a + b).normalized();
            let reach_m = line.iter().map(|&d| arc(d, mid, radius)).fold(0.0, f64::max) + spec.wall_m;
            out.push(Valley { line, mid, reach_m });
        }
    }
    out
}

/// Flat calm ground with high ground up wind of it.
fn seas(c: &Cinder, seed: u64, radius: f64, grid: &MacroGrid, h: &[f64], pans: &[Pan], ground: &impl Fn(V3) -> f64) -> Vec<Sea> {
    let spec = c.spec().dunes;
    let k = c.scale();
    let pole = c.wind_pole();
    let wind = |d: V3| pole.cross(d).normalized();
    let mut found: Vec<(f64, V3, f64)> = (0..grid.len())
        .filter(|&v| grid.is_node(v) && v % 7 == 0)
        .filter_map(|v| {
            let d = grid.dir(v);
            let t = (vnoise(d * (radius / 3000.0)) + 0.5).clamp(0.0, 1.0);
            let r = k * (spec.radius_m[0] + (spec.radius_m[1] - spec.radius_m[0]) * t);
            let clear = c.rift_distance(d) > r + 1500.0 * k
                && c.basins.iter().all(|b| arc(d, b.centre, radius) > b.radius_m * 1.1 + 0.6 * r)
                && pans.iter().all(|p| arc(d, p.centre, radius) > p.reach_m + r + 300.0);
            if !clear {
                return None;
            }
            let (e, n) = tangent_frame(d);
            let flat = [e, -e, n, -n].iter().map(|&t| (ground(walk(d, t * (0.6 * r), 1.0, radius)) - h[v]).abs()).fold(0.0, f64::max);
            if flat > 90.0 {
                return None;
            }
            let lee = [1.2, 1.8, 2.5].iter().map(|&m| ground(walk(d, wind(d) * (-m * r), 1.0, radius)) - h[v]).fold(f64::MIN, f64::max);
            Some((lee - flat + vnoise(d * (radius / 700.0) + crate::math::v3(seed as f64 % 64.0, 0.0, 0.0)), d, r))
        })
        .collect();
    found.sort_by(|a, b| b.0.total_cmp(&a.0));
    let mut out: Vec<Sea> = Vec::new();
    for (_, d, r) in found {
        if out.len() >= spec.count {
            break;
        }
        if out.iter().any(|s| arc(s.sea.centre, d, radius) < s.radius_m + r + 6000.0 * k) {
            continue;
        }
        out.push(Sea { sea: DuneSea { centre: d, wind: wind(d), area_km2: std::f64::consts::PI * r * r * 1e-6 }, radius_m: r });
    }
    out
}

impl Valley {
    /// How deep it cuts and how much `d` lies on its floor.
    fn at(&self, d: V3, radius: f64, spec: &ValleySpec) -> (f64, f64) {
        if arc(d, self.mid, radius) > self.reach_m {
            return (0.0, 0.0);
        }
        // (The most of any stretch, not the nearest one's: where the line folds back, the nearest
        // jumps from one stretch to another and the ground would step.)
        let (mut cut, mut bed) = (0.0f64, 0.0f64);
        // (No stretch is longer than 300 m.)
        let far = (spec.wall_m + 310.0) / radius;
        for (i, w) in self.line.windows(2).enumerate() {
            if (d - w[0]).dot(d - w[0]) > far * far {
                continue;
            }
            let ab = w[1] - w[0];
            let t = ((d - w[0]).dot(ab) / ab.dot(ab).max(1e-18)).clamp(0.0, 1.0);
            let near = (d - w[0] - ab * t).length() * radius;
            let t = (i as f64 + t) / (self.line.len() - 1) as f64;
            // (A head that ends in nothing, round.)
            let taper = 1.0 - 0.5 * t;
            let (floor, wall) = (0.5 * spec.floor_m * taper, spec.wall_m * taper);
            if near >= wall {
                continue;
            }
            cut = cut.max(spec.depth_m * (1.0 - t).powf(0.6) * smoothstep(wall, floor, near));
            bed = bed.max(smoothstep(floor * 1.6, floor, near) * (1.0 - smoothstep(0.7, 1.0, t)));
        }
        (cut, bed)
    }
}

impl Laid {
    /// The ground `h` at `d` with the valleys cut and the pans filled.
    pub fn finish(&self, d: V3, h: f64, radius: f64, spec: &ValleySpec) -> f64 {
        // (The deepest of the valleys that meet here.)
        let mut h = h - self.valleys.iter().map(|v| v.at(d, radius, spec).0).fold(0.0, f64::max);
        for p in &self.pans {
            let off = arc(d, p.centre, radius);
            if off >= p.reach_m + RIM_M {
                continue;
            }
            let over = h - p.level_m;
            let filled = if over >= SHORE_M {
                h
            } else if over <= -SHORE_M {
                p.level_m
            } else {
                p.level_m + (over + SHORE_M) * (over + SHORE_M) / (4.0 * SHORE_M)
            };
            h += (filled - h) * smoothstep(p.reach_m + RIM_M, p.reach_m, off);
        }
        h
    }

    /// How much the ground at `d`, `h` high, is a pan's salt (0..1); the shore is soft and
    /// ragged.
    pub fn salt(&self, d: V3, h: f64, radius: f64) -> f64 {
        let mut out: f64 = 0.0;
        for p in &self.pans {
            let off = arc(d, p.centre, radius);
            if off < p.reach_m + RIM_M {
                let ragged = 2.2 * vnoise(d * (radius / 130.0)) + 1.2 * vnoise(d * (radius / 41.0));
                out = out.max(smoothstep(p.level_m + 3.0, p.level_m + 0.6, h + ragged) * smoothstep(p.reach_m + RIM_M, p.reach_m, off));
            }
        }
        out
    }

    /// How much `d` is the floor of a dry valley (0..1).
    pub fn bed(&self, d: V3, radius: f64, spec: &ValleySpec) -> f64 {
        self.valleys.iter().map(|v| v.at(d, radius, spec).1).fold(0.0, f64::max)
    }

    /// The dune seas' sand at `d`.
    pub fn sand(&self, d: V3, radius: f64, size: f64, seed: i32, spacing: [f64; 2]) -> Sand {
        for s in &self.seas {
            let off = arc(d, s.sea.centre, radius);
            if off >= s.radius_m * 1.4 {
                continue;
            }
            // Drawn out down wind, the edge uneven.
            let inside = s.radius_m * (1.0 + 0.3 * vnoise(d * (radius / 1300.0))) - off;
            if inside <= 0.0 {
                continue;
            }
            // (The sea piece's dunes on a smaller planet, then blown up: larger in every way.)
            let out = Shape::new(seed).sand(&s.sea, inside / size, d, radius / size, spacing.map(|x| x / size));
            return Sand { cover: out.cover, dune_m: out.dune_m * size, ripple_m: out.ripple_m.map(|r| r * size) };
        }
        Sand::default()
    }
}
