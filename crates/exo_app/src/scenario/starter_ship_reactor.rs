//! The reactor aboard (#394).
//!
//! `starter_ship_reactor_fall`: what a STOP in flight costs, measured. From a height, with the pilot
//! holding Space or nothing, somebody reaches the start stand after some seconds (or never) and
//! works it at `PRESS_S` per control. Direct: the ship's pose between runs, STOP and the stand.
//!
//! `starter_ship_reactor_shots`: the STOP and the restart as a player sees them, from the service
//! space and from the bridge, in flight (window runs; the player is placed, the controls are direct).
//!
//! `starter_ship_crew_reactor_host` and `_guest` (two processes, they imply `--cold-start`): the
//! guest starts the dark ship by hand, the host takes off, the guest presses STOP in flight, the
//! thrust drops on the host, the guest restarts, the host lands. Run by hand as in
//! `starter_ship_crew.rs`.
use super::cargo::{look_at, prompt};
use super::starter_ship::{anchor, go_to, tap_f};
use super::starter_ship_crew::{sees, ship_agl, until, world_of, GUEST, HOST};
use super::starter_ship_mech::{close_from_inside, lower_from_outside, press, wait_leaf};
use super::*;
use crate::starter_ship::reactor_screens::ScreenTab;
use display_core::reactor_main::Tab;
use crate::interact::Usable;
use crate::net_live::Net;
use crate::starter_ship::machines::{Control, MachineControl, Mains, ShipMachines, Want};
use crate::starter_ship::mechanisms::{Which, DOOR_TRAVEL_S};
use crate::starter_ship::support::ShipSupport;
use device_core::leaf::Motion;
use reactor_core::StartStage;

/// A player's time from one control of the stand to the next (s).
const PRESS_S: f64 = 0.6;
/// Ordinary flying height: the delivery's cruise (m over the ground).
const CRUISE: f64 = 80.0;
/// Level flight before the STOP (s), so the engines carry the ship when the mains fail. Started cold
/// with Space held they give nothing for their spool time, and the batteries never win that back.
const LEVEL_S: f64 = 1.5;

#[derive(Clone, Copy)]
struct Fall {
    height: f64,
    speed: f64,
    held: &'static [KeyCode],
    /// Seconds from STOP until somebody stands at the start stand; None: nobody goes.
    hands_after: Option<f64>,
    /// The junction box took one hit by the bolts before.
    hit_box: bool,
    /// Seconds from STOP until somebody switches the cabin's power off; None: it stays on.
    dark_after: Option<f64>,
}

#[derive(Resource, Default)]
struct Falls {
    ground: Option<(DVec3, DQuat)>,
    lowest: f64,
    worst_sink: f64,
    back_at: Option<f64>,
    /// Distance from the planet's centre at the STOP, and when the ship was `height` below it: the
    /// fall without the hills.
    from_r: f64,
    fallen_at: Option<f64>,
    rows: Vec<String>,
}

fn mains(w: &World) -> Mains {
    w.resource::<ShipMachines>().mains
}

fn sink(w: &mut World) -> f64 {
    let o = ship_frame_of(w).origin;
    let up = planet(w).up(o);
    -ship_vel(w).dot(up)
}

/// The next control a careful pair of hands works, if it offers something.
fn next_press(w: &World) -> Option<Want> {
    let v = w.resource::<ShipMachines>().reactor;
    let c = (0..3).map(Control::Switch).find(|c| matches!(v.offer(*c).want, Ok(Want::Switch(_, true)))).unwrap_or(Control::Lever);
    v.offer(c).want.ok()
}

