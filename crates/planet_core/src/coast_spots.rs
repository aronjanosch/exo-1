//! Named spots on the coasts' forms for the look harness: the best of each by the shore field, so
//! a picture shows what a seed made and not a hand's choice.

use crate::look::{tangent_frame, walk, Spot};
use crate::math::*;
use crate::planet::Planet;

impl Planet {
    /// `cliff`, `beach` (on the waterline, facing inland), `fjord` (in its middle, facing
    /// the head), `arch` (among the islands). None where the planet has no such place.
    pub(crate) fn coast_spot(&self, kind: &str) -> Option<Spot> {
        let grid = &self.coarse.shore;
        if grid.is_empty() {
            return None;
        }
        if kind == "fjord" {
            let path = &grid.fjords.first()?.path;
            let (d, ahead) = (path[path.len() / 3].dir, path[path.len() / 3 + 3].dir);
            return Some(Spot { dir: d, facing: (ahead - d * d.dot(ahead)).normalized() });
        }
        let w = grid.n + 1;
        let at = |k: usize| {
            let (face, j, i) = (k / (w * w), (k / w) % w, k % w);
            cube_to_sphere(face, -1.0 + i as f64 * 2.0 / grid.n as f64, -1.0 + j as f64 * 2.0 / grid.n as f64)
        };
        // Inland: up the distance's slope.
        let inland = |d: V3| {
            let (e, n) = tangent_frame(d);
            let dist = |t: V3, m: f64| {
                let p = walk(d, t, m, self.radius);
                let face = face_of(p);
                let (a, b) = sphere_to_face_ab(face, p);
                grid.dist_at(face, a, b)
            };
            let g = e * (dist(e, 200.0) - dist(e, -200.0)) + n * (dist(n, 200.0) - dist(n, -200.0));
            if g.length() > 1e-6 { g.normalized() } else { e }
        };
        if kind == "arch" {
            return self.arch_spot(&at, &inland);
        }
        let mut scored: Vec<(f64, usize)> = (0..grid.dist.len())
            .filter_map(|k| {
                let dist = f64::from(grid.dist[k]);
                let part = |c: usize| f64::from(grid.kind[k][c]) / 255.0;
                let (beach, cliff, open, behind) = (part(0), part(1), part(3), f64::from(grid.kind[k][4]) * 4.0);
                let score = match kind {
                    "cliff" if dist.abs() < 70.0 => crate::coast::cliff_form(cliff, behind).1 * (0.3 + open) * behind.min(280.0),
                    "beach" if dist.abs() < 70.0 => crate::coast::beach_presence(beach) * (1.2 - open) * (1.0 - smoothstep(60.0, 250.0, behind) * 0.5),
                    _ => return None,
                };
                (score > 0.0).then_some((score, k))
            })
            .collect();
        scored.sort_by(|a, b| b.0.total_cmp(&a.0).then(a.1.cmp(&b.1)));
        // On the waterline itself (the outline moves it off the grid): the best candidate that has
        // land there, and for a beach sand over shallow water.
        if kind == "cliff" || kind == "beach" {
            for &(_, k) in scored.iter().step_by(3).take(60) {
                let d = at(k);
                let up = inland(d);
                let ground = |m: f64| self.height_at(walk(d, up, m, self.radius)) - self.sea;
                let Some(shore) = (-40..40).map(|i| f64::from(i) * 6.0).find(|&m| ground(m) > 0.0 && ground(m - 12.0) <= 0.0) else { continue };
                if kind == "beach" && !((0.5..9.0).contains(&ground(shore + 40.0)) && (-12.0..0.0).contains(&ground(shore - 50.0))) {
                    continue;
                }
                let dir = walk(d, up, shore + if kind == "beach" { 18.0 } else { 0.0 }, self.radius);
                return Some(Spot { dir, facing: (up - dir * dir.dot(up)).normalized() });
            }
        }
        let d = at(scored.first()?.1);
        Some(Spot { dir: d, facing: inland(d) })
    }

    /// On the water with the most separate islands within 1.5 km, looking at them.
    fn arch_spot(&self, at: &dyn Fn(usize) -> V3, inland: &dyn Fn(V3) -> V3) -> Option<Spot> {
        let grid = &self.coarse.shore;
        let w = grid.n + 1;
        let island = |k: usize| grid.dist[k] > 0 && grid.kind[k][5] > 0;
        // Each island's middle (on its face; one across an edge counts twice, which is no harm).
        let mut seen = vec![false; grid.dist.len()];
        let mut middles: Vec<V3> = Vec::new();
        for start in 0..grid.dist.len() {
            if seen[start] || !island(start) {
                continue;
            }
            let (mut stack, mut sum) = (vec![start], v3(0.0, 0.0, 0.0));
            seen[start] = true;
            while let Some(k) = stack.pop() {
                sum = sum + at(k);
                let (j, i) = ((k / w) % w, k % w);
                let near = [(i > 0).then(|| k - 1), (i + 1 < w).then(|| k + 1), (j > 0).then(|| k - w), (j + 1 < w).then(|| k + w)];
                for q in near.into_iter().flatten() {
                    if !seen[q] && island(q) {
                        seen[q] = true;
                        stack.push(q);
                    }
                }
            }
            middles.push(sum.normalized());
        }
        let near = |d: V3| middles.iter().filter(|&&m| self.radius * d.dot(m).clamp(-1.0, 1.0).acos() < 1500.0).count();
        let (_, best) = middles.iter().map(|&m| (near(m), m)).max_by(|a, b| a.0.cmp(&b.0))?;
        // Out on the water beside that island.
        let (e, _) = tangent_frame(best);
        let d = (0..60).map(|i| walk(best, e, f64::from(i) * 25.0, self.radius)).find(|&d| self.height_at(d) < self.sea - 1.0)?;
        let back = best - d * d.dot(best);
        let facing = if back.length() > 1e-9 { back.normalized() } else { inland(d) };
        Some(Spot { dir: d, facing })
    }
}
