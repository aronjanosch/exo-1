//! Ways over the ground: A* on a 4 m grid with 32 directions, after Galin et al. 2010. Cost is
//! length times a slope penalty; walking on a way that is already there is cheaper, which is
//! what makes paths merge instead of running side by side.
use crate::ground::{Ground, HALF};
use glam::{DVec2, dvec2};
use std::cmp::Ordering;
use std::collections::BinaryHeap;

const STEP: f64 = 4.0;
const M: usize = (2.0 * HALF / STEP) as usize + 1;
/// A flight of stairs, no steeper (33°).
const MAX_RISE: f64 = 0.65;
/// Steeper than this a door counts as behind a climb (`EASY_MAX_DEG`, with some room).
const EASY_RISE: f64 = 0.40;
/// Two ways this close at different heights need a wall between them.
const BESIDE: f64 = 6.0;

/// Every step (dx, dy) with coprime parts up to 3: 32 directions, so a street can keep to a
/// contour that does not run along the grid.
fn mask() -> Vec<(i32, i32, f64)> {
    let gcd = |mut a: i32, mut b: i32| { while b != 0 { (a, b) = (b, a % b) } a };
    let mut out = Vec::new();
    for dy in -3i32..=3 {
        for dx in -3i32..=3 {
            if (dx, dy) != (0, 0) && gcd(dx.abs(), dy.abs()) == 1 {
                out.push((dx, dy, (dx as f64).hypot(dy as f64) * STEP));
            }
        }
    }
    out
}

pub struct Router {
    /// No way through: water, houses, the pad.
    blocked: Vec<bool>,
    used: Vec<bool>,
    /// Level of the way that runs within `BESIDE` of this cell.
    beside: Vec<Option<f64>>,
    z: Vec<f64>,
    mask: Vec<(i32, i32, f64)>,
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

fn at(k: usize) -> DVec2 {
    dvec2((k % M) as f64, (k / M) as f64) * STEP - HALF
}
fn index(q: DVec2) -> usize {
    let c = |v: f64| ((v + HALF) / STEP).round().clamp(0.0, (M - 1) as f64) as usize;
    c(q.y) * M + c(q.x)
}

impl Router {
    pub fn new(g: &Ground) -> Router {
        Router {
            blocked: (0..M * M).map(|k| g.wet_within(at(k), 2.0)).collect(),
            used: vec![false; M * M],
            beside: vec![None; M * M],
            z: (0..M * M).map(|k| g.height(at(k))).collect(),
            mask: mask(),
        }
    }

    pub fn block(&mut self, inside: impl Fn(DVec2) -> bool) {
        for k in 0..M * M {
            self.blocked[k] |= inside(at(k));
        }
    }

    pub fn blocks(&self) -> Vec<bool> {
        self.blocked.clone()
    }
    pub fn restore(&mut self, blocks: Vec<bool>) {
        self.blocked = blocks;
    }

    pub fn mark_used(&mut self, pts: &[DVec2]) {
        for &p in pts {
            self.used[index(p)] = true;
            for k in (0..M * M).filter(|&k| at(k).distance(p) < BESIDE) {
                let z = self.z[index(p)];
                if self.beside[k].is_none_or(|b| (b - self.z[k]).abs() < (z - self.z[k]).abs()) {
                    self.beside[k] = Some(z);
                }
            }
        }
    }

    fn open_near(&self, q: DVec2) -> Option<usize> {
        (0..M * M).filter(|&k| !self.blocked[k] && at(k).distance(q) < 6.0).min_by(|&a, &b| at(a).distance(q).total_cmp(&at(b).distance(q)))
    }

    /// The cheapest way from `from` to the first cell where `goal` holds, straight ends added.
    /// `slope_weight` is how much a street cares: 1 for a lane, more to keep to the contour.
    pub fn find(&self, from: DVec2, slope_weight: f64, goal: impl Fn(DVec2) -> bool) -> Option<(Vec<DVec2>, f64)> {
        let mut best = vec![f64::MAX; M * M];
        let mut came = vec![usize::MAX; M * M];
        // The nearest open cell: the one under a door may already lie in the house.
        let start = self.open_near(from)?;
        best[start] = 0.0;
        let mut open = BinaryHeap::from([Open(0.0, start)]);
        while let Some(Open(cost, k)) = open.pop() {
            if cost > best[k] {
                continue;
            }
            if goal(at(k)) {
                let mut pts = vec![at(k)];
                let mut i = k;
                while i != start {
                    i = came[i];
                    pts.push(at(i));
                }
                pts.reverse();
                if pts[0].distance(from) > 1.5 {
                    pts.insert(0, from);
                } else {
                    pts[0] = from;
                }
                return Some((pts, cost));
            }
            let (x, y) = ((k % M) as i32, (k / M) as i32);
            for &(dx, dy, len) in &self.mask {
                let (nx, ny) = (x + dx, y + dy);
                if nx < 0 || ny < 0 || nx >= M as i32 || ny >= M as i32 {
                    continue;
                }
                let n = ny as usize * M + nx as usize;
                // A long step must not jump a wall: the cells it passes count too.
                let parts = dx.abs().max(dy.abs());
                let shut = (1..=parts).any(|i| {
                    let part = |d: i32| (d as f64 * i as f64 / parts as f64).round() as i32;
                    self.blocked[(y + part(dy)) as usize * M + (x + part(dx)) as usize]
                });
                if shut {
                    continue;
                }
                let rise = (self.z[n] - self.z[k]).abs() / len;
                if rise > MAX_RISE {
                    continue;
                }
                // In proportion to the climb, so a hairpin gains nothing over a flight of stairs
                // straight up. (Squared, as in the paper, it does: half of all ports had the
                // legs of hairpins stacked without room for a bank.)
                let mut c = len * (1.0 + slope_weight * 1.3 * rise / 0.15 + 12.0 * (rise - EASY_RISE).max(0.0) / 0.1);
                if !self.used[n] && self.beside[n].is_some_and(|z| (z - self.z[n]).abs() > 1.0) {
                    c *= 4.0;
                }
                if self.used[n] && self.used[k] {
                    c *= 0.45;
                }
                if cost + c < best[n] {
                    best[n] = cost + c;
                    came[n] = k;
                    open.push(Open(cost + c, n));
                }
            }
        }
        None
    }
}

/// Corner cutting (Chaikin, twice), then points 2 m apart.
pub fn smooth(pts: &[DVec2]) -> Vec<DVec2> {
    let mut p = pts.to_vec();
    for _ in 0..2 {
        if p.len() < 3 {
            break;
        }
        let mut q = vec![p[0]];
        for w in p.windows(2) {
            q.push(w[0].lerp(w[1], 0.25));
            q.push(w[0].lerp(w[1], 0.75));
        }
        q.push(*p.last().expect("not empty"));
        p = q;
    }
    resample(&p, 2.0)
}

pub fn resample(p: &[DVec2], step: f64) -> Vec<DVec2> {
    let mut out = vec![p[0]];
    let mut left = step;
    for w in p.windows(2) {
        let (mut a, b) = (w[0], w[1]);
        while a.distance(b) >= left {
            a += (b - a).normalize() * left;
            out.push(a);
            left = step;
        }
        left -= a.distance(b);
    }
    let end = *p.last().expect("not empty");
    if out.last().expect("not empty").distance(end) > 0.3 {
        out.push(end);
    }
    out
}

pub fn length(p: &[DVec2]) -> f64 {
    p.windows(2).map(|w| w[0].distance(w[1])).sum()
}
