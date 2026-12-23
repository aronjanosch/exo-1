//! The crew trial's pump station (#343): hold repair on a translated, turning, moving ship, and
//! the emergency cooling, against the one engine-room simulation. The rig's stations and poses
//! are a local fixture here: a ship entity moved every tick, the engineer's pose handed to
//! `CrewPoses` the way the rig's host system does.
use crate::common;
use bevy::math::{DQuat, DVec3};
use bevy::prelude::*;
use avian3d::prelude::{Position, Rotation};
use exo_app::controls::Controls;
use exo_app::crew_trial::pump::{PumpAim, PumpView};
use exo_app::crew_trial::{CrewPoses, CrewTrial, StationId, TrialStart, TrialStations};
use exo_app::dev_area::ship::ReactorSim;
use exo_app::items::{Items, LOCAL};
use exo_app::repair::{RepairPlay, RepairSessions};
use exo_app::walker::{Player, EYE_HEIGHT};
use exo_app::{build_app, Options};
use device_core::pump_trial::{EcoolState, RepairState};
use item_core::wire::{ReactorAsk, RepairAsk, RepairDevice, RepairTool};

// Stations are floor points, as the rig has them; the aim boxes sit on them.
const PUMP_AT: DVec3 = DVec3::new(0.0, 0.0, -3.0);
const PUMP_LOOK: DVec3 = DVec3::new(-0.1, 0.35, -3.0);
const PANEL_AT: DVec3 = DVec3::new(1.5, 0.0, -1.4);
const PANEL_REACH: f64 = 1.4;
/// Centres of the panel's two targets (upper: pump mode, lower: E-COOL), and where to stand.
const MODE_LOOK: DVec3 = DVec3::new(1.85, 1.025, -1.4);
const ECOOL_LOOK: DVec3 = DVec3::new(1.85, 0.575, -1.4);
const AT_PANEL: DVec3 = DVec3::new(0.8, 0.0, -1.4);
const FEET: DVec3 = DVec3::new(0.0, 0.0, -1.6);
const REACH: f64 = 2.4;
const DT: f64 = 1.0 / 60.0;

/// Where the fixture's engineer stands and looks, ship-local. The dev area's walker step knows
/// nothing of this ship, so the fixture puts the body back after every tick, as the rig's host
/// system would hold the walker in the cabin.
#[derive(Resource)]
struct Pin {
    ship: Entity,
    pos: DVec3,
    forward: DVec3,
    pitch: f64,
}

fn pin_player(pin: Res<Pin>, mut q: Query<&mut Player>) {
    let Ok(mut pl) = q.single_mut() else { return };
    pl.ship = Some(pin.ship);
    pl.noclip = false;
    pl.w.pos = pin.pos;
    pl.w.vel = DVec3::ZERO;
    pl.w.forward = pin.forward;
    pl.pitch = pin.pitch;
    pl.cabin_up = DVec3::Y;
}

struct Rig {
    app: App,
    ship: Entity,
    t: f64,
    /// The host's pose for slot 1 when it differs from the walker's own.
    pose: Option<DVec3>,
    /// Slot 1 is not aboard (left, disconnected).
    away: bool,
    others: Vec<(u32, DVec3)>,
    /// The ship does not move or turn.
    still: bool,
}

/// The ship's pose at time `t`: far from the origin, moving, turning in two axes.
fn ship_pose(t: f64) -> (DVec3, DQuat) {
    (DVec3::new(4000.0, -250.0, 900.0) + DVec3::new(31.0, 2.0, -7.0) * t, DQuat::from_rotation_y(0.7 + 0.15 * t) * DQuat::from_rotation_x(0.25 - 0.05 * t))
}

