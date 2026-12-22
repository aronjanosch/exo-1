//! `starter_ship_cargo` (#371, #382): one case the whole way. Pick up the small case on the apron, carry
//! it up the ramp, up the stair and back down, set it down on the fore rail spot and secure it there
//! (F at the case), load the medium case as the loose control (set down in the occupied fore spot:
//! refused, it stays loose and available), fly (lift-off, run and hard brake both ways, roll),
//! measure both cases' displacement against the deck, land, release (and once more: a duplicate
//! release), carry it out onto the ground, carry it back in and secure it again; then the medium
//! case goes onto the aft spot, so both are secured at the same time.
//!
//! Every action goes through `Controls` (keys held, F taps, the view turned at a target) unless a
//! line says "direct": then the step writes a message or state itself, and the report says so.
//! A per-tick tracker follows the small case: same entity, finite pose and condition, no second
//! crate, no jump between ticks beyond what its velocity explains (securing squares it up on its
//! rail spot by up to 0.15 m on purpose; that tick is not counted), and which frame it is in.
use super::cargo::{held, look_at};
use super::starter_ship::{anchor, feet_local};
use super::*;
use crate::cargo::Crate;
use crate::restraint::{SecureRequest, Secured, SecuredAt, ShipRails};
use crate::starter_ship::cargo::TrialCase;
use crate::starter_ship::StarterShip;
use grab_core::rails::SpotState;

fn case_e(w: &mut World, name: &str) -> Option<Entity> {
    w.query::<(Entity, &TrialCase)>().iter(w).find(|(_, t)| t.0 == name).map(|(e, _)| e)
}

fn eb(c: &Ctx, k: &'static str) -> Entity {
    Entity::from_bits(c.v[k] as u64)
}

fn cargo_count(w: &mut World) -> usize {
    w.query::<&Crate>().iter(w).filter(|c| !c.item).count()
}

fn spots(w: &mut World) -> Vec<SpotState> {
    w.query::<&ShipRails>().iter(w).next().map(|r| r.bay.state.clone()).expect("the trial ship has deck rails")
}

fn spot_id(w: &World, e: Entity) -> Option<String> {
    w.get::<SecuredAt>(e).map(|s| s.id.clone())
}

fn secured(w: &World, e: Entity) -> bool {
    w.get::<Secured>(e).is_some()
}

/// World pose and velocity of a crate.
fn crate_state(w: &mut World, e: Entity) -> Option<(DVec3, DVec3, bool)> {
    let (f, v) = (ship_frame_of(w), ship_vel(w));
    let c = w.get::<Crate>(e)?;
    Some(match c.ship {
        Some(_) => (f.to_world(c.body.pos), v + f.rot * c.body.vel, true),
        None => (c.body.pos, c.body.vel, false),
    })
}

/// Ship-local position of a crate in the cabin (deck-relative), None outside.
fn deck_pos(w: &World, e: Entity) -> Option<DVec3> {
    w.get::<Crate>(e).filter(|c| c.ship.is_some()).map(|c| c.body.pos)
}

/// The per-tick tracker of the small case (see the module comment). `c.v["snap"]` set: this tick may
/// square it up on a rail spot (secure moves it up to 0.15 m on purpose).
fn track(w: &mut World, c: &mut Ctx) {
    let Some(&bits) = c.v.get("small") else { return };
    let e = Entity::from_bits(bits as u64);
    let n = cargo_count(w) as f64;
    c.v.insert("max_count", c.v.get("max_count").copied().unwrap_or(0.0).max(n));
    let Some((pos, vel, inside)) = crate_state(w, e) else {
        c.v.insert("lost", 1.0);
        return;
    };
    let cond = w.get::<Crate>(e).unwrap().condition;
    if !pos.is_finite() || !vel.is_finite() || !cond.is_finite() {
        c.v.insert("nan", 1.0);
    }
    let was_in = c.v.get("inside").copied().unwrap_or(0.0) == 1.0;
    // In the cabin both ticks: against the deck (a ship that changes speed sharply would show as a
    // jump in the world); across a hand-over or outside: in the world.
    let local = w.get::<Crate>(e).filter(|c| c.ship.is_some()).map(|c| (c.body.pos, c.body.vel));
    let prev = if inside && was_in { (c.p.get("small_lprev"), c.p.get("small_lvel")) } else { (c.p.get("small_prev"), c.p.get("small_vel")) };
    let now = if inside && was_in { local.unwrap().0 } else { pos };
    if let (Some(&p0), Some(&v0)) = prev {
        let jump = now.distance(p0 + v0 * c.dt);
        if c.v.get("snap").copied().unwrap_or(0.0) == 0.0 {
            if jump > 0.1 {
                println!("JUMP small case {:.0} mm in '{}' (inside {inside}, was {was_in})", jump * 1e3, c.phase);
            }
            c.v.insert("max_jump", c.v.get("max_jump").copied().unwrap_or(0.0).max(jump));
        }
    }
    let was_inside = c.v.get("inside").copied().unwrap_or(0.0) == 1.0;
    if inside != was_inside && c.ticks > 0 {
        *c.v.entry(if inside { "boardings" } else { "exits" }).or_insert(0.0) += 1.0;
    }
    // Close trace while the case goes down or up the ramp.
    if (c.phase.starts_with("unload") || c.phase.starts_with("reload")) && c.ticks % 15 == 0 {
        let (lp, in_ship) = w.get::<Crate>(e).map(|c| (c.body.pos, c.ship.is_some())).unwrap();
        let b = w.get::<crate::avian_crates::AvianCrate>(e).is_some();
        let feet = feet_local(w);
        let br = w.resource::<crate::grab::Grab>().breaks;
        let sv = ship_vel(w);
        let acc = c.p.get("trace_sv").map_or(0.0, |v| (sv - *v).length() / c.dt);
        c.p.insert("trace_sv", sv);
        let gr = with_ship(w, |s| s.grounded);
        let k = w.get::<Crate>(e).unwrap();
        let diag = format!("asleep {} grounded {} contact {} locked {} g {:.2} secured {} vel {:.3}", k.body.asleep, k.body.grounded, k.body.contact, k.locked, k.g, secured(w, e), k.body.vel.length());
        println!("CARRY {} t{} case ship {} local? ({:.2},{:.2},{:.2}) avian {b} held {} breaks {br} ship accel {acc:.2} grounded {gr} feet ({:.2},{:.2},{:.2}) {diag}", c.phase, c.ticks, in_ship, lp.x, lp.y, lp.z, held(w) == Some(e), feet.x, feet.y, feet.z);
    }
    c.v.insert("inside", inside as u8 as f64);
    if let Some((lp, lv)) = local {
        c.p.insert("small_lprev", lp);
        c.p.insert("small_lvel", lv);
    }
    c.p.insert("small_prev", pos);
    c.p.insert("small_vel", vel);
}

