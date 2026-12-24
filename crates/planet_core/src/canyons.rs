//! Spike 15, piece `canyons` (#154): connected canyons along the river courses the drainage has,
//! where a river runs under high dry ground. The courses are chosen once after the drainage; the
//! rivers on them are lowered to the canyon floor, so their water lies on it, and the ground is cut
//! to a flat floor with stepped walls. A point away from every canyon costs one grid lookup.
use crate::drainage::Mouth;
use crate::grid::Grid;
use crate::math::*;
use crate::planet::River;
use crate::recipe::CanyonSpec;
use crate::rivers::{vnoise, RiverIndex, CURVE_STEPS};

/// Beyond its full depth a wall goes on upwards over this far (m), steeper and steeper, so a
/// mountain standing over the canyon is met without a step.
const SKIRT_M: f64 = 150.0;
const SKIRT_RISE_M: f64 = 900.0;
/// The walls' irregularity: how far they move in and out (m) and over what length.
const WOBBLE_M: f64 = 22.0;
const WOBBLE_WAVE_M: f64 = 90.0;
/// How far (m) from the river the rim ground is read.
const RIM_AT_M: f64 = 280.0;
/// The head of a canyon rises to the river's own bed over this length (m).
const HEAD_M: f64 = 700.0;
/// The most ground over the floor at a mouth: a ship flies in.
const MOUTH_RIM_M: f64 = 110.0;
/// Canyons keep this far apart (m).
const APART_M: f64 = 2500.0;

/// What the choice of courses reads from the planet.
pub trait Land {
    /// The ground without canyons (m above the base radius).
    fn ground(&self, dir: V3) -> f64;
    fn moisture(&self, dir: V3) -> f64;
    /// Rift mask 0..1.
    fn rift(&self, dir: V3) -> f64;
}

#[derive(Debug, Clone)]
pub struct Canyon {
    pub length_m: f64,
    pub max_depth_m: f64,
    pub median_depth_m: f64,
    pub floor_m: f64,
    /// Share of the course under dry air, and under a rift.
    pub dry_share: f64,
    pub rift_share: f64,
    pub side_canyons: usize,
    /// The floor's line from the mouth up: direction and height above the base radius.
    pub course: Vec<(V3, f64)>,
}

#[derive(Debug, Clone, Copy)]
struct Seg {
    a: V3,
    b: V3,
    floor: [f64; 2],
    half: [f64; 2],
}

#[derive(Default)]
pub struct Canyons {
    /// Deepest and longest first: `list[0]` is the signature canyon.
    pub list: Vec<Canyon>,
    segs: Vec<Seg>,
    grid: Option<Grid>,
    /// The rivers with their beds on the canyon floors; empty without canyons.
    pub rivers: Vec<River>,
    radius: f64,
    wall_slope: f64,
    step_m: f64,
    max_depth_m: f64,
}

struct Node {
    rim: f64,
    dry: f64,
    rift: f64,
}

struct Candidate {
    score: f64,
    /// River indices from the mouth up, and the floor at each.
    path: Vec<usize>,
    floors: Vec<f64>,
    along: Vec<f64>,
}

impl Canyons {
    pub fn is_empty(&self) -> bool {
        self.segs.is_empty()
    }

    fn reach_u(&self) -> f64 {
        self.max_depth_m / self.wall_slope + SKIRT_M
    }

    /// The ground at `dir` after the canyons: `g` itself away from them.
    pub fn cut(&self, dir: V3, g: f64) -> f64 {
        let Some(grid) = &self.grid else { return g };
        let near = grid.at(dir);
        if near.is_empty() {
            return g;
        }
        let p = dir * self.radius;
        let reach = self.reach_u();
        let full = reach - SKIRT_M;
        // The floor under the point, and the lowest wall over it with that wall's floor. The
        // ledges rise with the wall, so they are cut once, for the lowest.
        let mut bottom = f64::MAX;
        let mut wall = (f64::MAX, 0.0);
        let mut wobble = None;
        for &i in near {
            let s = &self.segs[i as usize];
            let ab = s.b - s.a;
            let ap = p - s.a;
            let len2 = ab.dot(ab);
            let t = if len2 > 0.0 { (ap.dot(ab) / len2).clamp(0.0, 1.0) } else { 0.0 };
            let off = ap - ab * t;
            let half = s.half[0] + (s.half[1] - s.half[0]) * t;
            let far = half + reach + WOBBLE_M;
            let d2 = off.dot(off);
            if d2 > far * far {
                continue;
            }
            let floor = s.floor[0] + (s.floor[1] - s.floor[0]) * t;
            // No lower than what is already found: the rest cannot change the result.
            if floor >= wall.0.min(bottom) {
                continue;
            }
            let mut u = d2.sqrt() - half;
            if u <= 0.0 {
                bottom = bottom.min(floor);
                continue;
            }
            // Grows from the floor's edge, so the floor keeps its width.
            u += *wobble.get_or_insert_with(|| vnoise(p * (1.0 / WOBBLE_WAVE_M))) * WOBBLE_M * (u / WOBBLE_M).min(1.0);
            let over = (u - full).max(0.0) / SKIRT_M;
            let smooth = floor + self.wall_slope * u.max(0.0) + SKIRT_RISE_M * over * over;
            if smooth < wall.0 {
                wall = (smooth, floor);
            }
        }
        if wall.0 < f64::MAX {
            // Ledges and risers at fixed heights, as the rock's strata lie.
            let k = wall.0 / self.step_m;
            let f = k - k.floor();
            bottom = bottom.min((self.step_m * (k.floor() + smoothstep(0.45, 1.0, f))).max(wall.1));
        }
        g.min(bottom)
    }

