//! Co-op on the starter ship (#390): two app instances in one process over loopback, one ship.
//! Every wait polls for an outcome with a time limit.
use exo_app::precision::Wide;
use avian3d::prelude::*;
use bevy::math::{DQuat, DVec3};
use bevy::prelude::*;
use exo_app::crate_net::{CrateId, CrateNet};
use exo_app::health::HealthState;
use exo_app::interact::{Usable, UseRequest};
use exo_app::starter_ship::machines::{Control, MachineControl, Mains, ShipMachines, TableThump, Want};
use exo_app::starter_ship::mechanisms::{Mechanism, Mechanisms, Which};
use exo_app::starter_ship::support::ShipSupport;
use device_core::leaf::Motion;
use exo_app::items::Items;
use exo_app::menu::{start_session_with, Session};
use exo_app::net_live::{Net, RemoteWalker, SessionHull};
use exo_app::origin::WorldPose;
use exo_app::ship::{cabin_contains, in_cabin, CabinShape, RemoteShip, Ship};
use exo_app::starter_ship::StarterShip;
use exo_app::walker::Player;
use exo_app::{build_app, Options};
use exo_app::items_net::RemoteBodies;
use item_core::cargo_wire::{key, CrateAsk};
use net_core::loose::{BodyFrame, Pose};
use std::time::{Duration, Instant};

pub(crate) struct Crew {
    pub(crate) host: App,
    pub(crate) guest: App,
    pub(crate) port: u16,
}

impl Crew {
    pub(crate) fn step(&mut self) {
        self.host.update();
        self.guest.update();
        std::thread::sleep(Duration::from_millis(2));
    }

    pub(crate) fn until(&mut self, secs: f64, what: &str, mut done: impl FnMut(&mut Crew) -> bool) {
        let t0 = Instant::now();
        while !done(self) {
            assert!(t0.elapsed().as_secs_f64() < secs, "timed out after {secs} s: {what}");
            self.step();
        }
        println!("{what}");
    }
}

pub(crate) fn app() -> App {
    let o = Options { headless: true, trial: Some("starter_ship".into()), ..Default::default() };
    let mut app = build_app(&o);
    app.finish();
    app.cleanup();
    app.update();
    app
}

pub(crate) fn host(port_base: u16) -> (App, u16) {
    let port = port_base + (std::process::id() % 400) as u16;
    let mut host = app();
    start_session_with(host.world_mut(), &Session::Host { port }, &[]).expect("host");
    (host, port)
}

pub(crate) fn join(app: &mut App, port: u16) {
    start_session_with(app.world_mut(), &Session::Join { address: format!("127.0.0.1:{port}"), slot: 2 }, &[]).expect("join");
}

pub(crate) fn crew(host: App, port: u16) -> Crew {
    let mut guest = app();
    join(&mut guest, port);
    Crew { host, guest, port }
}

fn ships(app: &mut App) -> Vec<Entity> {
    let w = app.world_mut();
    w.query_filtered::<Entity, With<Ship>>().iter(w).collect()
}

fn remote_ships(app: &mut App) -> Vec<Entity> {
    let w = app.world_mut();
    w.query_filtered::<Entity, With<RemoteShip>>().iter(w).collect()
}

pub(crate) fn trial_ship(app: &App) -> Entity {
    app.world().resource::<StarterShip>().ship.expect("trial ship")
}

pub(crate) fn player<R>(app: &mut App, f: impl FnOnce(&mut Player) -> R) -> R {
    let w = app.world_mut();
    let mut pl = w.query::<&mut Player>().single_mut(w).unwrap();
    f(&mut pl)
}

pub(crate) fn walker_of(app: &mut App, owner: u32) -> Option<DVec3> {
    let w = app.world_mut();
    w.query::<(&RemoteWalker, &WorldPose)>().iter(w).find(|(r, _)| r.owner == owner).map(|(_, p)| p.pos)
}

/// Both walkers are known to the other side.
pub(crate) fn connected(c: &mut Crew) {
    c.until(30.0, "connected, both see each other", |c| walker_of(&mut c.host, 2).is_some() && walker_of(&mut c.guest, 1).is_some());
}

pub(crate) fn anchor(app: &App, name: &str) -> DVec3 {
    app.world().resource::<StarterShip>().geo.anchor(name).at
}

fn shape(app: &App) -> CabinShape {
    app.world().get::<CabinShape>(trial_ship(app)).expect("the starter cabin").clone()
}

