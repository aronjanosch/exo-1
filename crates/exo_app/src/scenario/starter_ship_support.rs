//! The ramp's support decision (#376) on one scripted approach: parked, unparked (the drop onto
//! the feet), a low hover below the old 0.6 m threshold, a descent through it to touchdown, a keel
//! on a rock with the feet hanging, a lift-off. Each phase counts the flips of the new decision and
//! of the old rule (`legacy`) on the same ticks, so before and after compare on the same trajectory
//! (the decision does not steer the ship while the ramp stays closed).
//!
//! Scripted: nobody pilots during the hover and descent; `Ship::test_input` drives the ship (a
//! controller on the support plane's height). The hover holds a 2e-5 lateral input: a pilot with a
//! hand on the stick, so the landing-feet settle push (for a pilot who lets go) stays off. The
//! walker is put at the helm (test shortcut, reported). Ramp use goes through `UseRequest`, the
//! same message F on a panel sends (no walk to the panel).
use super::starter_ship::anchor;
use super::starter_ship_physics::{put_in_cabin, support_agl, tap_f_until, tilt_deg};
use super::*;
use crate::interact::UseRequest;
use crate::starter_ship::mechanisms::{Mechanism, Mechanisms};
use crate::starter_ship::support::ShipSupport;
use crate::Layer;
use device_core::leaf::Motion;

fn sup(w: &World) -> ShipSupport {
    w.resource::<ShipSupport>().clone()
}

fn ramp(w: &World) -> Mechanism {
    let e = w.resource::<Mechanisms>().ramp.expect("ramp spawned");
    w.get::<Mechanism>(e).unwrap().clone()
}

/// The lowest foot gap (m) to the terrain this tick.
fn min_gap(s: &ShipSupport) -> f64 {
    s.feet.iter().map(|f| f.gap).fold(f64::INFINITY, f64::min)
}

/// Press the inside ramp panel (the same message F sends).
fn use_ramp_panel(w: &mut World) {
    let e = w.resource::<Mechanisms>().ramp_inside.expect("panel");
    w.write_message(UseRequest(e));
}

/// Phase bookkeeping: flips of both rules from here.
fn mark(w: &World, c: &mut Ctx) {
    let s = sup(w);
    c.v.insert("f0", s.flips as f64);
    c.v.insert("l0", s.legacy_flips as f64);
    c.v.insert("legacy_air", 0.0);
    c.v.insert("new_air", 0.0);
}

/// Per tick: count ticks where a rule says landed while every foot hangs clear of the ground.
fn count_air(w: &World, c: &mut Ctx) {
    let s = sup(w);
    let airborne = s.feet.iter().all(|f| !f.contact && f.gap > 0.1);
    if airborne && s.legacy {
        *c.v.get_mut("legacy_air").unwrap() += 1.0;
    }
    if airborne && s.landed() {
        *c.v.get_mut("new_air").unwrap() += 1.0;
    }
}

fn flips(w: &World, c: &Ctx) -> (u32, u32) {
    let s = sup(w);
    (s.flips - c.v["f0"] as u32, s.legacy_flips - c.v["l0"] as u32)
}

/// Unpiloted vertical input like a pilot tapping up and down: a small push outside a 10 cm band
/// around the target, none inside (the coupled flight model then holds the height).
fn hover_input(w: &mut World, target: f64) {
    let agl = support_agl(w);
    let up = planet(w).up(ship_frame_of(w).origin);
    let vu = ship_vel(w).dot(up);
    // Up without a pause until the feet are clear: on them the sideways trace of thrust that keeps
    // the ground rules out is held back (#397), and they would settle the ship again.
    let y = if agl < target - 0.05 && (vu < 0.3 || agl < 0.1) {
        0.15
    } else if agl > target + 0.05 && vu > -0.3 {
        -0.15
    } else {
        0.0
    };
    with_ship(w, |s| s.test_input.thrust = DVec3::new(2e-5, y, 0.0));
}

