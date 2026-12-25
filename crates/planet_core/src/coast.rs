//! Spike 17 piece 2A, coasts. One coarse field on the macro grid carries everything: the signed
//! distance to the shore, the coast type, how exposed the shore is and how high the land behind
//! it stands. The bake cleans the map (no crumbs of islands and ponds outside the archipelagos,
//! bays and capes of a few kilometres) before the drainage runs on it, and the ground near the
//! shore gets a clear slope through sea level.

use crate::drainage::{MacroGrid, Mesh, RadixHeap};
use crate::math::*;
use crate::rivers::vnoise;

/// How far from the shore the field measures (m); farther out it holds this.
pub const REACH_M: f64 = 3000.0;
/// Smoothing passes over the raw distance: about three grid cells, so crumbs below some 200 m go.
const SMOOTH_PASSES: usize = 10;
/// Bays and capes: (wavelength, amplitude) of the shore's swing, m.
const BAYS: [(f64, f64); 2] = [(6500.0, 650.0), (2200.0, 260.0)];
/// Smaller land is sunk and smaller water filled, outside the archipelagos (m²).
const MIN_ISLAND_M2: f64 = 1.5e6;
const MIN_SEA_M2: f64 = 4.0e6;
/// Archipelagos: how many, how far one reaches and how far apart they lie (m).
const ARCHIPELAGOS: usize = 2;
const ARCH_RADIUS_M: f64 = 4500.0;
const ARCH_GAP_M: f64 = 18000.0;
/// Outline detail added at full resolution, from 2 km down to 80 m: (wavelength, amplitude on
/// low shore, at cliffs, at beaches), m. Beaches keep long calm arcs.
const OUTLINE: [[f64; 4]; 5] = [[2000.0, 220.0, 280.0, 170.0], [850.0, 150.0, 230.0, 60.0], [360.0, 70.0, 140.0, 0.0], [170.0, 34.0, 70.0, 0.0], [80.0, 13.0, 28.0, 0.0]];
/// The cleaning moves ground this close to sea level fully, and ground farther off not at all
/// (m): peaks stay as they are, pits under the sea may be filled from deeper.
const CLEAN_UP_M: (f64, f64) = (25.0, 60.0);
const CLEAN_DOWN_M: (f64, f64) = (80.0, 160.0);
/// Nor where a mountain chain is strong (the plates' mask).
const CLEAN_CHAIN: (f64, f64) = (0.15, 0.5);
/// Land smaller than this is an island and gets a back (m²), rising this high by its size (m).
const ISLAND_M2: f64 = 3.0e7;
const ISLAND_BACK_M: (f64, f64) = (15.0, 120.0);
/// Water this far from any shore, in a piece at least this large (m, m²), is an inlet that stays.
const INLET_M: f64 = 180.0;
const INLET_M2: f64 = 1.0e6;
/// Shares of the shore's length. The rest is low shore.
const BEACH_SHARE: f64 = 0.24;
const CLIFF_SHARE: f64 = 0.18;
/// Land behind the shore is read this far inland (m).
const BEHIND_M: f64 = 450.0;
/// The open sea that makes a shore fully exposed (m).
const FETCH_M: f64 = 7000.0;
/// Passes that soften the change from one coast type to the next along the shore.
const TYPE_PASSES: usize = 6;
/// A beach biome reaches this far inland (m) and no higher than this over the sea.
pub const BEACH_WIDTH_M: f64 = 90.0;
pub const BEACH_HEIGHT_M: f64 = 6.0;

/// The biome rows of the shore and the seabed (`hearth.json`).
pub const BEACH_BIOME: u8 = 4;
pub const SEABED_BIOME: u8 = 5;