/// Stands the guest on the apron at the case: the host gives one only within reach (#391).
fn stand_at_case(c: &mut Crew, id: u32) {
    let w = c.host.world_mut();
    let at = w.query::<(&CrateId, &exo_app::cargo::Crate)>().iter(w).find(|(i, _)| i.0 == id).unwrap().1.body.pos;
    let ship = trial_ship(&c.host);
    let (p, r) = (c.host.world().get::<Position>(ship).unwrap().0, c.host.world().get::<Rotation>(ship).unwrap().0.wide());
    let local = r.inverse() * (at - p);
    stand(&mut c.guest, DVec3::new(local.x, 0.1, local.z + 1.3), false);
    heard(c);
}

/// Puts the host's ship `up` metres above its parking spot, flying at `vel`.
pub(crate) fn fly_host(host: &mut App, up: f64, vel: DVec3) {
    let e = trial_ship(host);
    let w = host.world_mut();
    let p = w.get::<Position>(e).unwrap().0;
    let away = p - w.resource::<exo_app::env::PlanetRes>().centre;
    w.get_mut::<Position>(e).unwrap().0 = p + away.normalize() * up;
    w.get_mut::<LinearVelocity>(e).unwrap().0 = vel.as_vec3();
    w.get_mut::<Ship>(e).unwrap().parked = false;
    w.entity_mut(e).insert(RigidBody::Dynamic);
}

#[test]
fn the_guest_stands_on_the_apron_beside_the_one_starter_ship() {
    let (h, port) = host(25000);
    let mut c = crew(h, port);
    connected(&mut c);
    for _ in 0..60 {
        c.step();
    }
    let ship = trial_ship(&c.guest);
    assert_eq!(ships(&mut c.guest), vec![ship], "the guest has exactly one ship");
    assert_eq!(remote_ships(&mut c.guest), vec![ship], "it is the picture of the host's");
    assert_eq!(c.guest.world().resource::<Net>().proxy_of(1), Some(ship));
    assert_eq!(shape(&c.guest), shape(&c.host));
    assert_eq!(ships(&mut c.host).len(), 1);
    assert!(remote_ships(&mut c.host).is_empty(), "the guest has no ship: no proxy of one");
    assert_eq!(c.host.world().resource::<Net>().proxy_of(2), None);
    assert!(c.guest.world().get::<Position>(ship).unwrap().0.distance(c.host.world().get::<Position>(trial_ship(&c.host)).unwrap().0) < 0.1);
    let (feet, aboard) = player(&mut c.guest, |p| (p.w.pos, p.ship));
    assert_eq!(aboard, None, "outside, on the apron");
    let host_feet = player(&mut c.host, |p| p.w.pos);
    assert!((0.5..3.0).contains(&feet.distance(host_feet)), "beside the host, not on its spot: {} m", feet.distance(host_feet));
    let seen = walker_of(&mut c.host, 2).unwrap();
    assert!(seen.distance(feet) < 0.5, "the host sees the guest {} m off", seen.distance(feet));
}

#[test]
fn a_guest_in_the_mess_is_aboard_the_hosts_cabin() {
    let (h, port) = host(25400);
    let mut c = crew(h, port);
    connected(&mut c);
    let ship = trial_ship(&c.guest);
    let spot = anchor(&c.guest, "mess") + DVec3::Y * 0.02;
    player(&mut c.guest, |p| {
        p.ship = Some(ship);
        p.w.pos = spot;
        p.w.halt();
        p.cabin_up = DVec3::Y;
    });
    c.until(10.0, "the host has the guest in its cabin at the same place", |c| c.host.world().resource::<Net>().cabin_pose_of(2).is_some_and(|p| p.pos.distance(spot) < 0.3));
    let seen = c.host.world().resource::<Net>().cabin_pose_of(2).unwrap().pos;
    let cabin = shape(&c.host);
    assert!(in_cabin(Some(&cabin), seen, 0.0), "{seen:?}");
    assert!(!cabin_contains(seen, 0.3), "the mess is outside the Kackfass-1 box");
    assert_eq!(player(&mut c.guest, |p| p.ship), Some(ship), "and the guest stays aboard");
}

#[test]
fn a_guest_with_another_hull_is_refused() {
    let (h, port) = host(25800);
    let mut c = crew(h, port);
    c.guest.world_mut().resource_mut::<SessionHull>().0.geometry ^= 1;
    c.until(20.0, "the guest is told why", |c| c.guest.world().resource::<Net>().refused.is_some());
    for _ in 0..120 {
        c.step();
    }
    assert!(c.host.world().resource::<Net>().peer_slots().is_empty(), "not a peer");
    assert!(walker_of(&mut c.host, 2).is_none());
    let net = c.guest.world().resource::<Net>();
    assert!(!net.connected());
    let text = net.refusal_text().unwrap();
    assert!(text.contains("files differ"), "{text}");
}

