//! The crew rig (#342): a host pilots, a guest works the pump panel of the same moving ship, two
//! app instances in one process over loopback. Every wait polls for an outcome with a time limit.
use exo_app::precision::Wide;
use bevy::math::DVec3;
use bevy::prelude::*;
use avian3d::prelude::*;
use exo_app::controls::Controls;
use exo_app::crew_trial::rig::{self, RigState, GUEST_START, PUMP_PANEL_POS};
use exo_app::crew_trial::{CrewPoses, CrewTrial, Denied};
use exo_app::dev_area::ship::{ReactorCounts, ReactorSim};
use exo_app::items::Items;
use exo_app::menu::{start_session_with, Session};
use exo_app::net_live::Net;
use exo_app::ship::{cabin_contains, RemoteShip, Ship};
use exo_app::walker::Player;
use exo_app::{build_app, Options};
use item_core::wire::{PumpMode, ReactorAsk, ReactorFault};
use std::time::{Duration, Instant};

struct Crew {
    host: App,
    guest: App,
    start: Instant,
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
        println!("[{:5.1} s] {what}", self.start.elapsed().as_secs_f64());
    }

    fn run_ticks(&mut self, n: usize) {
        for _ in 0..n {
            self.step();
        }
    }
}

fn app() -> App {
    let o = Options { headless: true, dev_area: true, warm_reactor: true, ..Default::default() };
    let mut app = build_app(&o);
    // The integration registers the rig and inserts `CrewTrial` through its launch flag; this
    // is the test-only way to start it.
    rig::plugin(&mut app);
    app.insert_resource(CrewTrial::default());
    app.finish();
    app.cleanup();
    app.update();
    app
}

/// Host and guest joined, the host seated at the helm, the guest standing in the host's cabin and
/// known there by the host.
fn join(port_base: u16) -> Crew {
    let port = port_base + (std::process::id() % 400) as u16;
    let (mut host, mut guest) = (app(), app());
    let start = Instant::now();
    start_session_with(host.world_mut(), &Session::Host { port }, &[]).expect("host");
    start_session_with(guest.world_mut(), &Session::Join { address: format!("127.0.0.1:{port}"), slot: 2 }, &[]).expect("join");
    let mut c = Crew { host, guest, start };
    c.until(30.0, "connected, both see each other", |c| {
        c.host.world_mut().query::<&exo_app::net_live::RemoteWalker>().iter(c.host.world()).count() == 1
            && c.guest.world_mut().query::<&exo_app::net_live::RemoteWalker>().iter(c.guest.world()).count() == 1
    });
    c.until(20.0, "the guest is aboard the host's ship and the host knows it", |c| aboard(&mut c.host, 2) && aboard(&mut c.host, 1));
    c
}

fn aboard(app: &mut App, slot: u32) -> bool {
    app.world().resource::<CrewPoses>().aboard.iter().any(|p| p.0 == slot)
}

fn pose(app: &App, slot: u32) -> Option<DVec3> {
    app.world().resource::<CrewPoses>().aboard.iter().find(|p| p.0 == slot).map(|p| p.1)
}

fn player<R>(app: &mut App, f: impl FnOnce(&mut Player) -> R) -> R {
    let w = app.world_mut();
    let mut pl = w.query::<&mut Player>().single_mut(w).unwrap();
    f(&mut pl)
}

fn own_ship(app: &mut App) -> Entity {
    let w = app.world_mut();
    w.query_filtered::<Entity, (With<Ship>, Without<RemoteShip>)>().single(w).unwrap()
}

fn host_ship_state(app: &mut App) -> (DVec3, DVec3, Quat) {
    let e = own_ship(app);
    let w = app.world();
    (w.get::<Position>(e).unwrap().0, w.get::<LinearVelocity>(e).unwrap().0.wide(), w.get::<Rotation>(e).unwrap().0)
}

fn ask(app: &mut App, a: ReactorAsk) {
    app.world_mut().resource_mut::<Items>().ask_reactor(a);
}

fn flow(app: &App) -> f64 {
    app.world().resource::<ReactorSim>().room.flow()
}

fn mode(app: &App) -> PumpMode {
    app.world().resource::<Items>().reactor.expect("news").pump_mode
}

