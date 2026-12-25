//! Where the `regions` piece puts its regions. No discs: each region grows node by node along the
//! fields that suit its kind (plate chain and rift, moisture, height, a river to carry), so its
//! outline is theirs. The bake keeps, per node of a coarse cube grid, the region near it and the
//! signed distance to its border; a point reads four nodes.

use crate::drainage::{MacroGrid, Mesh};
use crate::math::*;
use crate::rivers::vnoise;
use std::cmp::Reverse;
use std::collections::BinaryHeap;

/// Cells per cube face edge.
pub const GRID: usize = 256;
/// How far outside a region the grid still knows of it (m): outliers and thinning reach there.
pub const REACH_M: f64 = 3000.0;
/// How far inside the distance counts (m).
const DEEP_M: f64 = 4000.0;

/// What kind of ground a spot is.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Code {
    Needles = 1,
    Basalt = 2,
    Mountains = 3,
    Badlands = 4,
}

impl Code {
    pub fn from_u32(v: u32) -> Option<Code> {
        [Code::Needles, Code::Basalt, Code::Mountains, Code::Badlands].into_iter().find(|c| *c as u32 == v)
    }
}

/// One region the layout found.
#[derive(Clone, Debug, PartialEq)]
pub struct Spot {
    pub code: Code,
    pub centre: V3,
    pub area_m2: f64,
    /// Mean and lowest ground inside (m above the sea).
    pub mean_m: f64,
    pub low_m: f64,
    /// Badlands: towards the side the plateau breaks off. Basalt: towards the cone.
    pub towards: V3,
    /// Badlands: the river the canyon follows, upstream first, as (dir, ground m above the sea).
    pub path: Vec<(V3, f64)>,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Layout {
    pub spots: Vec<Spot>,
    /// Per node `(face * w + j) * w + i`: spot index + 1, 0 for none.
    pub id: Vec<u8>,
    /// Signed distance to that spot's border (m), positive inside.
    pub sd: Vec<i16>,
}

/// What the layout reads at a node.
#[derive(Clone, Copy, Debug, Default)]
pub struct Land {
    /// Ground above the sea (m).
    pub h: f64,
    pub chain: f64,
    pub rift: f64,
    pub moist: f64,
    /// Catchment of the water through the node without any region (m2).
    pub flow: f64,
    /// Kept free (hand-placed places).
    pub taken: bool,
}

/// How many of a kind and how large.
#[derive(Clone, Copy, Debug)]
pub struct Want {
    pub code: Code,
    pub count: usize,
    pub area_km2: [f64; 2],
}

/// Whether a node may start a region of `code`, may belong to one, and how well it suits.
fn suits(code: Code, l: &Land) -> (bool, bool, f64) {
    let land = l.h > 12.0 && !l.taken;
    let (seed, keep, score) = match code {
        Code::Mountains => (l.chain > 0.3, l.chain > 0.06 || l.h > 250.0, 2.5 * l.chain + l.h.min(600.0) / 600.0),
        Code::Badlands => (l.moist < -0.05 && l.chain < 0.15, l.moist < 0.25 && l.chain < 0.35, -l.moist + l.h.min(300.0) / 600.0 - l.chain),
        Code::Needles => (l.moist > 0.05 && l.chain < 0.25 && l.h < 500.0, l.moist > -0.2 && l.chain < 0.45, l.moist - l.chain - l.rift - l.h.max(0.0) / 900.0),
        Code::Basalt => (l.rift > 0.25 && l.h < 220.0, l.chain < 0.2 && l.h < 250.0 && (l.rift > 0.02 || l.h < 150.0), 1.2 * l.rift + 0.2 - l.h.max(0.0) / 400.0),
    };
    (land && seed, land && keep, score)
}

impl Layout {
    pub fn is_empty(&self) -> bool {
        self.spots.is_empty()
    }

