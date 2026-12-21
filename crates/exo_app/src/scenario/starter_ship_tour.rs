//! `starter_ship_tour` (#372): review captures at eye height along the trial's trip, walked
//! through `Controls` (the route legs of `starter_ship.rs`). Each viewpoint turns the view at a
//! named target, waits for the picture to settle and takes a `shot` (window runs; headless the
//! shot is a no-op, so the tour is also a test). Viewpoints that need a mechanism another lane
//! brings (moving ramp, case pick-up) log what they found and go on with what exists.
use super::cargo::{crate_world_pos, held, look_at};
use super::starter_ship::{anchor, anchor_or, feet_local, go_to};
use super::starter_ship_verify::{expect_deck, in_ship, note, ramp_foot, ramp_head, ship_state};
use super::*;
use crate::cargo::Crate;
use crate::starter_ship::StarterShip;
use std::path::PathBuf;

/// Ship-frame point -> the look target.
type Target = fn(&World) -> DVec3;

/// Turn the view at `target` (ship frame), let the frame settle `settle` s, take shot `tag`.
fn view(s: &mut Vec<Step>, dir: &PathBuf, windowed: bool, tag: &'static str, target: Target, settle: f64) {
    s.push(Box::new(move |w, _| {
        let t = target(w);
        let f = ship_frame_of(w);
        look_at(w, f.to_world(t));
        true
    }));
    s.push(wait(settle));
    let dir = dir.clone();
    s.push(Box::new(move |w, c| {
        // Look again: a walker on a moving deck has turned with it.
        let t = target(w);
        let f = ship_frame_of(w);
        if !with_player(w, |p| p.seated) {
            look_at(w, f.to_world(t));
        }
        let p = feet_local(w);
        let (agl, v, _, _) = ship_state(w);
        let seated = with_player(w, |p| p.seated);
        let carrying = held(w).is_some();
        note(c, format!(
            "TOUR {tag}: feet {:.2} {:.2} {:.2} (ship), looking at {:.2} {:.2} {:.2} (ship), in cabin {}, seated {seated}, carrying {carrying}, ship {agl:.1} m above ground at {v:.1} m/s{}",
            p.x, p.y, p.z, t.x, t.y, t.z, in_ship(w), if windowed { "" } else { " (headless: no picture)" }
        ));
        shot(w, c, &dir, windowed, tag);
        true
    }));
    // The screenshot is written a few frames later; under lavapipe a frame is ~0.25 s simulated.
    s.push(wait(if windowed { 1.5 } else { 0.3 }));
}

fn ship_centre(_: &World) -> DVec3 {
    DVec3::new(0.0, 3.5, 0.0)
}

fn small_case(w: &mut World) -> Option<Entity> {
    let mut v: Vec<(Entity, usize)> = w.query::<(Entity, &Crate)>().iter(w).filter(|(_, c)| !c.item).map(|(e, c)| (e, c.size)).collect();
    v.sort_by_key(|x| x.1);
    v.first().map(|x| x.0)
}

/// Look at the small case and tap F (pick up or set down); logs the result.
fn case_f(s: &mut Vec<Step>, what: &'static str, pick: bool) {
    s.push(Box::new(move |w, c| {
        if pick {
            if let Some(e) = small_case(w) {
                let at = crate_world_pos(w, e);
                look_at(w, at);
            }
        } else {
            with_player(w, |p| p.pitch = -0.4);
        }
        let _ = c;
        true
    }));
    s.push(wait(0.3));
    s.push(Box::new(|w, _| {
        tap(w, KeyCode::KeyF);
        true
    }));
    s.push(wait(1.0));
    // A case resting on a rail spot (#382) may take three F: secure, release, pick up.
    for _ in 0..2 {
        s.push(Box::new(move |w, c| {
            if pick && held(w).is_none() {
                note(c, format!("TOUR {what}: F did not pick it up (prompt \"{}\"), one more F", super::cargo::prompt(w)));
                if let Some(e) = small_case(w) {
                    let at = crate_world_pos(w, e);
                    look_at(w, at);
                }
                tap(w, KeyCode::KeyF);
            }
            true
        }));
        s.push(wait(1.0));
    }
    s.push(Box::new(move |w, c| {
        with_player(w, |p| p.pitch = 0.0);
        let h = held(w).is_some();
        note(c, format!("TOUR {what}: holding a case {h} (prompt \"{}\")", super::cargo::prompt(w)));
        true
    }));
}