impl Rig {
    fn new(worn_to: f64) -> Rig {
        let o = Options { start: Some("dev_area".into()), headless: true, out_dir: common::out_dir("crew-pump"), ..Default::default() };
        let mut app = build_app(&o);
        app.finish();
        app.cleanup();
        let (p, r) = ship_pose(0.0);
        let ship = app.world_mut().spawn((Position(p), Rotation(r.as_quat()))).id();
        exo_app::crew_trial::pump::plugin(&mut app);
        let mut rig = Rig { app, ship, t: 0.0, pose: None, away: false, others: Vec::new(), still: false };
        // The dev area's walker and bodies come up first.
        for _ in 0..600 {
            rig.app.update();
            let ready = rig.app.world().resource::<exo_app::dev_area::DevArea>().frame.is_some() && rig.app.world().resource::<exo_app::health::HealthState>().bodies.contains_key(&LOCAL);
            if ready {
                break;
            }
        }
        let w = rig.app.world_mut();
        w.insert_resource(CrewTrial { start: TrialStart::Worn, generation: 1 });
        w.insert_resource(TrialStations { ship: Some(ship), stations: vec![(StationId::Pump, PUMP_AT, REACH), (StationId::PumpPanel, PANEL_AT, PANEL_REACH)] });
        w.insert_resource(CrewPoses::default());
        w.insert_resource(Pin { ship, pos: FEET, forward: DVec3::NEG_Z, pitch: 0.0 });
        rig.app.add_systems(FixedUpdate, pin_player.after(exo_app::phases::Fx::Effects));
        rig.knock_pump(worn_to);
        rig.give("wrench");
        rig.look_at(PUMP_LOOK);
        rig
    }

    /// The engineer's feet, ship-local, at once.
    fn stand(&mut self, at: DVec3) {
        self.app.world_mut().resource_mut::<Pin>().pos = at;
        let w = self.app.world_mut();
        let mut q = w.query::<&mut Player>();
        q.single_mut(w).unwrap().w.pos = at;
    }

    /// F, once.
    fn tap_f(&mut self) {
        self.app.world_mut().resource_mut::<Controls>().taps.push(KeyCode::KeyF);
        self.tick();
    }

    fn mode(&self) -> item_core::wire::PumpMode {
        self.app.world().resource::<Items>().reactor.unwrap().pump_mode
    }

    fn prompt(&self) -> String {
        self.app.world().resource::<exo_app::interact::Interaction>().prompt.clone()
    }

    fn give(&mut self, def: &str) {
        let mut items = self.app.world_mut().resource_mut::<Items>();
        let stack = items.defs.get(def).expect("item def").stack_of(1);
        assert!(items.give(0.0, LOCAL, stack).is_ok());
        for _ in 0..30 {
            self.tick();
        }
        assert!(self.app.world().resource::<Items>().client.view.count(def) >= 1, "{def} in the bar");
    }

    fn knock_pump(&mut self, share: f64) {
        let mut sim = self.app.world_mut().resource_mut::<ReactorSim>();
        let c = sim.room.pump_mut().condition_mut();
        let max = c.tuning().max;
        let now = c.fraction();
        if share < now {
            c.damage((now - share) * max);
        } else {
            c.restore((share - now) * max);
        }
    }

    fn look_at(&mut self, at: DVec3) {
        let mut pin = self.app.world_mut().resource_mut::<Pin>();
        let d = at - (pin.pos + DVec3::Y * EYE_HEIGHT);
        let h = DVec3::new(d.x, 0.0, d.z);
        pin.forward = h.normalize();
        pin.pitch = d.y.atan2(h.length());
        // At once, not at the end of the next tick.
        let (forward, pitch) = (pin.forward, pin.pitch);
        let w = self.app.world_mut();
        let mut q = w.query::<&mut Player>();
        let mut pl = q.single_mut(w).unwrap();
        pl.w.forward = forward;
        pl.pitch = pitch;
    }

    /// One fixed tick: the ship moves, the host's pose list is written, then the game updates.
    fn tick(&mut self) {
        self.t += DT;
        let (p, r) = if self.still { ship_pose(0.0) } else { ship_pose(self.t) };
        let (ship, pose, away, others) = (self.ship, self.pose, self.away, self.others.clone());
        let w = self.app.world_mut();
        *w.get_mut::<Position>(ship).unwrap() = Position(p);
        *w.get_mut::<Rotation>(ship).unwrap() = Rotation(r.as_quat());
        let own = w.resource::<Pin>().pos;
        let mut aboard = others;
        if !away {
            aboard.push((LOCAL, pose.unwrap_or(own)));
        }
        w.resource_mut::<CrewPoses>().aboard = aboard;
        self.app.update();
    }

    fn until(&mut self, secs: f64, what: &str, mut done: impl FnMut(&mut Rig) -> bool) {
        let ticks = (secs / DT) as usize;
        for _ in 0..ticks {
            if done(self) {
                return;
            }
            self.tick();
        }
        assert!(done(self), "not reached within {secs} s of game time: {what}");
    }

    fn hold(&mut self, on: bool, click: bool) {
        let mut c = self.app.world_mut().resource_mut::<Controls>();
        c.primary_held = on;
        // The window clears an unused click every frame; the test does it here.
        c.click = click;
    }