#[test]
fn a_late_guest_boards_the_flying_ship_and_stays() {
    let (mut h, port) = host(26200);
    fly_host(&mut h, 60.0, DVec3::new(40.0, 0.0, 0.0));
    let mut c = crew(h, port);
    let ship = trial_ship(&c.guest);
    c.until(30.0, "the guest is put aboard", |c| player(&mut c.guest, |p| p.ship) == Some(ship));
    let mess = anchor(&c.guest, "mess");
    let start = c.guest.world().get::<Position>(ship).unwrap().0;
    // 3 s of game time with the ship under way.
    for i in 0..180 {
        c.step();
        let (aboard, at, grounded) = player(&mut c.guest, |p| (p.ship, p.w.pos, p.w.grounded));
        assert_eq!(aboard, Some(ship), "tick {i}: thrown out at {at:?}");
        assert!(at.is_finite() && at.distance(mess) < 1.0, "tick {i}: {at:?}");
        assert!(i < 60 || grounded, "tick {i}: not standing");
    }
    let moved = c.guest.world().get::<Position>(ship).unwrap().0.distance(start);
    assert!(moved > 10.0, "the ship flew while the guest stood in it: {moved:.1} m");
    let up = c.guest.world().get::<Rotation>(ship).unwrap().0.wide() * DVec3::Y;
    assert!(player(&mut c.guest, |p| p.view_up.dot(up) > 0.99));
}

#[test]
fn a_rejoin_on_the_same_slot_leaves_before_it_joins() {
    let (h, port) = host(26600);
    let mut c = crew(h, port);
    connected(&mut c);
    // What the host keeps for the slot: a case in the guest's hands and a running refill. The old
    // guest then vanishes without a word.
    c.until(10.0, "the host has numbered its cases", |c| c.host.world_mut().query::<&CrateId>().iter(c.host.world()).count() == 2);
    let id = c.host.world_mut().query::<&CrateId>().iter(c.host.world()).next().unwrap().0;
    stand_at_case(&mut c, id);
    c.host.world_mut().resource_mut::<CrateNet>().asks.push((2, CrateAsk::Take { id }));
    c.host.update();
    c.host.world_mut().resource_mut::<Items>().note_refill(2, true);
    assert_eq!(c.host.world().resource::<CrateNet>().book.holder(id), Some(2));
    let old = std::mem::replace(&mut c.guest, app());
    // Silent for over a second: the slot counts as free.
    let t0 = Instant::now();
    while t0.elapsed() < Duration::from_millis(1300) {
        c.host.update();
        std::thread::sleep(Duration::from_millis(2));
    }
    assert_eq!(c.host.world().resource::<CrateNet>().book.holder(id), Some(2), "still held: nothing was heard of a leave");
    join(&mut c.guest, c.port);
    c.until(30.0, "the new guest is in", |c| c.guest.world().resource::<Net>().connected() && walker_of(&mut c.host, 2).is_some());
    assert_eq!(c.host.world().resource::<Net>().peer_slots(), vec![2]);
    assert_eq!(c.host.world().resource::<CrateNet>().book.holder(id), None, "the old connection's case was let go");
    assert!(!c.host.world().resource::<Items>().refilling.contains(&2), "and its refill stopped");
    c.until(10.0, "the new guest has both cases", |c| c.guest.world_mut().query::<&CrateId>().iter(c.guest.world()).count() == 2);
    drop(old);
}

/// The guest's cabin in space: no vacuum for a crewmate aboard (the host is skipped there too).
#[test]
fn a_guest_aboard_in_space_keeps_their_health() {
    let (mut h, port) = host(27000);
    fly_host(&mut h, 9000.0, DVec3::ZERO);
    let mut c = crew(h, port);
    let ship = trial_ship(&c.guest);
    c.until(30.0, "the guest is put aboard", |c| player(&mut c.guest, |p| p.ship) == Some(ship) && walker_of(&mut c.host, 2).is_some());
    // 30 s of game time: decompression used to kill in about 12.
    for _ in 0..1800 {
        c.host.update();
        c.guest.update();
    }
    let body = &c.host.world().resource::<HealthState>().bodies[&2];
    assert!(body.respawn_in.is_none() && body.health.strength("decompression") == 0.0 && body.health.vitality() > 99.0, "{:?}", body.health);
    assert_eq!(player(&mut c.guest, |p| p.ship), Some(ship));
}