fn fall(f: Fall) -> Step {
    Box::new(move |w, c| {
        if c.t == 0.0 {
            let who = f.hands_after.map_or("nobody at the stand".into(), |s| format!("at the stand after {s:.0} s"));
            let who = f.dark_after.map_or(who.clone(), |s| format!("{who}, cabin power off after {s:.0} s"));
            begin(w, c, &format!("{}{:.0} m, {:.0} m/s, {}, {who}", if f.hit_box { "box hit, " } else { "" }, f.height, f.speed, if f.held.is_empty() { "hands off".into() } else { format!("{:?} held", f.held) }));
            let (pos, rot) = w.resource::<Falls>().ground.unwrap();
            let up = planet(w).up(pos);
            teleport_ship(w, pos + up * f.height, rot);
            with_ship(w, |s| s.sc.reset_state());
            w.resource_mut::<ShipMachines>().renew(false);
            // The crash of the fall before has wrecked junction box 1.
            let mut junction = crate::starter_ship::junction_box::JunctionBox::default();
            if f.hit_box {
                junction.burn(0.41);
            }
            w.insert_resource(junction);
            c.v.insert("stopped", 0.0);
        }
        if c.t < LEVEL_S {
            let frame = ship_frame_of(w);
            let up = planet(w).up(frame.origin);
            let ahead = (frame.rot * DVec3::NEG_Z).reject_from(up).normalize_or_zero();
            let e = ship_e(w);
            w.get_mut::<LinearVelocity>(e).unwrap().0 = (ahead * f.speed).as_vec3();
            return false;
        }
        let t = c.t - LEVEL_S;
        let radius = ship_frame_of(w).origin.distance(planet(w).centre);
        if c.v["stopped"] == 0.0 {
            c.v.insert("stopped", 1.0);
            let mut m = w.resource_mut::<ShipMachines>();
            m.direct(Want::LiftCover).unwrap();
            m.direct(Want::Stop).unwrap();
            let mut r = w.resource_mut::<Falls>();
            (r.lowest, r.worst_sink, r.back_at) = (f64::MAX, 0.0, None);
            (r.from_r, r.fallen_at) = (radius, None);
            keys(w, f.held, true);
            c.v.insert("press", f.hands_after.unwrap_or(f64::MAX));
        }
        if f.dark_after.is_some_and(|s| t >= s) {
            w.resource_mut::<crate::starter_ship::junction_box::JunctionBox>().cabin_on = false;
        }
        if t >= c.v["press"] && mains(w) != Mains::On && let Some(want) = next_press(w) {
            w.resource_mut::<ShipMachines>().direct(want).unwrap();
            c.v.insert("press", t + PRESS_S);
        }
        let (agl, down, on) = (ship_agl(w), sink(w), mains(w) == Mains::On);
        let landed = with_ship(w, |s| s.grounded) || agl < 0.05;
        let mut r = w.resource_mut::<Falls>();
        r.lowest = r.lowest.min(agl);
        r.worst_sink = r.worst_sink.max(down);
        if on && r.back_at.is_none() {
            r.back_at = Some(t);
        }
        if r.fallen_at.is_none() && r.from_r - radius >= f.height {
            r.fallen_at = Some(t);
        }
        let saved = on && down < 0.5;
        if !landed && !saved && t < 90.0 {
            return false;
        }
        let (lowest, worst, back) = (r.lowest, r.worst_sink, r.back_at.map_or("-".into(), |b| format!("{b:.1}")));
        let fallen = r.fallen_at.map_or("-".into(), |b| format!("{b:.1}"));
        let end_s = if landed { format!("GROUND at {t:.1} s") } else if saved { format!("saved at {t:.1} s") } else { "still up after 90 s".into() };
        let line = format!("{}: {end_s}; mains back {back} s, {:.0} m down at {fallen} s, lowest {lowest:.1} m, fastest sink {worst:.1} m/s", c.phase, f.height);
        r.rows.push(line.clone());
        keys(w, f.held, false);
        c.v.insert(if landed { "hit" } else { "saved" }, worst);
        end(w, c, line);
        true
    })
}