fn report(w: &World, c: &mut Ctx, name: &str) -> (u32, u32) {
    let (n, l) = flips(w, c);
    let line = format!("SUPPORT {name}: flips new {n}, old rule {l}; ticks landed while all feet > 0.1 m up: new {}, old rule {}", c.v["new_air"], c.v["legacy_air"]);
    println!("{line}");
    c.report.push(line);
    (n, l)
}

pub(super) fn support_steps(s: &mut Vec<Step>, out_dir: &std::path::Path) {
    let csv = out_dir.join("support_trace.csv");
    s.push(Box::new(|w, c| {
        // The whole run in the trace (the game keeps the last 10 s).
        w.resource_mut::<ShipSupport>().cap = 20_000;
        let su = sup(w);
        check(c, su.landed() && su.feet.len() == 4, format!("parked: landed {} ({:?}), {} feet", su.landed(), su.support.reason(), su.feet.len()));
        true
    }));
    // Unpark by sitting down: the body turns dynamic and drops the 2 cm onto its feet.
    s.push(Box::new(|w, c| {
        let at = anchor(w, "seat_stand");
        put_in_cabin(w, at);
        check(c, true, "walker put at the helm (test shortcut)".into());
        mark(w, c);
        true
    }));
    s.push(wait(0.3));
    s.extend(tap_f_until("sit (unparks)", true));
    s.push(Box::new(|w, c| {
        count_air(w, c);
        if c.t < 3.0 {
            return false;
        }
        let (n, l) = report(w, c, "unpark drop");
        let su = sup(w);
        check(c, su.landed() && n == 0, format!("unparked on the feet: landed {} ({:?}), {n} flips (old rule {l}), feet in contact {}, lowest gap {:.3} m", su.landed(), su.support.reason(), su.feet.iter().filter(|f| f.contact).count(), min_gap(&su)));
        true
    }));
    s.extend(tap_f_until("stand (unpiloted test input drives)", false));
    // Low hover between 0.25 and 0.55 m (support plane), below the old 0.6 m threshold.
    s.push(Box::new(|w, c| {
        if c.t == 0.0 {
            begin(w, c, "low hover 0.25..0.55 m, 12 s");
            mark(w, c);
            c.v.insert("tried", 0.0);
            c.v.insert("agl_min", f64::INFINITY);
            c.v.insert("agl_max", 0.0);
        }
        // Rise to 0.45 m, then a slow sweep 0.3..0.5 m.
        let target = if c.t < 3.0 { 0.45 } else { 0.4 + 0.1 * ((c.t - 3.0) * 0.7).sin() };
        hover_input(w, target);
        if c.t > 3.0 {
            count_air(w, c);
            let agl = support_agl(w);
            *c.v.get_mut("agl_min").unwrap() = c.v["agl_min"].min(agl);
            *c.v.get_mut("agl_max").unwrap() = c.v["agl_max"].max(agl);
            // Try the ramp panel mid-hover, as the playtest's crewmate would.
            if c.v["tried"] == 0.0 && c.t > 6.0 {
                use_ramp_panel(w);
                c.v.insert("tried", 1.0);
            }
        }
        if c.t < 12.0 {
            return false;
        }
        let r = ramp(w);
        end(w, c, format!("support plane {:.2}..{:.2} m, ramp {:?} at {:.2}", c.v["agl_min"], c.v["agl_max"], r.leaf.motion(), r.leaf.pos()));
        let (n, _) = report(w, c, "low hover");
        check(c, c.v["agl_min"] > 0.15 && c.v["agl_max"] < 0.6, format!("hovered below the old threshold: {:.2}..{:.2} m", c.v["agl_min"], c.v["agl_max"]));
        // One flip allowed: the lock as the ship leaves the ground at the start of the phase.
        check(c, !sup(w).landed() && c.v["new_air"] == 0.0 && n <= 1, format!("hover: never landed in the air (new decision), {n} flips (the lift from the ground)"));
        check(c, r.leaf.is_closed() && r.leaf.pos() == 0.0, format!("hover: ramp panel refused lowering, ramp {:?} at {:.2}", r.leaf.motion(), r.leaf.pos()));
        true
    }));
    // Up to 2 m, then down through 0.6 m to touchdown and rest.
    s.push(Box::new(|w, c| {
        hover_input(w, 2.0);
        c.t > 6.0
    }));
    s.push(Box::new(|w, c| {
        if c.t == 0.0 {
            begin(w, c, "descend through 0.6 m to touchdown");
            mark(w, c);
            c.v.insert("release_gap", f64::NAN);
            c.v.insert("release_t", f64::NAN);
            c.v.insert("contact_t", f64::NAN);
        }
        count_air(w, c);
        let su = sup(w);
        let touching = su.feet.iter().filter(|f| f.contact).count() >= 3;
        if touching && c.v["contact_t"].is_nan() {
            c.v.insert("contact_t", c.t);
        }
        // Down at a gentle rate until the feet touch; then hands off.
        let y = if c.v["contact_t"].is_nan() { (-0.4 * (support_agl(w) + 0.3)).clamp(-0.3, -0.02) } else { 0.0 };
        with_ship(w, |s| s.test_input.thrust = DVec3::new(0.0, y, 0.0));
        if su.landed() && c.v["release_t"].is_nan() {
            c.v.insert("release_t", c.t);
            c.v.insert("release_gap", su.feet.iter().map(|f| f.gap).fold(f64::NEG_INFINITY, f64::max));
        }
        let done = !c.v["release_t"].is_nan() && c.t - c.v["release_t"] > 3.0;
        if !done && c.t < 40.0 {
            return false;
        }
        with_ship(w, |s| s.test_input.thrust = DVec3::ZERO);
        let (n, l) = report(w, c, "descent");
        let (rt, ct, rg) = (c.v["release_t"], c.v["contact_t"], c.v["release_gap"]);
        let tilt = tilt_deg(w);
        end(w, c, format!("contact at {ct:.2} s, release at {rt:.2} s, highest foot gap at release {rg:.3} m, tilt {tilt:.2} deg"));
        check(c, rt >= ct && rt - ct < 2.0 && rg < 0.1 && c.v["new_air"] == 0.0, format!("descent: released {:.2} s after contact, feet within {rg:.3} m", rt - ct));
        check(c, n == 1 && sup(w).landed(), format!("descent: one release, no flicker (new {n} flips, old rule {l})"));
        true
    }));
    // The ramp lowers now, from the same panel.
    s.push(Box::new(|w, c| {
        if c.t == 0.0 {
            use_ramp_panel(w);
        }
        let r = ramp(w);
        if r.leaf.motion() == Motion::Open || c.t > 6.0 {
            check(c, r.leaf.is_open(), format!("landed: panel lowers the ramp ({:?})", r.leaf.motion()));
            return true;
        }
        false
    }));
    s.push(Box::new(|w, c| {
        if c.t == 0.0 {
            use_ramp_panel(w);
        }
        let r = ramp(w);
        if r.leaf.is_closed() || c.t > 6.0 {
            check(c, r.leaf.is_closed(), format!("ramp raised again ({:?})", r.leaf.motion()));
            return true;
        }
        false
    }));
    // Lift-off: the lock comes on the first departing sample.
    s.push(Box::new(|w, c| {
        if c.t == 0.0 {
            begin(w, c, "lift-off");
            mark(w, c);
            c.v.insert("gap_while_landed", 0.0);
        }
        hover_input(w, 3.0);
        let su = sup(w);
        if su.landed() {
            c.v.insert("gap_while_landed", c.v["gap_while_landed"].max(min_gap(&su)));
        }
        if c.t < 4.0 {
            return false;
        }
        let (n, l) = report(w, c, "lift-off");
        let agl = support_agl(w);
        end(w, c, format!("lowest foot gap while still landed {:.3} m, now {agl:.2} m up", c.v["gap_while_landed"]));
        check(c, !su.landed() && n == 1 && c.v["gap_while_landed"] < 0.12, format!("lift-off: locked once ({n} flips, old rule {l}), feet off by at most {:.3} m while still landed ({:?})", c.v["gap_while_landed"], su.support.reason()));
        true
    }));
    // Obstruction: a rock under the keel, feet hanging. Not support.
    s.push(Box::new(|w, c| {
        let f = ship_frame_of(w);
        let p = planet(w);
        let at = f.to_world(DVec3::new(0.0, 0.0, 1.0));
        let up = p.up(at);
        let ground = at - up * p.above_ground(at);
        let rot = f.rot;
        // Top 0.95 m above the ground: the keel (0.55 m above the support plane) rests on it with the
        // support plane 0.4 m up, under the old rule's 0.6 m.
        w.spawn((RigidBody::Static, Collider::cuboid(4.0, 1.15, 4.0), Position(ground + up * 0.375), Rotation(rot.as_quat()), CollisionLayers::new(Layer::World, LayerMask::ALL), Name::new("test:rock")));
        check(c, true, "rock 0.95 m high under the keel (test fixture)".into());
        true
    }));
    s.push(Box::new(|w, c| {
        if c.t == 0.0 {
            begin(w, c, "keel on a rock, feet hanging");
            mark(w, c);
            c.v.insert("grounded", 0.0);
            c.v.insert("landed_ticks", 0.0);
        }
        let y = if c.t < 10.0 { -0.15 } else { 0.0 };
        with_ship(w, |s| s.test_input.thrust = DVec3::new(0.0, y, 0.0));
        count_air(w, c);
        let su = sup(w);
        if with_ship(w, |s| s.grounded) {
            *c.v.get_mut("grounded").unwrap() += 1.0;
        }
        if su.landed() {
            *c.v.get_mut("landed_ticks").unwrap() += 1.0;
        }
        if c.t < 14.0 {
            return false;
        }
        let (n, l) = report(w, c, "keel on a rock");
        let standing = su.feet.iter().filter(|f| f.contact || f.gap < 0.1).count();
        let tilt = tilt_deg(w);
        end(w, c, format!("hull contact ticks {}, feet standing {standing}/4, gaps {:?}, tilt {tilt:.1} deg", c.v["grounded"], su.feet.iter().map(|f| (f.gap * 100.0).round() / 100.0).collect::<Vec<_>>()));
        check(c, standing >= 3 || c.v["landed_ticks"] == 0.0, format!("rock: landed only on three feet (landed ticks {}, standing {standing}, new flips {n}, old rule {l}, old-rule landed with all feet up {} ticks)", c.v["landed_ticks"], c.v["legacy_air"]));
        true
    }));
    s.push(Box::new(move |w, c| {
        let su = sup(w);
        let _ = std::fs::create_dir_all(csv.parent().unwrap());
        let ok = std::fs::write(&csv, su.csv()).is_ok();
        let line = format!("SUPPORT total: flips new {}, old rule {}; trace {} rows, {} transitions -> {}", su.flips, su.legacy_flips, su.rows.len(), su.changes.len(), csv.display());
        println!("{line}");
        c.report.push(line);
        check(c, ok, "trace written".into());
        true
    }));
}

