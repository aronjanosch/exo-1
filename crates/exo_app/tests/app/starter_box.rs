//! Junction box 1 in the running starter ship (#395): damage, heat, the engine switch and the
//! wrench, alone and in co-op. The load is set as the flight would have written it.
use exo_app::precision::Wide;
use crate::starter_cargo::face;
use crate::starter_crew::*;
use avian3d::prelude::*;
use bevy::ecs::message::{MessageCursor, Messages};
use bevy::math::DVec3;
use bevy::prelude::*;
use exo_app::controls::Controls;
use exo_app::crew_trial::TrialPower;
use exo_app::interact::{Usable, UseRequest};
use exo_app::items::{Items, LooseItem};
use exo_app::net_live::Net;
use exo_app::ship::Ship;
use exo_app::starter_ship::mechanisms::Mechanisms;
use exo_app::starter_ship::StarterShip;
use exo_app::starter_ship::box_blows::BoxBlow;
use exo_app::starter_ship::junction_box::{BoxChanged, BoxEventKind, BoxPass, BoxSwitch, JunctionBox, RepairTuning};
use exo_app::walker::{Player, EYE_HEIGHT};
use item_core::box_wire::BoxAsk;
use item_core::wire::{self, ToHost};
use reactor_core::box_damage::{Blow, BoxTuning};

/// The bolts case at 3 m/s.
fn strike(host: &mut App) {
    let at = anchor(host, "junction_box_1");
    host.world_mut().write_message(BoxBlow { blow: Blow::Case { mass: 60.0, speed: 3.0 }, at });
}

/// Condition, heat, `BoxPass`, switch.
fn seen(app: &App) -> (f64, f64, f64, bool) {
    let b = app.world().resource::<JunctionBox>();
    (b.condition, b.heat, app.world().resource::<BoxPass>().0, b.engines_on)
}

fn full_load(app: &mut App) {
    app.world_mut().resource_mut::<TrialPower>().effort = 1.0;
}

#[derive(Default)]
struct Events(MessageCursor<BoxChanged>, Vec<BoxEventKind>);

impl Events {
    fn read(&mut self, app: &App) {
        let new: Vec<_> = self.0.read(app.world().resource::<Messages<BoxChanged>>()).map(|e| e.event).collect();
        self.1.extend(new);
    }

    fn count(&self, what: BoxEventKind) -> usize {
        self.1.iter().filter(|e| **e == what).count()
    }
}

/// `secs` of game time under full load.
fn loaded(c: &mut Crew, secs: f64, host: &mut Events, guest: &mut Events) {
    for _ in 0..(secs * 60.0) as usize {
        full_load(&mut c.host);
        c.step();
        host.read(&c.host);
        guest.read(&c.guest);
    }
}

/// Turns and tilts the walker towards a ship-frame point.
pub(crate) fn look(app: &mut App, to: DVec3) {
    face(app, to);
    player(app, |p| {
        let d = to - (p.w.pos + DVec3::Y * EYE_HEIGHT);
        p.pitch = (d.y / d.length()).asin();
    });
}

/// In front of the box, looking at it.
fn at_box(app: &mut App) {
    let at = anchor(app, "junction_box_1_use");
    stand(app, at + DVec3::Y * 0.02, true);
    look(app, DVec3::new(-2.6, 2.05, 4.22));
}

pub(crate) fn button(app: &mut App, on: bool) {
    let mut c = app.world_mut().resource_mut::<Controls>();
    c.primary_held = on;
    c.click = on;
}

fn wrenches(app: &mut App) -> Vec<DVec3> {
    let w = app.world_mut();
    w.query::<(&LooseItem, &exo_app::cargo::Crate)>().iter(w).filter(|(l, _)| l.def == "wrench").map(|(_, c)| c.body.pos).collect()
}

fn has_wrench(app: &App) -> bool {
    let v = &app.world().resource::<Items>().client.view;
    v.slot(v.selected).is_some_and(|s| s.item.kind.as_str() == "wrench")
}

/// F on the wrench on its hook; the switch stays as it is.
fn take_wrench(app: &mut App) {
    let at = wrenches(app)[0];
    let spot = anchor(app, "wrench_hook_use");
    stand(app, spot + DVec3::Y * 0.02, true);
    look(app, at);
    app.world_mut().resource_mut::<Controls>().taps.push(KeyCode::KeyF);
}

