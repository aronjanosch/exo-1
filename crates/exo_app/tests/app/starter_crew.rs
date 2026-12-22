//! Co-op on the starter ship (#390): two app instances in one process over loopback, one ship.
//! Every wait polls for an outcome with a time limit.
use avian3d::prelude::*;
use bevy::math::DVec3;
use bevy::prelude::*;
use exo_app::crate_net::{CrateId, CrateNet};
use exo_app::health::HealthState;
use exo_app::items::Items;
use exo_app::menu::{start_session_with, Session};
use exo_app::net_live::{Net, RemoteWalker, SessionHull};
use exo_app::origin::WorldPose;
use exo_app::ship::{cabin_contains, in_cabin, CabinShape, RemoteShip, Ship};
use exo_app::starter_ship::StarterShip;
use exo_app::walker::Player;
use exo_app::{build_app, Options};
use item_core::cargo_wire::CrateAsk;
use std::time::{Duration, Instant};

struct Crew {
    host: App,
    guest: App,
    port: u16,
}

impl Crew {
    fn step(&mut self) {
        self.host.update();
        self.guest.update();
        std::thread::sleep(Duration::from_millis(2));
    }

    fn until(&mut self, secs: f64, what: &str, mut done: impl FnMut(&mut Crew) -> bool) {
        let t0 = Instant::now();
        while !done(self) {
            assert!(t0.elapsed().as_secs_f64() < secs, "timed out after {secs} s: {what}");
            self.step();
        }
        println!("{what}");
    }
}

fn app() -> App {
    let o = Options { headless: true, trial: Some("starter_ship".into()), ..Default::default() };
    let mut app = build_app(&o);
    app.finish();
    app.cleanup();
    app.update();
    app
}

fn host(port_base: u16) -> (App, u16) {
    let port = port_base + (std::process::id() % 400) as u16;
    let mut host = app();
    start_session_with(host.world_mut(), &Session::Host { port }, &[]).expect("host");
    (host, port)
}

fn join(app: &mut App, port: u16) {
    start_session_with(app.world_mut(), &Session::Join { address: format!("127.0.0.1:{port}"), slot: 2 }, &[]).expect("join");
}

fn crew(host: App, port: u16) -> Crew {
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

fn trial_ship(app: &App) -> Entity {
    app.world().resource::<StarterShip>().ship.expect("trial ship")
}

fn player<R>(app: &mut App, f: impl FnOnce(&mut Player) -> R) -> R {
    let w = app.world_mut();
    let mut pl = w.query::<&mut Player>().single_mut(w).unwrap();
    f(&mut pl)
}

fn walker_of(app: &mut App, owner: u32) -> Option<DVec3> {
    let w = app.world_mut();
    w.query::<(&RemoteWalker, &WorldPose)>().iter(w).find(|(r, _)| r.owner == owner).map(|(_, p)| p.pos)
}

/// Both walkers are known to the other side.
fn connected(c: &mut Crew) {
    c.until(30.0, "connected, both see each other", |c| walker_of(&mut c.host, 2).is_some() && walker_of(&mut c.guest, 1).is_some());
}

fn anchor(app: &App, name: &str) -> DVec3 {
    app.world().resource::<StarterShip>().geo.anchor(name).at
}

fn shape(app: &App) -> CabinShape {
    app.world().get::<CabinShape>(trial_ship(app)).expect("the starter cabin").clone()
}

/// Puts the host's ship `up` metres above its parking spot, flying at `vel`.
fn fly_host(host: &mut App, up: f64, vel: DVec3) {
    let e = trial_ship(host);
    let w = host.world_mut();
    let p = w.get::<Position>(e).unwrap().0;
    let away = p - w.resource::<exo_app::env::PlanetRes>().centre;
    w.get_mut::<Position>(e).unwrap().0 = p + away.normalize() * up;
    w.get_mut::<LinearVelocity>(e).unwrap().0 = vel;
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
    let up = c.guest.world().get::<Rotation>(ship).unwrap().0 * DVec3::Y;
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