/// Look at a ship-frame point from where the walker stands (heading and pitch).
fn look_at_ship(w: &mut World, p: DVec3) {
    let f = ship_frame_of(w);
    let t = f.to_world(p);
    face_towards(w, t);
    with_player(w, |pl| {
        let eye = pl.world_pos(f) + pl.world_up(f) * crate::walker::EYE_HEIGHT;
        pl.pitch = (t - eye).normalize().dot(pl.world_up(f)).clamp(-1.0, 1.0).asin();
    });
}

/// The ramp leaf's and the controls' transforms stay finite with unit scale (a NaN or a collapsed
/// scale would draw as stretched triangles).
fn leaf_sane(w: &mut World) -> Option<String> {
    let mut q = w.query::<(&Name, &GlobalTransform, &Transform)>();
    for (n, g, t) in q.iter(w) {
        if !n.as_str().starts_with("mech:") {
            continue;
        }
        let (s, r, p) = g.to_scale_rotation_translation();
        if !(p.is_finite() && r.is_finite() && t.translation.is_finite() && (s - Vec3::ONE).abs().max_element() < 1e-3) {
            return Some(format!("{n}: global {p:?} {r:?} scale {s:?}, local {:?}", t.translation));
        }
    }
    None
}

/// Window review (#376): the ramp closing and the lift-off from behind the stern, few shots
/// (lavapipe). Also checks the moving parts' transforms every tick. Ship unparked by test shortcut
/// for the lift-off (nobody seated; `test_input` climbs).
pub(super) fn ramp_shots_steps(s: &mut Vec<Step>, shot: &dyn Fn(&'static str) -> Step) {
    let view = DVec3::new(0.0, 2.6, 14.25);
    s.push(Box::new(move |w, c| {
        let f = ship_frame_of(w);
        place_walker(w, f.to_world(DVec3::new(1.0, 0.0, 26.0)));
        look_at_ship(w, view);
        check(c, true, "walker put 12 m behind the stern (test shortcut)".into());
        let e = w.resource::<Mechanisms>().ramp_outside.unwrap();
        w.write_message(UseRequest(e));
        c.v.insert("bad", 0.0);
        true
    }));
    let watch = move |name: &'static str, done: fn(&Mechanism) -> bool| -> Step {
        Box::new(move |w, c| {
            look_at_ship(w, view);
            if let Some(b) = leaf_sane(w) {
                check(c, false, format!("{name}: {b}"));
                return true;
            }
            let r = ramp(w);
            if done(&r) || c.t > 12.0 {
                check(c, done(&r), format!("{name}: ramp {:?} at {:.2}", r.leaf.motion(), r.leaf.pos()));
                return true;
            }
            false
        })
    };
    s.push(watch("ramp lowered", |r| r.leaf.is_open()));
    s.push(wait(0.5));
    s.push(shot("ramp-open"));
    s.push(wait(0.6));
    s.push(Box::new(|w, _| {
        let e = w.resource::<Mechanisms>().ramp_outside.unwrap();
        w.write_message(UseRequest(e));
        true
    }));
    s.push(watch("closing to 0.6", |r| r.leaf.pos() <= 0.6));
    s.push(shot("ramp-closing-060"));
    s.push(watch("closing to 0.3", |r| r.leaf.pos() <= 0.3));
    s.push(shot("ramp-closing-030"));
    s.push(watch("closing to 0.1", |r| r.leaf.pos() <= 0.1));
    s.push(shot("ramp-closing-010"));
    s.push(watch("closed", |r| r.leaf.is_closed()));
    s.push(shot("ramp-closed"));
    s.push(wait(0.6));
    s.push(shot("ramp-closed-later"));
    s.push(wait(0.6));
    // Lift-off, nobody seated: unparked (test shortcut), the test input climbs.
    s.push(Box::new(|w, _| {
        let e = ship_e(w);
        w.entity_mut(e).insert(RigidBody::Dynamic);
        with_ship(w, |s| {
            s.parked = false;
            s.sc.modes.grav_comp = true;
            s.test_input.thrust = DVec3::new(0.0, 0.5, 0.0);
        });
        true
    }));
    for (t, tag) in [(0.8, "liftoff-08"), (2.0, "liftoff-20")] {
        s.push(Box::new(move |w, c| {
            look_at_ship(w, view);
            if let Some(b) = leaf_sane(w) {
                check(c, false, format!("lift-off: {b}"));
                return true;
            }
            c.t >= t
        }));
        s.push(shot(tag));
    }
    s.push(Box::new(|w, c| {
        let su = sup(w);
        let agl = support_agl(w);
        check(c, !su.landed() && agl > 0.5, format!("lifted off: {agl:.2} m, support {:?}", su.support.reason()));
        with_ship(w, |s| s.test_input.thrust = DVec3::ZERO);
        true
    }));
    // The last picture is written a few slow frames later.
    s.push(wait(3.0));
}