/// Wraps a step so the tracker runs on each of its ticks.
fn t(mut s: Step) -> Step {
    Box::new(move |w, c| {
        track(w, c);
        s(w, c)
    })
}

/// Walk (W held, view at the target, level) until the feet are within `radius` (horizontal, ship
/// space) of the target or `limit` s pass. No teleport on a time-out: the check fails and the run
/// goes on from where the walker is.
fn walk_to(name: &'static str, target: impl Fn(&World) -> DVec3 + Send + Sync + 'static, radius: f64, limit: f64) -> Step {
    t(Box::new(move |w, c| {
        let tg = target(w);
        let f = ship_frame_of(w);
        if c.t == 0.0 {
            begin(w, c, name);
        }
        let head = super::starter_ship::round_the_shaft(w, tg);
        face_towards(w, f.to_world(head + DVec3::Y * 1.0));
        keys(w, &[KeyCode::KeyW], true);
        let p = feet_local(w);
        let d = DVec2::new(p.x - tg.x, p.z - tg.z).length();
        if d < radius || c.t >= limit {
            keys(w, &[KeyCode::KeyW], false);
            let carrying = held(w).is_some();
            end(w, c, format!("{:.1} s, feet ({:.2}, {:.2}, {:.2}) ship, {d:.2} m from target, carrying {carrying}", c.t, p.x, p.y, p.z));
            check(c, d < radius, format!("{name}: reached on foot"));
            return true;
        }
        false
    }))
}

fn wait_t(sec: f64) -> Step {
    t(wait(sec))
}

fn step(f: impl FnMut(&mut World, &mut Ctx) -> bool + Send + Sync + 'static) -> Step {
    t(Box::new(f))
}

/// Looks at case `k` and taps F; polls until `done` holds (or 3 s), then checks it. `snap` lets
/// the tracker skip the tick that squares the case up on a rail spot.
fn f_on(k: &'static str, what: &'static str, snap: bool, done: fn(&World, Entity) -> bool) -> Vec<Step> {
    vec![
        step(move |w, c| {
            let e = eb(c, k);
            if let Some((p, ..)) = crate_state(w, e) {
                look_at(w, p);
            }
            c.v.insert("snap", snap as u8 as f64);
            true
        }),
        wait_t(0.15),
        step(move |w, c| {
            let p = prompt(w);
            c.report.push(format!("{what}: prompt before F \"{p}\""));
            println!("{what}: prompt before F \"{p}\"");
            tap(w, KeyCode::KeyF);
            true
        }),
        step(move |w, c| {
            let e = eb(c, k);
            let ok = done(w, e);
            if ok || c.t > 3.0 {
                // Acknowledgement: the state change, from the F tap (scripted).
                check(c, ok, format!("{what} (acknowledged after {:.2} s)", c.t));
                c.v.insert("snap", 0.0);
                return true;
            }
            false
        }),
    ]
}

fn is_held(w: &World, e: Entity) -> bool {
    held(w) == Some(e)
}

fn ramp_foot(w: &World) -> DVec3 {
    let h = w.resource::<StarterShip>().geo.anchor("ramp_hinge");
    h.at + h.forward * (h.size.y + 0.8) - DVec3::Y * h.at.y
}

