//! The reactor aboard the flying Rustbucket (#394): the engine room behind five controls (three
//! switches, the START lever, STOP under its cover) and what the flight gets from it. The host owns
//! a `ShipReactor`; host and guest both read a `View`, so prompts and models are the same on both.
//!
//! Without the mains the batteries carry the ship: their lift starts just under its weight and sags,
//! so the time to restart is written in the height. Nobody has to press anything while it runs:
//! fuel and coolant stay full until the machines that need them are aboard (#395).
use crate::drive_link::{feed, trial_tuning};
use crate::engine_room::{EngineRoom, Input};
use crate::grid::Group;
use crate::startup::{StartStage, StartupTuning, Stand, LEVER_OFF, LEVER_PRIME, LEVER_RUN};
use crate::tuning::Tuning;
use serde::{Deserialize, Serialize};

/// `content/tuning/ship_machines.json`.
#[derive(Copy, Clone, Debug, PartialEq, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct AboardTuning {
    pub startup: StartupTuning,
    /// Share of the flight's thrust the batteries give at the moment the mains fail, and at last.
    pub battery_thrust_first: f64,
    pub battery_thrust_last: f64,
    /// What the same thrust gains while the crew has the cabin's power switched off.
    pub battery_shed_gain: f64,
    /// Seconds in the air from the first to the last.
    pub battery_sag_s: f64,
    /// Seconds with the mains on until the batteries are as good as before.
    pub battery_recover_s: f64,
    /// Seconds from ignition to full thrust.
    pub thrust_return_s: f64,
    /// Seconds the STOP cover stays up by itself.
    pub cover_open_s: f64,
}

impl AboardTuning {
    pub fn from_json(text: &str) -> Result<AboardTuning, String> {
        let t: AboardTuning = content_core::parse_strict("ship_machines.json", text)?;
        let share = |v: f64| (0.0..=1.0).contains(&v);
        let time = |v: f64| v.is_finite() && v > 0.0;
        let s = &t.startup;
        if !share(t.battery_thrust_first) || !share(t.battery_thrust_last) || t.battery_thrust_last > t.battery_thrust_first {
            return Err("ship_machines.json: battery_thrust: 0..1, last at most first".into());
        }
        if !share(t.battery_shed_gain) || t.battery_thrust_first + t.battery_shed_gain > 1.0 {
            return Err("ship_machines.json: battery_shed_gain: 0..1, with battery_thrust_first at most 1".into());
        }
        if ![t.battery_sag_s, t.battery_recover_s, t.thrust_return_s, t.cover_open_s, s.prime_s, s.prime_kw, s.shutdown_s, s.run_up_boost].into_iter().all(time) {
            return Err("ship_machines.json: times, prime_kw and run_up_boost must be positive".into());
        }
        Ok(t)
    }
}

/// The ship's main power, for lights, screens and sound.
#[derive(Copy, Clone, Debug, Default, PartialEq, Eq)]
pub enum Mains {
    #[default]
    On,
    /// The trap charges or the reactor catches.
    Starting,
    /// On batteries.
    Off,
}

#[derive(Copy, Clone, Debug, PartialEq, Eq, Hash)]
pub enum Control {
    Switch(u8),
    Lever,
    Stop,
}

impl Control {
    pub const ALL: [Control; 5] = [Control::Switch(0), Control::Switch(1), Control::Switch(2), Control::Lever, Control::Stop];
}

/// What a press asks for: a state, never "toggle", so two players pressing at once do not undo
/// each other.
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub enum Want {
    Switch(u8, bool),
    Lever(u8),
    LiftCover,
    Stop,
}

impl Want {
    pub fn control(self) -> Control {
        match self {
            Want::Switch(i, _) => Control::Switch(i),
            Want::Lever(_) => Control::Lever,
            Want::LiftCover | Want::Stop => Control::Stop,
        }
    }
}

/// What F at a control does now.
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub struct Offer {
    pub verb: &'static str,
    pub name: &'static str,
    pub want: Result<Want, &'static str>,
}

/// All a player can see of the reactor.
#[derive(Copy, Clone, Debug, PartialEq)]
pub struct View {
    pub stage: StartStage,
    pub switches: [bool; 3],
    pub lever: u8,
    pub cover: bool,
    /// The trap's charge, 0..1 (the stand's five lamps).
    pub trap: f64,
    /// Share of the thrust the flight gets, 0..1.
    pub thrust: f64,
    /// 0 dark .. 1 running: rises as the reactor catches, gone at once with STOP (glow and hum).
    pub glow: f64,
    /// STOPs that worked since the start: a change is the moment.
    pub stops: u32,
}