/// The coast at a point.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Shore {
    /// To the shoreline (m), positive inland, negative at sea, at most `REACH_M`.
    pub dist_m: f64,
    /// Weights of the coast types, 0..1; the rest up to 1 is low shore.
    pub beach: f64,
    pub cliff: f64,
    pub fjord: f64,
    /// How open the shore lies to the sea's wind, 0..1.
    pub exposure: f64,
    /// The highest land within `BEHIND_M` of the shore here (m over the sea).
    pub behind_m: f64,
    /// How high the island's back rises here (m), 0 away from islands.
    pub island_m: f64,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct ShoreGrid {
    /// Cells per face edge.
    pub n: usize,
    /// Per vertex: metres to the shore, positive inland.
    pub dist: Vec<i16>,
    /// Per vertex, of the nearest shore: beach, cliff, fjord, exposure (bytes of 0..1) and the
    /// height behind in steps of 4 m; then, on and around an island, how high its back rises (m).
    pub kind: Vec<[u8; 6]>,
}

impl ShoreGrid {
    pub fn is_empty(&self) -> bool {
        self.dist.is_empty()
    }

    pub fn bytes(&self) -> usize {
        self.dist.len() * 8
    }

    fn cell(&self, face: usize, a: f64, b: f64) -> ([usize; 4], f64, f64) {
        let (n, w) = (self.n, self.n + 1);
        let u = ((a + 1.0) * 0.5 * n as f64).clamp(0.0, n as f64);
        let v = ((b + 1.0) * 0.5 * n as f64).clamp(0.0, n as f64);
        let (i, j) = ((u as usize).min(n - 1), (v as usize).min(n - 1));
        let k = (face * w + j) * w + i;
        ([k, k + 1, k + w, k + w + 1], u - i as f64, v - j as f64)
    }

    fn mix(k: [usize; 4], fu: f64, fv: f64, f: impl Fn(usize) -> f64) -> f64 {
        let x0 = f(k[0]) + (f(k[1]) - f(k[0])) * fu;
        let x1 = f(k[2]) + (f(k[3]) - f(k[2])) * fu;
        x0 + (x1 - x0) * fv
    }

    /// The distance alone: what most points need.
    pub fn dist_at(&self, face: usize, a: f64, b: f64) -> f64 {
        let (k, fu, fv) = self.cell(face, a, b);
        Self::mix(k, fu, fv, |k| f64::from(self.dist[k]))
    }

    /// The distance, smooth across cells (cubic B-spline): bilinear shows the grid as square
    /// facets and stair steps wherever the ground follows it. Past a face's edge the values run
    /// on in a straight line, so both faces agree on the edge itself.
    pub fn smooth_at(&self, face: usize, a: f64, b: f64) -> f64 {
        let (n, w) = (self.n as isize, self.n + 1);
        let u = ((a + 1.0) * 0.5 * n as f64).clamp(0.0, n as f64);
        let v = ((b + 1.0) * 0.5 * n as f64).clamp(0.0, n as f64);
        let (i, j) = ((u as isize).min(n - 1), (v as isize).min(n - 1));
        let weights = |t: f64| {
            let (t2, t3, s) = (t * t, t * t * t, 1.0 - t);
            [s * s * s / 6.0, (3.0 * t3 - 6.0 * t2 + 4.0) / 6.0, (-3.0 * t3 + 3.0 * t2 + 3.0 * t + 1.0) / 6.0, t3 / 6.0]
        };
        let (wu, wv) = (weights(u - i as f64), weights(v - j as f64));
        let base = face * w * w;
        let raw = |i: isize, j: isize| f64::from(self.dist[base + j as usize * w + i as usize]);
        let row = |i: isize, j: isize| match i {
            _ if i < 0 => 2.0 * raw(0, j) - raw(1, j),
            _ if i > n => 2.0 * raw(n, j) - raw(n - 1, j),
            _ => raw(i, j),
        };
        let at = |i: isize, j: isize| match j {
            _ if j < 0 => 2.0 * row(i, 0) - row(i, 1),
            _ if j > n => 2.0 * row(i, n) - row(i, n - 1),
            _ => row(i, j),
        };
        (0..4).map(|y| wv[y] * (0..4).map(|x| wu[x] * at(i + x as isize - 1, j + y as isize - 1)).sum::<f64>()).sum()
    }

