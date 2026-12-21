//! The drive link of the crew flight trial (#341): what the flight model feeds the engine room and
//! what it gets back, in `f64` and without engine types.
//!
//! One fixed tick: `feed` (the previous flight tick's effort `u`, 0..1), `EngineRoom::step`, then
//! `supply`. `feed` sets the engine's throttle (its target, `u * 100`); the room's `Engine` owns the
//! Engines demand (its force follows the target, the demand follows the force, `engine.rs`). The
//! target is never derived from the delivered thrust, so a lost supply cannot lower its own demand.
#[cfg(test)]
mod tests;

use crate::engine_room::{EngineRoom, Input, PumpMode};
use crate::grid::Group;
use crate::tuning::Tuning;

/// The app's fixed step, s (`exo_app::TICK`, 16 666 667 ns). The measurements run at it.
pub const TICK_S: f64 = 0.016_666_667;

/// Why the Engines group gets nothing that no amount of waiting fixes: a switch, a broken box or a
/// reactor that does not deliver. The crew sees these as outages, not as a weak supply.
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub enum Cut {
    /// The Engines breaker is off, or its limit is 0.
    Breaker,
    /// The junction box is broken and passes nothing.
    Junction,
    /// The reactor is off or SCRAMmed.
    ReactorOff,
    /// The reactor is imploded, ejected or broken.
    ReactorBroken,
    /// The reactor is on but delivers 0 kW (cold, or a converter at rest).
    ReactorNoOutput,
    /// The pilot asks for thrust and the grid dropped the group below its minimum ratio (the reactor
    /// is still catching up with the demand, or short). Not a switch: it ends when the supply arrives.
    Shed,
}

impl Cut {
    /// A real outage (a switch, a broken box, a reactor that does not deliver), as opposed to `Shed`,
    /// which ends by itself when the reactor has caught up with the demand.
    pub fn is_outage(self) -> bool {
        self != Cut::Shed
    }
}

/// The engines' share of the grid after one `EngineRoom::step`.
#[derive(Copy, Clone, Debug, PartialEq)]
pub struct Supply {
    /// How hard the engines can work, 0..1: the room's own engine result, `Engine::thrust_share` at
    /// JB-1's voltage (0 below the engine's minimum voltage 0.5, else the voltage times the engine's
    /// condition factor), times the breaker limit. The flight scales its thrust by this and nothing
    /// else, so the electrical loss and the voltage gate are applied once: not the grid's
    /// delivered/requested on top (the voltage already is the grid's share at JB-1), and not
    /// `engine_thrust()` (that also carries `|force|`, which the flight's own `u` already is).
    /// At zero demand it is the limit (1 by default) while the supply is connected, so the first
    /// burn after a coast is not blocked, and 0 with a `cut` while it is not.
    pub fraction: f64,
    /// The hard reason for a zero supply, if there is one. `None` with a weak supply is not an outage.
    pub cut: Option<Cut>,
    /// kW the Engines group asked for (`u` times the full demand, times the breaker limit).
    pub requested_kw: f64,
    /// kW the Engines group got.
    pub delivered_kw: f64,
}

/// Rates (of the full throttle per second, 1 = 100 % of target) at which the engine's target follows
/// the effort. The engine's force then follows the target (`engine::FORCE_RATE`) and the demand the
/// force, on the power curve `(|force| / 100)^1.5`: the kW fall slower than linearly at the top.
#[derive(Copy, Clone, Debug, PartialEq)]
pub struct Slew {
    pub up_per_s: f64,
    pub down_per_s: f64,
}

impl Slew {
    /// The demand follows the effort at once (what the room does without a drive link).
    pub const NONE: Slew = Slew { up_per_s: f64::INFINITY, down_per_s: f64::INFINITY };
}

/// Feeds the flight's effort into the room once per tick, before `EngineRoom::step`: wander off
/// (the dev helm stand-in) and the engines' throttle. A non-finite effort is 0.
pub fn feed(room: &mut EngineRoom, effort: f64) {
    feed_slewed(room, effort, TRIAL_SLEW);
}

/// `feed` with the demand slew `slew` (rates assume the app's fixed step `TICK_S`).
pub fn feed_slewed(room: &mut EngineRoom, effort: f64, slew: Slew) {
    room.set_engine_wander(false);
    let u = if effort.is_finite() { effort.clamp(0.0, 1.0) } else { 0.0 };
    room.set_drive_effort(u);
    // The trial drives forward only: the target 0..100, slewed in shares of the full throttle.
    let cur = (room.engine_throttle() / 100.0).clamp(0.0, 1.0);
    let next = if u >= cur { u.min(cur + slew.up_per_s * TICK_S) } else { u.max(cur - slew.down_per_s * TICK_S) };
    room.set_engine_throttle(next * 100.0);
}

/// The trial's target slew: a rise is taken at once, a release lets the engine's target (and with
/// it the electrical demand) fall over 2 s (0.5 of full per second). The converter follows the load
/// with a lag of about 1 s; without the
/// slew a release leaves the supply above twice the load for that time (overvoltage hits on the
/// junction box). The release reaches the flight at once: thrust follows `u`, only the kW fall
/// slowly. TODO(initiator): value (feel), measured in #341.
pub const TRIAL_SLEW: Slew = Slew { up_per_s: f64::INFINITY, down_per_s: 0.5 };