impl View {
    pub fn mains(&self) -> Mains {
        match self.stage {
            StartStage::Cold | StartStage::Boot => Mains::Off,
            StartStage::Prime => Mains::Starting,
            StartStage::RunUp | StartStage::Running | StartStage::ShutDown => if self.thrust >= 1.0 { Mains::On } else { Mains::Starting },
        }
    }

    pub fn offer(&self, c: Control) -> Offer {
        let lit = matches!(self.stage, StartStage::RunUp | StartStage::Running | StartStage::ShutDown);
        match c {
            Control::Switch(i) => {
                let on = self.switches.get(i as usize).copied().unwrap_or(false);
                let name = ["Battery", "Trap", "Injector"].get(i as usize).copied().unwrap_or("Switch");
                let want = if i > 2 {
                    Err("no such switch")
                } else if lit {
                    Err("locked while the reactor runs")
                } else if self.stage == StartStage::Prime {
                    Err("locked while the trap charges")
                } else {
                    Ok(Want::Switch(i, !on))
                };
                Offer { verb: if on { "Switch off" } else { "Switch on" }, name, want }
            }
            Control::Lever => {
                let primed = self.stage == StartStage::Prime;
                let want = if lit {
                    Err("running: STOP is the red button")
                } else if primed && self.trap >= 1.0 {
                    Ok(Want::Lever(LEVER_RUN))
                } else if primed {
                    Err("the trap is charging")
                } else if !self.switches.iter().all(|s| *s) {
                    Err("all three switches first")
                } else {
                    Ok(Want::Lever(LEVER_PRIME))
                };
                Offer { verb: if primed || lit { "Start" } else { "Prime" }, name: "Reactor", want }
            }
            Control::Stop => {
                let want = if !self.cover {
                    Ok(Want::LiftCover)
                } else if lit || self.stage == StartStage::Prime {
                    Ok(Want::Stop)
                } else {
                    Err("the reactor is off")
                };
                Offer { verb: if self.cover { "STOP" } else { "Lift" }, name: if self.cover { "the reactor" } else { "STOP cover" }, want }
            }
        }
    }
}

#[derive(Clone, Debug)]
pub struct ShipReactor {
    room: EngineRoom,
    t: AboardTuning,
    stand: Stand,
    /// Seconds the cover stays up.
    cover_s: f64,
    /// 0 fresh .. 1 sagged.
    sag: f64,
    /// 0 just lit .. 1 full thrust.
    back: f64,
    stops: u32,
    /// The cabin's power is off: the batteries have only the engines to feed.
    shed: bool,
}

impl ShipReactor {
    /// Running, or `cold`: dark, on tired batteries, all controls off.
    pub fn new(base: &Tuning, t: AboardTuning, seed: u64, cold: bool) -> ShipReactor {
        let mut tuning = trial_tuning(base);
        tuning.startup = t.startup;
        tuning.reactor.scram_fill_loss = 0.0;
        let mut room = EngineRoom::from_tuning(&tuning, seed);
        room.set_wear(false);
        feed(&mut room, 0.0);
        room.battery_mut().set_recharge(1.0);
        if cold {
            room.cold_reactor();
        } else {
            room.set_power(true);
            room.warm_start();
        }
        let (stand, sag, back) = if cold { (Stand::cold(), 1.0, 0.0) } else { (Stand::warm(), 0.0, 1.0) };
        ShipReactor { room, t, stand, cover_s: 0.0, sag, back, stops: 0, shed: false }
    }

    /// New values for the running reactor (a saved tuning file).
    pub fn set_tuning(&mut self, t: AboardTuning) {
        self.t = t;
        self.room.set_startup(t.startup);
    }

    pub fn tuning(&self) -> AboardTuning {
        self.t
    }

    /// The cabin's power switched off (`true`) or on.
    pub fn set_shed(&mut self, off: bool) {
        self.shed = off;
    }

    pub fn room(&self) -> &EngineRoom {
        &self.room
    }

    fn lit(&self) -> bool {
        self.room.reactor().power_on() && matches!(self.room.start().stage(), StartStage::RunUp | StartStage::Running | StartStage::ShutDown)
    }

