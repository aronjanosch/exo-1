//! Verification of the starter-ship trial (#372) through `Controls`, on top of the route in
//! `starter_ship.rs`: the ship parked at a turned heading, a ramp retry, flight kilometres away
//! from the plot, a roll with the walker standing, pushes against the hull walls in flight, a
//! blocked seat exit, the return landing and repeated take-off/landing cycles.
//!
//! Every direct state change (a teleport, a case moved by hand, flight input without a pilot) is
//! printed as a `SHORTCUT` line so the report can tell scripted controls from test hooks. Missing
//! mechanisms of other lanes print `SKIP`, never a pass. Layout and feel values are reported, not
//! asserted; the checks are the broken-game ones (finite, in the cabin, no lost or doubled case,
//! valid seat transitions, gravity on exit).
use super::starter_ship::{anchor, anchor_or, feet_local, go_to};
use super::*;
use crate::cargo::Crate;
use crate::ship::{in_cabin, CabinShape, Helm};
use crate::starter_ship::StarterShip;
use std::sync::{Arc, Mutex};

/// Prints and records a line that is neither a pass nor a fail.
pub(super) fn note(c: &mut Ctx, line: String) {
    println!("{line}");
    c.report.push(line);
}

pub(super) fn shortcut(c: &mut Ctx, what: &str) {
    note(c, format!("SHORTCUT {what}"));
}

pub(super) fn in_ship(w: &mut World) -> bool {
    let e = ship_e(w);
    with_player(w, |p| p.ship == Some(e))
}

/// A point on the ramp's ground line `out` metres beyond its foot, ship frame, ground height.
pub(super) fn ramp_foot(w: &World, out: f64) -> DVec3 {
    let h = w.resource::<StarterShip>().geo.anchor("ramp_hinge");
    h.at + h.forward * (h.size.y + out) - DVec3::Y * h.at.y
}

/// Just inside the ramp head, ship frame.
pub(super) fn ramp_head(w: &World) -> DVec3 {
    let h = w.resource::<StarterShip>().geo.anchor("ramp_hinge");
    h.at - h.forward * 1.0
}

/// (support plane above ground, speed, grounded, tilt degrees).
pub(super) fn ship_state(w: &mut World) -> (f64, f64, bool, f64) {
    let f = ship_frame_of(w);
    let pl = planet(w);
    let agl = pl.above_ground(f.origin);
    let v = ship_vel(w).length();
    let tilt = (f.rot * DVec3::Y).angle_between(pl.up(f.origin)).to_degrees();
    let grounded = with_ship(w, |s| s.grounded);
    (agl, v, grounded, tilt)
}

/// Level rotation for `up` with the nose along `fwd` projected on the horizon.
pub(super) fn level_rot(up: DVec3, fwd: DVec3) -> DQuat {
    let f = (fwd - up * fwd.dot(up)).try_normalize().unwrap_or_else(|| up.any_orthonormal_vector());
    DQuat::from_mat3(&bevy::math::DMat3::from_cols(f.cross(up), up, -f))
}

/// What can grow, leak or turn invalid over a run.
#[derive(Clone, Copy, Debug, Default)]
pub(super) struct Audit {
    pub entities: usize,
    pub crates: usize,
    pub colliders: usize,
    pub ship_colliders: usize,
    pub finite: bool,
    /// The walker's cabin membership agrees with the cabin shape (with the enter/leave margins).
    pub membership: bool,
    pub crates_ok: bool,
}

pub(super) fn audit(w: &mut World) -> Audit {
    let e = ship_e(w);
    let f = ship_frame_of(w);
    let shape = w.get::<CabinShape>(e).cloned();
    let (inside, seated, local, feet_ok) = {
        let fl = feet_local(w);
        with_player(w, |p| (p.ship == Some(e), p.seated, fl, p.w.pos.is_finite() && p.w.vel.is_finite() && p.w.forward.is_finite()))
    };
    // Feet enter at 0.2 m inside a volume and leave at 0.3 m outside (README of the manifest).
    let membership = seated || if inside { in_cabin(shape.as_ref(), local, 0.35) } else { !in_cabin(shape.as_ref(), local, -0.25) };
    let ship_ok = f.origin.is_finite() && f.rot.is_finite() && ship_vel(w).is_finite();
    let crates: Vec<(Option<Entity>, DVec3, bool)> = w.query::<&Crate>().iter(w).filter(|c| !c.item).map(|c| (c.ship, c.body.pos, c.body.vel.is_finite())).collect();
    let crates_ok = crates.iter().all(|(s, p, v)| p.is_finite() && *v && (s.is_none() || *s == Some(e)));
    let colliders = w.query::<&Collider>().iter(w).count();
    let ship_colliders = w.query::<&ColliderOf>().iter(w).filter(|o| o.body == e).count();
    Audit { entities: w.entities().count_spawned() as usize, crates: crates.len(), colliders, ship_colliders, finite: ship_ok && feet_ok, membership, crates_ok }
}