pub(super) fn tour_steps(s: &mut Vec<Step>, out_dir: &std::path::Path, windowed: bool) {
    let dir = out_dir.to_path_buf();
    // Window runs load the hull model and terrain after `settle`; give them time.
    s.push(wait(if windowed { 6.0 } else { 0.5 }));
    s.push(Box::new(|w, c| {
        let geo = &w.resource::<StarterShip>().geo;
        note(c, format!("TOUR geometry '{}', model {}", geo.source, geo.model.as_ref().map_or("none (proxy boxes)".to_string(), |m| m.path.clone())));
        true
    }));
    view(s, &dir, windowed, "01-exterior-apron", ship_centre, 1.0);
    // The ramp starts closed (#368).
    s.push(go_to("tour: toward the ramp", |w| ramp_foot(w, 6.0), 0.8));
    view(s, &dir, windowed, "02-ramp-closed", |w| ramp_foot(w, 0.0) + DVec3::Y * 2.0, 1.0);
    super::starter_ship_mech::lower_from_outside(s, "tour: to the ramp post");
    s.push(go_to("tour: back in front of the ramp", |w| ramp_foot(w, 6.0), 0.8));
    view(s, &dir, windowed, "03-ramp-lowered", |w| anchor(w, "cargo_bay") + DVec3::Y * 1.5, 1.0);
    // The case on the apron, carried aboard.
    s.push(go_to("tour: to the small case", |w| w.resource::<StarterShip>().geo.anchor("case_small").at + DVec3::Z * 1.2, 0.4));
    case_f(s, "pick up the small case", true);
    view(s, &dir, windowed, "04-carrying-case-to-ramp", |w| anchor(w, "cargo_bay") + DVec3::Y * 1.2, 0.8);
    s.push(go_to("tour: carry to the ramp foot", |w| ramp_foot(w, 0.8), 0.6));
    s.push(go_to("tour: carry into the bay", |w| anchor(w, "cargo_bay") + DVec3::Z * 1.0, 0.6));
    view(s, &dir, windowed, "05-carrying-case-in-bay", |w| anchor(w, "clamp") + DVec3::Y * 0.4, 0.8);
    s.push(go_to("tour: carry to the clamp", |w| anchor(w, "clamp") + DVec3::Z * 1.2, 0.5));
    case_f(s, "set the case down by the clamp", false);
    s.push(go_to("tour: to the bay door", ramp_head, 0.5));
    view(s, &dir, windowed, "06-clamp-from-bay-door", |w| anchor(w, "clamp") + DVec3::Y * 0.5, 0.8);
    // From the bay side of the service door, looking through it into the reactor space
    // (standing inside, the camera only met the bare fore wall).
    s.push(go_to("tour: to the bay centre", |w| anchor(w, "cargo_bay"), 0.6));
    super::starter_ship_verify::open_service_door(s, "tour: to the service door panel");
    s.push(go_to("tour: to the service door", |w| anchor(w, "door_service") + DVec3::Z * 1.6, 0.5));
    view(s, &dir, windowed, "07-reactor-service-through-door", |w| anchor(w, "reactor_service") + DVec3::Y * 1.0, 0.8);
    s.push(go_to("tour: back into the bay", |w| anchor(w, "cargo_bay") + DVec3::Z * 3.0, 0.6));
    // Closed from the stern panel before lift-off (#368), seen from the bay.
    super::starter_ship_mech::close_from_inside(s, "tour: to the stern panel");
    s.push(go_to("tour: bay centre for the closed ramp", |w| anchor(w, "cargo_bay"), 0.6));
    view(s, &dir, windowed, "07b-ramp-closed-from-bay", |w| ramp_head(w) + DVec3::Y * 1.2, 0.8);
    s.push(go_to("tour: to the stair foot", |w| anchor(w, "stair_foot") + DVec3::Z * 0.8, 0.5));
    view(s, &dir, windowed, "08-stair-bottom", |w| anchor(w, "stair_top") + DVec3::Y * 1.6, 0.8);
    s.push(go_to("tour: up the stair", |w| anchor(w, "stair_top"), 0.5));
    view(s, &dir, windowed, "09-stair-top-looking-down", |w| anchor(w, "stair_foot"), 0.8);
    s.push(go_to("tour: to the mess", |w| anchor(w, "mess"), 0.7));
    view(s, &dir, windowed, "10-mess-side-window", |w| anchor(w, "window_mess"), 0.8);
    s.push(go_to("tour: mess to the bridge portal", |w| anchor_or(w, "bridge_portal", "seat_stand"), 0.6));
    s.push(go_to("tour: to the helm", |w| anchor(w, "seat_stand"), 0.4));
    view(s, &dir, windowed, "11-helm-standing", |w| anchor(w, "window_bridge"), 0.8);
    s.push(Box::new(|w, _| {
        tap(w, KeyCode::KeyF);
        true
    }));
    s.push(wait(0.6));
    view(s, &dir, windowed, "12-bridge-seated-parked", |w| anchor(w, "window_bridge"), 1.0);
    s.push(hold_until("tour: lift off (Space)", &[KeyCode::Space], 10.0, |w| ship_state(w).0 > 60.0));
    s.push(wait(2.0));
    s.push(Box::new(|w, _| {
        tap(w, KeyCode::KeyF);
        true
    }));
    s.push(wait(0.5));
    s.push(go_to("tour: helm to the bridge portal in flight", |w| anchor_or(w, "bridge_portal", "seat_stand"), 0.6));
    s.push(go_to("tour: to the mess in flight", |w| anchor(w, "mess"), 0.7));
    s.push(expect_deck("tour: mess in flight", "main"));
    view(s, &dir, windowed, "13-mess-window-flying", |w| {
        let a = w.resource::<StarterShip>().geo.anchor("window_mess");
        a.at - DVec3::Y * 0.6
    }, 0.8);
    s.push(go_to("tour: mess to the bridge portal in flight", |w| anchor_or(w, "bridge_portal", "seat_stand"), 0.6));
    s.push(go_to("tour: back to the helm in flight", |w| anchor(w, "seat_stand"), 0.4));
    view(s, &dir, windowed, "14-return-to-helm", |w| anchor(w, "seat") + DVec3::Y * 0.8, 0.6);
    s.push(Box::new(|w, _| {
        tap(w, KeyCode::KeyF);
        true
    }));
    s.push(wait(0.5));
    s.push(hold_until("tour: descend to 15 m (Ctrl)", &[KeyCode::ControlLeft], 30.0, |w| ship_state(w).0 < 15.0));
    view(s, &dir, windowed, "15-landing-approach-seated", |w| anchor(w, "window_bridge") - DVec3::Y * 1.0, 0.3);
    s.push(hold_until("tour: land (Ctrl)", &[KeyCode::ControlLeft], 30.0, |w| {
        let (agl, _, grounded, _) = ship_state(w);
        grounded || agl < 0.3
    }));
    s.push(wait(2.0));
    s.push(Box::new(|w, _| {
        tap(w, KeyCode::KeyF);
        true
    }));
    s.push(wait(0.5));
    s.push(go_to("tour: helm to the gallery", |w| anchor(w, "stair_top") - DVec3::Z * 1.0, 0.5));
    s.push(go_to("tour: down the stair", |w| anchor(w, "stair_foot") + DVec3::Z * 0.6, 0.5));
    super::starter_ship_mech::lower_from_inside(s, "tour: to the stern panel (landed)");
    s.push(go_to("tour: to the case", |w| anchor(w, "clamp") + DVec3::Z * 1.2, 0.5));
    case_f(s, "pick the case up for unloading", true);
    // Timed with drop detection (`DROPPED` line): after a landing the case has slipped out here.
    s.push(super::starter_ship_routes::route("tour: carry out of the landed ship", "-", vec![
        ("ramp head", ramp_head as super::starter_ship_routes::Wp, 0.5),
        ("apron", |w| ramp_foot(w, 5.0), 0.6),
    ]));
    // Reported, not failed, until the cargo fix lands (#371): the headless tour stays a smoke test.
    s.push(Box::new(|w, c| {
        if held(w).is_none() && c.v.get("dropped").copied() == Some(1.0) {
            note(c, "FINDING tour: the case is no longer in the hands after carrying it out of the landed ship (see DROPPED above). TODO(#371)".into());
        }
        true
    }));
    view(s, &dir, windowed, "16-unloading-on-apron", ship_centre, 0.8);
    case_f(s, "set the case down on the apron", false);
    // The carried case fills the lower half of the carrying shot; one more after setting it down.
    s.push(go_to("tour: step back from the case", |w| ramp_foot(w, 9.0) + DVec3::X * 2.5, 0.8));
    view(s, &dir, windowed, "16b-case-unloaded-on-apron", |w| ramp_foot(w, 3.0) + DVec3::Y * 2.5, 0.8);
    s.push(go_to("tour: back to the player start", |w| w.resource::<StarterShip>().geo.anchor("player_start").at, 1.0));
    view(s, &dir, windowed, "17-exterior-after-landing", ship_centre, 0.8);
}