    fn share(&self) -> f64 {
        self.app.world().resource::<ReactorSim>().room.pump().condition().fraction()
    }

    fn sessions(&self) -> usize {
        self.app.world().resource::<RepairSessions>().sessions.len()
    }

    fn attempt_on(&self) -> bool {
        self.app.world().resource::<RepairPlay>().0.is_some()
    }

    fn completed(&self) -> u32 {
        self.app.world().resource::<RepairSessions>().completed
    }

    fn tank(&self) -> f64 {
        self.app.world().resource::<ReactorSim>().room.pump().tank()
    }

    fn view(&self) -> PumpView {
        self.app.world().resource::<PumpView>().clone()
    }

    fn aim(&self) -> PumpAim {
        *self.app.world().resource::<PumpAim>()
    }

    fn ask(&mut self, slot: u32, a: RepairAsk) {
        self.app.world_mut().resource_mut::<Items>().repair_asks.push((slot, a));
    }

    fn start_hold(&mut self) {
        self.hold(true, true);
        self.tick();
        self.hold(true, false);
    }
}

fn start_ask() -> RepairAsk {
    RepairAsk::Start { device: RepairDevice::CoolantPump, tool: RepairTool::Wrench }
}

#[test]
fn hold_repair_on_a_moving_turning_ship_and_the_restored_flow() {
    let mut rig = Rig::new(0.25);
    rig.until(2.0, "the label reads the worn pump and offers the repair", |r| r.view().repair == Some(RepairState::Ready));
    assert!(rig.aim().aimed && rig.aim().near, "the look hits the pump in the ship's frame");
    let v = rig.view();
    assert!(v.pump_visible && v.panel_visible, "both labels show next to the machines");
    assert!(v.pump_text().contains("WORN") && v.pump_text().contains("HOLD LMB TO REPAIR"), "{}", v.pump_text());

    // Looking away from the pump: no repair offered, a click starts nothing.
    rig.look_at(PUMP_LOOK + DVec3::new(3.0, 0.0, 0.0));
    rig.until(1.0, "look away reads LOOK AT THE PUMP", |r| r.view().repair == Some(RepairState::LookAt));
    rig.start_hold();
    for _ in 0..30 {
        rig.tick();
    }
    assert!(!rig.attempt_on() && rig.sessions() == 0, "no attempt when not looking at the pump");
    rig.hold(false, false);
    rig.look_at(PUMP_LOOK);

    // Hold: the attempt runs at the machine, the condition rises, no ring.
    let before = rig.share();
    rig.start_hold();
    rig.until(2.0, "the host opens the attempt", |r| r.sessions() == 1 && r.attempt_on());
    rig.until(3.0, "the pump condition rises while held", |r| r.share() > before + 0.02);
    assert!(rig.app.world().resource::<RepairPlay>().0.as_ref().unwrap().session.ring.zones.is_empty(), "the timing ring is off");
    let repairing = rig.view().repair;
    assert!(matches!(repairing, Some(RepairState::Repairing { .. })), "{repairing:?}");

    // Release: the attempt ends on both sides and the pump stops rising.
    rig.hold(false, false);
    rig.until(1.0, "release ends the attempt", |r| !r.attempt_on() && r.sessions() == 0);
    let kept = rig.share();
    for _ in 0..60 {
        rig.tick();
    }
    assert!(rig.share() <= kept + 1e-6, "nothing repairs by itself after release ({kept:.3} to {:.3})", rig.share());
    assert!(kept > before, "the progress is kept");

    // Hold to the end: one completion, then the flow is whole again.
    rig.knock_pump(0.96);
    rig.start_hold();
    rig.until(60.0, "the pump is whole", |r| r.share() >= 1.0);
    rig.until(2.0, "the attempt closes", |r| !r.attempt_on() && r.sessions() == 0);
    assert_eq!(rig.completed(), 1, "one completion for one repair");
    rig.hold(false, false);
    rig.until(2.0, "the label reads the whole pump", |r| r.view().repair == Some(RepairState::Whole));
    assert!(rig.view().pump_text().contains("PUMP OK"));
    let flow = rig.app.world().resource::<Items>().reactor.unwrap().flow;
    assert!((rig.view().flow - flow).abs() < 1e-9, "the label shows the simulation's flow, not its own");
}