fn flip(app: &mut App) {
    let w = app.world_mut();
    let e = w.query::<(Entity, &BoxSwitch)>().iter(w).find(|(_, s)| **s == BoxSwitch::Engines).unwrap().0;
    w.write_message(UseRequest(e));
}

fn ask(guest: &mut App, a: BoxAsk) {
    assert!(guest.world_mut().resource_mut::<Net>().send_reliable(None, &wire::encode(&ToHost::Box(a))));
}

pub(crate) fn joined(port_base: u16) -> Crew {
    let (h, port) = host(port_base);
    let mut c = crew(h, port);
    with_state(&mut c);
    c
}

#[test]
fn a_hit_box_weakens_both_sides_and_burns_once_under_full_load() {
    let mut c = joined(40000);
    let (mut host, mut guest) = (Events::default(), Events::default());
    strike(&mut c.host);
    let mut ticks = 0;
    while host.count(BoxEventKind::Ignited) == 0 {
        loaded(&mut c, 1.0 / 60.0, &mut host, &mut guest);
        ticks += 1;
        assert!(ticks < 60 * 60, "no fire after 60 s: {:?}", seen(&c.host));
    }
    let burns_after = ticks as f64 / 60.0;
    println!("fire after {burns_after:.1} s at full load");
    assert!(burns_after >= 20.0, "{burns_after}");
    loaded(&mut c, 3.0, &mut host, &mut guest);
    let (h, g) = (seen(&c.host), seen(&c.guest));
    println!("host {h:?} guest {g:?}");
    assert!(h.0 < 1.0 && h.2 < 1.0 && h.1 == 1.0);
    // The fire takes the condition on and on: the guest is a few ticks behind.
    assert!((h.0 - g.0).abs() < 0.01 && (h.2 - g.2).abs() < 0.01 && (h.1, h.3) == (g.1, g.3));
    assert!(c.guest.world().resource::<JunctionBox>().burnt);
    for e in [&host, &guest] {
        // The reminder sparks in between come by chance.
        let steps: Vec<_> = e.1.iter().copied().filter(|k| *k != BoxEventKind::Sparked).collect();
        assert_eq!(steps, [BoxEventKind::Damaged, BoxEventKind::Smoking, BoxEventKind::Ignited]);
    }
}

#[test]
fn the_switch_takes_the_load_off_and_the_guest_works_it_from_within_reach() {
    let mut c = joined(40400);
    let (mut host, mut guest) = (Events::default(), Events::default());
    strike(&mut c.host);
    loaded(&mut c, 15.0, &mut host, &mut guest);
    let hot = seen(&c.host).1;
    assert!(hot > 0.3, "{hot}");

    // From across the hold the ask changes nothing.
    let bay = anchor(&c.guest, "cargo_bay");
    stand(&mut c.guest, bay + DVec3::Y * 0.02, true);
    heard(&mut c);
    ask(&mut c.guest, BoxAsk::Switch { on: false });
    run_for(&mut c, 30);
    assert!(seen(&c.host).3);

    at_box(&mut c.guest);
    heard(&mut c);
    // F with the look on the middle of the box is not the switch's, F with the look on it is.
    c.guest.world_mut().resource_mut::<Controls>().taps.push(KeyCode::KeyF);
    run_for(&mut c, 30);
    assert!(seen(&c.host).3 && seen(&c.guest).3, "the engines stay on");
    let switch = anchor(&c.guest, "junction_box_1_toggle_1");
    look(&mut c.guest, switch);
    run_for(&mut c, 5);
    c.guest.world_mut().resource_mut::<Controls>().taps.push(KeyCode::KeyF);
    c.until(10.0, "both have the engines off", |c| !seen(&c.host).3 && !seen(&c.guest).3);
    run_for(&mut c, 10);
    let (h, g) = (seen(&c.host), seen(&c.guest));
    assert_eq!((h.2, g.2), (0.3, 0.3));
    // The other switch is the cabin's alone.
    let cabin = |app: &App| app.world().resource::<JunctionBox>().cabin_on;
    let switch = anchor(&c.guest, "junction_box_1_toggle_2");
    look(&mut c.guest, switch);
    run_for(&mut c, 5);
    c.guest.world_mut().resource_mut::<Controls>().taps.push(KeyCode::KeyF);
    c.until(10.0, "both have the cabin dark", |c| !cabin(&c.host) && !cabin(&c.guest));
    assert!(!seen(&c.host).3 && !seen(&c.guest).3, "the engines' switch stays as it was");
    loaded(&mut c, 90.0, &mut host, &mut guest);
    assert_eq!((seen(&c.host).1, seen(&c.guest).1), (0.0, 0.0), "cooled under a commanded full load");
    assert_eq!((host.count(BoxEventKind::Ignited), guest.count(BoxEventKind::Ignited)), (0, 0));
    assert!(!c.host.world().resource::<JunctionBox>().burnt);

    flip(&mut c.guest);
    c.until(10.0, "both have the engines on", |c| seen(&c.host).3 && seen(&c.guest).3);
    run_for(&mut c, 10);
    assert_eq!(seen(&c.host), seen(&c.guest));
    assert!(seen(&c.host).2 > 0.3);
}