    /// Grows the regions. `lands` per node of `grid` (canonical nodes), `down` the node each
    /// node drains to without any region.
    pub fn grow(grid: &MacroGrid, seed: u64, radius: f64, lands: &[Land], down: &[u32], wants: &[Want], gap_m: f64) -> Layout {
        let w = GRID + 1;
        let total = 6 * w * w;
        let sphere = 4.0 * std::f64::consts::PI * radius * radius;
        let salt = (seed % 977) as f64 * 0.619;
        let mut owner = vec![0u8; total];
        let mut blocked = vec![false; total];
        let mut nb = Vec::with_capacity(16);
        let mut out = Layout::default();
        let mut random = (0u32..).map(|n| hash01(seed as u32 ^ 0x6c61_796f, 3, n, 0, 0) as f64);
        // One of every kind first, then the second of each.
        let rounds = wants.iter().map(|w| w.count).max().unwrap_or(0);
        for round in 0..rounds {
            for want in wants.iter().filter(|w| w.count > round) {
                if out.spots.len() >= 250 {
                    break;
                }
                let area = (want.area_km2[0] + (want.area_km2[1] - want.area_km2[0]) * random.next().unwrap()) * 1e6;
                let area = area.min(0.03 * sphere);
                let reach = (area / std::f64::consts::PI).sqrt();
                // Seeds from the best suited down.
                let scored = crate::planet::par_map(total, |v| {
                    if !grid.is_node(v) || blocked[v] {
                        return None;
                    }
                    let (ok, _, s) = suits(want.code, &lands[v]);
                    // A canyon needs a river to follow.
                    let s = if want.code == Code::Badlands { s + (lands[v].flow / 20e6).min(2.0) } else { s };
                    (ok && (want.code != Code::Badlands || lands[v].flow > 6e6)).then(|| (s + 0.4 * vnoise(grid.dir(v) * (radius / 3000.0) + v3(salt, round as f64, 0.0)), v))
                });
                let mut seeds: Vec<(f64, usize)> = scored.into_iter().flatten().collect();
                seeds.sort_unstable_by(|a, b| b.0.total_cmp(&a.0).then(a.1.cmp(&b.1)));
                let mut tried: Vec<V3> = Vec::new();
                for &(_, start) in &seeds {
                    let from = grid.dir(start);
                    if tried.iter().any(|&t| radius * t.dot(from).clamp(-1.0, 1.0).acos() < reach) {
                        continue;
                    }
                    tried.push(from);
                    if tried.len() > 24 {
                        break;
                    }
                    let mut members = Vec::new();
                    let mut size = 0.0;
                    let mut queued = vec![start];
                    let mut seen = std::collections::HashSet::from([start]);
                    let mut heap = BinaryHeap::from([(0u32, Reverse(start))]);
                    while let Some((_, Reverse(v))) = heap.pop() {
                        members.push(v);
                        size += grid.area_m2(v);
                        if size >= area {
                            break;
                        }
                        grid.neighbours(v, &mut nb);
                        for &u in &nb {
                            if seen.contains(&u) || blocked[u] || !suits(want.code, &lands[u]).1 {
                                continue;
                            }
                            seen.insert(u);
                            queued.push(u);
                            let d = grid.dir(u);
                            let ragged = 0.55 * vnoise(d * (radius / 2300.0) + v3(salt, 3.0, round as f64)) + 0.3 * vnoise(d * (radius / 800.0) + v3(7.0, salt, 0.0));
                            let far = radius * from.dot(d).clamp(-1.0, 1.0).acos() / reach;
                            // Lava spreads out round its vent; the other kinds follow their fields far.
                            let compact = if want.code == Code::Basalt { 1.3 } else { 0.45 };
                            let priority = suits(want.code, &lands[u]).2 + ragged - compact * far;
                            heap.push((crate::drainage::key(priority as f32), Reverse(u)));
                        }
                    }
                    // Too small to be a place of its own.
                    if size < 0.45 * area.min(want.area_km2[0] * 1e6) {
                        continue;
                    }
                    let id = out.spots.len() as u8 + 1;
                    for &v in &members {
                        owner[v] = id;
                    }
                    let spot = out.describe(grid, radius, want.code, &members, size, lands, down);
                    out.spots.push(spot);
                    // Room around it: no other region closer than the gap.
                    let near = distances(grid, &members, |_| true, gap_m);
                    for (v, _) in near {
                        blocked[v] = true;
                    }
                    break;
                }
            }
        }
        // Signed distances from each border, both ways.
        let mut id = vec![0u8; total];
        let mut sd = vec![-(REACH_M as i16); total];
        // Each spot's distances are its own: worked out side by side, laid over each other in order.
        let half = 0.5 * radius * std::f64::consts::FRAC_PI_2 / GRID as f64;
        let reached = crate::planet::par_map(out.spots.len(), |k| {
            let me = k as u8 + 1;
            let mut nb = Vec::with_capacity(16);
            let border: Vec<usize> = (0..total)
                .filter(|&v| {
                    if !grid.is_node(v) || owner[v] != me {
                        return false;
                    }
                    grid.neighbours(v, &mut nb);
                    nb.iter().any(|&u| owner[u] != me)
                })
                .collect();
            (distances(grid, &border, |v| owner[v] == me, DEEP_M), distances(grid, &border, |v| owner[v] != me, REACH_M))
        });
        for (k, (inside, outside)) in reached.into_iter().enumerate() {
            let me = k as u8 + 1;
            for (v, d) in inside {
                id[v] = me;
                sd[v] = (d + half) as i16;
            }
            for (v, d) in outside {
                if owner[v] != me && (id[v] == 0 || (sd[v] as f64) < -(d - half)) {
                    id[v] = me;
                    sd[v] = -((d - half) as i16);
                }
            }
        }
        for v in 0..total {
            let c = grid.canon(v);
            if c != v {
                id[v] = id[c];
                sd[v] = sd[c];
            }
        }
        out.id = id;
        out.sd = sd;
        out
    }

