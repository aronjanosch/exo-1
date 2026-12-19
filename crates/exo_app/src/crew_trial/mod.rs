//! Crew flight trial (#339): an opt-in approach where a host pilots one ship and a guest works its
//! pump, with the engines drawing on the ship's reactor. Nothing here runs unless the trial is
//! started (`CrewTrial` resource present); normal starts stay unchanged.
//!
//! Ownership (one lane per file, #339): `rig.rs` #342 (room, stations, crew authority),
//! `pump.rs` #343 (pump repair and E-COOL interaction), `feedback.rs` #344 (read-only HUD and
//! sound), this file and the scheduling #345 (integration). Lanes only add their own `plugin`;
//! the integration registers them.
//!
//! Tick contract (one fixed tick, all in `FixedUpdate`):
//! 1. `Fx::Input`, before `reactor_step`: feed the effort `u` the ship asked for in the previous
//!    tick into the engine room once (`set_engine_throttle(u)`, wander off).
//! 2. `reactor_step` advances the one `ReactorSim` (never a second reactor).
//! 3. `Fx::Input`, after `reactor_step`: publish `TrialPower::fraction` and `cut` from that step.
//! 4. `Fx::Ship`, `ship_control`: the trial ship flies with `fraction` (a current hard cut wins)
//!    and records the new pre-electrical effort `u` into `TrialPower::effort`.
//! 5. `Fx::Effects`: the snapshot is written from the finished tick. Nothing reads the snapshot
//!    to drive physics.

use bevy::prelude::*;

pub mod feedback;
pub mod pump;
pub mod rig;

/// Which start of the approach (#339 A and B). Both share orientation, mass, speed, seed, target.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum TrialStart {
    /// A: healthy pump, stable AUTO, normal coolant and fuel.
    #[default]
    Healthy,
    /// B: the pump worn to 25/100 (works, repairable, E-COOL allowed).
    Worn,
}

/// Present only while the trial runs. `generation` grows with each retry; anything carrying an
/// older generation (queued input, a repair attempt, a pending cue) is stale and dropped.
#[derive(Resource, Clone, Debug, Default)]
pub struct CrewTrial {
    pub start: TrialStart,
    pub generation: u32,
}

/// Why the engines get less than they ask, or nothing.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Constraint {
    #[default]
    None,
    /// The grid delivers part of the engine demand (reactor short of load).
    Limited,
    /// The engines are disconnected: breaker off, junction box broken, reactor down.
    Cut,
}

/// The power link between the engine room and the trial ship, one value per fixed tick.
/// Units: `effort` and `fraction` are unitless 0..1.
#[derive(Resource, Clone, Copy, Debug)]
pub struct TrialPower {
    /// Requested translational effort of the last flight tick, before electrical limiting.
    pub effort: f64,
    /// Available fraction from the last completed engine-room step. 1 at powered idle.
    pub fraction: f64,
    pub constraint: Constraint,
}

impl Default for TrialPower {
    fn default() -> Self {
        TrialPower { effort: 0.0, fraction: 1.0, constraint: Constraint::None }
    }
}

/// Approach phase (#339 A): flying in, stopped at the marker for the hold, past the overshoot plane
/// (recovery still possible), done.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Phase {
    #[default]
    Approach,
    Holding,
    Overshot,
    Done { recovered: bool },
}

/// One consistent read-only view of a finished tick, written by the integration and read by
/// presentation (#344) and the pump view (#343). Logical only: no wire format.
/// Units: m, m/s, m/s², kW, °C as the reactor reports it, % for condition and tank, s for timers.
#[derive(Resource, Clone, Debug, Default)]
pub struct TrialSnapshot {
    pub generation: u32,
    pub tick: u64,
    pub phase: Phase,
    /// Along the initial approach axis, positive before the marker.
    pub signed_range: f64,
    /// Along the approach axis, positive while closing in.
    pub closing_speed: f64,
    /// Actual 3D distance to the marker and speed relative to it.
    pub distance: f64,
    pub speed: f64,
    /// Usable braking against the motion at the current available fraction; `None` when unknown.
    pub braking_accel: Option<f64>,
    pub requested_kw: f64,
    pub delivered_kw: f64,
    pub power_fraction: f64,
    pub constraint: Constraint,
    pub temperature: f64,
    /// °C/s, smoothed.
    pub temperature_trend: f64,
    /// Coolant flow 0..1 (`EngineRoom::flow`).
    pub flow: f64,
    /// Pump condition 0..100.
    pub pump_condition: f64,
    pub pump_functioning: bool,
    /// Coolant tank 0..100.
    pub tank: f64,
    pub ecool_allowed: bool,
    /// s left of the running emergency cooling, 0 when off.
    pub ecool_active_s: f64,
    /// s until the emergency cooling can be pressed again.
    pub ecool_cooldown_s: f64,
    /// Result so far.
    pub closest: f64,
    pub peak_temperature: f64,
}