    /// The island's back alone, for points far inland.
    pub fn island_at(&self, face: usize, a: f64, b: f64) -> f64 {
        let (k, fu, fv) = self.cell(face, a, b);
        Self::mix(k, fu, fv, |k| f64::from(self.kind[k][5]))
    }

    pub fn at(&self, face: usize, a: f64, b: f64) -> Shore {
        let (k, fu, fv) = self.cell(face, a, b);
        let part = |c: usize| Self::mix(k, fu, fv, |k| f64::from(self.kind[k][c]) / 255.0);
        Shore {
            dist_m: Self::mix(k, fu, fv, |k| f64::from(self.dist[k])),
            beach: part(0),
            cliff: part(1),
            fjord: part(2),
            exposure: part(3),
            behind_m: part(4) * 255.0 * 4.0,
            island_m: part(5) * 255.0,
        }
    }
}

/// The distance with the outline's detail. `p`: metres from the centre.
pub fn outline(dist_m: f64, p: V3, beach: f64, cliff: f64) -> f64 {
    let d = dist_m.abs();
    let low = (1.0 - beach - cliff).max(0.0);
    let mut swing = 0.0;
    for [wave, a, b, c] in OUTLINE {
        // An octave reaches as far as it can move the waterline: the fine ones cost nothing
        // away from the shore.
        let reach = a.max(b);
        let near = 1.0 - smoothstep(1.3 * reach, 2.2 * reach, d);
        let amp = (a * low + b * cliff + c * beach) * near;
        if amp > 0.0 {
            // (Value noise seldom nears its ends: stretched. Cliffs take it folded, which
            // makes sharp heads and round coves.)
            let n = vnoise(p * (1.0 / wave) + v3(wave, 7.0, 3.0));
            let folded = 1.0 - 2.5 * n.abs();
            swing += amp * (n * 1.8 + (folded - n * 1.8) * cliff).clamp(-1.0, 1.0);
        }
    }
    dist_m + swing
}

/// How much the cleaning may move ground `h` (m above the base radius) where the mountain
/// chain's mask is `chain`: all of it near sea level, none of high ground or of a strong chain.
pub fn clean_share(h: f64, sea: f64, chain: f64) -> f64 {
    let (from, to) = if h > sea { CLEAN_UP_M } else { CLEAN_DOWN_M };
    (1.0 - smoothstep(from, to, (h - sea).abs())) * (1.0 - smoothstep(CLEAN_CHAIN.0, CLEAN_CHAIN.1, chain))
}

/// The ground `h` with an island's form in it: a back that rises from the shore towards the
/// middle, and a shelf around it that follows the outline. Only ever raises.
pub fn island(h: f64, sea: f64, dist_m: f64, back_m: f64, p: V3) -> f64 {
    let is = smoothstep(2.0, 14.0, back_m);
    if is <= 0.0 {
        return h;
    }
    if dist_m >= 0.0 {
        // Crests and saddles along the back.
        let crest = 1.0 - vnoise(p * (1.0 / 420.0) + v3(5.0, 1.0, 9.0)).abs() * 1.5;
        let rise = (0.3 * dist_m).min(back_m * (0.55 + 0.45 * crest.max(0.0)));
        let rough = 4.0 * vnoise(p * (1.0 / 90.0)) * smoothstep(20.0, 120.0, dist_m);
        h.max(h + (sea + rise + rough + 1.0 - h) * is * smoothstep(0.0, 25.0, dist_m))
    } else {
        let shelf = sea - 1.0 - 0.18 * -dist_m * (1.0 + 0.5 * vnoise(p * (1.0 / 260.0)));
        h + (shelf - h).max(0.0) * is * (1.0 - smoothstep(250.0, 550.0, -dist_m))
    }
}

