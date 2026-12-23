//! `starter_ship_desk` (#399, #162): START and the landing gear through the pilot's keys. The gear
//! stays under a standing ship, no take-off without START, a belly landing, and feet that are asked
//! down on the belly wait for room instead of pushing the ship up.
use super::starter_ship::{anchor, tap_f};
use super::starter_ship_crew::{ship_agl, until};
use super::*;
use crate::starter_ship::support::ShipSupport;

fn landed(w: &World) -> bool {
    w.resource::<ShipSupport>().landed()
}

fn press(k: KeyCode) -> Step {
    Box::new(move |w, _| {
        tap(w, k);
        true
    })
}

fn look_down(w: &mut World, deg: f64) {
    let e = ship_e(w);
    if let Some(mut v) = w.get_mut::<crate::starter_ship::helm::HelmView>(e) {
        v.pitch = -deg.to_radians();
    }
}

pub(super) fn steps(s: &mut Vec<Step>, shot_step: &dyn Fn(&'static str) -> Step) {
    let picture = |s: &mut Vec<Step>, tag: &'static str| {
        s.push(wait(0.6));
        s.push(shot_step(tag));
        s.push(wait(0.4));
    };
    s.push(settle());
    s.push(Box::new(|w, _| {
        let (e, at) = (ship_e(w), anchor(w, "seat_stand"));
        with_player(w, |p| {
            p.ship = Some(e);
            p.w.pos = at + DVec3::Y * 0.05;
            p.w.halt();
        });
        let to = ship_frame_of(w).to_world(anchor(w, "seat") + DVec3::Y * 0.6);
        face_towards(w, to);
        true
    }));
    s.push(wait(0.5));
    s.extend(tap_f("sit down", true));
    s.push(until("the ship stands", 10.0, |w, _| landed(w)));
    s.push(press(KeyCode::KeyG));
    s.push(wait(0.5));
    s.push(Box::new(|w, c| {
        let down = with_ship(w, |s| s.gear.down && s.gear.locked_down());
        check(c, down, "G on the ground leaves the gear down".into());
        true
    }));
    picture(s, "parked");
    s.push(press(KeyCode::KeyR));
    s.push(wait(0.3));
    picture(s, "drive-off");
    s.push(Box::new(|w, c| {
        keys(w, &[KeyCode::Space], c.t < 2.0);
        if c.t < 2.3 {
            return false;
        }
        let (on, agl) = (with_ship(w, |s| s.drive.on), ship_agl(w));
        check(c, !on && agl < 0.3, format!("no take-off without START ({agl:.2} m)"));
        true
    }));
    s.push(press(KeyCode::KeyR));
    s.push(wait(0.3));
    s.push(hold_until("take off (Space)", &[KeyCode::Space], 20.0, |w| ship_agl(w) > 15.0));
    s.push(wait(2.0));
    picture(s, "hover-gear-down");
    s.push(press(KeyCode::KeyG));
    s.push(until("the gear is up", 5.0, |w, _| with_ship(w, |s| s.gear.pos() == 0.0)));
    picture(s, "hover-gear-up");
    s.push(Box::new(|w, _| {
        look_down(w, 30.0);
        true
    }));
    picture(s, "looking-down");
    s.push(Box::new(|w, _| {
        look_down(w, 6.0);
        tap(w, KeyCode::KeyL);
        true
    }));
    picture(s, "outside-gear-up");
    s.push(press(KeyCode::KeyL));
    s.push(hold_until("down on the belly (Ctrl)", &[KeyCode::ControlLeft], 40.0, |w| ship_agl(w) < 0.0 && ship_vel(w).length() < 0.05));
    s.push(until("the belly carries the ship", 15.0, |w, _| ship_agl(w) < -0.5 && ship_vel(w).length() < 0.02));
    s.push(wait(1.0));
    s.push(Box::new(|w, c| {
        let (agl, v) = (ship_agl(w), ship_vel(w).length());
        c.v.insert("belly", agl);
        check(c, agl < -0.2 && v < 0.1 && !landed(w), format!("rests on its belly, not on feet ({agl:.2} m, {v:.3} m/s)"));
        tap(w, KeyCode::KeyG);
        true
    }));
    s.push(wait(4.0));
    s.push(Box::new(|w, c| {
        let (agl, v, raised) = (ship_agl(w), ship_vel(w).length(), with_ship(w, |s| s.gear.raised_m()));
        let was = c.v["belly"];
        check(c, (agl - was).abs() < 0.15 && v < 0.1 && raised > 0.1, format!("the feet wait for room: {was:.2} -> {agl:.2} m, {v:.3} m/s, soles {raised:.2} m up"));
        true
    }));
    s.push(hold_until("up again (Space)", &[KeyCode::Space], 20.0, |w| ship_agl(w) > 6.0));
    s.push(until("the gear is down", 5.0, |w, _| with_ship(w, |s| s.gear.locked_down())));
    s.push(land("land on the feet (Ctrl)"));
    s.push(until("the ship stands on its feet", 15.0, |w, _| landed(w)));
    picture(s, "landed");
}