pub(super) fn fall_steps(s: &mut Vec<Step>) {
    s.push(Box::new(|w, c| {
        let f = ship_frame_of(w);
        let up = planet(w).up(f.origin);
        let agl = ship_agl(w);
        // The heading with the lowest ground ahead: on the big planet a hill stands right before the start,
        // and the falls with speed ended in it.
        let pl = planet(w);
        let highest = |rot: DQuat| (1..=80).map(|n| pl.surface((f.origin - pl.centre + rot * DVec3::NEG_Z * (n as f64 * 50.0)).normalize())).fold(0.0, f64::max);
        let rot = (0..24).map(|n| DQuat::from_axis_angle(up, (n as f64 * 15.0).to_radians()) * f.rot).min_by(|a, b| highest(*a).total_cmp(&highest(*b))).unwrap();
        w.insert_resource(Falls { ground: Some((f.origin - up * agl, rot)), ..default() });
        let full = w.resource::<crate::crew_trial::TrialPower>().fraction;
        check(c, mains(w) == Mains::On && full == 1.0, format!("the reactor runs and the flight gets all of its thrust ({full})"));
        true
    }));
    let row = |height, speed, held, hands_after| Fall { height, speed, held, hands_after, hit_box: false, dark_after: None };
    const NOTHING: &[KeyCode] = &[];
    const UP: &[KeyCode] = &[KeyCode::Space];
    const ON: &[KeyCode] = &[KeyCode::KeyW];
    for (h, v, held) in [(40.0, 0.0, NOTHING), (CRUISE, 0.0, NOTHING), (CRUISE, 0.0, UP), (CRUISE, 30.0, NOTHING), (CRUISE, 30.0, UP), (CRUISE, 60.0, NOTHING), (CRUISE, 60.0, UP), (CRUISE, 60.0, ON), (CRUISE, 90.0, NOTHING), (CRUISE, 90.0, UP), (200.0, 0.0, NOTHING)] {
        s.push(fall(row(h, v, held, None)));
    }
    // Nobody gets to the stand, but somebody switches the cabin's power off: an empty ship stays up.
    s.push(Box::new(|_, c| {
        c.v.remove("hit");
        true
    }));
    s.push(fall(Fall { dark_after: Some(8.0), ..row(CRUISE, 0.0, UP, None) }));
    s.push(Box::new(|_, c| {
        let hit = c.v.get("hit").copied();
        check(c, hit.is_none(), format!("cabin power off after 8 s from {CRUISE} m: still up after 90 s, hit at {hit:?} m/s"));
        true
    }));
    // The run from the mess to the stand takes about 8 s; an argument costs 6 more.
    // A hit junction box changes nothing about it: it passes more than the batteries give.
    for (speed, held, after, saves, hit_box) in [
        (0.0, UP, 8.0, true, false),
        (0.0, NOTHING, 8.0, true, false),
        (60.0, NOTHING, 8.0, true, false),
        (60.0, UP, 8.0, true, false),
        (0.0, UP, 14.0, false, false),
        (0.0, NOTHING, 8.0, true, true),
        (0.0, UP, 8.0, true, true),
        (60.0, NOTHING, 8.0, true, true),
    ] {
        s.push(Box::new(|_, c| {
            c.v.remove("hit");
            c.v.remove("saved");
            true
        }));
        s.push(fall(Fall { hit_box, ..row(CRUISE, speed, held, Some(after)) }));
        s.push(Box::new(move |_, c| {
            let (hit, saved) = (c.v.get("hit").copied(), c.v.contains_key("saved"));
            check(c, saved == saves, format!("{speed} m/s, {held:?} held, box hit {hit_box}, at the stand after {after} s from {CRUISE} m: saved {saved} (want {saves}), hit at {hit:?} m/s"));
            true
        }));
    }
    s.push(Box::new(|w, c| {
        for r in std::mem::take(&mut w.resource_mut::<Falls>().rows) {
            println!("FALL {r}");
            c.report.push(r);
        }
        true
    }));
}

/// Aim at a control of the reactor, check that the prompt is this one's, press F, and wait until
/// this side's state shows it.
fn work(s: &mut Vec<Step>, name: &'static str, control: Control, says: &'static str, done: impl Fn(&ShipMachines) -> bool + Send + Sync + 'static) {
    s.push(Box::new(move |w, _| {
        let at = w.query::<(&MachineControl, &Usable)>().iter(w).find(|(m, _)| m.0 == control).map(|(_, u)| u.at).expect("control");
        let f = ship_frame_of(w);
        look_at(w, f.to_world(at));
        true
    }));
    s.push(wait(0.25));
    s.push(Box::new(move |w, c| {
        let p = prompt(w);
        check(c, p.contains(says), format!("{name}: the prompt is \"{p}\""));
        tap(w, KeyCode::KeyF);
        true
    }));
    s.push(until(name, 2.0, move |w, _| done(w.resource::<ShipMachines>())));
}