/// The ground `h` (m above the base radius) bent to the shore: land above the sea and water
/// below it, with a slope through sea level that is clear but no profile. High land behind a
/// cliff may stand steeply over the water.
pub fn bend(h: f64, sea: f64, dist_m: f64, cliff: f64) -> f64 {
    let d = dist_m.abs();
    if dist_m >= 0.0 {
        let lo = sea + (0.025 * d).min(2.5);
        let hi = sea + (0.16 + 1.3 * cliff * cliff) * d;
        h.clamp(lo, hi.max(lo))
    } else {
        let hi = sea - (0.05 * d).min(5.0);
        let lo = sea - (0.3 + 0.5 * cliff) * d;
        h.clamp(lo.min(hi), hi)
    }
}

/// The finished ground `h` kept on its side of the shore: at least this far over the sea on
/// land and under it at sea.
pub fn hold(h: f64, sea: f64, dist_m: f64) -> f64 {
    if dist_m >= 0.0 { h.max(sea + (0.02 * dist_m).min(1.0)) } else { h.min(sea - (0.03 * -dist_m).min(2.0)) }
}

/// How much of the fine relief stays at this distance from the shore: little at the waterline,
/// where ten metres of bumps would be islands and ponds again.
pub fn keep(dist_m: f64, cliff: f64) -> f64 {
    let low = 0.15 + 0.85 * smoothstep(15.0, 220.0, dist_m.abs());
    low + (1.0 - low) * 0.6 * cliff
}

/// What the bake reads of the planet to lay the coasts.
pub trait Land: Sync {
    /// The direction the wind blows to at `d`.
    fn wind(&self, d: V3) -> V3;
    /// Mountain chain (0..1), rock hardness (0 sediment .. 1 granite) and how cold and wet (0..1).
    fn chain_hard_fjord(&self, d: V3, behind_m: f64) -> (f64, f64, f64);
}

/// Signed distance (m) from the zero crossing of `s` over the mesh, and the nearest shore node.
fn distance(grid: &MacroGrid, s: &[f32]) -> (Vec<f32>, Vec<u32>) {
    let n = grid.len();
    let mut dist = vec![REACH_M as f32; n];
    let mut from = vec![u32::MAX; n];
    let mut heap = RadixHeap::new();
    let key = |d: f32, v: usize| ((crate::drainage::key(d) as u64) << 32) | v as u64;
    let mut nb = Vec::with_capacity(16);
    for v in 0..n {
        if !grid.is_node(v) {
            continue;
        }
        grid.neighbours(v, &mut nb);
        for &u in &nb {
            if (s[v] > 0.0) != (s[u] > 0.0) {
                let share = (s[v].abs() / (s[v].abs() + s[u].abs()).max(1e-6)).clamp(0.05, 0.95);
                let d = grid.dist_m(v, u) as f32 * share;
                if d < dist[v] {
                    dist[v] = d;
                    from[v] = v as u32;
                }
            }
        }
    }
    let mut start: Vec<(u64, u32)> = (0..n).filter(|&v| from[v] != u32::MAX).map(|v| (key(dist[v], v), v as u32)).collect();
    start.sort_unstable();
    for (k, v) in start {
        heap.push(k, v);
    }
    while let Some((k, v)) = heap.pop() {
        let v = v as usize;
        if k != key(dist[v], v) {
            continue;
        }
        grid.neighbours(v, &mut nb);
        for &u in &nb {
            // Only along its own side: the other side's nodes are all seeded at the shore.
            if (s[u] > 0.0) != (s[v] > 0.0) {
                continue;
            }
            let d = dist[v] + grid.dist_m(v, u) as f32;
            if d < dist[u] {
                dist[u] = d;
                from[u] = from[v];
                let next = key(d, u);
                // (The heap only takes keys at or above the last one popped.)
                heap.push(next.max(k), u as u32);
            }
        }
    }
    for v in 0..n {
        if s[v] <= 0.0 {
            dist[v] = -dist[v];
        }
    }
    (dist, from)
}