fn tank(app: &App) -> f64 {
    app.world().resource::<ReactorSim>().room.pump().tank()
}

fn state(app: &App) -> &RigState {
    app.world().resource::<RigState>()
}

/// Where a guest stands to reach the panel.
fn at_panel() -> DVec3 {
    PUMP_PANEL_POS + DVec3::new(-0.6, 0.02, 0.0)
}

fn guest_stands_at(c: &mut Crew, at: DVec3) {
    player(&mut c.guest, |p| {
        p.w.pos = at;
        p.w.halt();
    });
}

fn verdicts_for(app: &App, a: ReactorAsk) -> Vec<Result<(), Denied>> {
    state(app).log.iter().filter(|v| v.ask == a).map(|v| v.result).collect()
}

#[test]
fn the_host_flies_and_the_guest_changes_the_pump_of_the_same_ship() {
    let mut c = join(23000);
    // One ship: the guest is in the proxy of the host's ship, its own ship stays parked.
    let proxy = c.guest.world().resource::<Net>().proxy_of(1).expect("proxy of the host's ship");
    assert_eq!(player(&mut c.guest, |p| p.ship), Some(proxy));
    let guest_own = own_ship(&mut c.guest);
    assert!(c.guest.world().get::<Ship>(guest_own).unwrap().parked, "the guest's own ship is parked out of the way");
    assert!(player(&mut c.host, |p| p.seated), "the host starts seated at the helm");
    assert_eq!(c.host.world().resource::<Items>().host.inventory(2).count("wrench"), 1, "the guest has a wrench");
    c.until(10.0, "the guest's wrench is confirmed on its side", |c| c.guest.world().resource::<Items>().client.confirmed.count("wrench") == 1);

    // The host flies: up and forward off the ground first, then rolling (a roll on the ground
    // would only lay the hull on the terrain).
    let (p0, _, _) = host_ship_state(&mut c.host);
    c.host.world_mut().resource_mut::<Controls>().held.extend([KeyCode::KeyW, KeyCode::Space]);
    c.until(60.0, "the ship is off the ground and fast", |c| {
        let (p, v, _) = host_ship_state(&mut c.host);
        p.distance(p0) > 30.0 && v.length() > 5.0
    });
    let (_, _, q0) = host_ship_state(&mut c.host);
    c.host.world_mut().resource_mut::<Controls>().held.insert(KeyCode::KeyQ);
    let mut worst_off_floor = 0.0f64;
    let mut max_speed = 0.0f64;
    let mut max_turn = 0.0f32;
    c.until(60.0, "the ship rolls through a half turn under power", |c| {
        let (_, v, q) = host_ship_state(&mut c.host);
        max_speed = max_speed.max(v.length());
        max_turn = max_turn.max(q0.angle_between(q));
        // The guest stays aboard the whole time: in the cabin box, finite, in the proxy.
        let (gp, gs) = player(&mut c.guest, |p| (p.w.pos, p.ship));
        assert!(gp.is_finite() && cabin_contains(gp, 0.3), "the guest left the cabin: {gp:?}");
        assert_eq!(gs, Some(proxy));
        worst_off_floor = worst_off_floor.max((gp.y - 0.3).abs());
        max_turn > 1.5
    });
    println!("flight: speed {max_speed:.1} m/s, turned {:.0} deg, guest at most {worst_off_floor:.2} m off the floor line", max_turn.to_degrees());
    assert!(max_speed > 5.0);
    // The host's knowledge of the guest stays in the cabin frame while the ship moves.
    let gp = pose(&c.host, 2).expect("still aboard");
    assert!(cabin_contains(gp, 0.3), "{gp:?}");
    // The guest sees the proxy move with the ship: one ship in both worlds.
    let (hp, ..) = host_ship_state(&mut c.host);
    let proxy_pos = c.guest.world().get::<Position>(proxy).unwrap().0;
    assert!(proxy_pos.distance(hp) < 50.0, "the proxy follows the host's ship ({:.1} m apart)", proxy_pos.distance(hp));

    // The guest walks to the panel and sets the pump to Low; the host's flow really drops.
    let f0 = flow(&c.host);
    assert_eq!(mode(&c.host), PumpMode::High);
    guest_stands_at(&mut c, at_panel());
    c.until(10.0, "the host places the guest at the panel", |c| pose(&c.host, 2).is_some_and(|p| p.distance(PUMP_PANEL_POS) < 1.4));
    ask(&mut c.guest, ReactorAsk::SetPumpMode(PumpMode::Low));
    c.until(20.0, "the host's pump runs Low and its flow dropped", |c| {
        c.host.world().resource::<ReactorSim>().room.pump().mode() == reactor_core::engine_room::PumpMode::Low && flow(&c.host) < f0 - 0.1
    });
    c.until(20.0, "the guest sees the same mode and flow as the host", |c| {
        let g = c.guest.world().resource::<Items>().reactor.expect("news");
        g.pump_mode == PumpMode::Low && (g.flow - flow(&c.host)).abs() < 0.03
    });
    assert!(state(&c.host).admitted() >= 1 && state(&c.host).denied(Denied::OutOfReach) == 0);
    // Restore it.
    ask(&mut c.guest, ReactorAsk::SetPumpMode(PumpMode::High));
    c.until(30.0, "restored: host flow back up, the guest sees High", |c| {
        let g = c.guest.world().resource::<Items>().reactor.expect("news");
        g.pump_mode == PumpMode::High && flow(&c.host) > f0 - 0.05 && (g.flow - flow(&c.host)).abs() < 0.03
    });
    // Still one ship: the guest's world has the host's ship once (a proxy) and its own ship
    // never moved; nothing flies alongside.
    let proxies: Vec<u32> = {
        let w = c.guest.world_mut();
        w.query::<&RemoteShip>().iter(w).map(|r| r.owner).collect()
    };
    assert_eq!(proxies, vec![1], "the guest knows exactly one other ship: the host's");
    assert!(c.guest.world().get::<LinearVelocity>(guest_own).unwrap().0.length() < 1e-6, "the guest's own ship stays parked");
    // Still aboard.
    assert_eq!(player(&mut c.guest, |p| p.ship), Some(proxy));
    assert!(pose(&c.host, 2).is_some());
}