pub(super) type Audits = Arc<Mutex<Vec<(&'static str, Audit)>>>;

/// Records an audit under `name` and checks the invalid-state parts of it.
pub(super) fn audit_step(name: &'static str, log: Audits) -> Step {
    Box::new(move |w, c| {
        let a = audit(w);
        let (feet, inside) = (feet_local(w), in_ship(w));
        let f = ship_frame_of(w);
        let pl = planet(w);
        // Where the ship stands against the first audit, and how high the ramp's foot hangs.
        let first = *c.p.entry("audit_ship0").or_insert(f.origin);
        let up = pl.up(f.origin);
        let d = f.origin - first;
        let lip = pl.above_ground(f.to_world(ramp_foot(w, 0.0)));
        let (agl, _, grounded, tilt) = ship_state(w);
        note(c, format!(
            "AUDIT {name}: entities {}, cases {}, colliders {} (ship {}), walker feet {:.2} {:.2} {:.2} (ship), in cabin {inside} | ship {:.2} m sideways from the first audit, support {agl:.2} m above ground, tilt {tilt:.2} deg, grounded {grounded}, ramp foot {lip:.2} m above ground",
            a.entities, a.crates, a.colliders, a.ship_colliders, feet.x, feet.y, feet.z, (d - up * d.dot(up)).length()
        ));
        check(c, a.finite && a.membership && a.crates_ok, format!("{name}: transforms finite {}, cabin membership right {}, cases valid {}", a.finite, a.membership, a.crates_ok));
        log.lock().unwrap().push((name, a));
        true
    })
}

/// Compares the last audit with the first: the case count and the ship's colliders must stay;
/// entities and all colliders are reported (terrain patches come and go with the view).
pub(super) fn audit_compare(name: &'static str, log: Audits, entity_slack: usize) -> Step {
    Box::new(move |_, c| {
        let l = log.lock().unwrap().clone();
        let (Some((n0, a0)), Some((n1, a1))) = (l.first(), l.last()) else { return true };
        let line = l.iter().map(|(n, a)| format!("{n}: {}/{}/{}/{}", a.entities, a.crates, a.colliders, a.ship_colliders)).collect::<Vec<_>>().join(" | ");
        note(c, format!("AUDIT {name} (entities/cases/colliders/ship colliders): {line}"));
        check(c, a1.crates == a0.crates && a1.ship_colliders == a0.ship_colliders,
            format!("{name}: cases {} -> {}, ship colliders {} -> {} ('{n0}' to '{n1}')", a0.crates, a1.crates, a0.ship_colliders, a1.ship_colliders));
        check(c, a1.entities <= a0.entities + entity_slack,
            format!("{name}: entities {} -> {} (+{} allowed), colliders {} -> {}", a0.entities, a1.entities, entity_slack, a0.colliders, a1.colliders));
        true
    })
}

/// Outside and on the ground, and gravity along the planet's down at the walker.
pub(super) fn outside_with_gravity(name: &'static str) -> Step {
    Box::new(move |w, c| {
        let inside = in_ship(w);
        let pw = player_world(w);
        let pl = planet(w);
        let agl = pl.above_ground(pw);
        let (up, grounded) = with_player(w, |p| (p.up, p.w.grounded));
        let g = pl.gravity_at(pw);
        let off_g = up.angle_between(-g).to_degrees();
        let off_up = up.angle_between(pl.up(pw)).to_degrees();
        check(c, !inside && agl < 0.3 && grounded, format!("{name}: outside on the ground (in cabin {inside}, {agl:.2} m above ground, grounded {grounded})"));
        check(c, off_g < 2.0 && off_up < 2.0 && g.length() > 1.0, format!("{name}: gravity points to the planet (walker up {off_g:.2} deg from -g, {off_up:.2} deg from the planet's up, |g| {:.2})", g.length()));
        true
    })
}

pub(super) fn expect_deck(name: &'static str, deck: &'static str) -> Step {
    Box::new(move |w, c| {
        let p = feet_local(w);
        let geo = w.resource::<StarterShip>().geo.clone();
        let y = if deck == "main" { geo.main_deck } else { geo.lower_deck };
        let inside = in_ship(w);
        check(c, inside && (p.y - y).abs() < 0.15 && p.is_finite(), format!("{name}: on the {deck} deck in the cabin (feet y {:.2}, deck {y:.2}, in cabin {inside})", p.y));
        true
    })
}

pub(super) fn tap_f(name: &'static str, want_seated: bool) -> Vec<Step> {
    vec![
        Box::new(|w, _| {
            tap(w, KeyCode::KeyF);
            true
        }),
        wait(0.4),
        Box::new(move |w, c| {
            let seated = with_player(w, |p| p.seated);
            let piloted = with_ship(w, |s| s.piloted);
            check(c, seated == want_seated && piloted == want_seated, format!("{name}: seated {seated}, piloted {piloted}"));
            true
        }),
    ]
}

/// From the apron (ramp foot) to the helm on foot.
pub(super) fn board_to_helm(s: &mut Vec<Step>, tag: &'static str) {
    let names: [&'static str; 5] = match tag {
        "rot" => ["rot: apron to ramp foot", "rot: up the ramp", "rot: to the stair", "rot: up the stair", "rot: to the helm"],
        "c1" => ["cycle 1: apron to ramp foot", "cycle 1: up the ramp", "cycle 1: to the stair", "cycle 1: up the stair", "cycle 1: to the helm"],
        "c2" => ["cycle 2: apron to ramp foot", "cycle 2: up the ramp", "cycle 2: to the stair", "cycle 2: up the stair", "cycle 2: to the helm"],
        "c3" => ["cycle 3: apron to ramp foot", "cycle 3: up the ramp", "cycle 3: to the stair", "cycle 3: up the stair", "cycle 3: to the helm"],
        _ => ["apron to ramp foot", "up the ramp", "to the stair", "up the stair", "to the helm"],
    };
    s.push(go_to(names[0], |w| ramp_foot(w, 0.8), 0.6));
    s.push(go_to(names[1], |w| anchor(w, "cargo_bay") + DVec3::Z * 3.0, 0.6));
    s.push(go_to(names[2], |w| anchor(w, "stair_foot"), 0.5));
    s.push(go_to(names[3], |w| anchor(w, "stair_top"), 0.5));
    s.push(go_to(names[4], |w| anchor(w, "seat_stand"), 0.4));
}

/// From standing at the helm down and out to the apron.
pub(super) fn helm_to_apron(s: &mut Vec<Step>, tag: &'static str) {
    let names: [&'static str; 4] = match tag {
        "rot" => ["rot: helm to the gallery", "rot: down the stair", "rot: to the ramp head", "rot: down the ramp"],
        "c1" => ["cycle 1: helm to the gallery", "cycle 1: down the stair", "cycle 1: to the ramp head", "cycle 1: down the ramp"],
        "c2" => ["cycle 2: helm to the gallery", "cycle 2: down the stair", "cycle 2: to the ramp head", "cycle 2: down the ramp"],
        "c3" => ["cycle 3: helm to the gallery", "cycle 3: down the stair", "cycle 3: to the ramp head", "cycle 3: down the ramp"],
        _ => ["helm to the gallery", "down the stair", "to the ramp head", "down the ramp"],
    };
    s.push(go_to(names[0], |w| anchor(w, "stair_top") - DVec3::Z * 1.0, 0.5));
    s.push(go_to(names[1], |w| anchor(w, "stair_foot") + DVec3::Z * 0.6, 0.5));
    s.push(go_to(names[2], ramp_head, 0.5));
    s.push(go_to(names[3], |w| ramp_foot(w, 4.0), 0.6));
    s.push(wait(0.5));
}

/// Turns the parked ship (and the player and the apron cases with it) about the local up through
/// the ship origin. A direct state change until the trial has a heading of its own (#367).
pub(super) fn turn_parked(deg: f64) -> Step {
    Box::new(move |w, c| {
        let e = ship_e(w);
        let f = ship_frame_of(w);
        let up = planet(w).up(f.origin);
        let q = DQuat::from_axis_angle(up, deg.to_radians());
        w.get_mut::<Rotation>(e).unwrap().0 = q * f.rot;
        let pw = player_world(w);
        let fwd = with_player(w, |p| p.w.forward);
        place_walker(w, f.origin + q * (pw - f.origin));
        with_player(w, |p| p.w.forward = q * fwd);
        let mut n = 0;
        for mut cr in w.query::<&mut Crate>().iter_mut(w) {
            if cr.ship.is_none() && !cr.item {
                cr.body.pos = f.origin + q * (cr.body.pos - f.origin);
                cr.body.forward = q * cr.body.forward;
                n += 1;
            }
        }
        shortcut(c, &format!("turned the parked ship {deg:.0} deg about the local up (Rotation set), the walker and {n} apron cases with it (no heading in the trial yet, #367)"));
        true
    })
}

/// Walk halfway up the ramp, turn back to the foot, then the normal route boards. With a moving
/// ramp (#368, a `Usable` named like a ramp) it also raises the ramp with the walker on it.
fn ramp_retry(s: &mut Vec<Step>) {
    s.push(go_to("ramp retry: apron to ramp foot", |w| ramp_foot(w, 0.8), 0.6));
    s.push(go_to("ramp retry: halfway up", |w| {
        let h = w.resource::<StarterShip>().geo.anchor("ramp_hinge");
        let drop = w.resource::<StarterShip>().geo.anchor("ramp_lowered_deg").at.x.to_radians();
        let out = DVec3::new(h.forward.x, 0.0, h.forward.z).normalize();
        h.at + out * (h.size.y * 0.5 * drop.cos()) - DVec3::Y * (h.size.y * 0.5 * drop.sin())
    }, 0.4));
    s.push(Box::new(|w, c| {
        let p = feet_local(w);
        let ok = p.is_finite() && p.y > 0.1;
        check(c, ok, format!("ramp retry: standing on the ramp (feet y {:.2} ship, in cabin {})", p.y, in_ship(w)));
        let ramp = w.query::<&crate::interact::Usable>().iter(w).any(|u| u.name.to_lowercase().contains("ramp"));
        if !ramp {
            note(c, "SKIP ramp retry: raise the ramp with the walker on it (no ramp control `Usable` on this build, #368)".into());
        }
        true
    }));
    s.push(go_to("ramp retry: back down to the foot", |w| ramp_foot(w, 1.5), 0.6));
}

/// Hold W towards `dir_local` (ship frame) for `secs`: the walker must stay inside and finite.
fn push_wall(name: &'static str, dir: fn(&World) -> DVec3, secs: f64) -> Step {
    Box::new(move |w, c| {
        let e = ship_e(w);
        if c.t == 0.0 {
            begin(w, c, name);
            c.v.insert("out", 0.0);
            c.v.insert("bad", 0.0);
            c.p.insert("start", feet_local(w));
        }
        let f = ship_frame_of(w);
        let d = dir(w);
        let p = feet_local(w);
        face_towards(w, f.to_world(p + d * 10.0 + DVec3::Y));
        keys(w, &[KeyCode::KeyW, KeyCode::ShiftLeft], true);
        let shape = w.get::<CabinShape>(e).cloned();
        if !in_ship(w) || !in_cabin(shape.as_ref(), p, 0.35) {
            *c.v.get_mut("out").unwrap() += 1.0;
        }
        if !p.is_finite() {
            *c.v.get_mut("bad").unwrap() += 1.0;
        }
        if c.t >= secs {
            keys(w, &[KeyCode::KeyW, KeyCode::ShiftLeft], false);
            let moved = p - c.p["start"];
            let along = moved.dot(d);
            end(w, c, format!("pushed {secs:.0} s, moved {along:.2} m toward the wall, feet {:.2} {:.2} {:.2}", p.x, p.y, p.z));
            check(c, c.v["out"] == 0.0 && c.v["bad"] == 0.0, format!("{name}: stays inside the hull ({} ticks outside, {} non-finite)", c.v["out"], c.v["bad"]));
            return true;
        }
        false
    })
}

/// The stern in flight. Without a ramp control the checkpoint's static ramp stays lowered in
/// flight and the walker would walk off it, so the step is skipped; with one (#368) the walker
/// raises it from inside and then pushes against it.
fn stern_push(s: &mut Vec<Step>) {
    s.push(Box::new(|w, c| {
        let ramp = w.query::<&crate::interact::Usable>().iter(w).find(|u| u.name.to_lowercase().contains("ramp")).map(|u| (u.at, u.ship.is_some()));
        match ramp {
            None => {
                note(c, "SKIP far: walk out over the stern in flight (no ramp control on this build: the proxy ramp stays lowered in flight, #368)".into());
                c.v.insert("stern", 0.0);
            }
            Some((at, in_ship_frame)) => {
                c.v.insert("stern", 1.0);
                c.p.insert("ramp_ctl", at);
                c.v.insert("ramp_ctl_ship", in_ship_frame as u8 as f64);
            }
        }
        true
    }));
    s.push(Box::new(|w, c| {
        if c.v["stern"] == 0.0 {
            return true;
        }
        // Walk to the control (inside), look at it, F: the ramp should rise.
        let target = anchor(w, "ramp_control_inside") - DVec3::Z * 0.8;
        let f = ship_frame_of(w);
        let p = feet_local(w);
        if c.t == 0.0 {
            begin(w, c, "far: to the inside ramp control");
        }
        face_towards(w, f.to_world(target + DVec3::Y));
        keys(w, &[KeyCode::KeyW], true);
        if DVec2::new(p.x - target.x, p.z - target.z).length() < 0.5 || c.t > 10.0 {
            keys(w, &[KeyCode::KeyW], false);
            let at = c.p["ramp_ctl"];
            let at = if c.v["ramp_ctl_ship"] == 1.0 { f.to_world(at) } else { at };
            super::cargo::look_at(w, at);
            end(w, c, format!("{:.1} s", c.t));
            return true;
        }
        false
    }));
    s.push(wait(0.3));
    s.push(Box::new(|w, c| {
        if c.v["stern"] == 1.0 {
            tap(w, KeyCode::KeyF);
            note(c, format!("far: F at the ramp control (prompt \"{}\")", super::cargo::prompt(w)));
        }
        true
    }));
    s.push(Box::new(|_, c| c.v["stern"] == 0.0 || c.t > 8.0));
    s.push(Box::new(|w, c| {
        if c.v["stern"] == 0.0 {
            return true;
        }
        let t = ramp_head(w);
        let f = ship_frame_of(w);
        let p = feet_local(w);
        face_towards(w, f.to_world(t + DVec3::Y));
        keys(w, &[KeyCode::KeyW], true);
        DVec2::new(p.x - t.x, p.z - t.z).length() < 0.5 || c.t > 8.0
    }));
    let mut push = Some(push_wall("far: walk into the raised ramp in flight", |w| w.resource::<StarterShip>().geo.anchor("ramp_hinge").forward, 3.0));
    s.push(Box::new(move |w, c| {
        if c.v["stern"] == 0.0 {
            return true;
        }
        (push.as_mut().unwrap())(w, c)
    }));
}

/// Unpiloted roll through the flight model (`Ship::test_input`, a test hook: one player cannot
/// fly and stand at once) while the walker stands: right for 1 s, left for 1 s, then no input.
fn roll_standing(name: &'static str, secs: f64) -> Step {
    Box::new(move |w, c| {
        let e = ship_e(w);
        if c.t == 0.0 {
            begin(w, c, name);
            shortcut(c, "roll input injected as flight input without a pilot (Ship::test_input)");
            c.v.insert("tilt", 0.0);
            c.v.insert("ymin", f64::MAX);
            c.v.insert("ymax", f64::MIN);
            c.v.insert("out", 0.0);
            c.v.insert("drift", 0.0);
            c.p.insert("start", feet_local(w));
            c.p.insert("up0", ship_frame_of(w).rot * DVec3::Y);
        }
        let roll = if c.t < 0.4 { 1.0 } else if c.t < 0.8 { -1.0 } else { 0.0 };
        with_ship(w, |s| s.test_input = flight_core::FlightInput { roll, ..default() });
        // Roll against the pose the step started in (the ship need not be level to the planet).
        let tilt = (ship_frame_of(w).rot * DVec3::Y).angle_between(c.p["up0"]).to_degrees();
        let p = feet_local(w);
        *c.v.get_mut("tilt").unwrap() = c.v["tilt"].max(tilt);
        *c.v.get_mut("ymin").unwrap() = c.v["ymin"].min(p.y);
        *c.v.get_mut("ymax").unwrap() = c.v["ymax"].max(p.y);
        *c.v.get_mut("drift").unwrap() = c.v["drift"].max(p.distance(c.p["start"]));
        let shape = w.get::<CabinShape>(e).cloned();
        if !in_ship(w) || !p.is_finite() || !in_cabin(shape.as_ref(), p, 0.35) {
            *c.v.get_mut("out").unwrap() += 1.0;
        }
        if c.t >= secs {
            with_ship(w, |s| s.test_input = flight_core::FlightInput::default());
            let deck = w.resource::<StarterShip>().geo.main_deck;
            end(w, c, format!("largest roll from the start pose {:.1} deg, walker feet y {:.3}..{:.3} (deck {deck:.2}), drift {:.3} m, now {tilt:.1} deg off the start pose", c.v["tilt"], c.v["ymin"], c.v["ymax"], c.v["drift"]));
            if c.v["tilt"] < 3.0 {
                note(c, format!("OBSERVE {name}: the unpiloted ship hardly rolled ({:.1} deg); the roll check is weak on this build", c.v["tilt"]));
            }
            let floor_ok = c.v["ymin"] > deck - 0.1 && c.v["ymax"] < deck + 0.6;
            check(c, c.v["out"] == 0.0 && floor_ok, format!("{name}: walker stays in the cabin on the deck ({} bad ticks)", c.v["out"]));
            return true;
        }
        false
    })
}

/// Poll until the ship is level again (assist), at most `limit` s; reported.
fn wait_level(name: &'static str, limit: f64) -> Step {
    Box::new(move |w, c| {
        let (agl, v, _, tilt) = ship_state(w);
        if tilt < 3.0 && c.t > 0.5 || c.t >= limit {
            note(c, format!("{name}: tilt {tilt:.1} deg after {:.1} s, {agl:.1} m above ground, {v:.2} m/s", c.t));
            return true;
        }
        false
    })
}

/// The first case that is not an item.
fn some_case(w: &mut World) -> Option<Entity> {
    let mut v: Vec<(Entity, usize)> = w.query::<(Entity, &Crate)>().iter(w).filter(|(_, c)| !c.item).map(|(e, c)| (e, c.size)).collect();
    v.sort_by_key(|x| x.1);
    v.first().map(|x| x.0)
}

/// Moves a case into the cabin at `at` (ship frame floor point). Direct state change.
fn put_case(w: &mut World, e: Entity, at: DVec3) {
    let ship = ship_e(w);
    if let Some(mut cr) = w.get_mut::<Crate>(e) {
        cr.ship = Some(ship);
        cr.body.pos = at + DVec3::Y * (cr.body.half.y + 0.02);
        cr.body.vel = DVec3::ZERO;
        cr.body.up = DVec3::Y;
        cr.body.forward = DVec3::NEG_Z;
        cr.locked = false;
    }
}

/// Seated at the helm: a case on the stand spot, then F. Either the seat keeps the pilot or the
/// pilot stands somewhere valid (in the cabin, on a deck, not inside the case).
fn blocked_seat_exit(s: &mut Vec<Step>) {
    s.extend(tap_f("blocked exit: sit", true));
    s.push(Box::new(|w, c| {
        let Some(e) = some_case(w) else {
            note(c, "SKIP blocked seat exit: no case in this world".into());
            c.v.insert("case", -1.0);
            return true;
        };
        let se = ship_e(w);
        let fallback = anchor(w, "seat_stand");
        let stand = w.get::<Helm>(se).map(|h| h.stand).unwrap_or(fallback);
        put_case(w, e, stand);
        c.v.insert("case", e.to_bits() as f64);
        shortcut(c, "moved a case onto the helm's stand spot (Crate state set) to block the seat exit");
        true
    }));
    s.push(wait(0.6));
    s.push(Box::new(|w, _| {
        tap(w, KeyCode::KeyF);
        true
    }));
    s.push(wait(0.6));
    s.push(Box::new(|w, c| {
        if c.v["case"] < 0.0 {
            return true;
        }
        let e = Entity::from_bits(c.v["case"] as u64);
        let (seated, piloted) = (with_player(w, |p| p.seated), with_ship(w, |s| s.piloted));
        let p = feet_local(w);
        let (cpos, half) = w.get::<Crate>(e).map(|cr| (cr.body.pos, cr.body.half)).unwrap();
        let d = p - cpos;
        let in_case = d.x.abs() < half.x && d.z.abs() < half.z && p.y < cpos.y + half.y - 0.05;
        let inside = in_ship(w);
        let ok = if seated { piloted } else { !piloted && inside && p.is_finite() && !in_case };
        note(c, format!("OBSERVE blocked exit: seated {seated}, feet {:.2} {:.2} {:.2}, case at {:.2} {:.2} {:.2}", p.x, p.y, p.z, cpos.x, cpos.y, cpos.z));
        let line = format!("blocked exit: valid seat transition (seated {seated}, piloted {piloted}, in cabin {inside}, inside the case {in_case})");
        if ok || !in_case || !p.is_finite() || !inside {
            check(c, ok, line);
        } else {
            // TODO(#369): a check once the helm lane's exit looks for a free spot; until then the
            // stand-up ignores what stands there and this is reported, not failed.
            note(c, format!("FINDING {line}: the pilot stood up into the case"));
        }
        // Clear the stand spot: the case goes to the cargo bay floor.
        put_case(w, e, anchor(w, "cargo_bay"));
        shortcut(c, "moved the case from the bridge to the cargo bay (Crate state set)");
        c.v.insert("was_seated", seated as u8 as f64);
        true
    }));
    s.push(wait(0.6));
    s.push(Box::new(|w, c| {
        if c.v.get("was_seated").copied().unwrap_or(0.0) == 1.0 {
            tap(w, KeyCode::KeyF);
        }
        true
    }));
    s.push(wait(0.5));
    s.push(Box::new(|w, c| {
        let seated = with_player(w, |p| p.seated);
        check(c, !seated && in_ship(w), format!("blocked exit: standing after the case is gone (seated {seated})"));
        true
    }));
}

/// The rotated route, the hull walls and roll in flight, kilometres away, and back.
pub(super) fn verify_steps(s: &mut Vec<Step>) {
    let log: Audits = Arc::default();
    s.push(audit_step("verify start", log.clone()));
    s.push(turn_parked(135.0));
    s.push(wait(0.5));
    s.push(Box::new(|w, c| {
        c.p.insert("park", ship_frame_of(w).origin);
        let f = ship_frame_of(w);
        c.p.insert("park_fwd", f.rot * DVec3::NEG_Z);
        true
    }));
    ramp_retry(s);
    // The whole checkpoint route at the turned heading: board, sit, stand, back out.
    super::starter_ship::walk_steps(s);
    s.push(outside_with_gravity("rot: after the walk"));
    s.push(audit_step("rot: after the walk", log.clone()));
    board_to_helm(s, "rot");
    s.push(expect_deck("rot: at the helm", "main"));
    s.extend(tap_f("rot: sit", true));
    s.push(hold_until("climb to 250 m (Space + Shift)", &[KeyCode::Space, KeyCode::ShiftLeft], 90.0, |w| ship_state(w).0 > 250.0));
    s.push(Box::new(|w, c| {
        c.p.insert("t0", ship_frame_of(w).origin);
        true
    }));
    // A few kilometres on the controls: forward with boost until 3 km over the ground.
    s.push(hold_until("fly 3 km (W + Shift)", &[KeyCode::KeyW, KeyCode::ShiftLeft], 120.0, |w| {
        let o = ship_frame_of(w).origin;
        let pl = planet(w);
        // Abort if the ground comes up.
        if pl.above_ground(o) < 80.0 {
            return true;
        }
        // The plot is the pole (`start_plot`, up +y from the planet centre); the step has no Ctx.
        (o - pl.centre).normalize().angle_between(DVec3::Y) * pl.radius > 3000.0
    }));
    s.push(hold_until("brake (X)", &[KeyCode::KeyX], 40.0, |w| ship_vel(w).length() < 0.5));
    // The plot is small (radius ~5 km): flying straight, the ship ends tilted to the new local up.
    s.push(aim("far: level out (mouse + Q/E)", 0.0, 6.0));
    s.push(Box::new(|w, c| {
        let o = ship_frame_of(w).origin;
        let pl = planet(w);
        let over = (o - pl.centre).normalize().angle_between((c.p["t0"] - pl.centre).normalize()) * pl.radius;
        let (agl, v, _, tilt) = ship_state(w);
        let up_turn = pl.up(o).angle_between(pl.up(c.p["park"])).to_degrees();
        let shifts = w.resource::<RenderOrigin>().shifts;
        note(c, format!("OBSERVE far: {over:.0} m over the ground from the climb point, {:.0} m from the world origin, local up turned {up_turn:.1} deg from the plot's, {agl:.0} m above ground, {v:.2} m/s, tilt {tilt:.1} deg, render-origin shifts {shifts} (headless: no view, no shifts)", o.length()));
        check(c, over > 2000.0 && agl > 30.0, format!("far: flew {over:.0} m on the controls and holds {agl:.0} m above ground"));
        true
    }));
    s.extend(tap_f("far: stand up in flight", false));
    s.push(audit_step("far: standing", log.clone()));
    s.push(go_to("far: helm to the bridge portal", |w| anchor_or(w, "bridge_portal", "seat_stand"), 0.6));
    s.push(go_to("far: portal to the mess", |w| anchor(w, "mess"), 0.7));
    s.push(expect_deck("far: mess", "main"));
    s.push(push_wall("far: walk into the mess window wall", |w| w.resource::<StarterShip>().geo.anchor("window_mess").forward, 3.0));
    s.push(push_wall("far: walk into the bow", |_| DVec3::NEG_Z, 4.0));
    s.push(go_to("far: back to the mess", |w| anchor(w, "mess"), 0.7));
    s.push(roll_standing("far: roll with the walker standing in the mess", 5.0));
    s.push(wait_level("far: level again", 15.0));
    s.push(go_to("far: mess to the stair top", |w| anchor(w, "stair_top"), 0.5));
    s.push(go_to("far: down the stair", |w| anchor(w, "stair_foot") + DVec3::Z * 0.6, 0.5));
    s.push(expect_deck("far: cargo bay", "lower"));
    // Around the stair's foot, not across its flank (a straight line from the foot climbs it).
    s.push(go_to("far: into the bay's aft part", |w| anchor(w, "cargo_bay") + DVec3::Z * 3.0, 0.6));
    s.push(go_to("far: to the bay centre", |w| anchor(w, "cargo_bay"), 0.6));
    s.push(push_wall("far: walk into the bay's starboard wall", |_| DVec3::X, 3.0));
    s.push(push_wall("far: walk into the bay's port wall", |_| DVec3::NEG_X, 4.0));
    stern_push(s);
    s.push(go_to("far: back to the stair", |w| anchor(w, "stair_foot"), 0.5));
    s.push(go_to("far: up the stair", |w| anchor(w, "stair_top"), 0.5));
    s.push(go_to("far: to the helm", |w| anchor(w, "seat_stand"), 0.4));
    blocked_seat_exit(s);
    s.push(audit_step("far: after the blocked exit", log.clone()));
    s.push(go_to("far: back to the helm", |w| anchor(w, "seat_stand"), 0.4));
    s.extend(tap_f("far: sit for the return", true));
    s.push(Box::new(|w, c| {
        let park = c.p["park"];
        let pl = planet(w);
        let up = pl.up(park);
        teleport_ship(w, park + up * 40.0, level_rot(up, c.p["park_fwd"]));
        shortcut(c, "flew back by teleport: ship set 40 m above its parked spot at the parked heading (Position/Rotation set)");
        true
    }));
    s.push(wait(1.0));
    s.push(hold_until("return: descend (Ctrl)", &[KeyCode::ControlLeft], 40.0, |w| {
        let (agl, _, grounded, _) = ship_state(w);
        grounded || agl < 0.3
    }));
    s.push(wait(3.0));
    s.push(Box::new(|w, c| {
        let (agl, v, grounded, tilt) = ship_state(w);
        check(c, agl < 0.5 && v < 0.5 && tilt < 5.0, format!("return: landed (support {agl:.2} m above ground, {v:.2} m/s, tilt {tilt:.1} deg, grounded {grounded})"));
        true
    }));
    s.extend(tap_f("return: stand up", false));
    s.push(go_to("return: helm to the gallery", |w| anchor(w, "stair_top") - DVec3::Z * 1.0, 0.5));
    s.push(go_to("return: down the stair", |w| anchor(w, "stair_foot") + DVec3::Z * 0.6, 0.5));
    s.push(go_to("return: to the ramp head", ramp_head, 0.5));
    s.push(go_to("return: down the ramp", |w| ramp_foot(w, 4.0), 0.6));
    s.push(wait(0.5));
    s.push(outside_with_gravity("return: on the apron"));
    s.push(audit_step("verify end", log.clone()));
    s.push(audit_compare("verify", log, 400));
}

/// Three take-off/landing loops without a restart, an audit after each.
pub(super) fn cycle_steps(s: &mut Vec<Step>) {
    let log: Audits = Arc::default();
    s.push(audit_step("cycle 0 (spawn)", log.clone()));
    for tag in ["c1", "c2", "c3"] {
        let (lift, down, landed, out, aud): (&'static str, &'static str, &'static str, &'static str, &'static str) = match tag {
            "c1" => ("cycle 1: lift off", "cycle 1: descend", "cycle 1: landed", "cycle 1: on the apron", "cycle 1"),
            "c2" => ("cycle 2: lift off", "cycle 2: descend", "cycle 2: landed", "cycle 2: on the apron", "cycle 2"),
            _ => ("cycle 3: lift off", "cycle 3: descend", "cycle 3: landed", "cycle 3: on the apron", "cycle 3"),
        };
        board_to_helm(s, tag);
        s.extend(tap_f(lift, true));
        s.push(hold_until(lift, &[KeyCode::Space], 8.0, |w| ship_state(w).0 > 25.0));
        s.push(wait(3.0));
        s.push(hold_until(down, &[KeyCode::ControlLeft], 40.0, |w| {
            let (agl, _, grounded, _) = ship_state(w);
            grounded || agl < 0.3
        }));
        s.push(wait(3.0));
        s.push(Box::new(move |w, c| {
            let (agl, v, grounded, tilt) = ship_state(w);
            check(c, agl < 0.5 && v < 0.5 && tilt < 5.0, format!("{landed}: support {agl:.2} m above ground, {v:.2} m/s, tilt {tilt:.1} deg, grounded {grounded}"));
            true
        }));
        s.extend(tap_f(landed, false));
        helm_to_apron(s, tag);
        s.push(outside_with_gravity(out));
        s.push(audit_step(aud, log.clone()));
    }
    // Cycle 1 to 3 at the same spot: nothing may pile up.
    let l2 = log.clone();
    s.push(Box::new(move |_, c| {
        let l = l2.lock().unwrap().clone();
        if l.len() >= 4 {
            let (a1, a3) = (l[1].1, l[3].1);
            check(c, a3.entities <= a1.entities + 20 && a3.colliders <= a1.colliders + 20 && a3.crates == a1.crates && a3.ship_colliders == a1.ship_colliders,
                format!("cycles: cycle 1 -> 3 entities {} -> {}, colliders {} -> {}, cases {} -> {}, ship colliders {} -> {}", a1.entities, a3.entities, a1.colliders, a3.colliders, a1.crates, a3.crates, a1.ship_colliders, a3.ship_colliders));
        }
        true
    }));
    s.push(audit_compare("cycles", log, 400));
}