    /// Share of the thrust the flight gets, 0..1. Exactly 1 while the reactor runs.
    pub fn thrust(&self) -> f64 {
        let battery = self.t.battery_thrust_first + (self.t.battery_thrust_last - self.t.battery_thrust_first) * self.sag + if self.shed { self.t.battery_shed_gain } else { 0.0 };
        if self.lit() { if self.back >= 1.0 { 1.0 } else { battery + (1.0 - battery) * self.back } } else { battery }
    }

    pub fn view(&self) -> View {
        View {
            stage: self.room.start().stage(),
            switches: self.stand.toggles,
            lever: self.stand.lever,
            cover: self.cover_s > 0.0,
            trap: self.room.start().trap(),
            thrust: self.thrust(),
            glow: if self.lit() { self.back } else { 0.0 },
            stops: self.stops,
        }
    }

    /// Does `want` if the control offers it now; what is so already is fine and changes nothing.
    pub fn ask(&mut self, want: Want) -> Result<(), &'static str> {
        let v = self.view();
        let done = match want {
            Want::Switch(i, on) => v.switches.get(i as usize) == Some(&on),
            Want::Lever(d) => v.lever == d,
            Want::LiftCover => v.cover,
            Want::Stop => false,
        };
        if done {
            return Ok(());
        }
        let offered = v.offer(want.control()).want?;
        if offered != want {
            return Err("not now");
        }
        match want {
            Want::Switch(i, on) => self.stand.toggles[i as usize] = on,
            Want::Lever(d) => self.stand.lever = d,
            Want::LiftCover => self.cover_s = self.t.cover_open_s,
            Want::Stop => {
                self.room.scram();
                self.stand = Stand { toggles: [false; 3], lever: LEVER_OFF };
                self.cover_s = self.t.cover_open_s.min(1.0);
                self.back = 0.0;
                self.stops += 1;
            }
        }
        Ok(())
    }

    /// One fixed tick. `effort`: what the flight asked of the engines last tick, 0..1. `flying`: the
    /// batteries carry the ship (on the ground they do not sag).
    pub fn step(&mut self, dt: f64, effort: f64, flying: bool) {
        if !dt.is_finite() || dt <= 0.0 {
            return;
        }
        self.cover_s = (self.cover_s - dt).max(0.0);
        let lit = self.lit();
        // On batteries only the lamps draw, and twice the trap's charge is always left (the lamps draw
        // on while it charges): a crew that takes its time can still restart.
        for g in [Group::Engines, Group::LifeSupport] {
            self.room.set_breaker(g, lit);
        }
        let reserve = 2.0 * self.room.start().prime_need_kwmin();
        if self.room.start().stage() != StartStage::Prime && self.room.battery().charge_kwmin() < reserve {
            self.room.battery_mut().set_charge_kwmin(reserve);
        }
        self.room.pump_mut().set_tank(100.0);
        let full: Vec<f64> = vec![100.0; self.room.reactor().canister_lives().len()];
        self.room.reactor_mut().set_canister_lives(&full);
        self.room.set_stand(self.stand);
        feed(&mut self.room, effort);
        let _ = self.room.step(dt, Input::auto());
        if self.lit() {
            self.back = (self.back + dt / self.t.thrust_return_s).min(1.0);
            self.sag = (self.sag - dt / self.t.battery_recover_s).max(0.0);
        } else {
            self.back = 0.0;
            if flying {
                self.sag = (self.sag + dt / self.t.battery_sag_s).min(1.0);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::drive_link::TICK_S;

    const FILE: &str = include_str!("../../../content/tuning/ship_machines.json");

    fn ship(cold: bool) -> ShipReactor {
        ShipReactor::new(&Tuning::shipped(), AboardTuning::from_json(FILE).unwrap(), 7, cold)
    }

    fn run(r: &mut ShipReactor, s: f64, effort: f64) {
        for _ in 0..(s / TICK_S).round() as usize {
            r.step(TICK_S, effort, true);
        }
    }

    /// F at a control, as a player does it.
    fn press(r: &mut ShipReactor, c: Control) -> Result<(), &'static str> {
        let want = r.view().offer(c).want?;
        r.ask(want)
    }

    /// Hands on every control the moment it offers something; gives the seconds to full thrust.
    fn restart(r: &mut ShipReactor) -> f64 {
        for i in 0..3 {
            press(r, Control::Switch(i)).unwrap();
        }
        run(r, 0.1, 0.0);
        press(r, Control::Lever).unwrap();
        let mut t = 0.0;
        while r.view().mains() != Mains::On && t < 120.0 {
            if r.view().trap >= 1.0 && r.view().lever == LEVER_PRIME {
                press(r, Control::Lever).unwrap();
            }
            r.step(TICK_S, 0.5, true);
            t += TICK_S;
        }
        t
    }

    #[test]
    fn a_warm_ship_gives_full_thrust_for_ten_minutes_of_hard_flying_untouched() {
        let mut r = ship(false);
        assert_eq!(r.view().mains(), Mains::On);
        let mut t = 0.0;
        while t < 900.0 {
            // Bursts, coasts and hovering, with full steps between them.
            let effort = match (t / 3.0) as u32 % 5 {
                0 => 1.0,
                1 => 0.3,
                2 => 0.0,
                3 => 1.0,
                _ => 0.6,
            };
            r.step(TICK_S, effort, true);
            assert_eq!(r.thrust(), 1.0, "at {t:.1} s");
            t += TICK_S;
        }
        let core = r.room().reactor();
        assert!(core.power_on() && !core.imploded() && core.timers().1 == 0.0, "heat {:.0}", core.heat());
    }

    #[test]
    fn stop_drops_everything_and_the_same_hands_bring_it_back_again_and_again() {
        let mut r = ship(false);
        for round in 1..=6 {
            assert_eq!(press(&mut r, Control::Stop), Ok(()));
            assert_eq!((r.view().cover, r.view().mains()), (true, Mains::On), "the first press only lifts the cover");
            assert_eq!(press(&mut r, Control::Stop), Ok(()));
            r.step(TICK_S, 1.0, true);
            let v = r.view();
            assert_eq!((v.mains(), v.stops, v.switches, v.lever), (Mains::Off, round, [false; 3], LEVER_OFF));
            assert!(v.thrust < 0.5);
            // A long argument does not strand the ship.
            run(&mut r, 400.0, 1.0);
            let t = restart(&mut r);
            assert!(t < 30.0, "round {round}: back after {t:.1} s");
            assert_eq!(r.thrust(), 1.0);
        }
    }

    #[test]
    fn a_cold_ship_starts_by_hand_and_the_order_is_kept() {
        let mut r = ship(true);
        assert_eq!(r.view().mains(), Mains::Off);
        assert!(press(&mut r, Control::Lever).is_err(), "switches first");
        assert_eq!(r.ask(Want::Lever(LEVER_RUN)), Err("all three switches first"), "no way round the trap");
        assert_eq!(r.ask(Want::Stop), Err("not now"), "not through the shut cover");
        assert_eq!(r.ask(Want::Switch(9, true)), Err("no such switch"));
        assert!(restart(&mut r) < 30.0);
    }

    #[test]
    fn two_players_pressing_the_same_thing_do_not_undo_each_other() {
        let mut r = ship(true);
        assert_eq!(r.ask(Want::Switch(0, true)), Ok(()));
        assert_eq!(r.ask(Want::Switch(0, true)), Ok(()));
        assert!(r.view().switches[0]);
        assert_eq!(r.ask(Want::LiftCover), Ok(()));
        assert_eq!(r.ask(Want::LiftCover), Ok(()));
        assert!(r.view().cover);
    }

    #[test]
    fn the_cabins_power_goes_to_the_lift_on_batteries_only() {
        let mut r = ship(false);
        r.set_shed(true);
        assert_eq!(r.thrust(), 1.0);
        r.ask(Want::LiftCover).unwrap();
        r.ask(Want::Stop).unwrap();
        run(&mut r, 60.0, 1.0);
        let dark = r.thrust();
        r.set_shed(false);
        assert!(dark > r.thrust() && r.thrust() == r.tuning().battery_thrust_last, "{dark} against {}", r.thrust());
    }

    #[test]
    fn broken_numbers_do_not_spread() {
        let mut r = ship(false);
        r.step(f64::NAN, f64::NAN, true);
        r.step(TICK_S, f64::INFINITY, true);
        let v = r.view();
        assert!(v.thrust == 1.0 && v.glow.is_finite() && v.trap.is_finite());
    }
}