#[test]
fn out_of_reach_wrong_ship_and_forbidden_controls_change_nothing_and_cost_nothing() {
    let mut c = join(23400);
    let low = ReactorAsk::SetPumpMode(PumpMode::Low);
    let cool = ReactorAsk::EmergencyCool;
    let tank0 = tank(&c.host);
    // At the start spot the panel is out of reach.
    assert!(pose(&c.host, 2).is_some_and(|p| p.distance(GUEST_START) < 0.5));
    ask(&mut c.guest, low);
    ask(&mut c.guest, cool);
    c.until(10.0, "the host refused both, out of reach", |c| verdicts_for(&c.host, low).len() == 1 && verdicts_for(&c.host, cool).len() == 1);
    assert_eq!(verdicts_for(&c.host, low), vec![Err(Denied::OutOfReach)]);
    assert_eq!(verdicts_for(&c.host, cool), vec![Err(Denied::OutOfReach)]);

    // Wrong ship: at the panel's place, but in the guest's own ship.
    let own = own_ship(&mut c.guest);
    player(&mut c.guest, |p| {
        p.ship = Some(own);
        p.w.pos = at_panel();
        p.w.halt();
    });
    c.until(10.0, "the host no longer has the guest aboard", |c| !aboard(&mut c.host, 2));
    ask(&mut c.guest, low);
    c.until(10.0, "refused: not aboard", |c| verdicts_for(&c.host, low).len() == 2);
    assert_eq!(verdicts_for(&c.host, low)[1], Err(Denied::NotAboard));
    // Outside on the planet is not aboard either.
    player(&mut c.guest, |p| {
        p.ship = None;
            });
    ask(&mut c.guest, cool);
    c.until(10.0, "refused: outside", |c| verdicts_for(&c.host, cool).len() == 2);
    assert_eq!(verdicts_for(&c.host, cool)[1], Err(Denied::NotAboard));

    // Back aboard at the panel: debug faults, reset and eject stay with the host.
    let proxy = c.guest.world().resource::<Net>().proxy_of(1).unwrap();
    player(&mut c.guest, |p| {
        p.ship = Some(proxy);
        p.w.pos = at_panel();
        p.w.halt();
        p.cabin_up = DVec3::Y;
    });
    c.until(10.0, "aboard at the panel again", |c| pose(&c.host, 2).is_some_and(|p| p.distance(PUMP_PANEL_POS) < 1.4));
    let forbidden = [ReactorAsk::Trigger(ReactorFault::PumpBreak), ReactorAsk::Trigger(ReactorFault::DrainCoolant), ReactorAsk::Reset, ReactorAsk::Press(0), ReactorAsk::Press(1), ReactorAsk::SetPower(false), ReactorAsk::SetThrottle(0.0)];
    for a in forbidden {
        ask(&mut c.guest, a);
    }
    c.until(10.0, "every forbidden control was refused", |c| forbidden.iter().all(|a| verdicts_for(&c.host, *a) == vec![Err(Denied::NotPermitted)]));
    c.run_ticks(60);
    let sim = c.host.world().resource::<ReactorSim>();
    assert!(sim.room.pump().condition().functioning(), "no fault was triggered");
    assert!(!sim.room.reactor().ejected() && sim.room.reactor().power_on(), "no eject, no scram");
    assert_eq!(sim.room.pump().mode(), reactor_core::engine_room::PumpMode::High, "the mode never changed");
    assert!((tank(&c.host) - tank0).abs() < 1.0, "no coolant was charged: {} -> {}", tank0, tank(&c.host));
    assert_eq!(c.host.world().resource::<ReactorCounts>().ecools, 0, "no emergency cooling ran");

    // The same guest at the panel is served (the refusals were about place and control).
    ask(&mut c.guest, ReactorAsk::SetPumpMode(PumpMode::Low));
    c.until(10.0, "at the panel the pump mode is accepted", |c| c.host.world().resource::<ReactorSim>().room.pump().mode() == reactor_core::engine_room::PumpMode::Low);
}

