//! `starter_ship_desk` (#399, #162): START and the landing gear through the pilot's keys. The gear
//! stays under a standing ship, no take-off without START, a belly landing, and feet that are asked
//! down on the belly wait for room instead of pushing the ship up.
use super::starter_ship::{anchor, tap_f};
use super::starter_ship_crew::{ship_agl, until};
use super::*;
use crate::starter_ship::hands::{Hands, Switch};
use crate::starter_ship::helm::HelmView;
use crate::starter_ship::support::ShipSupport;
use bevy::math::DVec2;

fn landed(w: &World) -> bool {
    w.resource::<ShipSupport>().landed()
}

fn press(k: KeyCode) -> Step {
    Box::new(move |w, _| {
        tap(w, k);
        true
    })
}

/// Holds the look-around key and moves the mouse until the switch is in the middle of the view, then
/// clicks it if `click`. The key stays down.
fn reach(name: &'static str, s: Switch, click: bool) -> Step {
    Box::new(move |w, c| {
        keys(w, &[KeyCode::AltLeft], true);
        let (over, head) = (w.resource::<Hands>().over, w.resource::<Hands>().head);
        let e = ship_e(w);
        let view = *w.get::<HelmView>(e).expect("a helm view");
        let to = anchor(w, "seat") + s.at() - view.eye;
        let flat = DVec2::new(to.x, to.z).length();
        let want = DVec2::new(to.y.atan2(flat) - view.pitch, -to.x.atan2(-to.z));
        let k = w.resource::<crate::controls::Bindings>().mouse.walker_sensitivity;
        let off = want - head;
        if over == Some(s) && off.length() < 0.02 || c.t > 5.0 {
            check(c, over == Some(s), format!("{name}: in view after {:.1} s", c.t));
            w.resource_mut::<Controls>().click = click;
            return true;
        }
        w.resource_mut::<Controls>().mouse = Vec2::new((-off.y / k * 0.2) as f32, (-off.x / k * 0.2) as f32);
        false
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
    for (land, name) in [(false, "port assists"), (true, "starboard assists"), (true, "starboard approach"), (true, "starboard drive")] {
        s.push(reach(name, Switch::Display { land }, true));
        s.push(wait(0.2));
    }
    s.push(Box::new(|w, c| {
        use display_core::helm::Page;
        let pages = w.resource::<Hands>().pages;
        check(c, pages == [Page::Assists, Page::Drive], format!("independent helm pages: {pages:?}"));
        keys(w, &[KeyCode::AltLeft], false);
        true
    }));
    picture(s, "flight-computer");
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
    s.push(Box::new(|w, c| {
        let r = ship_frame_of(w).rot;
        for (k, v) in [("rx", r.x), ("ry", r.y), ("rz", r.z), ("rw", r.w)] {
            c.v.insert(k, v);
        }
        true
    }));
    s.push(reach("GEAR", Switch::Rocker(2), false));
    picture(s, "look-at-gear");
    s.push(reach("click GEAR", Switch::Rocker(2), true));
    s.push(until("the gear is up", 5.0, |w, _| with_ship(w, |s| s.gear.pos() == 0.0)));
    s.push(Box::new(|w, c| {
        let r = ship_frame_of(w).rot;
        let was = bevy::math::DQuat::from_xyzw(c.v["rx"], c.v["ry"], c.v["rz"], c.v["rw"]);
        let turned = r.angle_between(was).to_degrees();
        check(c, turned < 1.0, format!("looking around does not steer ({turned:.2} deg)"));
        keys(w, &[KeyCode::AltLeft], false);
        true
    }));
    s.push(wait(1.0));
    s.push(Box::new(|w, c| {
        let h = *w.resource::<Hands>();
        check(c, !h.looking && h.head.length() < 0.01, "the head comes back".into());
        true
    }));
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
    s.push(wait(2.0));
    // It may rock on the front edge of its short keel, up to 8 degrees nose down.
    s.push(Box::new(|w, c| {
        let (agl, v) = (ship_agl(w), ship_vel(w).length());
        c.v.insert("belly", agl);
        check(c, agl < -0.1 && !landed(w), format!("rests on its belly, not on feet ({agl:.2} m, {v:.3} m/s)"));
        tap(w, KeyCode::KeyG);
        true
    }));
    s.push(wait(4.0));
    s.push(Box::new(|w, c| {
        let (agl, v, raised) = (ship_agl(w), ship_vel(w).length(), with_ship(w, |s| s.gear.raised_m()));
        let was = c.v["belly"];
        check(c, agl - was < 0.15 && raised > 0.1, format!("the feet wait for room: {was:.2} -> {agl:.2} m, {v:.3} m/s, soles {raised:.2} m up"));
        true
    }));
    picture(s, "belly-gear-waits");
    s.push(hold_until("up again (Space)", &[KeyCode::Space], 6.0, |w| ship_agl(w) > 6.0));
    // A foot driven through the terrain once held the ship from below.
    s.push(Box::new(|w, c| {
        let agl = ship_agl(w);
        check(c, agl > 5.0, format!("the feet do not hold it on the ground ({agl:.1} m)"));
        true
    }));
    s.push(until("the gear is down", 5.0, |w, _| with_ship(w, |s| s.gear.locked_down())));
    s.push(land("land on the feet (Ctrl)"));
    s.push(until("the ship stands on its feet", 15.0, |w, _| landed(w)));
    picture(s, "landed");
}
