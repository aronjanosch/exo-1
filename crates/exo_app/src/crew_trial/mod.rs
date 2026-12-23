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
//! 1. `Fx::Input`, before `ShipSet::Step` (after `ShipSet::Asks`): feed the effort `u` the ship asked for in the previous
//!    tick into the engine room once (`set_engine_throttle(u)`, wander off).
//! 2. `ship_step` (`ShipSet::Step`) advances the one `ReactorSim` (never a second reactor).
//! 3. `Fx::Input`, after `ShipSet::Step`: publish `TrialPower::fraction` and `cut` from that step.
//! 4. `Fx::Ship`, `ship_control`: the trial ship flies with `fraction` (a current hard cut wins)
//!    and records the new pre-electrical effort `u` into `TrialPower::effort`.
//! 5. `Fx::Effects`: the snapshot is written from the finished tick. Nothing reads the snapshot
//!    to drive physics.

use bevy::prelude::*;

pub mod feedback;
pub mod pump;
pub mod rig;
pub mod run;

use crate::phases::Fx;

/// The trial's systems and the lanes' plugins, host and guest alike (host-only work checks
/// `Items::role` inside). Registered by `--crew-approach=<healthy|worn>`.
pub fn plugin(start: TrialStart) -> impl Fn(&mut App) {
    move |app: &mut App| {
        app.insert_resource(CrewTrial { start, generation: 0 }).init_resource::<TrialPower>().init_resource::<TrialSnapshot>().init_resource::<TrialStations>().init_resource::<CrewPoses>().init_resource::<run::RetryAsk>().init_resource::<run::Result>();
        use crate::dev_area::ship::ShipSet;
        // The one room tick is `ship_step` in `ShipSet::Step`. The retry and the reset filter come
        // before the asks' owners read the asks; the feed comes after them (so the trial's effort,
        // not a bridge throttle ask, sets the engines' target) and before the step.
        app.add_systems(FixedUpdate, (run::retry_key, run::retry, run::drop_reset).chain().after(crate::controls::resolve_actions).before(ShipSet::Asks).in_set(Fx::Input));
        app.add_systems(FixedUpdate, run::power_feed.after(ShipSet::Asks).before(ShipSet::Step).in_set(Fx::Input));
        app.add_systems(FixedUpdate, run::power_read.after(ShipSet::Step).in_set(Fx::Input));
        app.add_systems(FixedUpdate, (run::snapshot, run::client_snapshot).in_set(Fx::Effects));
        rig::plugin(app);
        pump::plugin(app);
        feedback::plugin(app);
    }
}

/// Window-only parts of the lanes (views, sound).
pub fn window_plugin(app: &mut App) {
    feedback::window_plugin(app);
    pump::window_plugin(app);
    app.add_systems(Update, run::dress_marker);
}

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
    /// false: the trial ship flies at full authority (the uncoupled baseline of the scenario).
    pub linked: bool,
}

impl Default for TrialPower {
    fn default() -> Self {
        TrialPower { effort: 0.0, fraction: 1.0, constraint: Constraint::None, linked: true }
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
    /// Towards the marker, positive while closing in, negative while moving away.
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
    /// `constraint` is `Cut` only because of the self-ending shed after a full command from idle
    /// (`reactor_core::drive_link::Cut::Shed`, `!is_outage()`): not an outage, nobody is told.
    /// Added by #344; the integration fills it from `Supply::cut`.
    pub shed: bool,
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

/// A crew station aboard the trial ship. Stable across retries; the pump lane (#343) addresses
/// targets by this id, the rig (#342) places them.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum StationId {
    Helm,
    /// The panel with pump mode, tank and E-COOL.
    PumpPanel,
    /// The pump itself (the repair target).
    Pump,
}

/// Why the host refuses a crew action at a station.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Denied {
    /// The slot is not aboard the trial ship (another ship, outside, unknown, disconnected).
    NotAboard,
    OutOfReach,
    /// The control is not one the trial lets a crew member use (debug faults, reset, eject).
    NotPermitted,
    /// The request belongs to an earlier attempt (`CrewTrial::generation`).
    Stale,
}

/// Where the stations are, written by the rig (#342) on the host. Positions are ship-local (m,
/// the trial ship's frame), so they hold on a moving, turning ship.
#[derive(Resource, Clone, Debug, Default)]
pub struct TrialStations {
    pub ship: Option<Entity>,
    /// (id, ship-local position m, reach radius m).
    pub stations: Vec<(StationId, bevy::math::DVec3, f64)>,
}

/// Host-side pose of every crew member aboard the trial ship, ship-local m, refreshed each fixed
/// tick by the rig (#342) from the host's own walker and the guests' snapshots. A slot missing
/// here is not aboard. Never taken from a client's claim inside a request.
#[derive(Resource, Clone, Debug, Default)]
pub struct CrewPoses {
    pub aboard: Vec<(u32, bevy::math::DVec3)>,
}

impl TrialStations {
    pub fn station(&self, id: StationId) -> Option<(bevy::math::DVec3, f64)> {
        self.stations.iter().find(|s| s.0 == id).map(|s| (s.1, s.2))
    }

    /// The one check every crew action at a station goes through on the host.
    pub fn authorize(&self, poses: &CrewPoses, slot: u32, id: StationId) -> Result<(), Denied> {
        let pos = poses.aboard.iter().find(|p| p.0 == slot).map(|p| p.1).ok_or(Denied::NotAboard)?;
        let (at, reach) = self.station(id).ok_or(Denied::NotPermitted)?;
        if !pos.is_finite() || pos.distance(at) > reach {
            return Err(Denied::OutOfReach);
        }
        Ok(())
    }
}
