//! `starter_ship_routes` (#372): the #266 study's routes timed on foot through `Controls` (W held,
//! walking, view turned at the next waypoint each tick), first with free hands, then carrying the
//! small case. Times are observations for the comparison with the study's projections, never
//! asserted; a waypoint not reached in time is reported `NOT REACHED` and the route goes on from
//! where the walker stands.
use super::cargo::{crate_world_pos, held, look_at};
use super::starter_ship::{anchor, feet_local};
use super::starter_ship_verify::{note, ramp_foot, ramp_head};
use super::*;
use crate::cargo::Crate;
use crate::starter_ship::StarterShip;

pub(super) type Wp = fn(&World) -> DVec3;

pub(super) fn route(name: &'static str, study: &'static str, wps: Vec<(&'static str, Wp, f64)>) -> Step {
    Box::new(move |w, c| {
        if c.t == 0.0 {
            begin(w, c, name);
            c.v.insert("i", 0.0);
            c.v.insert("t_wp", 0.0);
            c.v.insert("len", 0.0);
            c.v.insert("missed", 0.0);
            c.v.insert("limit", 0.0);
            c.p.insert("last", player_world(w));
            c.v.insert("held0", held(w).is_some() as u8 as f64);
            c.v.insert("dropped", 0.0);
        }
        if c.v["held0"] == 1.0 && c.v["dropped"] == 0.0 && held(w).is_none() {
            c.v.insert("dropped", 1.0);
            let p = feet_local(w);
            note(c, format!("DROPPED {name}: the case left the hands {:.1} s in, walker feet {:.2} {:.2} {:.2} (ship), on the way to '{}'", c.t, p.x, p.y, p.z, wps[c.v["i"] as usize].0));
        }
        let i = c.v["i"] as usize;
        let (wp_name, wp, radius) = wps[i];
        let t = wp(w);
        let p = feet_local(w);
        if c.v["limit"] == 0.0 {
            let d = DVec2::new(p.x - t.x, p.z - t.z).length();
            c.v.insert("limit", c.t + 6.0 + d / 1.0);
        }
        let pw = player_world(w);
        *c.v.get_mut("len").unwrap() += pw.distance(c.p["last"]);
        c.p.insert("last", pw);
        let f = ship_frame_of(w);
        let head = super::starter_ship::round_the_shaft(w, t);
        face_towards(w, f.to_world(head + DVec3::Y * 1.0));
        keys(w, &[KeyCode::KeyW], true);
        let d = DVec2::new(p.x - t.x, p.z - t.z).length();
        // Same deck too: the decks overlap in plan, a waypoint below the walker is not reached.
        let reached = d < radius && (p.y - t.y).abs() < 0.6;
        if reached || c.t >= c.v["limit"] {
            if !reached {
                *c.v.get_mut("missed").unwrap() += 1.0;
                note(c, format!("NOT REACHED {name}: waypoint '{wp_name}' still {d:.2} m away after {:.1} s, feet {:.2} {:.2} {:.2} (ship)", c.t - c.v["t_wp"], p.x, p.y, p.z));
            }
            c.v.insert("t_wp", c.t);
            c.v.insert("limit", 0.0);
            *c.v.get_mut("i").unwrap() += 1.0;
            if c.v["i"] as usize >= wps.len() {
                keys(w, &[KeyCode::KeyW], false);
                let carrying = held(w).is_some();
                let line = format!(
                    "ROUTE {name}: {:.1} s, {:.1} m walked ({:.2} m/s), {} of {} waypoints reached, carrying {carrying} | study #266: {study}",
                    c.t, c.v["len"], c.v["len"] / c.t.max(1e-6), wps.len() - c.v["missed"] as usize, wps.len()
                );
                end(w, c, line);
                return true;
            }
        }
        false
    })
}

fn r1() -> Vec<(&'static str, Wp, f64)> {
    vec![("ramp foot", |w| ramp_foot(w, 0.8), 0.6), ("cargo bay", |w| anchor(w, "cargo_bay"), 0.6)]
}
fn r2() -> Vec<(&'static str, Wp, f64)> {
    vec![("stair foot", |w| anchor(w, "stair_foot"), 0.5), ("stair top", |w| anchor(w, "stair_top"), 0.5), ("helm", |w| anchor(w, "seat_stand"), 0.4)]
}
fn r3() -> Vec<(&'static str, Wp, f64)> {
    vec![
        ("gallery", |w| anchor(w, "stair_top") - DVec3::Z * 1.0, 0.5),
        ("stair foot", |w| anchor(w, "stair_foot") + DVec3::Z * 0.6, 0.5),
        // Around the stair, not over its flank, then through the service door.
        ("bay aft", |w| anchor(w, "cargo_bay") + DVec3::Z * 3.0, 0.6),
        ("bay centre", |w| anchor(w, "cargo_bay"), 0.6),
        ("service door", |w| anchor(w, "door_service") + DVec3::Z * 0.6, 0.4),
        ("reactor service", |w| anchor(w, "reactor_service"), 0.5),
    ]
}
fn r4() -> Vec<(&'static str, Wp, f64)> {
    vec![
        ("service door", |w| anchor(w, "door_service") - DVec3::Z * 0.6, 0.4),
        ("bay centre", |w| anchor(w, "cargo_bay"), 0.6),
        ("ramp head", ramp_head, 0.5),
    ]
}

fn legs(s: &mut Vec<Step>, carry: bool) {
    let (a, b, cc, d) = if carry {
        ("carrying: R1 apron -> cargo bay", "carrying: R2 cargo bay -> helm", "carrying: R3 helm -> reactor service", "carrying: R4 reactor service -> exit")
    } else {
        ("hands free: R1 apron -> cargo bay", "hands free: R2 cargo bay -> helm", "hands free: R3 helm -> reactor service", "hands free: R4 reactor service -> exit")
    };
    s.push(route(a, if carry { "R1a 10.2 m, 2.0 s (0.5 m case)" } else { "R1 10.2 m, 2.0 s" }, r1()));
    s.push(route(b, if carry { "R2 impossible with a case (ladder)" } else { "R2 22.8 m, 8.6 s (2.9 m ladder)" }, r2()));
    s.push(route(cc, if carry { "R3 impossible with a case (ladder)" } else { "R3 24.4 m, 8.9 s (2.9 m ladder)" }, r3()));
    s.push(route(d, "R4 10.1 m, 2.0 s", r4()));
    s.push(route(if carry { "carrying: exit -> apron (down the ramp)" } else { "hands free: exit -> apron (down the ramp)" }, "-", vec![("apron", |w| ramp_foot(w, 4.0), 0.6)]));
}

/// The small case's entity (smallest size row), if any.
fn small_case(w: &mut World) -> Option<Entity> {
    let mut v: Vec<(Entity, usize)> = w.query::<(Entity, &Crate)>().iter(w).filter(|(_, c)| !c.item).map(|(e, c)| (e, c.size)).collect();
    v.sort_by_key(|x| x.1);
    v.first().map(|x| x.0)
}

pub(super) fn routes_steps(s: &mut Vec<Step>) {
    s.push(Box::new(|w, c| {
        let speed = w.resource::<crate::tuning::Tuning>().walker.walk_speed;
        note(c, format!("ROUTE setup: walker walk speed {speed:.2} m/s (W, no Shift); study assumed 5.0 m/s and a ladder at 0.8 m/s; here a stair"));
        true
    }));
    // The ramp starts closed (#368): lower it at the post, then start R1 from the player start.
    super::starter_ship_mech::lower_from_outside(s, "routes: to the ramp post");
    // The service door starts closed (#368): open it once, untimed, so R3/R4 measure walking.
    s.push(super::starter_ship::go_to("routes: to the ramp foot", |w| ramp_foot(w, 0.8), 0.6));
    s.push(super::starter_ship::go_to("routes: up the ramp", |w| anchor(w, "cargo_bay") + DVec3::Z * 3.0, 0.6));
    super::starter_ship_verify::open_service_door(s, "routes: to the service door panel");
    s.push(super::starter_ship::go_to("routes: back to the ramp head", ramp_head, 0.5));
    s.push(super::starter_ship::go_to("routes: down the ramp", |w| ramp_foot(w, 3.0), 0.6));
    s.push(super::starter_ship::go_to("routes: back to the player start", |w| w.resource::<StarterShip>().geo.anchor("player_start").at, 0.6));
    legs(s, false);
    // Fetch the small case from its apron spot.
    s.push(route("to the small case", "-", vec![("case", |w| {
        let st = w.resource::<StarterShip>().geo.anchor("case_small").at;
        st + DVec3::Z * 1.2
    }, 0.4)]));
    s.push(Box::new(|w, c| {
        match small_case(w) {
            Some(e) => {
                let at = crate_world_pos(w, e);
                look_at(w, at);
                c.v.insert("case", e.to_bits() as f64);
            }
            None => {
                c.v.insert("case", -1.0);
            }
        }
        true
    }));
    s.push(wait(0.2));
    s.push(Box::new(|w, _| {
        tap(w, KeyCode::KeyF);
        true
    }));
    s.push(wait(1.0));
    s.push(Box::new(|w, c| {
        with_player(w, |p| p.pitch = 0.0);
        let ok = c.v["case"] >= 0.0 && held(w) == Some(Entity::from_bits(c.v["case"] as u64));
        c.v.insert("carrying", ok as u8 as f64);
        let prompt = super::cargo::prompt(w);
        note(c, format!("ROUTE pick-up of the small case: held {ok} (prompt \"{prompt}\")"));
        true
    }));
    // Carry legs run only with the case in hand; otherwise one SKIP line.
    let mut carry: Vec<Step> = Vec::new();
    legs(&mut carry, true);
    let carry = std::sync::Arc::new(std::sync::Mutex::new(carry));
    s.push(Box::new(move |w, c| {
        if c.v.get("carrying").copied().unwrap_or(0.0) == 0.0 {
            note(c, "SKIP carried routes: the small case was not picked up on this build".into());
            return true;
        }
        let mut steps = carry.lock().unwrap();
        let i = c.v.get("carry_i").copied().unwrap_or(0.0) as usize;
        if i >= steps.len() {
            return true;
        }
        if (steps[i])(w, c) {
            c.v.insert("carry_i", (i + 1) as f64);
            let still = held(w).is_some();
            note(c, format!("ROUTE carried leg {} done, case still held {still}", i + 1));
            // `run_script` resets `t` between steps only; reset it for the next inner leg.
            c.t = -c.dt;
        }
        false
    }));
}