#[test]
fn the_guest_takes_the_wrench_and_repairs_the_box() {
    let mut c = joined(40800);
    assert_eq!((wrenches(&mut c.host).len(), wrenches(&mut c.guest).len()), (1, 1));
    strike(&mut c.host);
    c.until(10.0, "the guest knows of the damage", |c| seen(&c.guest).0 < 1.0);
    let damaged = seen(&c.host).0;

    // No wrench: neither the button nor a bare ask does anything.
    at_box(&mut c.guest);
    heard(&mut c);
    button(&mut c.guest, true);
    ask(&mut c.guest, BoxAsk::Start);
    run_for(&mut c, 60);
    button(&mut c.guest, false);
    assert_eq!((seen(&c.host).0, c.host.world().resource::<JunctionBox>().repairer), (damaged, None));

    take_wrench(&mut c.guest);
    c.until(10.0, "the guest has the wrench", |c| has_wrench(&c.guest) && wrenches(&mut c.host).is_empty());
    assert!(seen(&c.host).3 && seen(&c.guest).3, "F on the wrench left the switch alone");

    // Too far away.
    let bay = anchor(&c.guest, "cargo_bay");
    stand(&mut c.guest, bay + DVec3::Y * 0.02, true);
    heard(&mut c);
    ask(&mut c.guest, BoxAsk::Start);
    run_for(&mut c, 60);
    assert_eq!(seen(&c.host).0, damaged);

    at_box(&mut c.guest);
    heard(&mut c);
    button(&mut c.guest, true);
    c.until(10.0, "the host has the guest at work", |c| c.host.world().resource::<JunctionBox>().repairer == Some(2));
    // Letting go keeps what is done.
    run_for(&mut c, 60);
    button(&mut c.guest, false);
    c.until(10.0, "stopped", |c| c.host.world().resource::<JunctionBox>().repairer.is_none());
    let partly = seen(&c.host).0;
    run_for(&mut c, 30);
    assert!(partly > damaged && partly < 1.0 && seen(&c.host).0 == partly, "{damaged} {partly}");

    at_box(&mut c.guest);
    button(&mut c.guest, true);
    let (mut host, mut guest) = (Events::default(), Events::default());
    let mut ticks = 0;
    while seen(&c.guest).0 < 1.0 {
        c.step();
        host.read(&c.host);
        guest.read(&c.guest);
        ticks += 1;
        assert!(ticks < 600, "not repaired: {:?}", seen(&c.host));
    }
    button(&mut c.guest, false);
    for _ in 0..30 {
        c.step();
        host.read(&c.host);
        guest.read(&c.guest);
    }
    println!("repaired: {damaged:.3} -> {partly:.3} -> 1, the rest in {:.1} s", ticks as f64 / 60.0);
    assert_eq!((seen(&c.host).0, seen(&c.host).2, seen(&c.guest).2), (1.0, 1.0, 1.0));
    assert_eq!((host.count(BoxEventKind::Repaired), guest.count(BoxEventKind::Repaired)), (1, 1));
}