/// At the start stand: the whole start by hand.
fn start_by_hand(s: &mut Vec<Step>) {
    work(s, "guest: battery switch on", Control::Switch(0), "switch on battery", |m| m.reactor.switches[0]);
    work(s, "guest: trap switch on", Control::Switch(1), "switch on trap", |m| m.reactor.switches[1]);
    work(s, "guest: injector switch on", Control::Switch(2), "switch on injector", |m| m.reactor.switches[2]);
    work(s, "guest: lever to PRIME", Control::Lever, "prime reactor", |m| m.reactor.stage == StartStage::Prime);
    s.push(until("guest: the five lamps are lit", 20.0, |w, _| w.resource::<ShipMachines>().reactor.trap >= 1.0));
    work(s, "guest: lever to RUN", Control::Lever, "start reactor", |m| matches!(m.reactor.stage, StartStage::RunUp | StartStage::Running));
    s.push(until("guest: the mains are on", 10.0, |w, _| mains(w) == Mains::On));
}

pub(super) fn guest_steps(s: &mut Vec<Step>) {
    s.push(until("guest: joined, the host's ship and walker are there", 240.0, |w, _| w.resource::<Net>().posed(HOST) && world_of(w, HOST).is_some()));
    s.push(until("guest: the ship is dark", 5.0, |w, _| mains(w) == Mains::Off));
    lower_from_outside(s, "guest: apron to the outside stern panel");
    s.push(go_to("guest: apron to ramp foot", |w| super::starter_ship_crew::ramp_foot_at(w, 0.8), 0.6));
    s.push(go_to("guest: over the ramp into the bay", |w| anchor(w, "cargo_bay") + DVec3::Z * 3.0, 0.6));
    s.push(go_to("guest: to the service door", |w| anchor(w, "door_service") + DVec3::new(0.5, 0.0, 1.2), 0.3));
    s.push(press("guest: door panel (aft): open", |m| m.door_aft));
    s.push(wait_leaf("guest: service door open", Which::Door, Motion::Open, DOOR_TRAVEL_S + 2.0));
    s.push(go_to("guest: into the service space", |w| anchor(w, "reactor_service") + DVec3::Z * 0.6, 0.3));
    s.push(go_to("guest: to the start stand", |w| anchor(w, "start_stand_use"), 0.2));
    s.push(until("guest: the host sits at the helm", 240.0, |w, _| {
        let seat = anchor(w, "seat");
        super::starter_ship_crew::drawn_local(w, HOST).is_some_and(|p| super::starter_ship_crew::horizontal(p, seat) < 0.8)
    }));
    start_by_hand(s);
    s.push(until("guest: the ship is at flying height", 120.0, |w, _| ship_agl(w) > CRUISE - 5.0));
    s.push(wait(2.0));
    s.push(go_to("guest: over to STOP", |w| anchor(w, "scram_use"), 0.2));
    work(s, "guest: lift the cover", Control::Stop, "lift stop cover", |m| m.reactor.cover);
    work(s, "guest: STOP", Control::Stop, "stop the reactor", |m| m.mains == Mains::Off);
    s.push(go_to("guest: back to the start stand", |w| anchor(w, "start_stand_use"), 0.2));
    start_by_hand(s);
    s.push(until("guest: landed", 120.0, |w, _| ship_agl(w) < 0.5 && ship_vel(w).length() < 0.05));
    s.push(wait(3.0));
}