    #[allow(clippy::too_many_arguments)]
    fn describe(&self, grid: &MacroGrid, radius: f64, code: Code, members: &[usize], area_m2: f64, lands: &[Land], down: &[u32]) -> Spot {
        let centre = members.iter().fold(V3::default(), |s, &v| s + grid.dir(v)).normalized();
        let mean_m = members.iter().map(|&v| lands[v].h).sum::<f64>() / members.len() as f64;
        let low_m = members.iter().map(|&v| lands[v].h).fold(f64::MAX, f64::min);
        let reach = (area_m2 / std::f64::consts::PI).sqrt();
        let arc = |v: usize| radius * centre.dot(grid.dir(v)).clamp(-1.0, 1.0).acos();
        let towards = match code {
            // The plateau breaks off towards the lower country.
            Code::Badlands => {
                let (e, n) = crate::look::tangent_frame(centre);
                (0..16)
                    .map(|k| {
                        let a = k as f64 / 16.0 * std::f64::consts::TAU;
                        let t = e * a.cos() + n * a.sin();
                        let side: Vec<f64> = members.iter().filter(|&&v| (grid.dir(v) - centre).normalized().dot(t) > 0.7 && arc(v) > 0.5 * reach).map(|&v| lands[v].h).collect();
                        let h = if side.is_empty() { f64::MAX } else { side.iter().sum::<f64>() / side.len() as f64 };
                        (h, t)
                    })
                    .min_by(|a, b| a.0.total_cmp(&b.0))
                    .map_or(e, |b| b.1)
            }
            Code::Basalt => {
                let top = members.iter().copied().filter(|&v| arc(v) < 0.6 * reach).max_by(|&a, &b| lands[a].rift.total_cmp(&lands[b].rift)).unwrap_or(members[0]);
                let d = grid.dir(top);
                (d - centre * centre.dot(d)).normalized()
            }
            _ => V3::default(),
        };
        let mut path = Vec::new();
        if code == Code::Badlands {
            // The biggest water inside, followed down and up (by the larger inflow).
            if let Some(&big) = members.iter().filter(|&&v| arc(v) < 0.6 * reach).max_by(|&&a, &&b| lands[a].flow.total_cmp(&lands[b].flow)) {
                let near = |v: usize| arc(v) < 1.7 * reach && lands[v].h > 3.0;
                let mut line = vec![big];
                let mut v = big;
                while down[v] != crate::drainage::NONE && near(down[v] as usize) && line.len() < 400 {
                    v = down[v] as usize;
                    line.push(v);
                }
                let mut v = big;
                let mut nb = Vec::with_capacity(16);
                while line.len() < 600 {
                    grid.neighbours(v, &mut nb);
                    let Some(up) = nb.iter().copied().filter(|&u| down[u] as usize == v && near(u) && lands[u].flow > 1e6).max_by(|&a, &b| lands[a].flow.total_cmp(&lands[b].flow)) else { break };
                    v = up;
                    line.insert(0, v);
                }
                // Never uphill: the canyon floor only falls.
                let mut floor = f64::MAX;
                path = line
                    .into_iter()
                    .map(|v| {
                        floor = floor.min(lands[v].h);
                        (grid.dir(v), floor)
                    })
                    .collect();
            }
        }
        Spot { code, centre, area_m2, mean_m, low_m, towards, path }
    }

