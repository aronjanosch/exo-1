//! Street first: the ground decides the main street, the street decides the houses. Lots are
//! taken along its edge, so every door is on a way by construction.
use super::*;
use super::kit::{Site, best_pad, condenser, size};
use std::f64::consts::TAU;

pub fn plan(g: &Ground, prog: Programme, seed: u64, rng: &mut Rng) -> Layout {
    let pad = best_pad(g, 70.0);
    let mut s = Site::new(g, Method::Street, seed, pad.unwrap_or(Disc { at: DVec2::ZERO, r: PAD_R, level: g.height(DVec2::ZERO) }));
    if pad.is_none() {
        s.out.faults.push(Fault::NoPad);
    }
    let pad = s.out.pad;
    main_street(&mut s, rng);
    plaza(&mut s);
    // What the crew comes for stands first, next to the pad; what they may find, further on.
    for role in [Role::Dock, Role::Canteen, Role::Store, Role::Workshop] {
        let want = |b: &Building, s: &Site| match role {
            Role::Dock => -b.at.distance(pad.at) + if s.sees_past_houses(pad.at, pad.level + 1.7, b.at, b.floor + 5.0) { 15.0 } else { 0.0 },
            Role::Workshop => -0.7 * b.at.distance(pad.at),
            _ => -b.at.distance(s.out.plaza.at),
        };
        if !lot(&mut s, rng, role, want) {
            spur(&mut s, rng);
            if !lot(&mut s, rng, role, want) {
                s.out.faults.push(Fault::NoRoom(role));
            }
        }
    }
    condenser(&mut s, rng);
    s.lookout(rng);
    for k in 0..prog.homes {
        // Full street: one more lane off it, then the rest along that.
        if !lot(&mut s, rng, Role::Home, |b, s| -0.35 * b.at.distance(s.out.plaza.at)) {
            spur(&mut s, rng);
            if !lot(&mut s, rng, Role::Home, |b, s| -0.35 * b.at.distance(s.out.plaza.at)) && k + 1 == prog.homes {
                s.out.faults.push(Fault::NoRoom(Role::Home));
            }
        }
    }
    s.pipe_and_shed(rng);
    s.out
}

/// From the pad's edge to the end that is cheapest to reach, 95 m out: on a slope that is along
/// the contour, on a plain any way (the seed's).
fn main_street(s: &mut Site, rng: &mut Rng) {
    let pad = s.out.pad;
    let turn = rng.range(0.0, TAU);
    let mut best: Option<(f64, Vec<DVec2>)> = None;
    for k in 0..16 {
        let dir = DVec2::from_angle(turn + k as f64 / 16.0 * TAU);
        let (from, to) = (pad.at + dir * (pad.r + 2.5), pad.at + dir * 95.0);
        if !Ground::inside(to, 12.0) || s.g.wet_within(to, 6.0) {
            continue;
        }
        let Some((mut pts, cost)) = s.router.find(from, 3.0, |q| q.distance(to) < 4.0) else { continue };
        pts.insert(0, pad.at + dir * (pad.r - 0.5));
        let cost = cost * rng.range(1.0, 1.25);
        if best.as_ref().is_none_or(|b| cost < b.0) {
            best = Some((cost, pts));
        }
    }
    if let Some((_, pts)) = best {
        s.lay(&pts, Way::Street);
    }
}

/// The flattest stretch of the street, a third to two thirds along.
fn plaza(s: &mut Site) {
    let Some(street) = s.out.paths.first() else { return };
    let n = street.pts.len();
    let r = 7.0;
    let at = (n / 3..=n * 2 / 3).map(|i| (street.pts[i], street.z[i])).min_by(|a, b| {
        let span = |q: DVec2| { let (lo, hi) = s.g.span(q, r); hi - lo };
        span(a.0).total_cmp(&span(b.0))
    });
    if let Some((at, level)) = at {
        s.out.plaza = Disc { at, r, level };
    }
}

/// The best free lot along any street or lane. False when there is none.
fn lot(s: &mut Site, rng: &mut Rng, role: Role, want: impl Fn(&Building, &Site) -> f64) -> bool {
    let (half, storeys) = size(role, rng);
    let mut best: Option<(f64, Building)> = None;
    for p in s.out.paths.iter().filter(|p| p.way != Way::Trail) {
        for i in 1..p.pts.len().saturating_sub(1) {
            let along = (p.pts[i + 1] - p.pts[i - 1]).normalize_or(DVec2::X);
            for side in [along.perp(), -along.perp()] {
                let at = p.pts[i] + side * (p.way.half_width() + 1.4 + half.y + rng.range(0.0, 1.2));
                let Some(b) = s.fits(role, half, storeys, at, (-side).to_angle()) else { continue };
                let (lo, hi) = b.ground_span(s.g);
                let score = want(&b, s) - 3.0 * (hi - lo) + rng.range(0.0, 4.0);
                if best.as_ref().is_none_or(|x| score > x.0) {
                    best = Some((score, b));
                }
            }
        }
    }
    match best {
        Some((_, b)) => {
            s.put(b);
            true
        }
        None => false,
    }
}

/// A lane from open ground back to what is there.
fn spur(s: &mut Site, rng: &mut Rng) {
    let c = s.out.plaza.at;
    for _ in 0..40 {
        let q = c + DVec2::from_angle(rng.range(0.0, TAU)) * rng.range(40.0, 80.0);
        let apart = s.out.paths.iter().flat_map(|p| &p.pts).map(|p| p.distance(q)).fold(f64::MAX, f64::min);
        if Ground::inside(q, 20.0) && apart > 24.0 && !s.g.wet_within(q, 8.0) && s.g.slope_deg(q, 6.0) < 22.0 && s.join(q, Way::Lane, 2.0) {
            return;
        }
    }
}