pub(super) fn host_steps(s: &mut Vec<Step>) {
    s.push(Box::new(|w, c| {
        let m = w.resource::<ShipMachines>();
        check(c, m.mains == Mains::Off && !m.reactor.switches[0], format!("host: a cold ship ({:?})", m.reactor));
        true
    }));
    s.push(until("host: a guest joins", 240.0, |w, _| world_of(w, GUEST).is_some()));
    s.push(until("host: the guest is in the service space", 240.0, |w, _| {
        let at = anchor(w, "start_stand_use");
        w.resource::<Net>().cabin_pose_of(GUEST).is_some_and(|p| super::starter_ship_crew::horizontal(p.pos, at) < 0.5 && p.pos.y < 2.0)
    }));
    s.push(go_to("host: apron to ramp foot", |w| super::starter_ship_crew::ramp_foot_at(w, 0.8), 0.6));
    s.push(go_to("host: up the ramp", |w| anchor(w, "cargo_bay") + DVec3::Z * 3.0, 0.6));
    close_from_inside(s, "host: to the stern panel");
    s.push(sees("host: the ramp is closed", 5.0, Which::Ramp, Motion::Closed));
    s.push(go_to("host: to the stair", |w| anchor(w, "stair_foot"), 0.5));
    s.push(go_to("host: up the stair", |w| anchor(w, "stair_top"), 0.5));
    s.push(go_to("host: to the helm", |w| anchor(w, "seat_stand"), 0.4));
    s.extend(tap_f("host: sit", true));
    s.push(until("host: a cold ship does not lift", 3.0, |w, c| {
        keys(w, &[KeyCode::Space], c.t < 2.0);
        c.t > 2.5 && ship_agl(w) < 0.5
    }));
    s.push(until("host: the guest brings the mains up", 60.0, |w, _| mains(w) == Mains::On));
    s.push(Box::new(|w, _| {
        tap(w, KeyCode::KeyR);
        true
    }));
    s.push(until("host: START releases the drive", 2.0, |w, _| with_ship(w, |s| s.drive.on)));
    s.push(hold_until("host: take off (Space)", &[KeyCode::Space], 20.0, |w| ship_agl(w) > CRUISE));
    s.push(until("host: the power goes", 60.0, |w, c| {
        c.v.insert("cut_agl", ship_agl(w));
        mains(w) == Mains::Off
    }));
    s.push(Box::new(|w, c| {
        if c.t == 0.0 {
            begin(w, c, "host: hold Space until the power is back");
            keys(w, &[KeyCode::Space], true);
            c.v.insert("low", f64::MAX);
            c.v.insert("least", 1.0);
        }
        let (agl, down, share) = (ship_agl(w), sink(w), with_ship(w, |s| s.sc.power()));
        let low = c.v["low"].min(agl);
        c.v.insert("low", low);
        let least = c.v["least"].min(share);
        c.v.insert("least", least);
        let worst = c.v.get("sink").copied().unwrap_or(0.0).max(down);
        c.v.insert("sink", worst);
        if mains(w) != Mains::On && c.t < 60.0 {
            return false;
        }
        keys(w, &[KeyCode::Space], false);
        let touched = w.resource::<ShipSupport>().landed();
        let from = c.v["cut_agl"];
        check(c, least < 0.35 && !touched && low > 3.0, format!("host: thrust fell to {least:.2}, from {from:.0} m down to {low:.0} m, fastest sink {worst:.1} m/s, power back after {:.1} s", c.t));
        end(w, c, String::new());
        true
    }));
    s.push(wait(3.0));
    s.push(land("host: land (Ctrl)"));
    s.push(wait(4.0));
    // One full run saw a jolt of 0.11 m/s here on a ship that stood; it has to come to rest.
    s.push(Box::new(|w, c| {
        let (agl, v) = (ship_agl(w), ship_vel(w).length());
        let rests = agl < 0.5 && v < 0.1;
        if !rests && c.t < 8.0 {
            println!("host: not at rest after {:.2} s: {agl:.3} m, {v:.3} m/s", c.t);
            return false;
        }
        check(c, rests, format!("host: landed ({agl:.2} m above ground, {v:.3} m/s, {:.1} s after the wait)", c.t));
        true
    }));
    s.push(wait(4.0));
}

/// Puts the player on a deck spot looking at a ship-frame point; the ship flies on by itself.
pub(super) fn view(at: impl Fn(&World) -> DVec3 + Send + Sync + 'static, look: impl Fn(&World) -> DVec3 + Send + Sync + 'static) -> Step {
    Box::new(move |w, _| {
        let e = ship_e(w);
        let (at, to) = (at(w), look(w));
        with_player(w, |p| {
            p.seated = false;
            p.ship = Some(e);
            p.w.pos = at + DVec3::Y * 0.03;
            p.w.halt();
        });
        let f = ship_frame_of(w);
        look_at(w, f.to_world(to));
        true
    })
}

fn direct(want: Want) -> Step {
    Box::new(move |w, c| {
        let done = w.resource_mut::<ShipMachines>().direct(want);
        check(c, done.is_ok(), format!("{want:?}: {done:?}"));
        true
    })
}