#[test]
fn a_request_after_a_retry_is_stale_until_the_guest_is_heard_again() {
    let mut c = join(23800);
    guest_stands_at(&mut c, at_panel());
    c.until(10.0, "the host places the guest at the panel", |c| pose(&c.host, 2).is_some_and(|p| p.distance(PUMP_PANEL_POS) < 1.4));
    let low = ReactorAsk::SetPumpMode(PumpMode::Low);
    // The request leaves the guest, then the retry happens on the host before the host takes it
    // in: the host's tick brings the datagrams in first, then sees the new generation.
    ask(&mut c.guest, low);
    c.guest.update();
    std::thread::sleep(Duration::from_millis(80));
    c.host.world_mut().resource_mut::<CrewTrial>().generation += 1;
    c.host.update();
    c.until(10.0, "the host judged it", |c| !verdicts_for(&c.host, low).is_empty());
    assert_eq!(verdicts_for(&c.host, low), vec![Err(Denied::Stale)]);
    assert_eq!(c.host.world().resource::<ReactorSim>().room.pump().mode(), reactor_core::engine_room::PumpMode::High, "the stale request changed nothing");
    // The guest is heard again: the next request is served.
    c.run_ticks(30);
    ask(&mut c.guest, low);
    c.until(10.0, "a fresh request after the retry is accepted", |c| c.host.world().resource::<ReactorSim>().room.pump().mode() == reactor_core::engine_room::PumpMode::Low);
    assert_eq!(state(&c.host).denied(Denied::Stale), 1);
}

#[test]
fn a_guest_who_leaves_is_forgotten_by_the_host() {
    let mut c = join(24200);
    guest_stands_at(&mut c, at_panel());
    c.until(10.0, "the host places the guest at the panel", |c| pose(&c.host, 2).is_some_and(|p| p.distance(PUMP_PANEL_POS) < 1.4));
    c.guest.world_mut().resource_mut::<Net>().say_bye();
    c.until(10.0, "the host dropped the peer", |c| !c.host.world().resource::<Net>().peer_slots().contains(&2));
    // Only the host's own pump panel use remains possible: no pose for the gone slot.
    c.host.update();
    assert!(!aboard(&mut c.host, 2), "no pose for a slot that left");
    assert!(aboard(&mut c.host, 1), "the pilot is still aboard");
}