/// Every wrench is on the hook, turned as the anchor says.
fn on_hook(app: &mut App) -> bool {
    let a = app.world().resource::<StarterShip>().geo.anchor("wrench_hook");
    let w = app.world_mut();
    let all: Vec<_> = w.query::<(&LooseItem, &exo_app::cargo::Crate)>().iter(w).filter(|(l, _)| l.def == "wrench").map(|(_, c)| (c.body.pos, c.body.rot())).collect();
    all.len() == 1 && all.iter().all(|(p, r)| p.distance(a.at) < 0.01 && (*r * DVec3::Y).dot(a.forward) > 0.999 && (*r * DVec3::NEG_Z).dot(DVec3::Y) > 0.999)
}

#[test]
fn the_wrench_hangs_through_a_hard_flight_until_the_guest_takes_it() {
    let mut c = joined(41600);
    c.until(10.0, "both see it on the hook", |c| on_hook(&mut c.host) && on_hook(&mut c.guest));
    let ship = trial_ship(&c.host);
    let parked = (*c.host.world().get::<Position>(ship).unwrap(), *c.host.world().get::<Rotation>(ship).unwrap(), *c.host.world().get::<RigidBody>(ship).unwrap());
    fly_host(&mut c.host, 300.0, DVec3::ZERO);
    let ahead = parked.1.0.wide() * DVec3::NEG_Z;
    for speed in [80.0, 0.0] {
        c.host.world_mut().get_mut::<LinearVelocity>(ship).unwrap().0 = (ahead * speed).as_vec3();
        for i in 0..60 {
            c.step();
            assert!(on_hook(&mut c.host) && on_hook(&mut c.guest), "tick {i} at {speed} m/s");
        }
    }
    let w = c.host.world_mut();
    w.entity_mut(ship).insert((parked.0, parked.1, parked.2, LinearVelocity::ZERO, AngularVelocity::ZERO));
    w.get_mut::<Ship>(ship).unwrap().parked = true;

    // F on the door's release below the hook is not the wrench's.
    let release = c.guest.world().resource::<Mechanisms>().door_release.unwrap();
    let release = c.guest.world().get::<Usable>(release).unwrap().at;
    let spot = anchor(&c.guest, "wrench_hook_use");
    stand(&mut c.guest, spot + DVec3::Y * 0.02, true);
    look(&mut c.guest, release);
    run_for(&mut c, 5);
    c.guest.world_mut().resource_mut::<Controls>().taps.push(KeyCode::KeyF);
    run_for(&mut c, 30);
    assert!(on_hook(&mut c.host) && !has_wrench(&c.guest));

    // Nor does a hand reach it through the bulkhead, from the service room.
    let hook = anchor(&c.guest, "wrench_hook");
    // As near to the bulkhead (its face is at z 3.9) as a walker stands.
    let behind = DVec3::new(hook.x, spot.y + 0.02, 3.54);
    stand(&mut c.guest, behind, true);
    look(&mut c.guest, hook);
    run_for(&mut c, 5);
    let feet = c.guest.world_mut().query::<&Player>().single(c.guest.world()).unwrap().w.pos;
    assert!(feet.distance(behind) < 0.3, "stands behind the wall: {feet} for {behind}");
    let reach = c.guest.world().resource::<exo_app::tuning::Tuning>().grab.hand_range;
    assert!(feet.z < 3.9 && (feet + DVec3::Y * EYE_HEIGHT).distance(hook) < reach, "only the wall is in the way: {feet}");
    look(&mut c.guest, hook);
    c.guest.world_mut().resource_mut::<Controls>().taps.push(KeyCode::KeyF);
    run_for(&mut c, 30);
    assert!(on_hook(&mut c.host) && !has_wrench(&c.guest), "taken through the wall");

    take_wrench(&mut c.guest);
    c.until(10.0, "gone from the hook on both", |c| has_wrench(&c.guest) && wrenches(&mut c.host).is_empty() && wrenches(&mut c.guest).is_empty());
    c.guest.world_mut().resource_mut::<Controls>().taps.push(KeyCode::KeyG);
    let deck = anchor(&c.host, "cargo_bay").y;
    let lies = |app: &mut App| wrenches(app).first().is_some_and(|p| p.y < deck + 0.2);
    c.until(10.0, "put down, it lies on the deck on both", |c| lies(&mut c.host) && lies(&mut c.guest));
}