pub(crate) fn mech(app: &mut App, which: Which) -> Mechanism {
    let m = *app.world().resource::<Mechanisms>();
    let e = if which == Which::Ramp { m.ramp } else { m.door };
    app.world().get::<Mechanism>(e.unwrap()).unwrap().clone()
}

/// F on a control, without the aim: what `interaction` sends.
pub(crate) fn use_control(app: &mut App, pick: fn(&Mechanisms) -> Option<Entity>) {
    let e = pick(app.world().resource::<Mechanisms>()).unwrap();
    app.world_mut().write_message(UseRequest(e));
}

/// Stands the player at a ship-frame spot: aboard (feet, ship-local) or outside.
pub(crate) fn stand(app: &mut App, at: DVec3, aboard: bool) {
    let ship = trial_ship(app);
    let (p, r) = (app.world().get::<Position>(ship).unwrap().0, app.world().get::<Rotation>(ship).unwrap().0.wide());
    let world = p + r * at;
    player(app, |pl| {
        pl.ship = aboard.then_some(ship);
        pl.w.pos = if aboard { at } else { world };
        pl.w.halt();
        if aboard {
            pl.cabin_up = DVec3::Y;
        } else {
            pl.up = r * DVec3::Y;
        }
    });
}

/// On the apron in front of the outside stern panel.
fn at_outside_panel(app: &mut App) {
    let a = anchor(app, "ramp_control_outside");
    stand(app, DVec3::new(a.x - 0.15, 0.1, a.z + 0.8), false);
}

fn at_inside_panel(app: &mut App) {
    let at = anchor(app, "ramp_control_inside") + DVec3::new(-0.2, -1.2, -0.95);
    stand(app, DVec3::new(at.x, anchor(app, "cargo_bay").y + 0.02, at.z), true);
}

pub(crate) fn run_for(c: &mut Crew, ticks: usize) {
    for _ in 0..ticks {
        c.step();
    }
}

/// Connected, and the guest has heard the host's state (the ship stands).
pub(crate) fn with_state(c: &mut Crew) {
    connected(c);
    c.until(20.0, "the guest hears the host's parts", |c| c.guest.world().resource::<ShipSupport>().landed());
}

/// The host hears the guest where it was put.
pub(crate) fn heard(c: &mut Crew) {
    run_for(c, 30);
}

pub(crate) fn both_at(c: &mut Crew, which: Which, motion: Motion) -> bool {
    let (h, g) = (mech(&mut c.host, which), mech(&mut c.guest, which));
    h.leaf.motion() == motion && g.leaf.motion() == motion && (h.shown_pos() - g.shown_pos()).abs() < 0.02
}

#[test]
fn the_guest_lowers_the_hosts_ramp_and_a_late_joiner_hears_it() {
    let (h, port) = host(27400);
    let mut c = crew(h, port);
    with_state(&mut c);
    at_outside_panel(&mut c.guest);
    heard(&mut c);
    use_control(&mut c.guest, |m| m.ramp_outside);
    c.guest.update();
    assert_eq!(mech(&mut c.guest, Which::Ramp).leaf.motion(), Motion::Opening, "the guest's lever moves at once");
    c.until(20.0, "both ramps are down", |c| both_at(c, Which::Ramp, Motion::Open));

    // A second guest process on the same slot joins the lowered ramp.
    c.guest = app();
    let t0 = Instant::now();
    while t0.elapsed() < Duration::from_millis(1300) {
        c.host.update();
        std::thread::sleep(Duration::from_millis(2));
    }
    join(&mut c.guest, c.port);
    c.until(30.0, "the late guest has the lowered ramp", |c| both_at(c, Which::Ramp, Motion::Open));

    // And one that joins half way.
    use_control(&mut c.host, |m| m.ramp_inside);
    for _ in 0..90 {
        c.host.update();
    }
    let half = mech(&mut c.host, Which::Ramp).leaf.pos();
    assert!((0.3..0.8).contains(&half), "{half}");
    c.guest = app();
    // Silent for over a second, so the slot is free; the host's leaf only moves with its updates.
    std::thread::sleep(Duration::from_millis(1300));
    join(&mut c.guest, c.port);
    c.until(30.0, "the half-way guest follows", |c| {
        let (h, g) = (mech(&mut c.host, Which::Ramp), mech(&mut c.guest, Which::Ramp));
        // Its copy leaves "closed" with the first state it hears.
        let heard = g.leaf.pos() > 0.0;
        if heard {
            println!("half way: host {:?} {:.3}, late guest {:?} {:.3}", h.leaf.motion(), h.leaf.pos(), g.leaf.motion(), g.leaf.pos());
            assert!(h.leaf.moving(), "the guest joined while the ramp moves");
            assert!(g.leaf.motion() == h.leaf.motion() && (g.shown_pos() - h.shown_pos()).abs() < 0.1);
        }
        heard
    });
    c.until(20.0, "and ends closed like the host's", |c| both_at(c, Which::Ramp, Motion::Closed));
}