/// One pass of averaging with the neighbours, on the nodes `of`.
fn soften<const C: usize>(grid: &MacroGrid, value: &mut Vec<[f32; C]>, of: impl Fn(usize) -> bool) {
    let mut next = value.clone();
    let mut nb = Vec::with_capacity(16);
    for v in 0..grid.len() {
        if !grid.is_node(v) || !of(v) {
            continue;
        }
        grid.neighbours(v, &mut nb);
        let (mut sum, mut count) = (value[v].map(|x| x * 2.0), 2.0);
        for &u in nb.iter().filter(|&&u| of(u)) {
            for c in 0..C {
                sum[c] += value[u][c];
            }
            count += 1.0;
        }
        next[v] = sum.map(|x| x / count);
    }
    *value = next;
}

/// Connected areas of one side (`land`) of `s`, with their size (m²).
fn areas(grid: &MacroGrid, s: &[f32], land: bool) -> (Vec<u32>, Vec<f64>) {
    let n = grid.len();
    let is = |v: usize| grid.is_node(v) && (s[v] > 0.0) == land;
    let mut comp = vec![u32::MAX; n];
    let mut size = Vec::new();
    let (mut stack, mut nb) = (Vec::new(), Vec::with_capacity(16));
    for v0 in 0..n {
        if !is(v0) || comp[v0] != u32::MAX {
            continue;
        }
        let id = size.len() as u32;
        comp[v0] = id;
        stack.push(v0);
        let mut area = 0.0;
        while let Some(v) = stack.pop() {
            area += grid.area_m2(v);
            grid.neighbours(v, &mut nb);
            for &u in &nb {
                if is(u) && comp[u] == u32::MAX {
                    comp[u] = id;
                    stack.push(u);
                }
            }
        }
        size.push(area);
    }
    (comp, size)
}

/// The score above which the highest `share` of `list` (score, weight) lies.
fn cut_for(list: &mut [(f32, f32)], share: f64) -> f32 {
    list.sort_unstable_by(|a, b| b.0.total_cmp(&a.0));
    let total: f64 = list.iter().map(|x| f64::from(x.1)).sum();
    let mut sum = 0.0;
    for &(score, w) in list.iter() {
        sum += f64::from(w);
        if sum >= total * share {
            return score;
        }
    }
    f32::MAX
}

/// Large inlets of the raw map that the smoothing closed come back, with the way to the open
/// sea they had. `raw` is the ground over the sea, `d0` its distance to the shore.
fn keep_inlets(grid: &MacroGrid, raw: &[f32], d0: &[f32], s: &mut [f32]) {
    let n = grid.len();
    let ocean = |of: &[f32]| {
        let (comp, size) = areas(grid, of, false);
        let largest = size.iter().enumerate().max_by(|a, b| a.1.total_cmp(b.1)).map(|(i, _)| i as u32);
        (0..n).map(|v| comp[v] != u32::MAX && Some(comp[v]) == largest).collect::<Vec<bool>>()
    };
    let (was, is) = (ocean(raw), ocean(s));
    // Broad water of the raw ocean that is land or cut off now.
    let lost: Vec<f32> = (0..n).map(|v| if was[v] && !is[v] && d0[v] < -(INLET_M as f32) { -1.0 } else { 1.0 }).collect();
    let (comp, size) = areas(grid, &lost, false);
    // The shortest way through the raw ocean from the sea as it is now.
    let mut from = vec![usize::MAX; n];
    let mut queue = std::collections::VecDeque::new();
    for v in (0..n).filter(|&v| grid.is_node(v) && is[v]) {
        from[v] = v;
        queue.push_back(v);
    }
    let mut order = Vec::new();
    let mut nb = Vec::with_capacity(16);
    while let Some(v) = queue.pop_front() {
        order.push(v);
        grid.neighbours(v, &mut nb);
        for &u in &nb {
            if was[u] && from[u] == usize::MAX {
                from[u] = v;
                queue.push_back(u);
            }
        }
    }
    let mut done = vec![false; size.len()];
    let mut open = Vec::new();
    for &v in &order {
        let c = comp[v] as usize;
        if comp[v] != u32::MAX && size[c] >= INLET_M2 && !done[c] {
            done[c] = true;
            open.push(v);
        }
    }
    let mut wet = Vec::new();
    for mut v in open {
        while !is[v] {
            wet.push(v);
            v = from[v];
        }
    }
    wet.extend((0..n).filter(|&v| comp[v] != u32::MAX && done[comp[v] as usize]));
    // With the water around them up to where the raw shore was.
    for _ in 0..2 {
        let mut more = Vec::new();
        for &v in &wet {
            grid.neighbours(v, &mut nb);
            more.extend(nb.iter().copied().filter(|&u| was[u]));
        }
        wet.extend(more);
        wet.sort_unstable();
        wet.dedup();
    }
    for v in wet {
        s[v] = s[v].min(d0[v].min(-60.0));
    }
}