    /// The spot near `dir` and the signed distance to its border (m), on the grid.
    pub fn at(&self, dir: V3) -> Option<(usize, f64)> {
        if self.id.is_empty() {
            return None;
        }
        let face = face_of(dir);
        let (a, b) = sphere_to_face_ab(face, dir);
        let w = GRID + 1;
        let u = ((a + 1.0) * 0.5 * GRID as f64).clamp(0.0, GRID as f64);
        let v = ((b + 1.0) * 0.5 * GRID as f64).clamp(0.0, GRID as f64);
        let (i, j) = ((u as usize).min(GRID - 1), (v as usize).min(GRID - 1));
        let (fu, fv) = (u - i as f64, v - j as f64);
        let k = (face * w + j) * w + i;
        let corners = [k, k + 1, k + w, k + w + 1];
        let &best = corners.iter().filter(|&&c| self.id[c] != 0).max_by_key(|&&c| self.sd[c])?;
        let me = self.id[best];
        let sd = |c: usize| if self.id[c] == me { self.sd[c] as f64 } else { -REACH_M };
        let x0 = sd(corners[0]) + (sd(corners[1]) - sd(corners[0])) * fu;
        let x1 = sd(corners[2]) + (sd(corners[3]) - sd(corners[2])) * fu;
        Some((me as usize - 1, x0 + (x1 - x0) * fv))
    }
}

/// Distances (m) from `from` over the nodes `pass` allows, up to `max`, in the order found.
fn distances(grid: &MacroGrid, from: &[usize], pass: impl Fn(usize) -> bool, max: f64) -> Vec<(usize, f64)> {
    let mut best = std::collections::HashMap::<usize, f64>::new();
    let mut heap: BinaryHeap<Reverse<(u32, usize)>> = BinaryHeap::new();
    for &v in from {
        best.insert(v, 0.0);
        heap.push(Reverse((0, v)));
    }
    let mut out = Vec::new();
    let mut nb = Vec::with_capacity(16);
    while let Some(Reverse((d, v))) = heap.pop() {
        let dist = best[&v];
        if d != crate::drainage::key(dist as f32) && d != 0 {
            continue;
        }
        out.push((v, dist));
        grid.neighbours(v, &mut nb);
        for &u in &nb {
            let next = dist + grid.dist_m(v, u);
            if next <= max && pass(u) && best.get(&u).is_none_or(|&b| next < b) {
                best.insert(u, next);
                heap.push(Reverse((crate::drainage::key(next as f32), u)));
            }
        }
    }
    out
}
