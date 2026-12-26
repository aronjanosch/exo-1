//! Spike 17 piece 4, mountain feet: a chain does not start on the plain. One field on the macro
//! grid, the rise in front of the chains' high ground (by the distance to it). The rise goes into
//! the coarse height before the drainage, so the rivers cut it.

use crate::drainage::{MacroGrid, Mesh};
use crate::math::*;
use crate::planet::par_map;
use crate::rivers::vnoise;

/// Ground counts as a chain's mountain from this far over the sea (m) and this chain mask.
pub const MOUNTAIN_M: f64 = 200.0;
pub const MOUNTAIN_CHAIN: f64 = 0.12;
/// The farthest a foothill stands from the mountains (m).
const REACH_M: f64 = 4000.0;
/// The farthest moraine lies from the mountains (m).
const MORAINE_M: f64 = 5500.0;

/// The rise per vertex (`(face * w + j) * w + i`) in `UNIT_M`, before the ground's own say.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct FootGrid {
    pub n: usize,
    pub rise: Vec<u16>,
}

const UNIT_M: f64 = 0.01;

impl FootGrid {
    pub fn is_empty(&self) -> bool {
        self.rise.is_empty()
    }

    pub fn bytes(&self) -> usize {
        self.rise.len() * 2
    }

    /// The rise (m) at face coordinates: Catmull-Rom through the vertices, so no crease follows
    /// the grid. Mesh and collision read this same function.
    #[inline]
    pub fn rise_at(&self, face: usize, a: f64, b: f64) -> f64 {
        let n = self.n;
        let u = ((a + 1.0) * 0.5 * n as f64).clamp(0.0, n as f64);
        let v = ((b + 1.0) * 0.5 * n as f64).clamp(0.0, n as f64);
        let (i, j) = ((u as usize).min(n - 1), (v as usize).min(n - 1));
        let w = |t: f64| [((2.0 - t) * t - 1.0) * t * 0.5, ((3.0 * t - 5.0) * t * t + 2.0) * 0.5, ((4.0 - 3.0 * t) * t + 1.0) * t * 0.5, (t - 1.0) * t * t * 0.5];
        let (wu, wv) = (w(u - i as f64), w(v - j as f64));
        let columns = [i.saturating_sub(1), i, i + 1, (i + 2).min(n)];
        let rows = [j.saturating_sub(1), j, j + 1, (j + 2).min(n)];
        let first = face * (n + 1) * (n + 1);
        let mut sum = 0.0;
        for (row, wy) in rows.into_iter().zip(wv) {
            let k = first + row * (n + 1);
            for (column, wx) in columns.into_iter().zip(wu) {
                sum += wy * wx * f64::from(self.rise[k + column]);
            }
        }
        sum.max(0.0) * UNIT_M
    }

    /// `mountain` per node of `grid`.
    pub fn lay(grid: &MacroGrid, n: usize, mountain: &[bool], worn: &[f32], radius: f64, seed: i32) -> FootGrid {
        let s: Vec<f32> = mountain.iter().map(|&m| if m { 1.0 } else { -1.0 }).collect();
        let (d, _) = crate::coast::distance(grid, &s, MORAINE_M);
        // Rounded off: the grid's own metric would show as straight edges.
        let mut soft = d.iter().map(|&x| [(-x).max(0.0)]).collect::<Vec<_>>();
        for _ in 0..4 {
            crate::coast::soften(grid, &mut soft, |_| true);
        }
        let rise = par_map(grid.len(), |k| {
            let c = grid.canon(k);
            let (d, dir) = (f64::from(soft[c][0]), grid.dir(c));
            let rise = hill(d, dir, radius, seed).max(rolling(d, f64::from(worn[c]), dir, radius, seed));
            (rise / UNIT_M).round() as u16
        });
        FootGrid { n, rise }
    }
}

/// The foothills' rise (m) `dist` from the mountains at `dir`: 40 to 200 m, lower and rounder
/// with distance.
fn hill(dist: f64, dir: V3, radius: f64, seed: i32) -> f64 {
    if dist >= REACH_M {
        return 0.0;
    }
    let p = dir * radius;
    let s = f64::from(seed % 1000);
    let reach = 3200.0 + 1300.0 * vnoise(p * (1.0 / 5000.0) + v3(s, 3.0, 41.0));
    let t = dist / reach.clamp(1500.0, REACH_M);
    if t >= 1.0 {
        return 0.0;
    }
    let near = (1.0 - t).powf(1.3);
    let broad = vnoise(p * (1.0 / 700.0) + v3(7.0, s, 2.0));
    // Sharp-backed ridges near the mountains, round lumps far from them.
    let ridge = 1.0 - (2.2 * vnoise(p * (1.0 / 460.0) + v3(s, 13.0, 5.0))).abs().min(1.0);
    let lump = smoothstep(-0.35, 0.4, broad);
    let shape = lump * (1.0 - 0.55 * near) + ridge * (0.35 + 0.4 * lump) * near + 0.2 * near;
    (60.0 + 160.0 * near) * (0.08 + 0.92 * shape.min(1.0)) * smoothstep(1.0, 0.75, t)
}

/// Low rolling country's rise (m), 10 to 40 m high: on old worn ground (`worn`, 0..1) and as
/// moraine near the chains, `dist` m from the mountains. Broad patches stay flat, so there are
/// great plains between.
fn rolling(dist: f64, worn: f64, dir: V3, radius: f64, seed: i32) -> f64 {
    let moraine = smoothstep(500.0, 1500.0, dist) * (1.0 - smoothstep(3500.0, MORAINE_M, dist));
    let share = smoothstep(0.0, 0.5, worn).max(moraine);
    if share <= 0.0 {
        return 0.0;
    }
    let p = dir * radius;
    let s = f64::from(seed % 1000);
    let rolls = smoothstep(-0.45, -0.2, vnoise(p * (1.0 / 5000.0) + v3(s, 31.0, 8.0)));
    if rolls <= 0.0 {
        return 0.0;
    }
    let height = 32.0 + 8.0 * smoothstep(-0.3, 0.3, vnoise(p * (1.0 / 2600.0) + v3(4.0, s, 19.0)));
    let back = smoothstep(-0.25, 0.25, vnoise(p * (1.0 / 520.0) + v3(s, 5.0, 27.0)));
    share * rolls * height * back
}