#[test]
fn an_ask_from_out_of_reach_moves_nothing_and_the_guest_goes_back() {
    let (h, port) = host(27800);
    let mut c = crew(h, port);
    with_state(&mut c);
    // The guest stands on the apron at its start, metres from the stern.
    use_control(&mut c.guest, |m| m.ramp_outside);
    c.guest.update();
    assert_eq!(mech(&mut c.guest, Which::Ramp).leaf.motion(), Motion::Opening);
    c.until(10.0, "the guest's ramp returns", |c| {
        assert!(mech(&mut c.host, Which::Ramp).leaf.is_closed(), "nothing moves on the host");
        let g = mech(&mut c.guest, Which::Ramp);
        g.leaf.is_closed() && g.ease == 0.0
    });
    let shown = &c.guest.world().resource::<exo_app::gameplay::Gameplay>().shown;
    assert!(shown.iter().any(|l| l.text == "Cargo ramp: out of reach"), "{shown:?}");
}

#[test]
fn the_ramp_does_not_close_on_a_guest_and_finishes_when_it_leaves() {
    let (h, port) = host(28400);
    let mut c = crew(h, port);
    with_state(&mut c);
    use_control(&mut c.host, |m| m.ramp_inside);
    c.until(20.0, "both ramps are down", |c| both_at(c, Which::Ramp, Motion::Open));

    // The guest stands on the lowered leaf, 1.6 m out from the hinge.
    let hinge = c.guest.world().resource::<StarterShip>().geo.anchor("ramp_hinge");
    let drop = anchor(&c.guest, "ramp_lowered_deg").x.to_radians();
    let on_leaf = hinge.at + hinge.forward * (1.6 * drop.cos()) - DVec3::Y * (1.6 * drop.sin() - 0.1);
    stand(&mut c.guest, on_leaf, false);
    run_for(&mut c, 60);
    let ship = trial_ship(&c.guest);
    let local = |c: &mut Crew| {
        let (p, r) = (c.guest.world().get::<Position>(ship).unwrap().0, c.guest.world().get::<Rotation>(ship).unwrap().0.wide());
        let (aboard, at) = player(&mut c.guest, |p| (p.ship.is_some(), p.w.pos));
        if aboard { at } else { r.inverse() * (at - p) }
    };
    let before = local(&mut c);
    assert!(before.y > 0.2 && player(&mut c.guest, |p| p.w.grounded), "standing on the leaf: {before:?}");
    use_control(&mut c.host, |m| m.ramp_inside);
    for i in 0..150 {
        c.step();
        let pos = mech(&mut c.host, Which::Ramp).leaf.pos();
        assert!(pos > 0.97, "tick {i}: the ramp closes on the guest: {pos}");
    }
    let after = local(&mut c);
    assert!(after.distance(before) < 0.1 && player(&mut c.guest, |p| p.w.grounded), "the guest is not thrown: {before:?} -> {after:?}");

    // Out of the way, raise again and drop out while it moves.
    stand(&mut c.guest, hinge.at + hinge.forward * 8.0 - DVec3::Y * (hinge.at.y - 0.1), false);
    heard(&mut c);
    use_control(&mut c.host, |m| m.ramp_inside);
    run_for(&mut c, 40);
    assert!(mech(&mut c.host, Which::Ramp).leaf.moving());
    c.guest.world_mut().resource_mut::<Net>().say_bye();
    c.guest = app();
    for _ in 0..400 {
        c.host.update();
    }
    assert!(mech(&mut c.host, Which::Ramp).leaf.is_closed(), "{:?}", mech(&mut c.host, Which::Ramp).leaf);
}

