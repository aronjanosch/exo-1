//! `restraint` (#353): the instrument case and the hardware case in the parked ship's cabin, with the
//! restraint. Measures the fragile impact meter in five situations and checks the restraint's rules.
use super::cargo::{clear_crates, crate_of, crate_world_pos, held, look_at, prompt, walker_in_cabin};
use super::warp::teleport_ship;
use super::*;
use crate::cargo::{cabin_floor_pos, Crate, Crates};
use crate::home_run::cases::{spawn_case, CaseKind, FragileLog, SecureRequest, Secured, ShipRestraint};
use bevy::math::DVec3;
use grab_core::restraint::{Restraint, RestraintState};

fn eb(c: &Ctx, k: &'static str) -> Entity {
    Entity::from_bits(c.v[k] as u64)
}

fn spawn_at(w: &mut World, kind: CaseKind, x: f64, z: f64) -> Entity {
    let ship = ship_e(w);
    let t = w.resource::<Crates>().0.clone();
    let cfg = w.resource::<crate::tuning::Tuning>().grab;
    let pos = cabin_floor_pos(&t, "small", x, z);
    let e = {
        let mut cmds = w.commands();
        spawn_case(&mut cmds, &t, &cfg, kind, Some(ship), pos, DVec3::NEG_Z)
    };
    w.flush();
    e
}

/// Puts a case back on the cabin floor at rest-able height, full condition (scenario shortcut).
fn reset_case(w: &mut World, e: Entity, x: f64, z: f64) {
    let ship = ship_e(w);
    let t = w.resource::<Crates>().0.clone();
    let pos = cabin_floor_pos(&t, "small", x, z);
    let mut c = w.get_mut::<Crate>(e).unwrap();
    c.ship = Some(ship);
    c.planet = None;
    c.locked = false;
    c.condition = 1.0;
    c.body.pos = pos;
    c.body.vel = DVec3::ZERO;
    c.body.forward = DVec3::NEG_Z;
    c.body.up = DVec3::Y;
    c.body.grounded = false;
    c.body.wake();
}

fn mark(w: &World) -> usize {
    w.resource::<FragileLog>().samples.len()
}

/// Peak impact speed, loss by the meter, and the loss the old generic rule would have taken,
/// for case `e` in log samples `from..`.
fn window(w: &World, e: Entity, from: usize) -> (f64, f64, f64) {
    let cfg = &w.resource::<crate::tuning::Tuning>().grab;
    w.resource::<FragileLog>().samples[from..].iter().filter(|s| s.e == e).fold((0.0, 0.0, 0.0), |(p, l, o), s| (f64::max(p, s.speed), l + s.loss, o + grab_core::impact_loss(cfg, s.speed)))
}

fn cond(w: &World, e: Entity) -> f64 {
    crate_of(w, e).map_or(f64::NAN, |c| c.condition)
}

fn at_rest(w: &World, e: Entity) -> bool {
    crate_of(w, e).is_some_and(|c| c.body.asleep || c.locked)
}

fn row(w: &World, c: &mut Ctx, phase: &str, case: &str, e: Entity, from: usize) {
    let (peak, loss, old) = window(w, e, from);
    let line = format!("TRACE {phase:<34} {case:<10} peak {peak:5.2} m/s | old rule -{old:.3} | meter -{loss:.3} | condition {:.3}", cond(w, e));
    println!("{line}");
    c.report.push(line);
}

fn restraint_state(w: &mut World) -> RestraintState {
    w.query::<&ShipRestraint>().iter(w).next().map(|r| r.state).unwrap()
}

fn request(w: &mut World, r: SecureRequest) {
    w.resource_mut::<Messages<SecureRequest>>().write(r);
}

fn crate_count(w: &mut World) -> usize {
    w.query::<&Crate>().iter(w).count()
}