/// Lays the coasts on the ground `h` (m above the base radius, per node of `grid`).
pub fn lay(grid: &MacroGrid, h: &[f32], sea: f64, radius: f64, seed: i32, land: &impl Land) -> ShoreGrid {
    let n = grid.len();
    let side = (n / 6) as f64;
    let cells = side.sqrt() as usize - 1;
    let seed = f64::from(seed % 1000);
    let nodes: Vec<usize> = (0..n).filter(|&v| grid.is_node(v)).collect();
    let total: f64 = nodes.iter().map(|&v| grid.area_m2(v)).sum();
    let wanted = nodes.iter().filter(|&&v| f64::from(h[v]) > sea).map(|&v| grid.area_m2(v)).sum::<f64>() / total;

    // The raw shore, smoothed.
    let raw: Vec<f32> = (0..n).map(|v| h[v] - sea as f32).collect();
    let (d0, _) = distance(grid, &raw);
    let mut s: Vec<[f32; 1]> = d0.iter().map(|&d| [d]).collect();
    for _ in 0..SMOOTH_PASSES {
        soften(grid, &mut s, |_| true);
    }

    // Archipelagos: where a chain drops into the sea.
    let mut shore: Vec<(f64, usize)> = nodes.iter().filter(|&&v| d0[v].abs() < 120.0).map(|&v| (land.chain_hard_fjord(grid.dir(v), 0.0).0 + 0.15 * vnoise(grid.dir(v) * 7.0 + v3(seed, 2.0, 5.0)), v)).collect();
    shore.sort_by(|a, b| b.0.total_cmp(&a.0).then(a.1.cmp(&b.1)));
    let mut arch: Vec<V3> = Vec::new();
    for &(_, v) in &shore {
        let d = grid.dir(v);
        if arch.iter().all(|&c| radius * d.dot(c).clamp(-1.0, 1.0).acos() > ARCH_GAP_M) {
            arch.push(d);
            if arch.len() == ARCHIPELAGOS {
                break;
            }
        }
    }
    // Each archipelago's islands are drawn out along the chain that drowned there.
    let along: Vec<V3> = arch
        .iter()
        .map(|&c| {
            let (e, n) = crate::look::tangent_frame(c);
            let chain = |t: V3, m: f64| land.chain_hard_fjord((c + t * (m / radius)).normalized(), 0.0).0;
            let grad = e * (chain(e, 1500.0) - chain(e, -1500.0)) + n * (chain(n, 1500.0) - chain(n, -1500.0));
            if grad.length() > 1e-6 { c.cross(grad).normalized() } else { e }
        })
        .collect();
    let in_arch = |d: V3| arch.iter().map(|&c| 1.0 - smoothstep(0.7 * ARCH_RADIUS_M, ARCH_RADIUS_M, radius * d.dot(c).clamp(-1.0, 1.0).acos())).fold(0.0, f64::max);

    // Bays and capes, and the archipelagos' islands.
    let swung: Vec<f32> = (0..n)
        .map(|v| {
            let p = grid.dir(v) * radius;
            let own = s[v][0] as f64;
            let mut out = own + BAYS.iter().map(|&(wave, amp)| amp * vnoise(p * (1.0 / wave) + v3(seed, 11.0, 3.0))).sum::<f64>();
            let w = in_arch(grid.dir(v));
            if w > 0.0 && out < 0.0 && out > -2600.0 {
                let d = grid.dir(v);
                let t = along.iter().zip(&arch).max_by(|a, b| d.dot(*a.1).total_cmp(&d.dot(*b.1))).map_or(v3(1.0, 0.0, 0.0), |x| *x.0);
                let q = p - t * (p.dot(t) * 0.65);
                let blob = vnoise(q * (1.0 / 520.0) + v3(3.0, seed, 19.0)) + 0.4 * vnoise(p * (1.0 / 320.0) + v3(29.0, 7.0, seed));
                let island = (blob - 0.38) * 520.0;
                out = out.max(out + (island - out) * w * f64::from(u8::from(island > 0.0)));
            }
            out as f32
        })
        .collect();

    // The same share of land as before: shift the whole shore until it fits.
    let share = |shift: f32| nodes.iter().filter(|&&v| swung[v] + shift > 0.0).map(|&v| grid.area_m2(v)).sum::<f64>() / total;
    let (mut lo, mut hi) = (-1200.0f32, 1200.0f32);
    for _ in 0..16 {
        let mid = 0.5 * (lo + hi);
        if share(mid) > wanted { hi = mid } else { lo = mid }
    }
    let mut s: Vec<f32> = swung.iter().map(|&x| x + 0.5 * (lo + hi)).collect();

    // Crumbs: small islands sink, small seas fill; the archipelagos keep their islands.
    let (comp, size) = areas(grid, &s, true);
    for &v in &nodes {
        if comp[v] != u32::MAX && size[comp[v] as usize] < MIN_ISLAND_M2 && in_arch(grid.dir(v)) <= 0.0 {
            s[v] = -40.0;
        }
    }
    let (comp, size) = areas(grid, &s, false);
    let ocean = size.iter().enumerate().max_by(|a, b| a.1.total_cmp(b.1)).map(|(i, _)| i as u32);
    for &v in &nodes {
        if comp[v] != u32::MAX && Some(comp[v]) != ocean && size[comp[v] as usize] < MIN_SEA_M2 {
            s[v] = 40.0;
        }
    }
    keep_inlets(grid, &raw, &d0, &mut s);
    for v in 0..n {
        s[v] = s[grid.canon(v)];
    }

    let (mut dist, from) = distance(grid, &s);
    // Away from the waterline the grid's own metric shows as straight contours: rounded off.
    let mut soft: Vec<[f32; 1]> = dist.iter().map(|&d| [d]).collect();
    for _ in 0..8 {
        soften(grid, &mut soft, |v| dist[v].abs() > 150.0);
    }
    for (d, x) in dist.iter_mut().zip(&soft) {
        *d = x[0];
    }

    // Islands: how high each one's back rises, spread a little over the water around it.
    let (comp, size) = areas(grid, &s, true);
    let mut back = vec![0.0f32; n];
    for &v in &nodes {
        if comp[v] != u32::MAX && size[comp[v] as usize] < ISLAND_M2 {
            let across = size[comp[v] as usize].sqrt();
            back[v] = (ISLAND_BACK_M.0 + (ISLAND_BACK_M.1 - ISLAND_BACK_M.0) * smoothstep(300.0, 3200.0, across)) as f32;
        }
    }
    let mut nb = Vec::with_capacity(16);
    for _ in 0..7 {
        let mut next = back.clone();
        for &v in &nodes {
            if back[v] == 0.0 && s[v] <= 0.0 {
                grid.neighbours(v, &mut nb);
                next[v] = nb.iter().map(|&u| back[u]).fold(0.0, f32::max);
            }
        }
        back = next;
    }

    // What each shore node is like.
    let shore: Vec<usize> = nodes.iter().copied().filter(|&v| from[v] == v as u32).collect();
    let nearest = |d: V3| {
        let face = face_of(d);
        let (a, b) = sphere_to_face_ab(face, d);
        let at = |x: f64| (((x + 1.0) * 0.5 * cells as f64).round().max(0.0) as usize).min(cells);
        grid.canon((face * (cells + 1) + at(b)) * (cells + 1) + at(a))
    };
    let mut kind = vec![[0.0f32; 5]; n];
    let mut scores = Vec::with_capacity(shore.len());
    for &v in &shore {
        let d = grid.dir(v);
        // Open sea upwind.
        let wind = land.wind(d);
        let mut open = 0.0;
        for step in 1..=20 {
            let m = FETCH_M * f64::from(step) / 20.0;
            let at = (d - wind * (m / radius)).normalized();
            if s[nearest(at)] > 0.0 && m > 300.0 {
                break;
            }
            open = m / FETCH_M;
        }
        // The highest land within reach inland.
        let mut behind = 0.0f64;
        let (mut ring, mut seen) = (vec![v], vec![v]);
        while let Some(at) = ring.pop() {
            grid.neighbours(at, &mut nb);
            for &u in &nb {
                if !seen.contains(&u) && s[u] > 0.0 && grid.dist_m(v, u) < BEHIND_M {
                    seen.push(u);
                    ring.push(u);
                    behind = behind.max(f64::from(h[u]) - sea);
                }
            }
        }
        let (chain, hard, cold_wet) = land.chain_hard_fjord(d, behind);
        let stretch = |salt: f64| vnoise(d * (radius / 3200.0) + v3(salt, seed, 5.0));
        let cliff = 0.9 * smoothstep(15.0, 110.0, behind) + 0.5 * open + 0.4 * hard + 0.7 * stretch(1.0);
        let beach = 0.7 * (1.0 - open) + 0.7 * (1.0 - hard) - 0.6 * smoothstep(20.0, 80.0, behind) + 0.8 * stretch(9.0);
        let fjord = f64::from(u8::from(chain > 0.15 && cold_wet > 0.35 && behind > 60.0));
        let w = grid.area_m2(v) as f32;
        kind[v] = [0.0, 0.0, fjord as f32, open as f32, behind as f32];
        scores.push((v, beach as f32, cliff as f32, w));
    }
    let cliff_cut = cut_for(&mut scores.iter().map(|x| (x.2, x.3)).collect::<Vec<_>>(), CLIFF_SHARE);
    for &(v, _, cliff, _) in &scores {
        kind[v][1] = f32::from(u8::from(cliff >= cliff_cut)) * (1.0 - kind[v][2]);
    }
    let rest: f64 = scores.iter().filter(|x| kind[x.0][1] + kind[x.0][2] == 0.0).map(|x| f64::from(x.3)).sum();
    let all: f64 = scores.iter().map(|x| f64::from(x.3)).sum();
    let beach_cut = cut_for(&mut scores.iter().filter(|x| kind[x.0][1] + kind[x.0][2] == 0.0).map(|x| (x.1, x.3)).collect::<Vec<_>>(), BEACH_SHARE * all / rest.max(1.0));
    for &(v, beach, _, _) in &scores {
        kind[v][0] = f32::from(u8::from(beach >= beach_cut && kind[v][1] + kind[v][2] == 0.0));
    }
    for _ in 0..TYPE_PASSES {
        soften(grid, &mut kind, |v| from[v] == v as u32);
    }

    let w = cells + 1;
    let mut out = ShoreGrid { n: cells, dist: vec![0; 6 * w * w], kind: vec![[0; 6]; 6 * w * w] };
    for k in 0..6 * w * w {
        let c = grid.canon(k);
        out.dist[k] = f64::from(dist[c]).round().clamp(-REACH_M, REACH_M) as i16;
        out.kind[k][5] = back[c].round() as u8;
        if from[c] != u32::MAX {
            let [beach, cliff, fjord, open, behind] = kind[from[c] as usize];
            let byte = |x: f32| (x.clamp(0.0, 1.0) * 255.0).round() as u8;
            out.kind[k] = [byte(beach), byte(cliff), byte(fjord), byte(open), (behind / 4.0).clamp(0.0, 255.0) as u8, out.kind[k][5]];
        }
    }
    out
}