#[test]
fn the_door_does_not_close_on_a_guest_in_the_doorway_or_on_its_crate() {
    let (h, port) = host(28800);
    let mut c = crew(h, port);
    with_state(&mut c);
    use_control(&mut c.host, |m| m.door_aft);
    c.until(20.0, "both doors are open", |c| both_at(c, Which::Door, Motion::Open));
    let door = anchor(&c.guest, "door_service") + DVec3::Y * 0.02;
    stand(&mut c.guest, door, true);
    heard(&mut c);
    use_control(&mut c.host, |m| m.door_aft);
    for i in 0..120 {
        c.step();
        let pos = mech(&mut c.host, Which::Door).leaf.pos();
        // The leaf's edge meets a body in the middle of the doorway at about 0.73.
        assert!(pos > 0.7, "tick {i}: the door closes on the guest: {pos}");
    }
    assert!(both_at(&mut c, Which::Door, Motion::Open), "it turned back on both sides: {:?}", mech(&mut c.host, Which::Door).leaf);

    // The guest steps aside and holds a case in the doorway instead.

    c.until(10.0, "the host has numbered its cases", |c| c.host.world_mut().query::<&CrateId>().iter(c.host.world()).count() == 2);
    let id = c.host.world_mut().query::<&CrateId>().iter(c.host.world()).next().unwrap().0;
    stand_at_case(&mut c, id);
    c.host.world_mut().resource_mut::<CrateNet>().asks.push((2, CrateAsk::Take { id }));
    c.host.update();
    assert_eq!(c.host.world().resource::<CrateNet>().book.holder(id), Some(2));
    stand(&mut c.guest, door + DVec3::Z * 3.0, true);
    heard(&mut c);
    let at = door + DVec3::Y * 0.8;
    let t = c.host.world().resource::<Net>().server_now();
    c.host.world_mut().resource_mut::<RemoteBodies>().tracks.entry(key(id)).or_default().push(Pose { t, frame: BodyFrame::Ship(1), pos: at, vel: DVec3::ZERO, rot: DQuat::IDENTITY });
    run_for(&mut c, 30);
    use_control(&mut c.host, |m| m.door_aft);
    for i in 0..120 {
        c.step();
        let pos = mech(&mut c.host, Which::Door).leaf.pos();
        assert!(pos > 0.3, "tick {i}: the door closes on the carried case: {pos}");
    }
    assert!(mech(&mut c.host, Which::Door).leaf.is_open(), "{:?}", mech(&mut c.host, Which::Door).leaf);
}

#[test]
fn in_flight_the_guest_is_told_why_the_ramp_stays_shut() {
    let (mut h, port) = host(29200);
    fly_host(&mut h, 60.0, DVec3::ZERO);
    let mut c = crew(h, port);
    let ship = trial_ship(&c.guest);
    c.until(30.0, "the guest is put aboard", |c| player(&mut c.guest, |p| p.ship) == Some(ship) && walker_of(&mut c.host, 2).is_some());
    at_inside_panel(&mut c.guest);
    heard(&mut c);
    assert!(!c.guest.world().resource::<ShipSupport>().landed(), "the guest shows the host's answer");
    // The prompt blocks F; the ask goes out anyway, as from a guest that had not heard yet.
    use_control(&mut c.guest, |m| m.ramp_inside);
    c.until(10.0, "refused with the text", |c| {
        assert!(mech(&mut c.host, Which::Ramp).leaf.is_closed());
        c.guest.world().resource::<exo_app::gameplay::Gameplay>().shown.iter().any(|l| l.text == "Cargo ramp: ship must stand on its feet")
    });
    c.until(10.0, "the guest's ramp is shut again", |c| mech(&mut c.guest, Which::Ramp).leaf.is_closed());
}

#[test]
fn a_guest_on_the_leaf_rides_it_down() {
    let (h, port) = host(29600);
    let mut c = crew(h, port);
    with_state(&mut c);
    use_control(&mut c.host, |m| m.ramp_inside);
    // About level: the leaf is 4 deg below horizontal at 0.85 and ends at 20.
    c.until(20.0, "both ramps are nearly down", |c| mech(&mut c.host, Which::Ramp).leaf.pos() > 0.8 && mech(&mut c.guest, Which::Ramp).shown_pos() > 0.8);
    let m = mech(&mut c.guest, Which::Ramp);
    let (centre, rot) = m.geom.pose(m.shown_pos());
    let feet = centre + rot * DVec3::new(0.0, m.geom.size.y * 0.5 + 0.03, -m.geom.size.z * 0.5 + 1.6);
    stand(&mut c.guest, feet, false);
    let ship = trial_ship(&c.guest);
    for i in 0..90 {
        c.step();
        let (p, r) = (c.guest.world().get::<Position>(ship).unwrap().0, c.guest.world().get::<Rotation>(ship).unwrap().0.wide());
        let (aboard, at, grounded) = player(&mut c.guest, |p| (p.ship.is_some(), p.w.pos, p.w.grounded));
        let at = if aboard { at } else { r.inverse() * (at - p) };
        let m = mech(&mut c.guest, Which::Ramp);
        let gap = m.geom.distance(m.shown_pos(), at);
        assert!((-0.05..0.3).contains(&gap), "tick {i}: feet {gap:.3} m off the leaf at {:.2}: {at:?}", m.shown_pos());
        assert!(at.distance(feet) < 1.0, "tick {i}: thrown to {at:?}");
        assert!(i < 30 || grounded, "tick {i}: not standing");
    }
    assert!(both_at(&mut c, Which::Ramp, Motion::Open));
}

