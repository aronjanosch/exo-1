//! The port as it stands: the ground after the pad, the plaza and the ways are cut into it, what
//! blocks walking and what blocks the view. Measures, explorers, maps and the greybox all read
//! this one grid.
use super::*;
use super::kit::smoothstep;
use crate::ground::{CELL, N};
use std::cmp::Ordering;
use std::collections::BinaryHeap;

/// Steepest ground the game's walker stands on, and the steepest that still feels like walking.
pub const WALKER_MAX_DEG: f64 = 50.0;
pub const EASY_MAX_DEG: f64 = 24.0;
const EYE: f64 = 1.7;
/// How much longer a stretch across country feels than one on a way. The patch's 2 m grid does not
/// see every step in the natural ground; on five ports the game's walker got stuck only there.
const OFF_WAY: f64 = 1.8;

pub struct Built {
    pub ground: Ground,
    /// Top of whatever is there: the ground or a roof.
    pub top: Vec<f64>,
    pub wall: Vec<bool>,
    pub way: Vec<bool>,
    /// Ground moved (m³).
    pub earth_m3: f64,
    /// Tallest cut or fill that ends in a wall steeper than the walker climbs (m).
    pub cliff_m: f64,
}

pub fn build(g: &Ground, l: &Layout) -> Built {
    let mut z = g.z.clone();
    let mut way = vec![false; z.len()];
    if let Some((c, half, level)) = l.plot {
        let turn = (l.plaza.at - l.pad.at).normalize_or(DVec2::X);
        for (k, z) in z.iter_mut().enumerate() {
            let d = Ground::at(k) - c;
            let out = DVec2::new((d.dot(turn).abs() - half.x).max(0.0), (d.dot(turn.perp()).abs() - half.y).max(0.0)).length();
            // The game's plots ease back over 40 to 120 m; 40 here, the patch ends soon after.
            *z += (level - *z) * (1.0 - smoothstep(out / 40.0));
        }
    }
    for (d, roll) in [(l.pad, PAD_ROLL), (l.plaza, 4.0), (l.lookout, 2.0)] {
        if d.r > 0.0 {
            for (k, z) in z.iter_mut().enumerate() {
                *z += (d.level - *z) * (1.0 - smoothstep((Ground::at(k).distance(d.at) - d.r) / roll));
            }
        }
    }
    // Ways: each cell takes the level of the nearest point, eased out over 2 m of bank.
    let mut near: Vec<(f64, f64)> = vec![(f64::MAX, 0.0); z.len()];
    for p in &l.paths {
        let w = p.way.half_width();
        for (q, level) in p.pts.iter().zip(&p.z) {
            let reach = ((w + 2.5) / CELL).ceil() as i64;
            let k0 = Ground::index(*q) as i64;
            for dy in -reach..=reach {
                for dx in -reach..=reach {
                    let (x, y) = (k0 % N as i64 + dx, k0 / N as i64 + dy);
                    if (0..N as i64).contains(&x) && (0..N as i64).contains(&y) {
                        let k = (y * N as i64 + x) as usize;
                        let d = Ground::at(k).distance(*q) - w;
                        if d < near[k].0 {
                            near[k] = (d, *level);
                        }
                    }
                }
            }
        }
    }
    for (k, (d, level)) in near.into_iter().enumerate() {
        if d < 2.5 {
            let q = Ground::at(k);
            let kept = [l.pad, l.plaza, l.lookout].iter().any(|c| q.distance(c.at) < c.r);
            if !kept {
                z[k] += (level - z[k]) * (1.0 - smoothstep(d / 2.5));
            }
            way[k] = d < 0.7;
        }
    }
    let mut wall = vec![false; z.len()];
    let mut top = z.clone();
    for b in &l.buildings {
        for k in 0..z.len() {
            let q = Ground::at(k);
            if (q.x - b.at.x).abs() < 12.0 && (q.y - b.at.y).abs() < 12.0 && b.distance(q) < 0.6 {
                wall[k] = true;
                top[k] = b.roof();
            }
        }
    }
    let earth = g.z.iter().zip(&z).map(|(a, b)| (a - b).abs()).sum::<f64>() * CELL * CELL;
    let after = Ground { z, water: g.water.clone() };
    let cliff = (0..after.z.len())
        .filter(|&k| (after.z[k] - g.z[k]).abs() > 0.3 && Ground::inside(Ground::at(k), 6.0))
        .filter(|&k| after.slope_deg(Ground::at(k), CELL) > WALKER_MAX_DEG.max(g.slope_deg(Ground::at(k), CELL) + 5.0))
        .map(|k| (after.z[k] - g.z[k]).abs())
        .fold(0.0, f64::max);
    Built { ground: after, top, wall, way, earth_m3: earth, cliff_m: cliff }
}

#[derive(PartialEq)]
struct Open(f64, usize);
impl Eq for Open {}
impl Ord for Open {
    fn cmp(&self, o: &Self) -> Ordering {
        o.0.total_cmp(&self.0).then(o.1.cmp(&self.1))
    }
}
impl PartialOrd for Open {
    fn partial_cmp(&self, o: &Self) -> Option<Ordering> {
        Some(self.cmp(o))
    }
}

/// Walking distance from one spot to every cell.
pub struct Reach {
    pub dist: Vec<f64>,
    came: Vec<u32>,
}

impl Built {
    pub fn walkable(&self, k: usize) -> bool {
        !self.wall[k] && self.ground.water[k] < 0.8
    }

