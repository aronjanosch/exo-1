//! The floating island (terrain piece `islands`): the ship sets down on it and on the two middle
//! ones and stays, the walker
//! walks over the edge and falls to the ground below. The ship is put above the island by a test
//! shortcut and flown down on Ctrl by the seated pilot. A crate set down on the island stays
//! there while the ship is away, and the ship is driven around and under it at 100 m/s.
use super::starter_ship::anchor;
use super::starter_ship_physics::{put_in_cabin, tap_f_until, tilt_deg};
use super::*;
use crate::cargo::{Crate, crate_bundle};
use crate::ship::basis_for_up;
use crate::starter_ship::support::ShipSupport;

/// What the steps hand on.
#[derive(Resource)]
struct Kept {
    case: Entity,
    park: DQuat,
    park_at: DVec3,
    last: Option<std::time::Instant>,
    worst_ms: f64,
    off: f64,
}

/// Where the walker starts: this far inside the edge (m).
const BACK_M: f64 = 2.5;

/// A point of the island's model in the world.
fn island_point(w: &mut World, l: [f64; 3]) -> DVec3 {
    let pl = planet(w);
    pl.centre + crate::env::from_v3(pl.pgen.islands[0].point(l))
}

/// Model coordinates of a world point.
fn island_local(w: &mut World, at: DVec3) -> [f64; 3] {
    let pl = planet(w);
    pl.pgen.islands[0].local(crate::env::to_v3(at - pl.centre))
}

/// The top's height under model (x, z).
fn top(w: &mut World, x: f64, z: f64) -> Option<f64> {
    planet(w).pgen.islands[0].top_at(x, z)
}

/// The driven line in model coordinates: a ring round the keel, then straight under its tip.
const RING_M: f64 = 260.0;
const PATH_M: f64 = std::f64::consts::TAU * RING_M + 700.0;

fn path(s: f64) -> [f64; 3] {
    let ring = std::f64::consts::TAU * RING_M;
    if s < ring {
        let a = s / RING_M;
        [a.cos() * RING_M, -90.0, a.sin() * RING_M]
    } else {
        // Down and across below the keel.
        let t = ((s - ring) / 700.0).min(1.0);
        let dip = (t * std::f64::consts::PI).sin().min(0.6) / 0.6;
        [RING_M - 2.0 * RING_M * t, -90.0 - 150.0 * dip, 0.0]
    }
}

/// Set the ship 6 m over island `k`'s landing place, fly it down on Ctrl and see that it stands.
fn middle_island(s: &mut Vec<Step>, k: usize, name: &'static str) {
    s.push(Box::new(move |w, _| {
        let pl = planet(w);
        let above = pl.centre + crate::env::from_v3(pl.pgen.islands[k].point([0.0, 6.0, 0.0]));
        let up = pl.up(above);
        teleport_ship(w, above, basis_for_up(up));
        with_ship(w, |s| {
            s.sc.reset_state();
            s.ground.release();
        });
        true
    }));
    s.push(land(name));
    s.push(wait(3.0));
    s.push(Box::new(|w, c| {
        c.p.insert("rest", ship_frame_of(w).origin);
        true
    }));
    s.push(wait(5.0));
    s.push(Box::new(move |w, c| {
        let at = ship_frame_of(w).origin;
        let pl = planet(w);
        let island = &pl.pgen.islands[k];
        let (l, model) = (island.local(crate::env::to_v3(at - pl.centre)), island.model);
        let agl = pl.above_ground(at);
        let moved = at.distance(c.p["rest"]);
        let landed = w.resource::<ShipSupport>().landed();
        let tilt = tilt_deg(w);
        check(
            c,
            landed && l[1].abs() < 0.6 && agl.abs() < 0.6 && moved < 0.02 && tilt < 2.0,
            format!("island {k} ({model}): ship stands, landed {landed}, {:.2} m over the island's origin, height over ground {agl:.2} m, moved {moved:.3} m in 5 s, tilt {tilt:.1} deg", l[1]),
        );
        true
    }));
}