fn ramp_out(w: &World) -> DVec3 {
    let h = w.resource::<StarterShip>().geo.anchor("ramp_hinge");
    h.at + h.forward * (h.size.y + 4.0) - DVec3::Y * h.at.y
}

/// Floor point at the middle of rail spot `id`.
fn rail_spot(w: &mut World, id: &str) -> DVec3 {
    w.query::<&ShipRails>().iter(w).next().and_then(|r| r.bay.spots.iter().find(|s| s.id == id).map(|s| s.floor())).expect("rail spot")
}

/// Where the walker stands to set a case down on spot `id`: just inside its inboard edge, `dz`
/// along the rail from its middle.
fn approach(id: &'static str, dz: f64) -> impl Fn(&World) -> DVec3 + Send + Sync + 'static {
    move |w| {
        let r = w.entity(w.resource::<StarterShip>().ship.unwrap()).get::<ShipRails>().unwrap();
        let s = r.bay.spots.iter().find(|s| s.id == id).unwrap();
        // Inside the footprint's inboard edge: a set-down case lands about 0.4 m ahead of the feet.
        s.floor() + DVec3::new(s.half[0] - 0.1, 0.0, dz)
    }
}

/// Look at the deck point `dz` along spot `id` from its middle, `up` above the floor, then F (set
/// down the held case); polls until the case rests.
fn set_down_on(id: &'static str, dz: f64, k: &'static str, what: &'static str) -> Vec<Step> {
    vec![
        step(move |w, _| {
            let at = rail_spot(w, id) + DVec3::new(0.0, 0.35, dz);
            let f = ship_frame_of(w);
            look_at(w, f.to_world(at));
            true
        }),
        wait_t(0.4),
        step(|w, _| {
            tap(w, KeyCode::KeyF);
            true
        }),
        step(move |w, c| {
            let e = eb(c, k);
            let rest = w.get::<Crate>(e).is_some_and(|c| c.body.asleep && c.ship.is_some());
            if rest && c.t > 0.5 || c.t > 5.0 {
                let p = deck_pos(w, e).unwrap_or(DVec3::NAN);
                let inside = w.query::<&ShipRails>().iter(w).next().is_some_and(|r| r.bay.spots.iter().any(|s| s.id == id && s.contains(p)));
                check(c, rest && held(w).is_none() && inside, format!("{what}: set down at rest inside spot {id} at ({:.2}, {:.2}, {:.2})", p.x, p.y, p.z));
                return true;
            }
            false
        }),
    ]
}

fn ship_agl(w: &mut World) -> f64 {
    let o = ship_frame_of(w).origin;
    planet(w).above_ground(o)
}

/// A flight manoeuvre: holds `ks` until `done` or `secs`, then keeps measuring `settle` s with
/// nothing held. Records each case's largest displacement against the deck from its start and the
/// ship's peak acceleration (from its velocity, per tick).
fn manoeuvre(name: &'static str, ks: &'static [KeyCode], secs: f64, settle: f64, done: fn(&mut World) -> bool) -> Step {
    step(move |w, c| {
        let (s, m) = (eb(c, "small"), eb(c, "medium"));
        if c.t == 0.0 {
            begin(w, c, name);
            keys(w, ks, true);
            for (k, e) in [("m_s0", s), ("m_m0", m)] {
                c.p.insert(k, deck_pos(w, e).unwrap_or(DVec3::NAN));
            }
            c.p.insert("m_v", ship_vel(w));
            c.v.insert("m_ds", 0.0);
            c.v.insert("m_dm", 0.0);
            c.v.insert("m_acc", 0.0);
            c.v.insert("m_release", f64::INFINITY);
        }
        let v = ship_vel(w);
        if c.t > 0.0 {
            let a = (v - c.p["m_v"]).length() / c.dt;
            c.v.insert("m_acc", c.v["m_acc"].max(a));
        }
        c.p.insert("m_v", v);
        for (k0, kd, e) in [("m_s0", "m_ds", s), ("m_m0", "m_dm", m)] {
            let d = deck_pos(w, e).map_or(f64::INFINITY, |p| p.distance(c.p[k0]));
            c.v.insert(kd, c.v[kd].max(d));
        }
        if c.v["m_release"].is_infinite() && (done(w) || c.t >= secs) {
            keys(w, ks, false);
            c.v.insert("m_release", c.t);
        }
        if c.t >= c.v["m_release"] + settle {
            let (ds, dm, acc) = (c.v["m_ds"], c.v["m_dm"], c.v["m_acc"]);
            let (agl, sp) = (ship_agl(w), ship_vel(w).length());
            let line = format!("TRACE manoeuvre {name:<28} keys {:.1} s | peak ship accel {acc:6.2} m/s2 | secured case {:7.1} mm | loose control {:7.1} mm against the deck | ship {agl:.1} m above ground, {sp:.1} m/s", c.v["m_release"], ds * 1e3, dm * 1e3);
            println!("{line}");
            c.report.push(line);
            end(w, c, format!("secured {:.1} mm, loose {:.1} mm", ds * 1e3, dm * 1e3));
            check(c, ds < 0.002, format!("{name}: the secured case stays put against the deck ({:.2} mm)", ds * 1e3));
            check(c, dm.is_finite(), format!("{name}: the loose control stays in the cabin"));
            let m = c.v.get("loose_moved_max").copied().unwrap_or(0.0).max(dm);
            c.v.insert("loose_moved_max", m);
            return true;
        }
        false
    })
}

fn speed_below(w: &mut World) -> bool {
    ship_vel(w).length() < 0.5
}

fn never(_: &mut World) -> bool {
    false
}

/// Through the bay to the helm, from wherever on the lower deck.
fn to_helm(s: &mut Vec<Step>, tag: &'static str) {
    let _ = tag;
    s.push(walk_to("to the stair foot", |w| anchor(w, "stair_foot"), 0.5, 20.0));
    s.push(walk_to("up the stair", |w| anchor(w, "stair_top"), 0.5, 15.0));
    s.push(walk_to("to the helm", |w| anchor(w, "seat_stand"), 0.4, 25.0));
}

/// Window runs: a screenshot (PNG in `dir`), nothing headless. The picture is taken at the next
/// rendered frame, and a slow (software) frame runs many fixed ticks, so the step then holds the
/// scene still (the walker does nothing) for 2 s of simulation.
fn snap(dir: &std::path::Path, windowed: bool, tag: &'static str) -> Step {
    let dir = dir.to_path_buf();
    step(move |w, c| {
        if c.t == 0.0 {
            shot(w, c, &dir, windowed, tag);
        }
        !windowed || c.t >= 2.0
    })
}

pub fn steps(s: &mut Vec<Step>, dir: &std::path::Path, windowed: bool) {
    // Window runs give the renderer a moment after each view change before the picture.
    let pause = if windowed { 1.5 } else { 0.0 };
    // --- Setup: the two apron cases and the deck rails.
    s.push(Box::new(|w, c| {
        let (sm, md) = (case_e(w, "case_small"), case_e(w, "case_medium"));
        let ok = sm.is_some() && md.is_some();
        check(c, ok, "setup: the small and the medium case stand on the apron as cases".into());
        let (Some(sm), Some(md)) = (sm, md) else { return true };
        c.v.insert("small", sm.to_bits() as f64);
        c.v.insert("medium", md.to_bits() as f64);
        let n_spots = w.query::<&ShipRails>().iter(w).next().map_or(0, |r| r.bay.spots.len());
        let n = cargo_count(w);
        let outside = [sm, md].iter().all(|e| w.get::<Crate>(*e).is_some_and(|c| c.ship.is_none()));
        check(c, n_spots == 2 && n == 2 && outside, format!("setup: deck rails with {n_spots} spots, {n} crates, both outside {outside}"));
        c.v.insert("cond0", w.get::<Crate>(sm).unwrap().condition);
        true
    }));
    // A ramp control, if the mechanism lane's ramp is there: lower it first (direct: the use message).
    s.push(step(|w, c| {
        if c.t == 0.0 {
            let ramp = w.query::<(Entity, &crate::interact::Usable)>().iter(w).find(|(_, u)| u.name.to_lowercase().contains("ramp")).map(|(e, u)| (e, u.verb.clone()));
            match ramp {
                Some((e, verb)) if verb.to_lowercase().contains("lower") => {
                    w.resource_mut::<Messages<crate::interact::UseRequest>>().write(crate::interact::UseRequest(e));
                    c.report.push("ramp: a ramp control exists; lowered it (direct UseRequest)".into());
                    c.v.insert("ramp_e", e.to_bits() as f64);
                }
                Some((_, verb)) => c.report.push(format!("ramp: a ramp control exists, verb \"{verb}\": left as it is")),
                None => c.report.push("ramp: no ramp control (static proxy ramp)".into()),
            }
        }
        // Poll until the control no longer offers "Lower" (or 15 s).
        let Some(&bits) = c.v.get("ramp_e") else { return true };
        let down = w.get::<crate::interact::Usable>(Entity::from_bits(bits as u64)).is_none_or(|u| !u.verb.to_lowercase().contains("lower"));
        down && c.t > 0.5 || c.t > 15.0
    }));

    // --- Pick up the small case on the apron (F).
    s.push(walk_to("apron: to the small case", |w| anchor(w, "case_small") + DVec3::Z * 1.3, 0.4, 20.0));
    s.extend(f_on("small", "apron: F picks up the small case", false, is_held));
    s.push(wait_t(0.5));
    // --- Carry it up the ramp into the bay.
    s.push(walk_to("carry: to the ramp foot", ramp_foot, 0.6, 20.0));
    s.push(wait_t(pause));
    s.push(snap(dir, windowed, "carry-case-at-ramp-foot"));
    s.push(walk_to("carry: up the ramp into the bay", |w| anchor(w, "cargo_bay") + DVec3::Z * 3.0, 0.6, 20.0));
    s.push(wait_t(0.5));
    s.push(step(|w, c| {
        let e = eb(c, "small");
        let inside = w.get::<Crate>(e).is_some_and(|c| c.ship.is_some());
        let y = deck_pos(w, e).map_or(f64::NAN, |p| p.y);
        let lower = w.resource::<StarterShip>().geo.lower_deck;
        check(c, is_held(w, e) && inside && y > lower, format!("carry: the small case is held and in the cabin above the lower deck (y {y:.2}, deck {lower:.2})"));
        true
    }));
    // --- Stair with cargo: up to the gallery and back down.
    s.push(walk_to("carry: to the stair foot", |w| anchor(w, "stair_foot"), 0.5, 15.0));
    s.push(walk_to("carry: up the stair", |w| anchor(w, "stair_top"), 0.5, 20.0));
    s.push(wait_t(0.5));
    s.push(step(|w, c| {
        let e = eb(c, "small");
        let geo = w.resource::<StarterShip>().geo.clone();
        let feet = feet_local(w);
        let y = deck_pos(w, e).map_or(f64::NAN, |p| p.y);
        check(c, is_held(w, e) && (feet.y - geo.main_deck).abs() < 0.2 && y > geo.main_deck, format!("stair: carried up to the main deck (feet y {:.2}, case y {y:.2}, held {})", feet.y, is_held(w, e)));
        true
    }));
    s.push(walk_to("carry: back down the stair", |w| anchor(w, "stair_foot") + DVec3::Z * 0.6, 0.5, 20.0));
    s.push(wait_t(0.5));
    s.push(step(|w, c| {
        let e = eb(c, "small");
        let geo = w.resource::<StarterShip>().geo.clone();
        let feet = feet_local(w);
        let y = deck_pos(w, e).map_or(f64::NAN, |p| p.y);
        check(c, is_held(w, e) && (feet.y - geo.lower_deck).abs() < 0.2 && y > geo.lower_deck && y < geo.main_deck, format!("stair: carried back down to the lower deck (feet y {:.2}, case y {y:.2})", feet.y));
        true
    }));
    // --- Set it down on the fore rail spot (F), then secure it where it rests (F at the case).
    // Round the stair's foot (its rail closes the side toward the spots).
    s.push(walk_to("carry: back into the bay's middle", |w| anchor(w, "cargo_bay") + DVec3::Z * 3.0, 0.6, 15.0));
    s.push(walk_to("carry: to the fore spot", approach("fore", -0.4), 0.3, 20.0));
    s.extend(set_down_on("fore", -0.45, "small", "rails: the small case"));
    s.push(step(|w, c| {
        let e = eb(c, "small");
        let p = deck_pos(w, e).unwrap_or(DVec3::NAN);
        let f = ship_frame_of(w);
        look_at(w, f.to_world(p));
        c.p.insert("small_rest", p);
        true
    }));
    s.push(wait_t(0.3));
    s.push(step(|w, c| {
        let tgt = w.resource::<crate::interact::Interaction>().target.clone();
        let e = eb(c, "small");
        check(c, tgt == Some(crate::interact::Target::Secure(e)), format!("rails: F at the set-down case would secure it (prompt \"{}\")", prompt(w)));
        c.v.insert("snap", 1.0);
        tap(w, KeyCode::KeyF);
        true
    }));
    s.push(step(|w, c| {
        let e = eb(c, "small");
        let ok = secured(w, e);
        if ok || c.t > 3.0 {
            let st = spots(w);
            let shift = deck_pos(w, e).map_or(f64::INFINITY, |p| p.distance(c.p["small_rest"]));
            check(c, ok && spot_id(w, e).as_deref() == Some("fore") && st[0] == SpotState::Secured(e.to_bits()) && held(w).is_none() && shift <= 0.15 + 1e-6, format!("rails: secured on the fore spot after {:.2} s where it rested ({:.1} mm squaring-up), hands free", c.t, shift * 1e3));
            c.v.insert("snap", 0.0);
            return true;
        }
        false
    }));

    s.push(wait_t(pause));
    s.push(snap(dir, windowed, "rails-fore-secured-close"));
    s.push(walk_to("view: to the ramp head", |w| { let h = w.resource::<StarterShip>().geo.anchor("ramp_hinge"); h.at - h.forward * 0.6 }, 0.4, 20.0));
    s.push(step(|w, c| {
        let p = deck_pos(w, eb(c, "small")).unwrap();
        let f = ship_frame_of(w);
        look_at(w, f.to_world(p));
        true
    }));
    s.push(wait_t(pause));
    s.push(snap(dir, windowed, "rails-from-ramp-head-fore-secured-aft-open"));
    // --- The medium case: the loose control. Carry it in and set it down in the occupied fore spot.
    s.push(walk_to("out for the medium case: ramp head", |w| { let h = w.resource::<StarterShip>().geo.anchor("ramp_hinge"); h.at - h.forward * 1.0 }, 0.5, 20.0));
    s.push(walk_to("down the ramp", ramp_out, 0.6, 20.0));
    s.push(walk_to("apron: to the medium case", |w| anchor(w, "case_medium") + DVec3::Z * 1.6, 0.4, 20.0));
    s.extend(f_on("medium", "apron: F picks up the medium case", false, is_held));
    s.push(wait_t(0.5));
    s.push(walk_to("medium: to the ramp foot", ramp_foot, 0.6, 25.0));
    s.push(walk_to("medium: up the ramp into the bay", |w| anchor(w, "cargo_bay") + DVec3::Z * 3.0, 0.6, 25.0));
    s.push(walk_to("medium: beside the occupied fore spot", approach("fore", 0.6), 0.3, 20.0));
    s.push(step(|w, c| {
        let md = eb(c, "medium");
        let carried = is_held(w, md) && w.get::<Crate>(md).is_some_and(|c| c.ship.is_some());
        check(c, carried, "second case: the medium case was carried up the ramp into the bay".into());
        let tgt = w.resource::<crate::interact::Interaction>().target.clone();
        check(c, tgt == Some(crate::interact::Target::Drop(md)), format!("second case: while held, F only sets it down (target {tgt:?}, prompt \"{}\")", prompt(w)));
        true
    }));
    s.extend(set_down_on("fore", 0.6, "medium", "second case: the medium case in the occupied fore spot"));
    s.push(step(|w, c| {
        let md = eb(c, "medium");
        let p = deck_pos(w, md).unwrap_or(DVec3::NAN);
        let f = ship_frame_of(w);
        look_at(w, f.to_world(p));
        true
    }));
    s.push(wait_t(0.3));
    s.push(step(|w, c| {
        let (sm, md) = (eb(c, "small"), eb(c, "medium"));
        let tgt = w.resource::<crate::interact::Interaction>().target.clone();
        let p = prompt(w);
        let note = w.resource::<crate::interact::Interaction>().view.note.clone();
        c.report.push(format!("second case: prompt at the occupied spot \"{p}\", note \"{note}\""));
        check(c, matches!(tgt, Some(crate::interact::Target::Crate(e, _)) if e == md), format!("second case: at the occupied spot F offers only to pick it up (target {tgt:?}, note \"{note}\")"));
        // Direct: the secure message itself, as a second player's request would arrive.
        w.resource_mut::<Messages<SecureRequest>>().write(SecureRequest::Secure(md));
        let _ = sm;
        true
    }));
    s.push(wait_t(0.3));
    s.push(step(|w, c| {
        let (sm, md) = (eb(c, "small"), eb(c, "medium"));
        let st = spots(w);
        let free = w.get::<Crate>(md).is_some_and(|c| !c.locked) && !secured(w, md);
        check(c, st[0] == SpotState::Secured(sm.to_bits()) && secured(w, sm) && free, format!("second case: a direct secure request into the occupied spot is refused; the small one stays secured, the medium one stays loose and available ({st:?})"));
        true
    }));

    // --- Fly with both aboard. The ramp interlock (#368) keeps an open-ramp ship on the ground:
    // close it from the stern panel first.
    super::starter_ship_mech::close_from_inside(s, "flight prep: to the stern panel");
    to_helm(s, "");
    s.push(step(|w, _| {
        tap(w, KeyCode::KeyF);
        true
    }));
    s.push(wait_t(0.5));
    s.push(step(|w, c| {
        let seated = with_player(w, |p| p.seated);
        check(c, seated, "flight: seated at the helm".into());
        with_ship(w, |s| s.sc.modes.grav_comp = true);
        true
    }));
    s.push(step(|w, c| {
        let f = ship_frame_of(w);
        c.p.insert("takeoff_at", f.origin);
        c.p.insert("takeoff_rot", DVec3::new(f.rot.x, f.rot.y, f.rot.z));
        c.v.insert("takeoff_rot_w", f.rot.w);
        true
    }));
    s.push(manoeuvre("take-off (Space)", &[KeyCode::Space], 8.0, 2.0, |w| ship_agl(w) > 25.0));
    // Short runs out and back, so the landing is on the plot's flat again (35 m radius).
    s.push(manoeuvre("forward run (W)", &[KeyCode::KeyW], 1.0, 0.0, never));
    s.push(manoeuvre("hard brake (X)", &[KeyCode::KeyX], 8.0, 2.0, speed_below));
    s.push(manoeuvre("back run (S)", &[KeyCode::KeyS], 1.0, 0.0, never));
    s.push(manoeuvre("hard brake back (X)", &[KeyCode::KeyX], 8.0, 2.0, speed_below));
    s.push(manoeuvre("roll left (Q)", &[KeyCode::KeyQ], 2.0, 2.0, never));
    s.push(manoeuvre("roll right (E)", &[KeyCode::KeyE], 2.0, 2.0, never));
    // Level the wings again (a leftover roll tilts the hover thrust and the ship drifts off the plot).
    s.push(step(|w, c| {
        let f = ship_frame_of(w);
        let up = planet(w).up(f.origin);
        // Starboard side up: roll right (E); down: roll left (Q).
        let r = (f.rot * DVec3::X).dot(up);
        let level = r.abs() < 0.01;
        // Short taps (4 ticks of 12), so the roll does not overshoot.
        let on = !level && c.ticks % 12 < 4;
        keys(w, &[KeyCode::KeyE], on && r > 0.0);
        keys(w, &[KeyCode::KeyQ], on && r < 0.0);
        if level && c.t > 1.0 || c.t > 15.0 {
            keys(w, &[KeyCode::KeyE, KeyCode::KeyQ], false);
            let line = format!("level out: roll {:.2} deg after {:.1} s", r.asin().to_degrees(), c.t);
            println!("{line}");
            c.report.push(line);
            return true;
        }
        false
    }));
    s.push(wait_t(2.0));
    // Direct (a test shortcut, not a game path): if the ship is still rolled or has drifted off the
    // plot's flat, put it back level over the take-off spot, at rest. The cases ride along in the
    // ship's frame; the report says whether this happened.
    s.push(step(|w, c| {
        let f = ship_frame_of(w);
        let pl = planet(w);
        let up = pl.up(f.origin);
        let tilt = (f.rot * DVec3::Y).angle_between(up).to_degrees();
        let d = f.origin - c.p["takeoff_at"];
        let off = (d - up * d.dot(up)).length();
        let moved = tilt > 2.0 || off > 15.0;
        let line = format!("before landing: tilt {tilt:.1} deg, {off:.1} m from the take-off spot; {}", if moved { "DIRECT: ship put back level over the take-off spot" } else { "flown back, no shortcut" });
        println!("{line}");
        c.report.push(line);
        if moved {
            let at = c.p["takeoff_at"];
            let rot = c.p["takeoff_rot"];
            let rot = DQuat::from_xyzw(rot.x, rot.y, rot.z, c.v["takeoff_rot_w"]);
            super::warp::teleport_ship(w, at + pl.up(at) * 30.0, rot);
        }
        true
    }));
    s.push(wait_t(2.0));
    s.push(manoeuvre("landing (Ctrl)", &[KeyCode::ControlLeft], 40.0, 3.0, |w| ship_agl(w) < 0.3 || with_ship(w, |s| s.grounded)));
    s.push(step(|w, c| {
        let agl = ship_agl(w);
        let f = ship_frame_of(w);
        let tilt = (f.rot * DVec3::Y).angle_between(planet(w).up(f.origin)).to_degrees();
        let moved = c.v.get("loose_moved_max").copied().unwrap_or(0.0);
        let up = planet(w).up(f.origin);
        let d = f.origin - c.p["takeoff_at"];
        let off = (d - up * d.dot(up)).length();
        check(c, agl < 0.6 && tilt < 8.0, format!("flight: landed ({agl:.2} m above ground, tilt {tilt:.1} deg, {off:.1} m from the take-off spot)"));
        let line = format!("TRACE loose control: largest displacement against the deck over all manoeuvres {:.1} mm ({})", moved * 1e3, if moved > 0.01 { "it moved" } else { "it did not move" });
        println!("{line}");
        c.report.push(line);
        tap(w, KeyCode::KeyF);
        true
    }));
    s.push(wait_t(0.5));

    // --- Back to the fore spot; release (F), a duplicate release (direct), pick up (F).
    s.push(walk_to("landed: to the gallery", |w| anchor(w, "stair_top") - DVec3::Z * 1.0, 0.5, 25.0));
    s.push(walk_to("landed: down the stair", |w| anchor(w, "stair_foot") + DVec3::Z * 0.6, 0.5, 20.0));
    s.push(walk_to("landed: into the bay's middle", |w| anchor(w, "cargo_bay") + DVec3::Z * 3.0, 0.6, 15.0));
    super::starter_ship_mech::lower_from_inside(s, "landed: to the stern panel");
    s.push(walk_to("landed: to the fore spot", approach("fore", -0.4), 0.45, 20.0));
    s.extend(f_on("small", "release: F releases the small case", true, |w, e| !secured(w, e)));
    s.push(step(|w, c| {
        let e = eb(c, "small");
        check(c, spots(w)[0] == SpotState::Released(e.to_bits()) && spot_id(w, e).is_none(), format!("release: the fore spot let go ({:?})", spots(w)));
        // Direct: a second release request for the same case.
        w.resource_mut::<Messages<SecureRequest>>().write(SecureRequest::Release(e));
        c.v.insert("count_before", cargo_count(w) as f64);
        true
    }));
    s.push(wait_t(0.3));
    s.push(step(|w, c| {
        let e = eb(c, "small");
        let n = cargo_count(w) as f64;
        check(c, spots(w)[0] == SpotState::Released(e.to_bits()) && !secured(w, e) && n == c.v["count_before"], format!("duplicate release (direct): nothing changes, {n} crates"));
        true
    }));
    s.push(wait_t(pause));
    s.push(snap(dir, windowed, "rails-fore-released"));
    s.extend(f_on("small", "unload: F picks the released case up", false, is_held));
    s.push(wait_t(0.3));
    // --- Carry it out onto the ground.
    s.push(walk_to("unload: to the ramp head", |w| { let h = w.resource::<StarterShip>().geo.anchor("ramp_hinge"); h.at - h.forward * 1.0 }, 0.5, 20.0));
    s.push(walk_to("unload: down the ramp", ramp_out, 0.6, 20.0));
    s.push(wait_t(0.5));
    s.push(step(|w, c| {
        let e = eb(c, "small");
        let out = w.get::<Crate>(e).is_some_and(|c| c.ship.is_none());
        check(c, is_held(w, e) && out && c.v.get("exits").copied().unwrap_or(0.0) >= 1.0, format!("unload: carried out, the case left the cabin (held {}, outside {out})", is_held(w, e)));
        with_player(w, |p| p.pitch = -0.5);
        true
    }));
    s.push(wait_t(0.4));
    s.push(step(|w, _| {
        tap(w, KeyCode::KeyF);
        true
    }));
    s.push(step(|w, c| {
        let e = eb(c, "small");
        let rest = w.get::<Crate>(e).is_some_and(|c| c.body.asleep || c.body.vel.length() < 0.02);
        if rest && c.t > 0.8 || c.t > 5.0 {
            let (pos, ..) = crate_state(w, e).unwrap();
            let h = planet(w).above_ground(pos) - 0.25;
            check(c, held(w).is_none() && h.abs() < 0.2, format!("unload: set down on the ground ({h:.2} m above it)"));
            return true;
        }
        false
    }));
    // --- Reload: up the ramp again, secure again.
    s.extend(f_on("small", "reload: F picks the case up again", false, is_held));
    s.push(wait_t(0.3));
    s.push(walk_to("reload: to the ramp foot", ramp_foot, 0.6, 20.0));
    s.push(walk_to("reload: up the ramp", |w| anchor(w, "cargo_bay") + DVec3::Z * 3.0, 0.6, 20.0));
    // The medium case stands loose near the fore spot's aft end: set the small one down at its
    // fore end, clear of it.
    s.push(walk_to("reload: to the fore spot", approach("fore", -0.4), 0.45, 20.0));
    s.extend(set_down_on("fore", -0.5, "small", "reload: the small case"));
    s.extend(f_on("small", "reload: F secures it again", true, |w, e| secured(w, e) && spot_id(w, e).as_deref() == Some("fore")));
    // --- The medium case is still available: pick it up and secure it on the aft spot.
    // Wherever the flight left the loose medium case: beside it, on its inboard side.
    s.push(step(|w, c| {
        let p = deck_pos(w, eb(c, "medium")).unwrap_or(DVec3::NAN);
        let line = format!("medium after the flight: loose at ({:.2}, {:.2}, {:.2}) on the deck", p.x, p.y, p.z);
        println!("{line}");
        c.report.push(line);
        true
    }));
    s.push(walk_to("medium again: beside it", |w| {
        let p = w.try_query::<(&TrialCase, &Crate)>().and_then(|mut q| q.iter(w).find(|(t, _)| t.0 == "case_medium").map(|(_, c)| c.body.pos)).unwrap_or(DVec3::ZERO);
        DVec3::new((p.x + 1.3).min(1.0), p.y, p.z)
    }, 0.4, 20.0));
    s.extend(f_on("medium", "medium again: F picks it up", false, is_held));
    s.push(wait_t(0.3));
    s.push(walk_to("medium: to the aft spot", approach("aft", 0.0), 0.3, 15.0));
    s.extend(set_down_on("aft", 0.0, "medium", "medium: on the aft spot"));
    s.extend(f_on("medium", "medium: F secures it on the aft spot", true, |w, e| secured(w, e) && spot_id(w, e).as_deref() == Some("aft")));
    s.push(step(|w, c| {
        let (sm, md) = (eb(c, "small"), eb(c, "medium"));
        let st = spots(w);
        check(c, st == vec![SpotState::Secured(sm.to_bits()), SpotState::Secured(md.to_bits())], format!("both cases secured at the same time in separate spots ({st:?})"));
        true
    }));
    s.push(wait_t(pause));
    s.push(snap(dir, windowed, "rails-both-secured"));
    // --- Totals.
    s.push(step(|w, c| {
        let e = eb(c, "small");
        let cr = w.get::<Crate>(e);
        let cond = cr.map_or(f64::NAN, |c| c.condition);
        let lost = c.v.get("lost").is_some();
        let nan = c.v.get("nan").is_some();
        let max_n = c.v.get("max_count").copied().unwrap_or(0.0);
        let jump = c.v.get("max_jump").copied().unwrap_or(0.0);
        let (b, x) = (c.v.get("boardings").copied().unwrap_or(0.0), c.v.get("exits").copied().unwrap_or(0.0));
        let line = format!("TRACE small case: same entity {}, condition {:.3} (start {:.3}), crates at most {max_n}, largest unexplained tick jump {:.1} mm, boardings {b}, exits {x}", !lost, cond, c.v["cond0"], jump * 1e3);
        println!("{line}");
        c.report.push(line);
        check(c, !lost && !nan && cond.is_finite() && max_n == 2.0, "whole way: one small case, finite pose and condition, never a third crate".into());
        check(c, jump < 0.25, format!("whole way: no teleport (largest jump against its velocity {:.1} mm)", jump * 1e3));
        check(c, b == 2.0 && x == 1.0, format!("whole way: boarded twice, left the cabin once (boardings {b}, exits {x})"));
        true
    }));
}