/// The supply of the step that just ran. Reads the engine's share at JB-1's voltage and the live
/// state of the breaker, junction box and reactor; never divides.
pub fn supply(room: &EngineRoom) -> Supply {
    let grid = room.grid();
    let s = grid.supply(Group::Engines);
    let limit = grid.limit(Group::Engines).clamp(0.0, 1.0);
    // What the pilot asks for, not what the engine's force (and so its demand) is right now.
    let requested_kw = finite(room.engines_full_kw() * room.drive_effort() * limit);
    let cut = cut_of(room, requested_kw > IDLE_KW);
    let delivered_kw = finite(s.delivered_kw).max(0.0);
    let fraction = if cut.is_some() && delivered_kw <= 0.0 {
        0.0
    } else if requested_kw > IDLE_KW {
        (finite(room.engine().thrust_share(room.voltage())) * limit).clamp(0.0, 1.0)
    } else {
        limit
    };
    Supply { fraction, cut, requested_kw, delivered_kw }
}

/// Below this request the engines count as idle (kW): the grid's ratio is not meaningful there.
const IDLE_KW: f64 = 1e-9;

fn finite(v: f64) -> f64 {
    if v.is_finite() { v } else { 0.0 }
}

fn cut_of(room: &EngineRoom, pilot_asks: bool) -> Option<Cut> {
    let grid = room.grid();
    let r = room.reactor();
    if !grid.breaker(Group::Engines) || grid.limit(Group::Engines) <= 0.0 {
        Some(Cut::Breaker)
    } else if r.imploded() || r.ejected() || !r.condition().functioning() {
        Some(Cut::ReactorBroken)
    } else if !r.power_on() {
        Some(Cut::ReactorOff)
    } else if !room.junction(0).condition().functioning() {
        Some(Cut::Junction)
    } else if r.output_kw() <= 0.0 {
        Some(Cut::ReactorNoOutput)
    } else if pilot_asks && !grid.supply(Group::Engines).on {
        Some(Cut::Shed)
    } else {
        None
    }
}

/// The two rooms of the trial: A and B start on the same ship, B with a worn pump.
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub enum TrialFixture {
    Healthy,
    Worn,
}

/// Pump condition of the worn fixture (0..100): works (broken below 20), asks for repair (below
/// 80). TODO(initiator): value; the issue names 25.
pub const WORN_PUMP_CONDITION: f64 = 25.0;

/// A room for the trial: warm started and settled on Auto, normal coolant (full tank) and fuel
/// (the canisters `Tuning` puts in), pump on High, aux off, wander off, engines at 0. The room's
/// own start is warm and running (`ReactorStart::warm`); the battery stays as `EngineRoom` makes it
/// (empty, recharge 0), so it neither covers an engine shortfall nor adds a charging load.
/// The worn fixture has the pump at `WORN_PUMP_CONDITION` from the start. Nothing else differs, and
/// `t` is not changed.
pub fn trial_room(t: &Tuning, fixture: TrialFixture, seed: u64) -> EngineRoom {
    trial_room_with(&trial_tuning(t), fixture, seed)
}

/// `t` with the trial's regulation (the file's values are not touched): Auto with feed-forward (it
/// leads the load, see `ReactorTuning::auto_feed_forward`), injection following its target with
/// Barotrauma's 1 s (the file has 4 s), the dev helm wander and the aux reactor off. Every other
/// value, the grid's demands and the engines' minimum ratio of 0.5 included, stays as it is.
pub fn trial_tuning(t: &Tuning) -> Tuning {
    let mut t = t.clone();
    t.reactor.auto_feed_forward = true;
    t.reactor.injection_lag_s = TRIAL_INJECTION_LAG_S;
    t.helm.engine_wander = false;
    t.room.aux_enabled = false;
    t
}

/// Seconds injection takes to follow its target in the trial (a time constant). TODO(initiator): value.
pub const TRIAL_INJECTION_LAG_S: f64 = 1.0;

pub(crate) fn trial_room_with(t: &Tuning, fixture: TrialFixture, seed: u64) -> EngineRoom {
    let mut room = EngineRoom::from_tuning(t, seed);
    room.set_aux(false);
    room.set_engine_wander(false);
    room.set_pump_mode(PumpMode::High);
    if fixture == TrialFixture::Worn {
        room.pump_mut().condition_mut().set_value(WORN_PUMP_CONDITION);
    }
    feed(&mut room, 0.0);
    room.warm_start();
    // Settle on the idle load with the fixture's own pump, at the app's step.
    for _ in 0..SETTLE_TICKS {
        feed(&mut room, 0.0);
        let _ = room.step(TICK_S, Input::auto());
    }
    room.pump_mut().set_tank(100.0);
    room
}

/// Ticks of idle after the warm start (90 s) so the first trace tick starts from rest.
const SETTLE_TICKS: usize = 5400;