#[test]
fn alone_the_player_repairs_their_own_box() {
    let mut a = app();
    strike(&mut a);
    a.update();
    take_wrench(&mut a);
    for _ in 0..30 {
        a.update();
    }
    assert!(has_wrench(&a) && seen(&a).3 && seen(&a).0 < 1.0);
    at_box(&mut a);
    button(&mut a, true);
    for _ in 0..600 {
        a.update();
    }
    assert_eq!((seen(&a).0, seen(&a).2), (1.0, 1.0));
}

#[test]
fn a_guest_who_joins_after_the_damage_knows_the_box() {
    let (mut h, port) = host(41200);
    strike(&mut h);
    for _ in 0..600 {
        full_load(&mut h);
        h.update();
    }
    at_box(&mut h);
    flip(&mut h);
    for _ in 0..10 {
        h.update();
    }
    assert!(seen(&h).0 < 1.0 && !seen(&h).3, "{:?}", seen(&h));
    let mut c = crew(h, port);
    with_state(&mut c);
    c.until(10.0, "the guest has the host's box", |c| seen(&c.guest).0 < 1.0);
    run_for(&mut c, 30);
    let (h, g) = (seen(&c.host), seen(&c.guest));
    assert!((h.0, h.2, h.3) == (g.0, g.2, g.3) && (h.1 - g.1).abs() < 0.05, "{h:?} {g:?}");
    assert_eq!(wrenches(&mut c.guest).len(), 1);
}

#[test]
fn without_a_blow_nothing_happens_to_the_box() {
    let mut a = app();
    let mut events = Events::default();
    for _ in 0..3600 {
        full_load(&mut a);
        a.update();
        events.read(&a);
    }
    assert_eq!(seen(&a), (1.0, 0.0, 1.0, true));
    assert!(events.1.is_empty(), "{:?}", events.1);
}

/// The reminder of a damaged box in quiet flight: the same bursts on both sides, none once repaired.
#[test]
fn a_damaged_cool_box_sparks_now_and_then_on_both_sides() {
    let mut c = joined(43600);
    let (mut host, mut guest) = (Events::default(), Events::default());
    let quiet = |c: &mut Crew, secs: usize, host: &mut Events, guest: &mut Events| {
        for _ in 0..secs * 60 {
            c.step();
            host.read(&c.host);
            guest.read(&c.guest);
        }
    };
    quiet(&mut c, 5, &mut host, &mut guest);
    assert_eq!((host.count(BoxEventKind::Sparked), guest.count(BoxEventKind::Sparked)), (0, 0), "a whole box is quiet");
    strike(&mut c.host);
    quiet(&mut c, 13, &mut host, &mut guest);
    let often = host.count(BoxEventKind::Sparked);
    quiet(&mut c, 82, &mut host, &mut guest);
    let n = host.count(BoxEventKind::Sparked) - often;
    println!("{often} bursts right after the blow, then {n} bursts in 82 s");
    assert!((5..=11).contains(&often) && (2..=4).contains(&n), "{often}, {n}");
    assert_eq!(guest.count(BoxEventKind::Sparked), often + n);
    assert_eq!(host.count(BoxEventKind::Smoking), 0);
}

#[test]
fn the_box_files_are_strict() {
    let rule = include_str!("../../../../content/tuning/junction_box.json");
    let ours = include_str!("../../../../content/tuning/junction_box_repair.json");
    assert!(BoxTuning::from_json(rule).is_ok() && RepairTuning::from_json(ours).is_ok());
    assert!(BoxTuning::from_json(&rule.replace("\"cool_s\"", "\"cool\"")).is_err());
    for (good, bad) in [("\"repair_s\": 8.0", "\"repair_s\": 0.0"), ("\"switch_off_share\": 0.3", "\"switch_off_share\": 1.3"), ("\"repair_s\"", "\"repair\"")] {
        assert!(ours.contains(good) && RepairTuning::from_json(&ours.replace(good, bad)).is_err(), "{bad}");
    }
}