fn at_stop(app: &mut App) {
    let at = anchor(app, "scram_use");
    stand(app, at + DVec3::Y * 0.02, true);
}

/// F on a control of the reactor, as `interact` sends it.
fn use_reactor(app: &mut App, control: Control) {
    let w = app.world_mut();
    let e = w.query::<(Entity, &MachineControl)>().iter(w).find(|(_, m)| m.0 == control).map(|(e, _)| e).unwrap();
    w.write_message(UseRequest(e));
}

fn machines(app: &App) -> &ShipMachines {
    app.world().resource::<ShipMachines>()
}

fn thrust(app: &App) -> f64 {
    app.world().resource::<exo_app::crew_trial::TrialPower>().fraction
}

#[test]
fn the_guests_stop_cuts_the_hosts_thrust_and_a_late_joiner_hears_it() {
    let (h, port) = host(25400);
    let mut c = crew(h, port);
    with_state(&mut c);
    assert_eq!((machines(&c.host).mains, machines(&c.guest).mains, thrust(&c.host)), (Mains::On, Mains::On, 1.0));

    // From the apron nothing happens, and the guest's copy stays the host's.
    use_reactor(&mut c.guest, Control::Stop);
    run_for(&mut c, 60);
    assert!(!machines(&c.host).reactor.cover && !machines(&c.guest).reactor.cover, "out of reach");

    at_stop(&mut c.guest);
    heard(&mut c);
    use_reactor(&mut c.guest, Control::Stop);
    c.until(10.0, "the cover is up on both", |c| machines(&c.host).reactor.cover && machines(&c.guest).reactor.cover);
    assert_eq!(thrust(&c.host), 1.0);
    use_reactor(&mut c.guest, Control::Stop);
    c.until(10.0, "both are dark", |c| machines(&c.host).mains == Mains::Off && machines(&c.guest).mains == Mains::Off);
    run_for(&mut c, 3);
    assert!(thrust(&c.host) < 0.35, "{}", thrust(&c.host));

    // Half a restart, then somebody new joins into it.
    for i in 0..2 {
        c.host.world_mut().resource_mut::<ShipMachines>().direct(Want::Switch(i, true)).unwrap();
    }
    c.guest = app();
    assert_eq!(machines(&c.guest).mains, Mains::On, "a new ship knows nothing yet");
    let t0 = Instant::now();
    while t0.elapsed() < Duration::from_millis(1300) {
        c.host.update();
        std::thread::sleep(Duration::from_millis(2));
    }
    join(&mut c.guest, c.port);
    c.until(30.0, "the late guest has the whole state", |c| {
        let (h, g) = (machines(&c.host).reactor, machines(&c.guest).reactor);
        machines(&c.guest).mains == Mains::Off && g.switches == [true, true, false] && g.lever == h.lever && g.stops == 1 && (g.thrust - h.thrust).abs() < 0.01
    });
    c.until(10.0, "and what the reactor's screens show", |c| {
        let (h, g) = (machines(&c.host).readings, machines(&c.guest).readings);
        g.output_kw == 0.0 && g.graph_output[..20].iter().any(|kw| *kw > 0) && (g.battery - h.battery).abs() < 0.05
    });

    // Joining was silent; the rest of the restart is heard on both machines.
    let restart = |app: &App| ["start lamp", "reactor catches"].map(|what| app.world().resource::<exo_app::starter_ship::sound::CueLog>().count(what));
    run_for(&mut c, 120);
    assert_eq!(restart(&c.guest), [0, 0], "joined into it");
    let ask = |c: &mut Crew, want| c.host.world_mut().resource_mut::<ShipMachines>().direct(want).unwrap();
    ask(&mut c, Want::Switch(2, true));
    run_for(&mut c, 30);
    ask(&mut c, Want::Lever(1));
    c.until(20.0, "five lamps on both", |c| restart(&c.host)[0] == 5 && restart(&c.guest)[0] == 5);
    ask(&mut c, Want::Lever(2));
    c.until(20.0, "both hear it catch", |c| restart(&c.host)[1] == 1 && restart(&c.guest)[1] == 1);
    run_for(&mut c, 120);
    assert_eq!((restart(&c.host), restart(&c.guest)), ([5, 1], [5, 1]));
}

