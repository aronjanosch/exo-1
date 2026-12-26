//! The floating island (terrain piece `islands`): the ship sets down on it and stays, the walker
//! walks over the edge and falls to the ground below. The ship is put above the island by a test
//! shortcut and flown down on Ctrl by the seated pilot.
use super::starter_ship::anchor;
use super::starter_ship_physics::{put_in_cabin, tap_f_until, tilt_deg};
use super::*;
use crate::ship::basis_for_up;
use crate::starter_ship::support::ShipSupport;

/// Where the walker starts: this far inside the edge (m).
const BACK_M: f64 = 8.0;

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

pub(super) fn steps(s: &mut Vec<Step>) {
    s.push(Box::new(|w, c| {
        let n = planet(w).pgen.islands.len();
        check(c, n == 1, format!("{n} island placed"));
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
