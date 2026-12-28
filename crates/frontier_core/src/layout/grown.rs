//! House by house, after Emilien et al. 2012: every newcomer weighs the ground, the ways and the
//! neighbours, takes the best spot it finds and beats a path to what is there. The next one
//! sees that path.
use super::*;
use super::kit::{Site, best_pad, condenser, size};
use std::f64::consts::TAU;

pub fn plan(g: &Ground, prog: Programme, seed: u64, rng: &mut Rng) -> Layout {
    let pad = best_pad(g, 70.0);
    let mut s = Site::new(g, Method::Grown, seed, pad.unwrap_or(Disc { at: DVec2::ZERO, r: PAD_R, level: g.height(DVec2::ZERO) }));
    if pad.is_none() {
        s.out.faults.push(Fault::NoPad);
    }
    settle(&mut s, rng, Role::Dock);
    plaza(&mut s, rng);
    for role in [Role::Canteen, Role::Workshop, Role::Store] {
        settle(&mut s, rng, role);
    }
    condenser(&mut s, rng);
    for _ in 0..prog.homes {
        settle(&mut s, rng, Role::Home);
    }
    s.lookout(rng);
    shortcut(&mut s);
    s.pipe_and_shed(rng);
    s.out
}

/// Bell around `best`, 1 there and 0 at `best ± width`.
fn like(v: f64, best: f64, width: f64) -> f64 {
    (1.0 - ((v - best) / width).powi(2)).max(-1.0)
}

fn interest(s: &Site, b: &Building) -> f64 {
    let o = &s.out;
    let pad = b.at.distance(o.pad.at);
    let (lo, hi) = b.ground_span(s.g);
    let ground = -0.5 * (hi - lo);
    let way = o.paths.iter().filter(|p| p.way != Way::Trail).flat_map(|p| &p.pts).map(|p| p.distance(b.door())).fold(pad - o.pad.r, f64::min);
    let next = o.buildings.iter().map(|x| x.at.distance(b.at)).fold(f64::MAX, f64::min);
    let climb = -0.05 * (b.floor - o.pad.level).abs();
    ground + climb
        + match b.role {
            Role::Dock => 2.0 * like(pad, 27.0, 14.0) + if s.sees_past_houses(o.pad.at, o.pad.level + 1.7, b.at, b.floor + 5.0) { 1.5 } else { 0.0 },
            Role::Canteen => 2.0 * like(b.at.distance(o.plaza.at), 14.0, 14.0),
            Role::Store => 1.6 * like(b.at.distance(o.plaza.at), 16.0, 18.0),
            Role::Workshop => 1.6 * like(pad, 32.0, 25.0),
            // Neighbours, but not at the window; a way near, but not the pad's noise.
            _ => 1.2 * like(next, 14.0, 14.0) + 1.0 * like(way, 5.0, 25.0) + 0.6 * like(pad, 70.0, 60.0),
        }
}

fn settle(s: &mut Site, rng: &mut Rng, role: Role) {
    let (half, storeys) = size(role, rng);
    let pad = s.out.pad;
    let mut spots: Vec<(f64, Building)> = Vec::new();
    for _ in 0..260 {
        let at = pad.at + DVec2::from_angle(rng.range(0.0, TAU)) * rng.range(20.0, 115.0);
        // The long side along the contour, the door downhill or up, whichever side the way is.
        let up = s.g.gradient(at, 6.0);
        let to = if s.out.plaza.r > 0.0 { s.out.plaza.at - at } else { pad.at - at };
        let mut face = if up.length() > 0.06 { up.normalize() } else { DVec2::from_angle((to.to_angle() / (TAU / 16.0)).round() * TAU / 16.0) };
        if face.dot(to) < 0.0 {
            face = -face;
        }
        if let Some(b) = s.fits(role, half, storeys, at, face.to_angle()) {
            spots.push((interest(s, &b) + rng.range(0.0, 0.5), b));
        }
    }
    spots.sort_by(|a, b| b.0.total_cmp(&a.0));
    if spots.is_empty() {
        return s.out.faults.push(Fault::NoRoom(role));
    }
    for (_, b) in spots.into_iter().take(4) {
        if s.put_joined(b, if role == Role::Home { Way::Lane } else { Way::Street }, 1.5) {
            return;
        }
    }
    s.out.faults.push(Fault::NoWay(role));
}

/// Open ground near the dock, before anyone builds on it.
fn plaza(s: &mut Site, rng: &mut Rng) {
    let c = s.out.find(Role::Dock).map_or(s.out.pad.at, |b| b.at);
    let r = 7.0;
    let mut best: Option<(f64, DVec2)> = None;
    for _ in 0..200 {
        let q = c + DVec2::from_angle(rng.range(0.0, TAU)) * rng.range(16.0, 45.0);
        if !Ground::inside(q, 30.0) || s.g.wet_within(q, r + 2.0) || q.distance(s.out.pad.at) < PAD_R + r + 5.0 || s.out.buildings.iter().any(|b| b.distance(q) < r + 1.0) {
            continue;
        }
        let (lo, hi) = s.g.span(q, r);
        let score = -(hi - lo) - 0.03 * q.distance(c);
        if best.is_none_or(|b| score > b.0) {
            best = Some((score, q));
        }
    }
    if let Some((_, at)) = best {
        // Joined before it counts as a goal, or it would join itself.
        s.join(at, Way::Street, 2.0);
        s.out.plaza = Disc { at, r, level: s.g.height(at) };
        // The way's end lies on the new level.
        if let Some(p) = s.out.paths.last_mut() {
            for (q, z) in p.pts.iter().zip(p.z.iter_mut()) {
                if q.distance(at) < r + 0.5 {
                    *z = s.out.plaza.level;
                }
            }
        }
    }
}

/// Emilien's villages are trees: every way ends at a door. One loop, between the two doors that
/// are close by air and far on foot.
fn shortcut(s: &mut Site) {
    let doors: Vec<DVec2> = s.out.buildings.iter().map(|b| b.door()).collect();
    let mut best: Option<(f64, DVec2, DVec2)> = None;
    for (i, &a) in doors.iter().enumerate() {
        for &b in &doors[i + 1..] {
            let air = a.distance(b);
            if !(20.0..70.0).contains(&air) {
                continue;
            }
            // Cheap stand-in for the walk: both to the plaza.
            let walk = a.distance(s.out.plaza.at) + b.distance(s.out.plaza.at);
            if best.is_none_or(|x| walk / air > x.0) {
                best = Some((walk / air, a, b));
            }
        }
    }
    if let Some((gain, a, b)) = best
        && gain > 1.8
        && let Some((mut pts, _)) = s.router.find(a, 1.0, |q| q.distance(b) < 5.0)
    {
        pts.push(b);
        s.lay(&pts, Way::Trail);
    }
}