#[test]
fn the_same_aim_holds_on_a_still_ship() {
    let mut rig = Rig::new(0.25);
    rig.still = true;
    rig.until(2.0, "ready on a still ship", |r| r.view().repair == Some(RepairState::Ready));
    let a = rig.aim();
    rig.still = false;
    for _ in 0..120 {
        rig.tick();
    }
    let b = rig.aim();
    assert!((a.eye - b.eye).length() < 1e-6 && a.aimed == b.aimed && (a.distance - b.distance).abs() < 1e-6, "{a:?} vs {b:?}: the ship's motion changes nothing in its own frame");
}

#[test]
fn wrong_tool_out_of_reach_and_wrong_actor_are_refused_and_never_repair() {
    let mut rig = Rig::new(0.25);
    rig.until(2.0, "ready", |r| r.view().repair == Some(RepairState::Ready));
    let start = rig.share();

    // The host's own books: slot 2 is not aboard, no wrench in its hands.
    rig.ask(2, start_ask());
    rig.tick();
    assert_eq!(rig.sessions(), 0, "a slot that is not aboard opens nothing");
    // Slot 2 aboard and in reach, but its hands are empty: the claimed tool is not enough.
    rig.others.push((2, FEET));
    rig.ask(2, start_ask());
    rig.tick();
    assert_eq!(rig.sessions(), 0, "no wrench in slot 2's hand, no attempt");
    // The wrong device in the trial.
    rig.ask(LOCAL, RepairAsk::Start { device: RepairDevice::Reactor, tool: RepairTool::Wrench });
    rig.tick();
    assert_eq!(rig.sessions(), 0, "the trial repairs the pump only");

    // Out of reach on the host's books while the client's aim is fine: refused, nothing rises.
    rig.pose = Some(FEET + DVec3::new(0.0, 0.0, 6.0));
    rig.start_hold();
    for _ in 0..60 {
        rig.tick();
    }
    assert_eq!(rig.sessions(), 0, "no repair at a distance");
    assert!(rig.share() <= start + 1e-6, "the pump did not rise");
    rig.hold(false, false);
    rig.pose = None;
    rig.until(2.0, "the refusal released the client's attempt", |r| !r.attempt_on());
}

#[test]
fn leaving_reach_a_retry_or_a_disconnect_ends_the_attempt_and_a_duplicate_input_changes_nothing() {
    let mut rig = Rig::new(0.25);
    rig.until(2.0, "ready", |r| r.view().repair == Some(RepairState::Ready));

    // Duplicate input: three starts in one tick make one attempt.
    for _ in 0..3 {
        rig.ask(LOCAL, start_ask());
    }
    rig.tick();
    assert_eq!(rig.sessions(), 1, "duplicate starts open one attempt");
    rig.ask(LOCAL, RepairAsk::Stop);
    rig.tick();
    assert_eq!(rig.sessions(), 0);

    // Leaving reach (the host's pose) ends it.
    rig.start_hold();
    rig.until(2.0, "attempt on", |r| r.sessions() == 1);
    rig.pose = Some(FEET + DVec3::new(0.0, 0.0, 6.0));
    rig.until(1.0, "leaving reach ends the attempt", |r| r.sessions() == 0);
    rig.until(1.0, "and the client's hold", |r| !r.attempt_on());
    rig.pose = None;
    rig.hold(false, false);
    rig.tick();

    // A retry (generation change) ends it, and the held button does not restart it by itself.
    rig.start_hold();
    rig.until(2.0, "attempt on again", |r| r.sessions() == 1);
    rig.app.world_mut().resource_mut::<CrewTrial>().generation += 1;
    rig.until(1.0, "a retry ends the attempt", |r| r.sessions() == 0);
    for _ in 0..30 {
        rig.tick();
    }
    assert_eq!(rig.sessions(), 0, "a held button does not restart an attempt");
    rig.hold(false, false);
    rig.tick();

    // A disconnect (no longer aboard) ends it.
    rig.start_hold();
    rig.until(2.0, "attempt on a third time", |r| r.sessions() == 1);
    rig.away = true;
    rig.until(1.0, "leaving the ship ends the attempt", |r| r.sessions() == 0);
    rig.away = false;
    rig.hold(false, false);

    // A duplicate completion: many starts around the finish give one completion.
    rig.knock_pump(0.99);
    rig.start_hold();
    for _ in 0..4 {
        rig.ask(LOCAL, start_ask());
        rig.tick();
    }
    rig.until(30.0, "whole", |r| r.share() >= 1.0);
    for _ in 0..4 {
        rig.ask(LOCAL, start_ask());
        rig.tick();
    }
    for _ in 0..30 {
        rig.tick();
    }
    assert_eq!(rig.completed(), 1, "one completion");
    assert_eq!(rig.sessions(), 0, "a whole pump takes no new attempt");
}

