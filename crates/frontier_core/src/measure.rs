//! What a layout is worth to someone on foot, in numbers.
use crate::ground::Ground;
use crate::layout::built::{Built, EASY_MAX_DEG, WALKER_MAX_DEG, build};
use crate::layout::*;
use glam::DVec2;
use serde::Serialize;
use std::f64::consts::TAU;

/// Walking pace of the game's walker (m/s).
pub const WALK: f64 = 5.0;

#[derive(Clone, Debug, Default, Serialize)]
pub struct Measures {
    pub buildings: usize,
    /// Doors the walker can get to at all, and without a slope over 24°.
    pub reached: usize,
    pub reached_easily: usize,
    /// Pairs of houses that stand in each other, houses on the pad, on a way, in water.
    pub overlaps: usize,
    pub on_way: usize,
    pub in_water: usize,
    /// Tallest bare wall under a floor and deepest a floor lies in the hill (m).
    pub plinth_max_m: f64,
    pub buried_max_m: f64,
    pub earth_m3: f64,
    /// See `Built::cliff_m`.
    pub cliff_m: f64,
    /// Tallest bank between two ways side by side, steeper than a walker climbs (m): the legs of a
    /// hairpin stacked too close. The 2 m grid does not see it, the game's walker hangs there.
    pub stacked_m: f64,
    /// Steepest and typical slope along the ways (deg).
    pub way_max_deg: f64,
    pub way_mean_deg: f64,
    /// Share of way length steep enough to need stairs (over 14°).
    pub stairs_share: f64,
    /// Seconds on foot from the pad to the dock's door, and to the farthest door.
    pub to_dock_s: f64,
    pub to_farthest_s: f64,
    /// Walked over straight, mean over the doors (easy ground only).
    pub detour: f64,
    pub dock_seen: bool,
    pub shed_seen: bool,
    /// Buildings seen from the pad.
    pub seen_from_pad: usize,
    /// Widest open sector for flying in (deg): nothing above 12° over the pad.
    pub approach_deg: f64,
    /// Spread of the houses' directions: 0 all alike, 1 all different.
    pub turn_spread: f64,
    pub faults: usize,
}

impl Measures {
    /// Broken: a player meets something wrong or cannot get somewhere.
    pub fn broken(&self) -> Vec<&'static str> {
        let mut v = Vec::new();
        let mut on = |c: bool, s| if c { v.push(s) };
        on(self.faults > 0, "missing piece");
        on(self.reached < self.buildings, "door out of reach");
        on(self.reached_easily < self.buildings, "door behind a climb");
        on(self.overlaps > 0, "houses overlap");
        on(self.on_way > 0, "house on a way");
        on(self.in_water > 0, "house in water");
        on(self.plinth_max_m > 4.0, "floats on a tall plinth");
        on(self.buried_max_m > 3.5, "buried in the hill");
        on(self.cliff_m > 2.5, "cliff from earthworks");
        on(self.stacked_m > 1.0, "ways stacked");
        on(self.approach_deg < 90.0, "pad boxed in");
        v
    }
}

pub fn measure(g: &Ground, l: &Layout) -> (Measures, Built) {
    let b = build(g, l);
    let mut m = Measures { buildings: l.buildings.len(), earth_m3: b.earth_m3, cliff_m: b.cliff_m, stacked_m: stacked(l), faults: l.faults.len(), ..Default::default() };
    let (any, easy) = (b.reach(l.pad.at, WALKER_MAX_DEG), b.reach(l.pad.at, EASY_MAX_DEG));
    let mut detours = Vec::new();
    for (i, h) in l.buildings.iter().enumerate() {
        let door = h.door();
        m.reached += b.distance(&any, door).is_some() as usize;
        if let Some(d) = b.distance(&easy, door) {
            m.reached_easily += 1;
            detours.push(d / l.pad.at.distance(door));
            m.to_farthest_s = m.to_farthest_s.max(d / WALK);
        }
        m.overlaps += l.buildings[i + 1..].iter().filter(|o| h.near(o, 0.0)).count() + (h.distance(l.pad.at) < l.pad.r) as usize;
        m.on_way += l.paths.iter().any(|p| p.pts.iter().any(|&q| h.distance(q) < if q.distance(door) < 4.0 { 0.01 } else { p.way.half_width() * 0.6 })) as usize;
        m.in_water += h.corners().iter().any(|&c| g.wet(c)) as usize;
        let (lo, hi) = h.ground_span(&b.ground);
        m.plinth_max_m = m.plinth_max_m.max(h.floor - lo);
        m.buried_max_m = m.buried_max_m.max(hi - h.floor);
        m.seen_from_pad += b.sees_building(l.pad.at, h) as usize;
    }
    m.detour = detours.iter().sum::<f64>() / detours.len().max(1) as f64;
    let (mut len, mut stairs, mut climb) = (0.0, 0.0, 0.0);
    for p in l.paths.iter().filter(|p| p.way != Way::Trail) {
        for (q, z) in p.pts.windows(2).zip(p.z.windows(2)) {
            let d = q[0].distance(q[1]).max(0.5);
            let deg = ((z[1] - z[0]).abs() / d).atan().to_degrees();
            len += d;
            climb += deg * d;
            stairs += if deg > 14.0 { d } else { 0.0 };
            m.way_max_deg = m.way_max_deg.max(deg);
        }
    }
    m.way_mean_deg = climb / f64::max(len, 1.0);
    m.stairs_share = stairs / f64::max(len, 1.0);
    if let Some(d) = l.find(Role::Dock) {
        m.to_dock_s = b.distance(&easy, d.door()).map_or(f64::NAN, |d| d / WALK);
        m.dock_seen = b.sees_building(l.pad.at, d);
    }
    m.shed_seen = l.find(Role::Shed).is_some_and(|s| b.sees_building(l.pad.at, s) || b.sees_building(l.plaza.at, s));
    m.approach_deg = approach(&b, l);
    let turn = l.homes().fold(DVec2::ZERO, |a, h| a + DVec2::from_angle(4.0 * h.face)) / l.homes().count().max(1) as f64;
    m.turn_spread = 1.0 - turn.length();
    (m, b)
}