pub(super) fn shot_steps(s: &mut Vec<Step>, shot_step: &dyn Fn(&'static str) -> Step) {
    let service = |w: &World| anchor(w, "reactor_service") + DVec3::new(0.2, 0.0, 1.0);
    let core = |w: &World| anchor(w, "reactor") + DVec3::Y * 1.5;
    let bridge = |w: &World| anchor(w, "seat_stand") + DVec3::Z * 1.2;
    let ahead = |w: &World| anchor(w, "window_bridge");
    let look = |s: &mut Vec<Step>, tag: &'static str, secs: f64| {
        s.push(wait(secs));
        s.push(shot_step(tag));
        // The picture is taken a frame later, and a software-rendered frame is 0.25 s of the game.
        s.push(wait(0.6));
    };
    s.push(wait(3.0));
    s.push(view(bridge, ahead));
    look(s, "bridge-running", 1.5);
    s.push(view(service, core));
    look(s, "service-running", 1.5);
    let console = |w: &World| anchor(w, "reactor_service");
    let screen = |w: &World| anchor(w, "screen_main") + DVec3::Y * 0.08;
    let tab = |t: Tab| -> Step {
        Box::new(move |w, _| {
            w.resource_mut::<ScreenTab>().0 = t;
            true
        })
    };
    s.push(view(console, screen));
    look(s, "console", 1.0);
    s.push(tab(Tab::History));
    look(s, "console-history", 0.6);
    s.push(tab(Tab::Control));
    s.push(view(|w| anchor(w, "canister_use"), |w| (anchor(w, "canister_1") + anchor(w, "canister_2")) * 0.5));
    look(s, "cells", 0.6);
    s.push(view(|w| { let d = w.resource::<crate::starter_ship::StarterShip>().geo.main_deck; DVec3::new(0.2, d, 2.75) }, |w| anchor(w, "reactor") + DVec3::Y * 3.7));
    look(s, "corridor-running", 0.8);
    s.push(view(|w| anchor(w, "scram_use"), |w| anchor(w, "scram_button")));
    s.push(direct(Want::LiftCover));
    look(s, "stop-cover-open", 0.6);
    s.push(direct(Want::Stop));
    s.push(view(console, screen));
    look(s, "console-stopped", 0.4);
    s.push(view(service, core));
    look(s, "service-just-stopped", 0.25);
    s.push(view(bridge, ahead));
    look(s, "bridge-on-batteries", 4.5);
    s.push(view(service, core));
    look(s, "service-on-batteries", 0.5);
    let cabin = |on: bool| -> Step {
        Box::new(move |w, _| {
            w.resource_mut::<crate::starter_ship::junction_box::JunctionBox>().cabin_on = on;
            true
        })
    };
    s.push(cabin(false));
    look(s, "service-cabin-off", 1.0);
    let at_box = |w: &World| anchor(w, "junction_box_1_use");
    let switches = |w: &World| (anchor(w, "junction_box_1_toggle_1") + anchor(w, "junction_box_1_toggle_2")) * 0.5;
    s.push(view(at_box, switches));
    look(s, "box-cabin-off", 0.6);
    s.push(cabin(true));
    look(s, "box-cabin-on", 0.6);
    s.push(view(bridge, ahead));
    s.push(cabin(false));
    look(s, "bridge-cabin-off", 0.8);
    s.push(cabin(true));
    for i in 0..3 {
        s.push(direct(Want::Switch(i, true)));
    }
    s.push(wait(0.1));
    s.push(direct(Want::Lever(1)));
    s.push(view(|w| anchor(w, "start_stand_use") + DVec3::Z * 0.2, |w| anchor(w, "start_lever_grip")));
    look(s, "stand-three-lamps", 3.3);
    s.push(view(console, screen));
    look(s, "console-prime", 0.3);
    s.push(until("the trap is charged", 10.0, |w, _| w.resource::<ShipMachines>().reactor.trap >= 1.0));
    s.push(direct(Want::Lever(2)));
    s.push(until("the mains are on", 10.0, |w, _| mains(w) == Mains::On));
    s.push(view(service, core));
    look(s, "service-running-again", 1.0);
}