pub fn restraint_steps(s: &mut Vec<Step>) {
    let def = Restraint::KACKFASS_1;
    // Setup: both cases on the floor, off the restraint's reach.
    s.push(Box::new(|w, c| {
        clear_crates(w);
        w.insert_resource(FragileLog::default());
        let i = spawn_at(w, CaseKind::Instrument, 1.2, 1.5);
        let h = spawn_at(w, CaseKind::Hardware, 1.2, -1.5);
        c.v.insert("i", i.to_bits() as f64);
        c.v.insert("h", h.to_bits() as f64);
        let ok = crate_of(w, i).is_some_and(|c| c.body.half == DVec3::splat(0.25) && c.body.mass == 15.0);
        check(c, ok, "restraint: a case is a 0.5 m, 15 kg crate".into());
        walker_in_cabin(w, DVec3::new(1.2, 0.32, 0.0));
        let at = crate_world_pos(w, i);
        look_at(w, at);
        begin(w, c, "restraint (a): set-down from carry");
        true
    }));
    s.push(wait(0.5));
    s.push(Box::new(|w, c| {
        c.v.insert("mark", mark(w) as f64);
        tap(w, KeyCode::KeyF);
        true
    }));
    s.push(Box::new(|w, c| {
        // Poll for the hold, then look down slowly (0.8 rad/s) so the case comes low to the floor.
        if held(w) != Some(eb(c, "i")) {
            return c.t > 3.0;
        }
        let dt = c.dt;
        with_player(w, |p| p.pitch = (p.pitch - 0.8 * dt).max(-1.45));
        with_player(w, |p| p.pitch <= -1.45)
    }));
    s.push(wait(1.0));
    s.push(Box::new(|w, c| {
        check(c, held(w) == Some(eb(c, "i")), "restraint (a): the walker carries the instrument case".into());
        tap(w, KeyCode::KeyF);
        true
    }));
    s.push(Box::new(|w, c| c.t > 0.3 && at_rest(w, eb(c, "i")) || c.t > 4.0));
    s.push(Box::new(|w, c| {
        let (e, from) = (eb(c, "i"), c.v["mark"] as usize);
        row(w, c, "(a) set-down from carry, looking down", "instrument", e, from);
        let (peak, loss, _) = window(w, e, from);
        // Even looking straight down the held case lets go about 0.5 m above the floor: the meter
        // counts that as one hit, never more than the per-hit cap. TODO(initiator): whether a set-down
        // from carry should be free (raise `fragile.safe_mps` to about 3.2) or cost this much.
        let cap = w.resource::<crate::tuning::Tuning>().grab.fragile.max_loss_per_hit;
        let hits = w.resource::<FragileLog>().samples[from..].iter().filter(|s| s.loss > 0.0).count();
        check(c, hits <= 1 && loss <= cap + 1e-9 && (cond(w, e) - (1.0 - loss)).abs() < 1e-9, format!("restraint (a): a set-down from carry is one hit at most (peak {peak:.2} m/s, loss {loss:.3})"));
        end(w, c, "done".into());
        // (b) a 1 m drop.
        reset_case(w, e, 1.2, 1.5);
        w.get_mut::<Crate>(e).unwrap().body.pos.y += 1.0;
        c.v.insert("mark", mark(w) as f64);
        begin(w, c, "restraint (b): 1 m drop");
        true
    }));
    s.push(Box::new(|w, c| (c.t > 0.5 && at_rest(w, eb(c, "i"))) || c.t > 4.0));
    s.push(Box::new(|w, c| {
        let (e, from) = (eb(c, "i"), c.v["mark"] as usize);
        row(w, c, "(b) 1 m drop", "instrument", e, from);
        let (peak, loss, _) = window(w, e, from);
        check(c, peak > 1.5 && loss > 0.0 && loss <= 0.4 + 1e-9 && cond(w, e) < 1.0 && cond(w, e) >= 0.0, format!("restraint (b): a 1 m drop costs some, finite condition (peak {peak:.2} m/s, loss {loss:.3})"));
        end(w, c, "done".into());
        true
    }));
    // (c) carry across the ramp.
    s.push(Box::new(|w, c| {
        let e = eb(c, "i");
        reset_case(w, e, 1.2, 2.0);
        walker_in_cabin(w, DVec3::new(1.2, 0.32, 1.0));
        let f = ship_frame_of(w);
        look_at(w, f.to_world(DVec3::new(1.2, 0.3, 8.0)));
        c.v.insert("mark", mark(w) as f64);
        begin(w, c, "restraint (c): carry across the ramp");
        true
    }));
    s.push(wait(0.6));
    s.push(Box::new(|w, _| {
        let f = ship_frame_of(w);
        look_at(w, f.to_world(DVec3::new(1.2, 0.3, 2.0)));
        true
    }));
    s.push(wait(0.2));
    s.push(Box::new(|w, _| {
        tap(w, KeyCode::KeyF);
        true
    }));
    s.push(Box::new(|w, c| held(w) == Some(eb(c, "i")) && c.t > 1.0 || c.t > 3.0));
    s.push(Box::new(|w, c| {
        check(c, held(w) == Some(eb(c, "i")), "restraint (c): carrying the instrument case".into());
        let f = ship_frame_of(w);
        look_at(w, f.to_world(DVec3::new(1.2, 0.5, 12.0)));
        with_player(w, |p| p.pitch = 0.0);
        keys(w, &[KeyCode::KeyW], true);
        true
    }));
    s.push(Box::new(|w, c| {
        let z = {
            let f = ship_frame_of(w);
            let p = player_world(w);
            f.to_local(p).z
        };
        if z > 7.0 || c.t > 14.0 {
            keys(w, &[KeyCode::KeyW], false);
            let e = eb(c, "i");
            let still = held(w) == Some(e);
            let (from, cond_now) = (c.v["mark"] as usize, cond(w, e));
            row(w, c, "(c) carry across the ramp", "instrument", e, from);
            check(c, cond_now.is_finite() && cond_now >= 0.0, format!("restraint (c): carry across the ramp, condition finite ({cond_now:.3}), still held {still}, walker z {z:.1}"));
            if still {
                tap(w, KeyCode::KeyF);
            }
            return true;
        }
        false
    }));
    s.push(wait(0.6));
    s.push(Box::new(|w, c| {
        end(w, c, "done".into());
        // Back into the cabin for the flight.
        for k in ["i", "h"] {
            let e = eb(c, k);
            let (x, z) = if k == "i" { (-0.6, 1.0) } else { (1.7, 2.0) };
            reset_case(w, e, x, z);
        }
        walker_in_cabin(w, DVec3::new(0.0, 0.32, 1.0));
        begin(w, c, "restraint: secure while held");
        true
    }));
    s.push(wait(0.5));
    s.push(Box::new(|w, c| {
        let at = crate_world_pos(w, eb(c, "i"));
        look_at(w, at);
        true
    }));
    s.push(wait(0.2));
    s.push(Box::new(|w, _| {
        tap(w, KeyCode::KeyF);
        true
    }));
    s.push(Box::new(|w, c| held(w) == Some(eb(c, "i")) && c.t > 0.8 || c.t > 3.0));
    s.push(Box::new(|w, c| {
        let (e, ship) = (eb(c, "i"), ship_e(w));
        let p = prompt(w);
        c.v.insert("n_crates", crate_count(w) as f64);
        check(c, held(w) == Some(e) && p.contains("secure"), format!("restraint: holding the case next to the free restraint offers to secure it: \"{p}\""));
        let _ = ship;
        tap(w, KeyCode::KeyF);
        true
    }));
    s.push(Box::new(|w, c| (restraint_state(w) != RestraintState::Empty && c.t > 0.2) || c.t > 3.0));
    s.push(wait(0.3));
    s.push(Box::new(move |w, c| {
        let e = eb(c, "i");
        let cr = crate_of(w, e).unwrap();
        let (cpos, exact) = (cr.body.pos, cr.body.pos == def.pose && cr.body.vel == DVec3::ZERO && cr.locked);
        check(c, restraint_state(w) == RestraintState::Secured(e.to_bits()), "restraint: F secured the case (state holds its key)".into());
        check(c, held(w).is_none(), "restraint: securing a held case ends the hold".into());
        check(c, exact && w.get::<Secured>(e).is_some(), format!("restraint: the case sits exactly in the restraint pose {cpos:?}"));
        // The secured case cannot be grabbed: aim at it, the offer is a release, F does not hold it.
        let at = crate_world_pos(w, e);
        look_at(w, at);
        true
    }));
    s.push(wait(0.3));
    s.push(Box::new(|w, c| {
        let p = prompt(w);
        check(c, p.contains("release"), format!("restraint: aimed at the secured case F offers a release: \"{p}\""));
        // Second case into the occupied restraint: refused.
        let h = eb(c, "h");
        reset_case(w, h, -0.6, 1.0);
        true
    }));
    s.push(wait(0.5));
    s.push(Box::new(|w, c| {
        let at = crate_world_pos(w, eb(c, "h"));
        look_at(w, at);
        true
    }));
    s.push(wait(0.2));
    s.push(Box::new(|w, _| {
        tap(w, KeyCode::KeyF);
        true
    }));
    s.push(Box::new(|w, c| held(w) == Some(eb(c, "h")) && c.t > 0.8 || c.t > 3.0));
    s.push(Box::new(|w, c| {
        let h = eb(c, "h");
        let p = w.resource::<crate::interact::Interaction>().view.note.clone();
        check(c, held(w) == Some(h) && p.contains("Restraint taken"), format!("restraint: the occupied restraint shows why: \"{p}\""));
        request(w, SecureRequest::Secure(h));
        true
    }));
    s.push(wait(0.3));
    s.push(Box::new(|w, c| {
        let (i, h) = (eb(c, "i"), eb(c, "h"));
        check(c, restraint_state(w) == RestraintState::Secured(i.to_bits()) && w.get::<Secured>(h).is_none() && held(w) == Some(h), "restraint: a second case into the occupied restraint is refused, the first stays, the hold stays".into());
        tap(w, KeyCode::KeyF);
        true
    }));
    s.push(wait(0.5));
    s.push(Box::new(|w, c| {
        end(w, c, "done".into());
        // The flight: instrument 2 loose, the hardware case loose, the first instrument secured.
        let h = eb(c, "h");
        reset_case(w, h, 1.7, 2.0);
        let i2 = spawn_at(w, CaseKind::Instrument, 1.7, 0.0);
        c.v.insert("i2", i2.to_bits() as f64);
        let i1 = eb(c, "i");
        let n = crate_count(w);
        check(c, n == 3, format!("restraint: three crates for the flight ({n})"));
        let _ = i1;
        c.v.insert("mark", mark(w) as f64);
        true
    }));
    s.push(Box::new(|w, _| {
        put_at_seat(w);
        true
    }));
    s.extend(sit());
    s.push(hold_until("restraint: take off and fly 20 s", &[KeyCode::Space, KeyCode::ShiftLeft], 20.0, |_| false));
    s.push(hold_until("restraint: firm brake", &[KeyCode::KeyX], 20.0, |w| ship_vel(w).length() < 0.5));
    s.push(Box::new(|w, c| {
        // A rough landing: a level ship over the ground, 10 m/s forward and 6 m/s down, no thrust.
        if c.t == 0.0 {
            begin(w, c, "restraint: rough landing");
            let pos = ship_frame_of(w).origin;
            let pl = planet(w);
            let up = pl.up(pos);
            let rot = crate::ship::basis_for_up(up);
            teleport_ship(w, pl.centre + up * (pl.surface(up) + 12.0), rot);
            let fwd = rot * DVec3::NEG_Z;
            let e = ship_e(w);
            w.get_mut::<avian3d::prelude::LinearVelocity>(e).unwrap().0 = fwd * 10.0 - up * 6.0;
            with_ship(w, |s| s.sc.modes.grav_comp = false);
            c.v.insert("touched", 0.0);
        }
        if with_ship(w, |s| s.grounded) {
            c.v.insert("touched", 1.0);
        }
        (c.v["touched"] > 0.0 && ship_vel(w).length() < 0.05 && c.t > 1.0) || c.t > 25.0
    }));
    s.push(wait(1.5));
    s.push(Box::new(move |w, c| {
        let (i1, i2, h) = (eb(c, "i"), eb(c, "i2"), eb(c, "h"));
        let from = c.v["mark"] as usize;
        let landed = with_ship(w, |s| s.grounded);
        row(w, c, "(d) flight + rough landing, loose", "instrument", i2, from);
        row(w, c, "(e) same flight, secured", "instrument", i1, from);
        let h_line = format!("TRACE {:<34} {:<10} condition {:.3}", "(d) same flight, standard case", "bolts", cond(w, h));
        println!("{h_line}");
        c.report.push(h_line);
        end(w, c, format!("landed {landed}"));
        let cr = crate_of(w, i1).unwrap();
        check(c, cr.body.pos == def.pose && cr.locked && w.get::<Secured>(i1).is_some() && cond(w, i1) == 1.0, format!("restraint (e): the secured case kept its exact pose and full condition through take-off, flight and a rough landing ({:?})", cr.body.pos));
        let safe = w.resource::<crate::tuning::Tuning>().grab.fragile.safe_mps;
        let log = &w.resource::<FragileLog>().samples[from..];
        let sum: f64 = log.iter().filter(|s| s.e == i2).map(|s| s.loss).sum();
        let phantom = log.iter().any(|s| s.loss > 0.0 && s.speed <= safe);
        let c2 = cond(w, i2);
        check(c, c2.is_finite() && (c2 - (1.0 - sum).max(0.0)).abs() < 1e-9 && !phantom, format!("restraint (d): the loose instrument lost {sum:.3} (condition {c2:.3}), only on impacts above {safe} m/s"));
        check(c, cond(w, h) == 1.0, "restraint (d): the standard case keeps condition 1.0".into());
        let finite = w.query::<&Crate>().iter(w).all(|c| c.body.pos.is_finite() && c.body.vel.is_finite() && c.condition.is_finite());
        check(c, finite, "restraint: no NaN in any case".into());
        // Release from too far: refused.
        with_player(w, |p| p.seated = false);
        with_ship(w, |s| s.piloted = false);
        walker_in_cabin(w, DVec3::new(1.5, 0.32, 2.5));
        request(w, SecureRequest::Release(i1));
        true
    }));
    s.push(wait(0.3));
    s.push(Box::new(move |w, c| {
        let i1 = eb(c, "i");
        check(c, restraint_state(w) == RestraintState::Secured(i1.to_bits()), "restraint: a release from too far is refused".into());
        begin(w, c, "restraint: release");
        walker_in_cabin(w, DVec3::new(-0.5, 0.32, 0.5));
        let f = ship_frame_of(w);
        look_at(w, f.to_world(def.pose));
        true
    }));
    s.push(wait(0.3));
    s.push(Box::new(|w, c| {
        let p = prompt(w);
        check(c, p.contains("release"), format!("restraint: next to it, F offers the release: \"{p}\""));
        c.v.insert("n_crates", crate_count(w) as f64);
        tap(w, KeyCode::KeyF);
        true
    }));
    s.push(Box::new(|w, c| (restraint_state(w) == RestraintState::Empty && c.t > 0.1) || c.t > 2.0));
    s.push(wait(1.0));
    s.push(Box::new(move |w, c| {
        let i1 = eb(c, "i");
        let n = crate_count(w) as f64;
        let cr = crate_of(w, i1);
        let ok = cr.is_some_and(|c| c.body.vel.length() < 1e-9 && !c.locked && c.ship.is_some() && c.body.pos.distance(def.pose) < 0.01);
        check(c, restraint_state(w) == RestraintState::Empty && w.get::<Secured>(i1).is_none(), "restraint: F released the case".into());
        check(c, ok, "restraint: the released case rests in the cabin with zero cabin-relative velocity".into());
        check(c, n == c.v["n_crates"] && w.get::<crate::home_run::cases::CaseLook>(i1).is_some(), format!("restraint: same entity, no duplicates after release ({n} crates)"));
        end(w, c, "done".into());
        true
    }));
}