fn stacked(l: &Layout) -> f64 {
    let pts: Vec<(usize, usize, DVec2, f64, f64)> = l.paths.iter().enumerate().flat_map(|(i, p)| p.pts.iter().zip(&p.z).enumerate().map(move |(k, (q, z))| (i, k, *q, *z, p.way.half_width()))).collect();
    // Where a way leaves another, the two are one slope.
    let joint = |i: usize, q: DVec2| [l.paths[i].pts.first(), l.paths[i].pts.last()].into_iter().flatten().any(|e| e.distance(q) < 6.0);
    let mut worst: f64 = 0.0;
    for (n, a) in pts.iter().enumerate() {
        for b in &pts[n + 1..] {
            if a.2.distance_squared(b.2) > 64.0 || a.0 == b.0 && b.1 - a.1 < 4 || a.0 != b.0 && (joint(a.0, b.2) || joint(b.0, a.2)) {
                continue;
            }
            let (gap, dz) = (a.2.distance(b.2) - a.4 - b.4, (a.3 - b.3).abs());
            if dz > gap.max(0.0) {
                worst = worst.max(dz);
            }
        }
    }
    worst
}

/// Widest run of directions in which nothing stands higher than 12° over the pad.
fn approach(b: &Built, l: &Layout) -> f64 {
    const K: usize = 36;
    let open: Vec<bool> = (0..K)
        .map(|k| {
            let dir = DVec2::from_angle(k as f64 / K as f64 * TAU);
            (9..60).all(|i| {
                let d = i as f64 * 2.0;
                let q = l.pad.at + dir * d;
                !Ground::inside(q, 0.0) || b.top[Ground::index(q)] - l.pad.level < 2.0 + d * 12f64.to_radians().tan()
            })
        })
        .collect();
    let (mut best, mut run) = (0, 0);
    for k in 0..2 * K {
        run = if open[k % K] { run + 1 } else { 0 };
        best = best.max(run.min(K));
    }
    best as f64 * 360.0 / K as f64
}

/// How alike two ports look from the pad: the share of building area they have in common when
/// both are turned and laid over each other as well as possible. 1 is the same port.
pub fn alike(a: &Layout, b: &Layout) -> f64 {
    const S: usize = 60;
    let raster = |l: &Layout, turn: f64| {
        let r = DVec2::from_angle(turn);
        let mut out = vec![false; S * S];
        for (k, c) in out.iter_mut().enumerate() {
            let q = (DVec2::new((k % S) as f64, (k / S) as f64) - S as f64 / 2.0) * 4.0;
            let q = l.pad.at + r.rotate(q);
            *c = l.buildings.iter().any(|h| h.distance(q) < 2.0);
        }
        out
    };
    let ra = raster(a, 0.0);
    (0..24)
        .map(|k| {
            let rb = raster(b, k as f64 / 24.0 * TAU);
            let both = ra.iter().zip(&rb).filter(|(x, y)| **x && **y).count();
            let any = ra.iter().zip(&rb).filter(|(x, y)| **x || **y).count();
            both as f64 / any.max(1) as f64
        })
        .fold(0.0, f64::max)
}

/// Plans until one holds: house by house first, street first in turn. The measures are the judge,
/// so a player never meets a port that failed them. Gives back the last one when none holds, and
/// what was wrong with each that was thrown away.
pub fn plan_sound(g: &Ground, prog: Programme, seed: u64, tries: u64) -> (Layout, Measures, Built, Vec<Vec<&'static str>>) {
    let mut thrown = Vec::new();
    for k in 0..tries.max(1) {
        let l = plan(if k % 2 == 0 { Method::Grown } else { Method::Street }, g, prog, seed + 1000 * k);
        let (m, b) = measure(g, &l);
        let broken = m.broken();
        if broken.is_empty() || k + 1 >= tries {
            if !broken.is_empty() {
                thrown.push(broken);
            }
            return (l, m, b, thrown);
        }
        thrown.push(broken);
    }
    unreachable!("the last try returns")
}