#[test]
fn the_wrong_tool_in_hand_reads_needs_the_wrench_and_the_host_refuses_a_claimed_one() {
    let mut rig = Rig::new(0.25);
    // Only the screwdriver in hand: its slot is selected through the player's own request.
    rig.give("screwdriver");
    let slot = {
        let items = rig.app.world().resource::<Items>();
        (0..8).find(|&i| items.client.view.slot(i).is_some_and(|s| s.item.kind.as_str() == "screwdriver")).expect("screwdriver slot")
    };
    let t = rig.t;
    rig.app.world_mut().resource_mut::<Items>().request(t, item_core::Request::Select { slot }).expect("select");
    rig.until(2.0, "the label says what is missing", |r| r.view().repair == Some(RepairState::NeedsWrench));
    // The client does not start with the wrong tool.
    rig.start_hold();
    for _ in 0..30 {
        rig.tick();
    }
    assert!(!rig.attempt_on() && rig.sessions() == 0);
    // A start that claims the wrench anyway is refused by the host's own inventory.
    rig.ask(LOCAL, start_ask());
    rig.tick();
    assert_eq!(rig.sessions(), 0, "the host does not take the ask's word for the tool");
}

#[test]
fn ecool_is_pressed_once_next_to_the_mode_and_tank_and_refusals_cost_nothing() {
    let mut rig = Rig::new(0.25);
    rig.until(2.0, "the panel reads ready on a worn pump", |r| r.view().ecool == Some(EcoolState::Ready));
    assert!(rig.view().panel_text().contains("E-COOL READY") && rig.view().panel_text().contains("TANK"));
    let before = rig.tank();
    rig.app.world_mut().resource_mut::<Items>().ask_reactor(ReactorAsk::EmergencyCool);
    rig.tick();
    rig.until(1.0, "the label reads active", |r| matches!(r.view().ecool, Some(EcoolState::Active { .. })));
    let after = rig.tank();
    assert!((before - after - 25.0).abs() < 1.0, "the press takes the 25 tank points once ({before:.2} to {after:.2})");
    // A second and a third press in the effect and in the cooldown cost nothing more than normal pumping.
    for _ in 0..2 {
        rig.app.world_mut().resource_mut::<Items>().ask_reactor(ReactorAsk::EmergencyCool);
        rig.tick();
    }
    rig.until(1.0, "settle", |_| true);
    assert!(after - rig.tank() < 0.5, "refused presses take nothing ({after:.2} to {:.2})", rig.tank());
    rig.until(15.0, "the effect ends and the cooldown shows", |r| matches!(r.view().ecool, Some(EcoolState::Cooldown { .. })));
    let cd = match rig.view().ecool {
        Some(EcoolState::Cooldown { left_s }) => left_s,
        _ => unreachable!(),
    };
    assert!(cd > 60.0 && cd <= 90.0, "the cooldown counts down from the simulation's 90 s ({cd:.1})");
    assert!(rig.view().panel_text().contains("RECHARGING"));
}

#[test]
fn ecool_names_a_broken_pump_and_an_empty_tank_and_takes_nothing() {
    let mut rig = Rig::new(0.1);
    rig.until(2.0, "pump broken", |r| r.view().ecool == Some(EcoolState::PumpBroken));
    let tank = rig.tank();
    rig.app.world_mut().resource_mut::<Items>().ask_reactor(ReactorAsk::EmergencyCool);
    for _ in 0..30 {
        rig.tick();
    }
    assert!(tank - rig.tank() < 0.5, "a broken pump takes no charge");
    assert!(!rig.app.world().resource::<ReactorSim>().room.ecool_active());

    // Repaired to worn (25) allows it; the coolant is short:
    rig.knock_pump(0.25);
    rig.app.world_mut().resource_mut::<ReactorSim>().room.pump_mut().set_tank(10.0);
    rig.until(2.0, "not enough coolant", |r| r.view().ecool == Some(EcoolState::NoCoolant));
    let tank = rig.tank();
    rig.app.world_mut().resource_mut::<Items>().ask_reactor(ReactorAsk::EmergencyCool);
    for _ in 0..30 {
        rig.tick();
    }
    assert!(tank - rig.tank() < 0.5, "a press without enough coolant takes nothing");
    assert!(rig.view().panel_text().contains("NOT ENOUGH COOLANT"));
}