    /// Whether a canyon's walls come within `within_m` of `dir`.
    pub fn touches(&self, dir: V3, within_m: f64) -> bool {
        let p = dir * self.radius;
        let reach = self.reach_u() - SKIRT_M + within_m;
        self.segs.iter().any(|s| {
            let ab = s.b - s.a;
            let t = ((p - s.a).dot(ab) / ab.dot(ab).max(1e-9)).clamp(0.0, 1.0);
            (p - (s.a + ab * t)).length() < s.half[0].max(s.half[1]) + reach
        })
    }

    /// Chooses the courses. `avoid` is ground that must stay as it is: (dir, radius in m).
    pub fn build(spec: &CanyonSpec, rivers: &[River], idx: &RiverIndex, radius: f64, sea: f64, land: &impl Land, avoid: &[(V3, f64)]) -> Canyons {
        let n = rivers.len();
        let mut up: Vec<Option<usize>> = vec![None; n];
        let mut into: Vec<Vec<usize>> = vec![Vec::new(); n];
        for (j, r) in rivers.iter().enumerate() {
            if let Mouth::River(i) = r.next {
                let i = i as usize;
                into[i].push(j);
                if up[i].is_none_or(|u| rivers[u].catchment_km2 < r.catchment_km2) {
                    up[i] = Some(j);
                }
            }
        }
        let pts: Vec<V3> = (0..n).map(|i| idx.curve_point(rivers, radius, i, 0.0)).collect();
        // The rim is the lower of the two sides: a canyon needs both its walls.
        let nodes: Vec<Node> = (0..n)
            .map(|i| {
                let d = pts[i].normalized();
                let to = up[i].map_or(rivers[i].to * radius, |u| pts[u]);
                let side = d.cross((to - pts[i]).normalized()).normalized();
                let at = |s: f64| land.ground((pts[i] + side * s).normalized());
                let dry = (land.moisture(d) < spec.dry_moisture) as u8 as f64;
                Node { rim: at(RIM_AT_M).min(at(-RIM_AT_M)), dry, rift: land.rift(d) }
            })
            .collect();
        let kept = |i: usize| avoid.iter().any(|&(d, r)| radius * pts[i].normalized().dot(d).clamp(-1.0, 1.0).acos() < r + spec.depth_m[1] / spec.wall_slope + spec.floor_m[1]);

        let [min_len, max_len] = spec.length_m;
        let [min_depth, max_depth] = spec.depth_m;
        let mut found: Vec<Candidate> = Vec::new();
        for m in 0..n {
            let floor0 = rivers[m].bed_m - 2.0;
            if nodes[m].rim - floor0 > MOUTH_RIM_M || floor0 < sea - 5.0 || kept(m) {
                continue;
            }
            let (mut path, mut floors, mut along) = (vec![m], vec![floor0], vec![0.0]);
            let (mut score, mut deep, mut all) = (0.0, 0.0, 0.0);
            let mut best: Option<(f64, usize)> = None;
            let mut i = m;
            while let Some(j) = up[i] {
                let ds = (pts[j] - pts[i]).length();
                let s = along.last().unwrap() + ds;
                if s > max_len || kept(j) {
                    break;
                }
                // Falls downstream: never under the floor below it, never over the river's bed.
                let floor = (floor0 + spec.grade * s).max(nodes[j].rim - max_depth).max(*floors.last().unwrap()).min(rivers[j].bed_m - 1.0);
                let depth = nodes[j].rim - floor;
                path.push(j);
                floors.push(floor);
                along.push(s);
                all += ds;
                if depth >= min_depth {
                    deep += ds;
                    score += depth.min(max_depth) * ds * (0.4 + 0.6 * nodes[j].dry) * (1.0 + nodes[j].rift);
                }
                // A prefix ends where the canyon is still deep: the head then rises from there.
                if s >= min_len && depth >= min_depth && deep >= spec.deep_share * all && best.is_none_or(|b| score > b.0) {
                    best = Some((score, path.len()));
                }
                i = j;
            }
            if let Some((score, len)) = best {
                path.truncate(len);
                floors.truncate(len);
                along.truncate(len);
                found.push(Candidate { score, path, floors, along });
            }
        }
        found.sort_by(|a, b| b.score.total_cmp(&a.score).then(a.path[0].cmp(&b.path[0])));

        let mut chosen: Vec<Candidate> = Vec::new();
        for c in found {
            if chosen.len() >= spec.count {
                break;
            }
            let clear = chosen.iter().all(|o| c.path.iter().all(|&i| o.path.iter().all(|&j| (pts[i] - pts[j]).length() > APART_M)));
            if clear {
                chosen.push(c);
            }
        }

        let mut out = Canyons { radius, wall_slope: spec.wall_slope, step_m: spec.step_m, max_depth_m: max_depth, ..Default::default() };
        if chosen.is_empty() {
            return out;
        }
        let mut cut = rivers.to_vec();
        let lower = |i: usize, floor: f64, cut: &mut Vec<River>| {
            if floor < cut[i].bed_m {
                let water = cut[i].level_m - cut[i].bed_m;
                cut[i].bed_m = floor;
                cut[i].level_m = floor + water;
            }
        };
        let mut lines: Vec<(Vec<usize>, Vec<f64>, f64)> = Vec::new();
        for (rank, c) in chosen.iter().enumerate() {
            let width = if rank == 0 { spec.floor_m[1] } else { spec.floor_m[0] };
            let len = *c.along.last().unwrap();
            // The last stretch rises to the bed, so the river comes in without a fall.
            let floors: Vec<f64> = c
                .path
                .iter()
                .zip(&c.floors)
                .zip(&c.along)
                .map(|((&i, &f), &s)| f + (rivers[i].bed_m - 1.0 - f) * smoothstep(len - HEAD_M, len, s))
                .collect();
            let mut sides = 0;
            for (k, &i) in c.path.iter().enumerate() {
                lower(i, floors[k], &mut cut);
                for &t in &into[i] {
                    if c.path.contains(&t) {
                        continue;
                    }
                    // A side canyon: up the tributary, rising until the floor meets its bed.
                    let (mut path, mut side_floors) = (vec![i, t], vec![floors[k]]);
                    let (mut j, mut s) = (t, (pts[t] - pts[i]).length());
                    loop {
                        let floor = (floors[k] + spec.side_grade * s).min(rivers[j].bed_m - 1.0).max(floors[k]);
                        side_floors.push(floor);
                        lower(j, floor, &mut cut);
                        let Some(next) = up[j] else { break };
                        if s > spec.side_length_m || floor >= rivers[j].bed_m - 1.5 {
                            break;
                        }
                        s += (pts[next] - pts[j]).length();
                        path.push(next);
                        j = next;
                    }
                    if floors[k] < rivers[t].bed_m - min_depth * 0.3 {
                        sides += 1;
                    }
                    lines.push((path, side_floors, spec.side_floor_m));
                }
            }
            let depths: Vec<f64> = c.path.iter().zip(&floors).map(|(&i, &f)| nodes[i].rim - f).collect();
            let mut sorted = depths.clone();
            sorted.sort_by(f64::total_cmp);
            out.list.push(Canyon {
                length_m: len,
                max_depth_m: *sorted.last().unwrap(),
                median_depth_m: sorted[sorted.len() / 2],
                floor_m: width,
                dry_share: c.path.iter().map(|&i| nodes[i].dry).sum::<f64>() / c.path.len() as f64,
                rift_share: c.path.iter().filter(|&&i| nodes[i].rift > 0.2).count() as f64 / c.path.len() as f64,
                side_canyons: sides,
                course: c.path.iter().zip(&floors).map(|(&i, &f)| (pts[i].normalized(), f)).collect(),
            });
            lines.push((c.path.clone(), floors, width));
        }

        let reach_u = out.reach_u();
        let mut grid = Grid::new(200.0, radius);
        for (path, floors, width) in &lines {
            for k in 0..path.len() - 1 {
                // The curve runs downstream: from the upper node to the lower one.
                let high = path[k + 1];
                // Half the river's pieces: chords of some 50 m carry walls this wide.
                for q in 0..CURVE_STEPS / 2 {
                    let step = 2.0 / CURVE_STEPS as f64;
                    let (t0, t1) = (q as f64 * step, (q + 1) as f64 * step);
                    let a = idx.curve_point(rivers, radius, high, t0);
                    let b = idx.curve_point(rivers, radius, high, t1);
                    let at = |t: f64| floors[k + 1] + (floors[k] - floors[k + 1]) * t;
                    let seg = Seg { a, b, floor: [at(t0), at(t1)], half: [width * 0.5; 2] };
                    let reach = (b - a).length() * 0.5 + width * 0.5 + reach_u + WOBBLE_M;
                    grid.insert_reach(out.segs.len() as u32, ((a + b) * 0.5).normalized(), reach);
                    out.segs.push(seg);
                }
            }
        }
        out.grid = Some(grid);
        out.rivers = cut;
        out
    }
}