/// The thump's target, where the reactor's STOP is: the table brings its own.
fn thump_spot(app: &mut App) -> Entity {
    let at = anchor(app, "scram_button");
    let w = app.world_mut();
    let ship = w.resource::<StarterShip>().ship;
    w.spawn((Usable { verb: "Thump".into(), name: "table".into(), at, ship, reach: 2.2, blocked: None }, TableThump)).id()
}

#[test]
fn the_table_jams_for_both_and_either_thump_frees_it() {
    let (h, port) = host(25700);
    let mut c = crew(h, port);
    with_state(&mut c);
    let (host_spot, guest_spot) = (thump_spot(&mut c.host), thump_spot(&mut c.guest));
    let jam = |c: &mut Crew, corner| c.host.world_mut().resource_mut::<ShipMachines>().jam(corner);
    let both = |c: &Crew, corner| machines(&c.host).table_jam == corner && machines(&c.guest).table_jam == corner;

    jam(&mut c, 3);
    c.until(10.0, "the same corner on both", |c| both(c, 3));
    jam(&mut c, 7);
    c.guest.world_mut().resource_mut::<ShipMachines>().jam(1);
    run_for(&mut c, 30);
    assert!(both(&c, 3), "no such corner, and a guest jams nothing");

    // From the apron the guest does not reach the frame.
    c.guest.world_mut().write_message(UseRequest(guest_spot));
    run_for(&mut c, 60);
    assert!(both(&c, 3), "out of reach");
    at_stop(&mut c.guest);
    heard(&mut c);
    c.guest.world_mut().write_message(UseRequest(guest_spot));
    c.until(10.0, "the guest's thump frees it for both", |c| both(c, 0));

    jam(&mut c, 2);
    c.until(10.0, "jammed again", |c| both(c, 2));
    c.host.world_mut().write_message(UseRequest(host_spot));
    c.until(10.0, "the host's thump frees it for both", |c| both(c, 0));

    jam(&mut c, 4);
    c.guest = app();
    let t0 = Instant::now();
    while t0.elapsed() < Duration::from_millis(1300) {
        c.host.update();
        std::thread::sleep(Duration::from_millis(2));
    }
    join(&mut c.guest, c.port);
    c.until(30.0, "a late guest hears the corner", |c| both(c, 4));
}

/// The screen hangs in a ship that flies away under its pointer; its tab is each player's own.
#[test]
fn a_guest_uses_the_reactor_screen_in_the_flying_ship() {
    use exo_app::controls::Controls;
    use exo_app::displays::{aim_at, world_point_of, ActiveDisplay, DisplayPanel};
    use exo_app::starter_ship::reactor_screens::{ScreenTab, MAIN};
    use display_core::reactor_main::{Tab, TAB_HISTORY};
    let (h, port) = host(25900);
    let mut c = crew(h, port);
    with_state(&mut c);
    let spot = anchor(&c.guest, "reactor_service") + DVec3::Y * 0.02;
    stand(&mut c.guest, spot, true);
    fly_host(&mut c.host, 200.0, DVec3::new(40.0, 0.0, 0.0));
    run_for(&mut c, 60);
    let screen = |app: &mut App| {
        let w = app.world_mut();
        w.query::<&DisplayPanel>().iter(w).find(|d| d.id == MAIN).unwrap().clone()
    };
    let using = |app: &App| app.world().resource::<ActiveDisplay>().using().is_some();
    let at = anchor(&c.guest, "screen_main");
    super::starter_box::look(&mut c.guest, at);
    run_for(&mut c, 5);
    c.guest.world_mut().resource_mut::<Controls>().taps.push(KeyCode::KeyF);
    c.until(5.0, "F takes the screen", |c| using(&c.guest));
    let d = screen(&mut c.guest);
    let key = world_point_of(c.guest.world(), &d, TAB_HISTORY, None).expect("the HISTORY key");
    aim_at(c.guest.world_mut(), key);
    // Nobody flies it, so it has braked by now.
    fly_host(&mut c.host, 0.0, DVec3::new(40.0, 0.0, 0.0));
    c.until(5.0, "the ship has moved on", |c| screen(&mut c.guest).centre.distance(d.centre) > 1.0);
    c.guest.world_mut().resource_mut::<Controls>().click = true;
    c.until(5.0, "HISTORY is open", |c| c.guest.world().resource::<ScreenTab>().0 == Tab::History);
    assert_eq!(c.host.world().resource::<ScreenTab>().0, Tab::Control, "the host keeps its own tab");
    assert!(using(&c.guest));
    c.guest.world_mut().resource_mut::<Controls>().taps.push(KeyCode::KeyF);
    c.until(5.0, "F leaves it", |c| !using(&c.guest));
}