    /// The nearest cell one can stand on, within 4 m.
    pub fn foot(&self, q: DVec2) -> Option<usize> {
        let k = Ground::index(q);
        if self.walkable(k) {
            return Some(k);
        }
        let mut best: Option<(f64, usize)> = None;
        for dy in -2i64..=2 {
            for dx in -2i64..=2 {
                let (x, y) = ((k % N) as i64 + dx, (k / N) as i64 + dy);
                if (0..N as i64).contains(&x) && (0..N as i64).contains(&y) {
                    let n = y as usize * N + x as usize;
                    let d = Ground::at(n).distance(q);
                    if self.walkable(n) && best.is_none_or(|b| d < b.0) {
                        best = Some((d, n));
                    }
                }
            }
        }
        best.map(|b| b.1)
    }

    /// Distances on foot where no step is steeper than `max_deg`.
    pub fn reach(&self, from: DVec2, max_deg: f64) -> Reach {
        self.reach_to(from, max_deg, None, 1.0)
    }

    /// The same for people who know the place: across country counts for more than it is.
    pub fn habits(&self, from: DVec2, max_deg: f64) -> Reach {
        self.reach_to(from, max_deg, None, OFF_WAY)
    }

    /// One walk, without working out all the others.
    pub fn walk_to(&self, from: DVec2, to: DVec2, max_deg: f64) -> Option<Vec<DVec2>> {
        let goal = self.foot(to)?;
        self.walk(&self.reach_to(from, max_deg, Some(goal), OFF_WAY), to)
    }

    /// Towards one cell only (A*, straight distance as the guess), or to all.
    fn reach_to(&self, from: DVec2, max_deg: f64, goal: Option<usize>, off_way: f64) -> Reach {
        let guess = |k: usize| goal.map_or(0.0, |g| Ground::at(k).distance(Ground::at(g)));
        let limit = max_deg.to_radians().tan();
        let mut dist = vec![f64::MAX; self.wall.len()];
        let mut came = vec![u32::MAX; self.wall.len()];
        let mut open = BinaryHeap::new();
        if let Some(s) = self.foot(from) {
            dist[s] = 0.0;
            open.push(Open(0.0, s));
        }
        while let Some(Open(f, k)) = open.pop() {
            let d = dist[k];
            if f > d + guess(k) + 1e-9 {
                continue;
            }
            if goal == Some(k) {
                break;
            }
            let (x, y) = ((k % N) as i64, (k / N) as i64);
            for dy in -1i64..=1 {
                for dx in -1i64..=1 {
                    let (nx, ny) = (x + dx, y + dy);
                    if (dx, dy) == (0, 0) || !(0..N as i64).contains(&nx) || !(0..N as i64).contains(&ny) {
                        continue;
                    }
                    let n = ny as usize * N + nx as usize;
                    // No squeezing through the corner between two walls.
                    if !self.walkable(n) || (dx != 0 && dy != 0 && !(self.walkable((y * N as i64 + nx) as usize) && self.walkable((ny * N as i64 + x) as usize))) {
                        continue;
                    }
                    let len = CELL * ((dx * dx + dy * dy) as f64).sqrt();
                    let rise = (self.ground.z[n] - self.ground.z[k]).abs();
                    if rise > limit * len {
                        continue;
                    }
                    let nd = d + len.hypot(rise) * if self.way[n] { 1.0 } else { off_way };
                    if nd < dist[n] {
                        dist[n] = nd;
                        came[n] = k as u32;
                        open.push(Open(nd + guess(n), n));
                    }
                }
            }
        }
        Reach { dist, came }
    }

    pub fn distance(&self, r: &Reach, to: DVec2) -> Option<f64> {
        self.foot(to).map(|k| r.dist[k]).filter(|d| *d < f64::MAX)
    }

    /// The walk from the start of `r` to `to`.
    pub fn walk(&self, r: &Reach, to: DVec2) -> Option<Vec<DVec2>> {
        let mut k = self.foot(to).filter(|&k| r.dist[k] < f64::MAX)?;
        let mut out = vec![Ground::at(k)];
        while r.came[k] != u32::MAX {
            k = r.came[k] as usize;
            out.push(Ground::at(k));
        }
        out.reverse();
        Some(out)
    }

    /// Whether someone standing at `from` sees a thing `up` m above the ground at `to`. The last
    /// 3 m do not count: the thing itself must not hide it.
    pub fn sees(&self, from: DVec2, to: DVec2, up: f64) -> bool {
        let (a, b) = (self.ground.height(from) + EYE, self.ground.height(to) + up);
        self.clear(from, a, to, b, 3.0)
    }

    pub fn clear(&self, from: DVec2, az: f64, to: DVec2, bz: f64, spare: f64) -> bool {
        let len = from.distance(to);
        let n = (len / CELL).ceil().max(1.0) as usize;
        (1..n).all(|i| {
            let t = i as f64 / n as f64;
            len * (1.0 - t) < spare || self.top[Ground::index(from.lerp(to, t))] < az + (bz - az) * t
        })
    }

    /// Whether the building is seen from `from`: its door side at door height or its roof edge.
    pub fn sees_building(&self, from: DVec2, b: &Building) -> bool {
        let eye = self.ground.height(from) + EYE;
        let spare = b.half.length() + 1.5;
        self.clear(from, eye, b.at, b.roof() - 0.3, spare) || self.clear(from, eye, b.door(), b.floor + 1.5, 1.0)
    }
}