#[test]
fn route_b_ecool_before_braking_then_repair_while_it_runs() {
    let mut rig = Rig::new(0.25);
    rig.until(2.0, "ready", |r| r.view().ecool == Some(EcoolState::Ready) && r.view().repair == Some(RepairState::Ready));
    rig.app.world_mut().resource_mut::<Items>().ask_reactor(ReactorAsk::EmergencyCool);
    rig.tick();
    rig.until(1.0, "active", |r| matches!(r.view().ecool, Some(EcoolState::Active { .. })));
    let before = rig.share();
    rig.start_hold();
    rig.until(5.0, "the repair rises during the extra cooling", |r| r.share() > before + 0.02);
    assert!(rig.app.world().resource::<ReactorSim>().room.ecool_active() || rig.view().ecool != Some(EcoolState::Ready));
}

fn cycle(m: item_core::wire::PumpMode) -> item_core::wire::PumpMode {
    exo_app::crew_trial::pump::next_mode(m)
}

#[test]
fn f_at_the_panel_cycles_the_mode_and_presses_e_cool_once_on_a_moving_ship() {
    let mut rig = Rig::new(0.25);
    rig.stand(AT_PANEL);

    // Not aimed at the panel: F does nothing there.
    rig.look_at(MODE_LOOK + DVec3::new(0.0, 0.0, 2.5));
    rig.tick();
    let (mode0, tank0) = (rig.mode(), rig.tank());
    rig.tap_f();
    for _ in 0..20 {
        rig.tick();
    }
    assert_eq!(rig.mode(), mode0, "F does nothing when the panel is not aimed at");

    // Far from the panel (the look is right, the reach is not): nothing.
    rig.stand(AT_PANEL - DVec3::new(0.0, 0.0, 3.5) + DVec3::new(-1.0, 0.0, 0.0));
    rig.look_at(MODE_LOOK);
    rig.tick();
    rig.tap_f();
    for _ in 0..20 {
        rig.tick();
    }
    assert_eq!(rig.mode(), mode0, "out of reach, F does nothing");
    rig.stand(AT_PANEL);

    // The upper target cycles High, Low, Off, High; each F is one step.
    rig.look_at(MODE_LOOK);
    rig.until(1.0, "the prompt names the mode step", |r| r.prompt().contains("pump mode"));
    let mut want = mode0;
    for _ in 0..3 {
        want = cycle(want);
        rig.tap_f();
        rig.until(3.0, "the mode follows one step", |r| r.mode() == want);
    }
    assert_eq!(rig.mode(), mode0, "three presses come round");

    // The lower target is E-COOL: ready on the prompt, one press spends one charge.
    rig.look_at(ECOOL_LOOK);
    rig.until(1.0, "the prompt offers E-COOL", |r| r.prompt().contains("E-COOL") && !r.prompt().contains('('));
    let before = rig.tank();
    rig.tap_f();
    rig.until(2.0, "E-COOL runs", |r| matches!(r.view().ecool, Some(EcoolState::Active { .. })));
    let after = rig.tank();
    assert!((before - after - 25.0).abs() < 1.0, "one charge of 25 points ({before:.2} to {after:.2}, tank0 {tank0:.2})");
    // Presses within the effect and the cooldown take nothing; the prompt says why.
    for _ in 0..3 {
        rig.tap_f();
    }
    for _ in 0..30 {
        rig.tick();
    }
    assert!(after - rig.tank() < 0.5, "a second press in the cooldown charges nothing");
    assert!(rig.prompt().contains("E-COOL (") && rig.prompt().contains("E-COOL ON"), "{}", rig.prompt());
    assert_eq!(rig.app.world().resource::<exo_app::dev_area::ship::ReactorCounts>().ecools, 1);
}

#[test]
fn f_at_e_cool_with_a_broken_pump_says_so_and_asks_nothing() {
    let mut rig = Rig::new(0.1);
    rig.stand(AT_PANEL);
    rig.look_at(ECOOL_LOOK);
    rig.until(2.0, "the prompt names the broken pump", |r| r.prompt().contains("PUMP BROKEN"));
    let tank = rig.tank();
    rig.tap_f();
    for _ in 0..30 {
        rig.tick();
    }
    assert!(tank - rig.tank() < 0.5 && rig.app.world().resource::<exo_app::dev_area::ship::ReactorCounts>().ecools == 0);
}