pub(super) fn steps(s: &mut Vec<Step>) {
    s.push(Box::new(|w, c| {
        let n = planet(w).pgen.islands.len();
        check(c, (5..=9).contains(&n), format!("{n} islands placed"));
        let at = anchor(w, "seat_stand");
        put_in_cabin(w, at);
        true
    }));
    s.push(wait(0.3));
    s.extend(tap_f_until("sit (unparks)", true));
    s.push(Box::new(|w, _| {
        let above = island_point(w, [0.0, 6.0, 0.0]);
        let up = planet(w).up(above);
        teleport_ship(w, above, basis_for_up(up));
        with_ship(w, |s| {
            s.sc.reset_state();
            s.sc.modes.grav_comp = true;
            s.ground.release();
        });
        true
    }));
    s.push(land("island: down on Ctrl"));
    s.push(wait(3.0));
    s.push(Box::new(|w, c| {
        let at = ship_frame_of(w).origin;
        c.p.insert("rest", at);
        true
    }));
    s.push(wait(10.0));
    s.push(Box::new(|w, c| {
        let f = ship_frame_of(w);
        let l = island_local(w, f.origin);
        let moved = f.origin.distance(c.p["rest"]);
        let landed = w.resource::<ShipSupport>().landed();
        let agl = planet(w).above_ground(f.origin);
        let tilt = tilt_deg(w);
        check(
            c,
            landed && l[1].abs() < 0.6 && agl.abs() < 0.6 && moved < 0.02 && tilt < 2.0,
            format!("island: ship stands, landed {landed}, {:.2} m over the island's origin, height over ground {agl:.2} m, moved {moved:.3} m in 10 s, tilt {tilt:.1} deg", l[1]),
        );
        true
    }));
    // A case on the landing place, the ship 1 km away and back (test shortcut: moved there).
    s.push(Box::new(|w, c| {
        let at = island_point(w, [12.0, 0.8, -10.0]);
        let table = w.resource::<crate::cargo::Crates>().0.clone();
        let e = w.spawn(crate_bundle(&table, "medium", None, at, DVec3::X)).id();
        let f = ship_frame_of(w);
        c.p.insert("park", f.origin);
        w.insert_resource(Kept { case: e, park: f.rot, park_at: f.origin, last: None, worst_ms: 0.0, off: 0.0 });
        true
    }));
    s.push(wait(4.0));
    s.push(Box::new(|w, c| {
        let case = w.resource::<Kept>().case;
        let at = w.get::<Crate>(case).unwrap().body.pos;
        c.p.insert("case", at);
        let away = island_point(w, [900.0, 500.0, 0.0]);
        let rot = w.resource::<Kept>().park;
        teleport_ship(w, away, rot);
        with_ship(w, |s| s.ground.release());
        true
    }));
    s.push(wait(8.0));
    s.push(Box::new(|w, c| {
        let (park, rot) = (c.p["park"], w.resource::<Kept>().park);
        let away = ship_frame_of(w).origin.distance(park);
        check(c, away > 1000.0, format!("island: ship is {away:.0} m from its landing place"));
        teleport_ship(w, park, rot);
        true
    }));
    s.push(wait(4.0));
    s.push(Box::new(|w, c| {
        let case = w.resource::<Kept>().case;
        let at = w.get::<Crate>(case).unwrap().body.pos;
        let l = island_local(w, at);
        let y = top(w, l[0], l[2]).unwrap_or(f64::NAN);
        let moved = at.distance(c.p["case"]);
        check(c, moved < 0.05 && (l[1] - y).abs() < 1.0, format!("island: case still there, moved {moved:.3} m, {:.2} m over the top", l[1] - y));
        true
    }));
    // Around the island at the keel's height, then under its tip: the velocity set every step.
    s.push(Box::new(|w, _| {
        let at = island_point(w, path(0.0));
        let rot = w.resource::<Kept>().park;
        teleport_ship(w, at, rot);
        true
    }));
    s.push(Box::new(|w, c| {
        let want = island_point(w, path(c.t * 100.0));
        let next = island_point(w, path(c.t * 100.0 + 1.0));
        let at = ship_frame_of(w).origin;
        let mut kept = w.resource_mut::<Kept>();
        let now = std::time::Instant::now();
        if let Some(last) = kept.last.replace(now) {
            kept.worst_ms = kept.worst_ms.max((now - last).as_secs_f64() * 1000.0);
        }
        // (The first steps after the jump to the start of the line do not count.)
        if c.t > 0.5 {
            kept.off = kept.off.max(at.distance(want));
        }
        let (off, worst) = (kept.off, kept.worst_ms);
        let e = ship_e(w);
        w.get_mut::<LinearVelocity>(e).unwrap().0 = ((next - want) * 100.0 + (want - at) * 4.0).as_vec3();
        if c.t * 100.0 < PATH_M {
            return false;
        }
        check(c, off < 20.0, format!("island: {PATH_M:.0} m around and under it at 100 m/s in {:.1} s, at most {off:.1} m off the line, longest step {worst:.0} ms", c.t));
        let (park, rot) = (c.p["park"], w.resource::<Kept>().park);
        teleport_ship(w, park, rot);
        true
    }));
    s.push(wait(4.0));
    // The two middle islands after the large one.
    middle_island(s, 1, "middle island 1: down on Ctrl");
    middle_island(s, 2, "middle island 2: down on Ctrl");
    s.push(Box::new(|w, _| {
        let (park, rot) = (w.resource::<Kept>().park_at, w.resource::<Kept>().park);
        teleport_ship(w, park, rot);
        true
    }));
    s.push(wait(4.0));
    s.extend(tap_f_until("stand up", false));
    s.push(Box::new(|w, c| {
        // Along the model's x to the edge.
        let mut edge = 40.0;
        while top(w, edge + 1.0, 0.0).is_some() {
            edge += 1.0;
        }
        let x = edge - BACK_M;
        let y = top(w, x, 0.0).unwrap_or(0.0);
        let at = island_point(w, [x, y + 0.3, 0.0]);
        let out = island_point(w, [x + 50.0, y + 0.3, 0.0]);
        with_player(w, |p| {
            p.ship = None;
            p.w.pos = at;
            p.w.forward = (out - at).normalize();
            p.w.halt();
            p.w.grounded = false;
        });
        c.v.insert("edge", edge);
        c.p.insert("start", at);
        true
    }));
    s.push(wait(1.0));
    s.push(Box::new(|w, c| {
        let at = player_world(w);
        let l = island_local(w, at);
        let y = top(w, l[0], l[2]).unwrap_or(f64::NAN);
        let grounded = with_player(w, |p| p.w.grounded);
        check(c, grounded && (l[1] - y).abs() < 0.1, format!("island: walker stands {BACK_M} m inside the edge, grounded {grounded}, feet {:.3} m over the top", l[1] - y));
        c.v.insert("rescues", w.resource::<WalkStats>().rescues as f64);
        keys(w, &[KeyCode::KeyW], true);
        true
    }));
    s.push(Box::new(|w, c| {
        let at = player_world(w);
        let l = island_local(w, at);
        if l[1] > -30.0 && c.t < 15.0 {
            return false;
        }
        keys(w, &[KeyCode::KeyW], false);
        check(c, l[1] <= -30.0 && l[0] > c.v["edge"] - 1.0, format!("island: walked over the edge and fell, {:.0} m under the top after {:.1} s", -l[1], c.t));
        true
    }));
    // The fall to the planet: the collision ring has to be there when the walker arrives.
    s.push(Box::new(|w, c| {
        let at = player_world(w);
        let above = planet(w).above_ground(at);
        let (grounded, speed) = with_player(w, |p| (p.w.grounded, p.w.vel.length()));
        if above < 40.0 && !c.v.contains_key("ring") {
            let patch = w.resource::<Ring>().has_patch_near(at);
            c.v.insert("ring", f64::from(u8::from(patch)));
        }
        if !(grounded && above < 2.0) && c.t < 90.0 {
            return false;
        }
        let rescues = w.resource::<WalkStats>().rescues as f64 - c.v["rescues"];
        let ring = c.v.get("ring").copied().unwrap_or(0.0) > 0.0;
        check(c, grounded && above > -0.3 && ring && rescues == 0.0, format!("island: down on the planet after {:.1} s, {above:.2} m over ground, collision there {ring}, {rescues} rescues, speed {speed:.1} m/s", c.t));
        true
    }));
}
