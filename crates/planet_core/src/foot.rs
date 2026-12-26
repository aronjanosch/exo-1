//! Spike 17 piece 4, mountain feet: a chain does not start on the plain. One field on the macro
//! grid, the distance to the chains' high ground, and a rise in front of it. The rise goes into
//! the coarse height before the drainage, so the rivers cut it.

use crate::drainage::{MacroGrid, Mesh};
use crate::math::*;
use crate::rivers::vnoise;

/// Ground counts as a chain's mountain from this far over the sea (m) and this chain mask.
pub const MOUNTAIN_M: f64 = 200.0;
pub const MOUNTAIN_CHAIN: f64 = 0.12;
/// The farthest a foothill stands from the mountains (m).
const REACH_M: f64 = 4000.0;

/// Distance (m) to the mountains per vertex (`(face * w + j) * w + i`).
#[derive(Clone, Debug, Default, PartialEq)]
pub struct FootGrid {
    pub n: usize,
    pub dist: Vec<u16>,
}

impl FootGrid {
    pub fn is_empty(&self) -> bool {
        self.dist.is_empty()
    }

    pub fn bytes(&self) -> usize {
        self.dist.len() * 2
    }

    pub fn dist_at(&self, face: usize, a: f64, b: f64) -> f64 {
        let n = self.n;
        let u = ((a + 1.0) * 0.5 * n as f64).clamp(0.0, n as f64);
        let v = ((b + 1.0) * 0.5 * n as f64).clamp(0.0, n as f64);
        let (i, j) = ((u as usize).min(n - 1), (v as usize).min(n - 1));
        let (fu, fv) = (u - i as f64, v - j as f64);
        let k = (face * (n + 1) + j) * (n + 1) + i;
        let g = |k: usize| f64::from(self.dist[k]);
        let x0 = g(k) + (g(k + 1) - g(k)) * fu;
        let x1 = g(k + n + 1) + (g(k + n + 2) - g(k + n + 1)) * fu;
        x0 + (x1 - x0) * fv
    }

    /// `mountain` per node of `grid`.
    pub fn lay(grid: &MacroGrid, n: usize, mountain: &[bool]) -> FootGrid {
        let s: Vec<f32> = mountain.iter().map(|&m| if m { 1.0 } else { -1.0 }).collect();
        let (d, _) = crate::coast::distance(grid, &s, REACH_M);
        // Rounded off: the grid's own metric would show as straight edges.
        let mut soft = d.iter().map(|&x| [(-x).max(0.0)]).collect::<Vec<_>>();
        for _ in 0..4 {
            crate::coast::soften(grid, &mut soft, |_| true);
        }
        FootGrid { n, dist: (0..grid.len()).map(|k| soft[grid.canon(k)][0].round() as u16).collect() }
    }
}

/// The foothills' rise (m) `dist` from the mountains at `dir`: 40 to 200 m, lower and rounder
/// with distance.
pub fn hill(dist: f64, dir: V3, radius: f64, seed: i32) -> f64 {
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
