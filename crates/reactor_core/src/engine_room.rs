//! The engine room: reactor, coolant pump, junction box and the grid of consumers, stepped together.
//!
//! Save (r42, #128): `RoomSave` is the plain data of the machines, `to_save` / `from_save` the way
//! there and back. The shape is Barotrauma's: each item saves its own condition and each component
//! its own state (`Item.Save`, Items/Item.cs:4503; `ItemComponent.Save`, Items/Components/ItemComponent.cs:1087).
//! The values come back from the tuning, not from the save, so a retuned room loads with its new values.
//! Engines (r38): the crew's throttle is the engine's target (`engine::Engine`, after Barotrauma's
//! `Engine.cs`); the engine's power draw is the Engines demand, and its thrust is shown on the HELM.
//! `engine_wander` is a dev driver that sets the target.
//!
//! Pump leak (r36): below 50 % condition the pump leaks coolant out of the tank, running or not,
//! at `pump_leak_max * (1 - c / 0.5)^2` tank fraction per second (c = condition, 0..1). The curve is
//! ours (Barotrauma's condition-squared curve, `OxygenGenerator.cs:55-59`, is the shape's source).
//! The hold repair of the pump raises its condition and so stops the leak.
//!   (`pump_low`, the time constants, `pump_use_low` and `pump_use_high`), TODO(initiator).
//!   the grid here: TODO(initiator), pump as a grid consumer.
//!   TODO(initiator): pump run-down and the reactor's coolant coast now stack after a switch-off.
//!   the cost, or with the pump broken. All values TODO(initiator).
use device_core::{Condition, ConditionSave, DeviceEvent, DeviceTuning};
use gameplay_core::rng::Rng;

use crate::airlock::AirlockSave;
use crate::battery::{Battery, BatterySave};
use crate::director::DirectorSave;
use gameplay_core::save::{Envelope, SaveError};
use crate::enemy::{EnemyTuning, Encounter, Outcome};
use crate::weapons::{Weapons, WeaponsSave};
use crate::engine::Engine;
use crate::helm::HelmTuning;
use crate::hull::{Hit, HitsTuning, Hull, HullTuning, Side, DEVICES, REACTOR_AT};
use crate::grid::{Grid, Group};
use crate::history::History;
use crate::jump::{JumpDrive, JumpSave};
use crate::startup::{ReactorStart, Stand, StartStage, Supplies};
use crate::reactor::{AlarmKind, Canister, Mode, Reactor, ReactorEvent, ReactorSave, ReactorTuning, CanisterKinds};
use crate::shield::{Shield, ShieldSave};
use crate::grid::GridSave;
use crate::tuning::Tuning;
use serde::{Deserialize, Serialize};

#[cfg(test)]
mod tests;

/// Values of the engine room beyond the reactor. TODO(initiator): every number is a starting
/// value; later from data.
#[derive(Copy, Clone, Debug, PartialEq, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct RoomTuning {
    pub pump: DeviceTuning,
    /// Degrees above the optimal band's top that add one unit of load (overload wear) to the pump.
    pub heat_wear_degrees: f64,
    pub junction: DeviceTuning,
    /// The oxygen generator's device values (r37, same numbers as the pump; TODO(initiator)).
    pub oxygen_generator: DeviceTuning,
    /// Supply above this multiple of the demand is overvoltage.
    pub overvolt_ratio: f64,
    /// Hits per second while overvolted (Barotrauma rolls 1 % per 60 Hz frame: 0.6). TODO(initiator).
    pub overvolt_hits_per_s: f64,
    /// Chance that the hit which breaks the box starts a fire. Barotrauma `FireProbability` 0.15.
    pub break_fire_chance: f64,
    pub sparks_per_s: f64,
    /// Size of a fire from the junction box (a break), metres.
    pub spark_fire_size: f64,
    pub surge_damage: f64,
    /// Coolant tank use while the pump runs, % of the tank per second, before any heat.
    /// TODO(initiator): value. Full tank at normal Auto load lasts about 10 min, at critical heat about 5 (#331).
    pub coolant_use_base: f64,
    /// Extra coolant use, % of the tank per second per unit of heat the reactor makes, at full
    /// flow: the pump uses more the more heat it carries away. TODO(initiator): value.
    pub coolant_use_per_heat: f64,
    /// The tank is low below this level, %. The pump's screen warns LOW.
    pub coolant_low: f64,
    /// The speed the Low mode settles at, 0..1 (High settles at 1, Off at 0). TODO(initiator).
    pub pump_low: f64,
    /// Seconds for the pump's speed to close 63 % of the gap up to its target. TODO(initiator).
    pub pump_spin_up_s: f64,
    /// Seconds for the pump's speed to close 63 % of the gap down to its target. TODO(initiator).
    pub pump_run_down_s: f64,
    /// Coolant use factor of the Low mode (times the use per heat, at full stream). TODO(initiator).
    pub pump_use_low: f64,
    /// Coolant use factor of the High mode. TODO(initiator).
    pub pump_use_high: f64,
    /// What one coolant canister adds to the tank, %.
    pub coolant_canister: f64,
    /// The coolant pump's leak at condition 0, tank fraction per second (`Pump::leak_rate`). Below
    /// half condition the leak runs at this times (1 - c / 0.5)^2. TODO(initiator): value (0.01: a
    /// broken pump drains a full tank in about 100 s).
    pub pump_leak_max: f64,
    /// Emergency cooling (PULSAR's manual button, `EngineRoom::emergency_cool`): the tank it takes
    /// at once, %. TODO(initiator): value.
    pub ecool_tank_cost: f64,
    /// Seconds the emergency cooling runs. TODO(initiator): value (PULSAR's is not in the manual).
    pub ecool_duration_s: f64,
    /// Extra cooling while it runs, degrees of the reactor's heat target, on top of the
    /// normal cooling. TODO(initiator): value.
    pub ecool_strength: f64,
    /// Seconds from the press until it can be pressed again (PULSAR's EmergencyCooldownTime). TODO(initiator): value.
    pub ecool_cooldown_s: f64,
    /// The aux reactor (PULSAR manual: auxiliary systems are not connected to the main reactor).
    /// On: the main grid carries the Engines group only; Life Support and Lights are fed by the aux
    /// reactor, and what they leave of its output boosts the main reactor. TODO(initiator): default.
    pub aux_enabled: bool,
    /// The aux reactor's output, kW. TODO(initiator): value.
    pub aux_output_kw: f64,
}

impl Default for RoomTuning {
    fn default() -> RoomTuning {
        RoomTuning {
            // Wear as in Barotrauma: normal wear stops at the floor (50), above the repair line (80)
            // for the pump and the junction box, so wear creates repair work but breaks nothing.
            pump: DeviceTuning { repair_threshold: 80.0, ..DeviceTuning::default() },
            heat_wear_degrees: 10.0,
            junction: DeviceTuning { repair_threshold: 80.0, ..DeviceTuning::default() },
            oxygen_generator: DeviceTuning { repair_threshold: 80.0, ..DeviceTuning::default() },
            overvolt_ratio: 2.0,
            overvolt_hits_per_s: 0.6,
            break_fire_chance: 0.15,
            sparks_per_s: 0.1,
            spark_fire_size: 0.05,
            surge_damage: 30.0,
            coolant_use_base: 0.0164,
            coolant_use_per_heat: 0.00064,
            coolant_low: 25.0,
            coolant_canister: 50.0,
            pump_leak_max: 0.01,
            ecool_tank_cost: 25.0,
            ecool_duration_s: 10.0,
            ecool_strength: 60.0,
            ecool_cooldown_s: 90.0,
            pump_low: 0.5,
            pump_spin_up_s: 3.0,
            pump_run_down_s: 12.0,
            pump_use_low: 0.6,
            pump_use_high: 1.5,
            aux_enabled: false,
            aux_output_kw: 500.0,
        }
    }
}

/// The pump's condition fraction below which it leaks (r36). TODO(initiator): value.
const PUMP_LEAK_BELOW: f64 = 0.5;

/// Barotrauma's `OverloadCooldown` (`PowerTransfer.cs:22`): no hits for this long after a break.
const OVERLOAD_COOLDOWN_S: f64 = 5.0;

/// The output counts as reached when it is within this many kW of the demand (the main screen's GRID_SLACK_KW).
const OUTPUT_SLACK_KW: f64 = 10.0;
/// ... and must stay so this long (the engines' demand climbs with the voltage, so a crossing on the way up is not the run-up's end).
const RUN_UP_HOLD_S: f64 = 2.0;

/// The warm start's step (1/60 s, a frame), Auto's speed factor during it (Barotrauma's speed 100),
/// the hold the reactor must keep settled (5 s), the cap (600 s) and the output tolerance (2 %).
/// TODO(initiator): values are ours, from the source's numbers.
const WARM_START_DT: f64 = 1.0 / 60.0;
const WARM_START_AUTO_BOOST: f64 = 100.0;
const WARM_START_HOLD_S: f64 = 5.0;
const WARM_START_CAP_S: f64 = 600.0;
const WARM_START_TOLERANCE: f64 = 0.02;

#[derive(Copy, Clone, Debug, PartialEq)]
pub struct Input {
    /// Auto sets the targets; Manual uses `injection` and `converter`.
    pub mode: Mode,
    pub injection: f64,
    pub converter: f64,
}

impl Input {
    pub fn auto() -> Input {
        Input { mode: Mode::Auto, injection: 0.0, converter: 0.0 }
    }

    pub fn manual(injection: f64, converter: f64) -> Input {
        Input { mode: Mode::Manual, injection, converter }
    }
}

#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub enum Source {
    Reactor,
    Pump,
    /// One of the three junction boxes (0..`JUNCTIONS`, `Group::junction`).
    Junction(usize),
    OxygenGenerator,
}

#[derive(Copy, Clone, Debug, PartialEq)]
pub enum RoomEvent {
    Reactor(ReactorEvent),
    /// The operator pressed the emergency cooling (`EngineRoom::emergency_cool`) in the last step.
    EmergencyCool,
    Device { source: Source, event: DeviceEvent },
    /// Sparks at junction box `0..JUNCTIONS`.
    Sparks(usize),
    /// A fire started outside the reactor (from sparks). Reactor fires come as `Reactor(Fire)`.
    Fire { size: f64, source: Source },
    /// A fire at a hit's impact (`EngineRoom::apply_hit`, r40): the same fire, placed where it hit.
    HitFire { size: f64, at: [f64; 2] },
    /// The enemy's turret fired (r41, `enemy.rs`): its shot hit the wall at `section` (`SECTION_CENTRES`).
    EnemyShot { section: usize },
}

#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub enum Fault {
    /// The coolant pump goes to just below its broken limit.
    PumpBreak,
    /// The oxygen generator goes to just below its broken limit (the dev faults screen's O2 gen break).
    OxygenGeneratorBreak,
    /// Engines and lights go off at once: overvoltage at the junction box, and Auto overshoots.
    LoadDrop,
    Surge,
    /// The engine room's hull breach at the blast's damage (`blast_breach_damage`): the section
    /// nearest the reactor.
    HullBreach,
    /// A light hit on a random point of the wall (`hull/hull.json` hits.light, r40).
    HitLight,
    /// A heavy hit on a random point of the wall (`hull/hull.json` hits.heavy, r40).
    HitHeavy,
}

#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub enum AlarmLevel {
    None,
    Warn,
    Danger,
}

/// The coolant pump's switch, PULSAR's three states (manual, `pulsar-mech-conduits.md` 1.4): Off
/// takes no coolant; Low is a steady small stream that drains the tank slowly; High is a large
/// stream that cools strongly and drains it quickly.
#[derive(Copy, Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum PumpMode {
    Off,
    Low,
    High,
}

/// The pump's state as a save holds it (the tuning comes back from the room's values).
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct PumpSave {
    pub condition: ConditionSave,
    pub mode: PumpMode,
    pub speed: f64,
    pub tank: f64,
}

#[derive(Clone, Debug)]
pub struct Pump {
    condition: Condition,
    mode: PumpMode,
    /// The pump's speed, 0..1: follows the mode's target with inertia (`spin`).
    speed: f64,
    /// Coolant left in the tank, 0..100 %. Empty: no flow.
    tank: f64,
}

impl Pump {
    pub fn new(tuning: &RoomTuning, seed: u64) -> Pump {
        Pump { condition: Condition::new(tuning.pump, seed), mode: PumpMode::High, speed: 1.0, tank: 100.0 }
    }

    pub fn to_save(&self) -> PumpSave {
        PumpSave { condition: self.condition.to_save(), mode: self.mode, speed: self.speed, tank: self.tank }
    }

    pub fn from_save(tuning: &RoomTuning, s: &PumpSave) -> Pump {
        Pump { condition: Condition::from_save(tuning.pump, &s.condition), mode: s.mode, speed: s.speed, tank: s.tank }
    }

    pub fn mode(&self) -> PumpMode {
        self.mode
    }

    pub fn set_mode(&mut self, mode: PumpMode) {
        self.mode = mode;
    }

    /// The speed the mode asks for, 0..1: Off 0, Low `pump_low`, High 1.
    fn target(&self, t: &RoomTuning) -> f64 {
        match self.mode {
            PumpMode::Off => 0.0,
            PumpMode::Low => t.pump_low.clamp(0.0, 1.0),
            PumpMode::High => 1.0,
        }
    }

    pub fn speed(&self) -> f64 {
        self.speed
    }

    /// Moves the speed toward the target: up with `pump_spin_up_s`, down with `pump_run_down_s`,
    /// an exponential approach (`dt / tau`, at most the whole gap).
    fn spin(&mut self, dt: f64, t: &RoomTuning) {
        let target = self.target(t);
        let tau = if target > self.speed { t.pump_spin_up_s } else { t.pump_run_down_s };
        self.speed += (target - self.speed) * (dt / tau.max(1e-9)).min(1.0);
    }

    fn use_factor(&self, t: &RoomTuning) -> f64 {
        match self.mode {
            PumpMode::Off => 0.0,
            PumpMode::Low => t.pump_use_low,
            PumpMode::High => t.pump_use_high,
        }
    }

    pub fn tank(&self) -> f64 {
        self.tank
    }

    pub fn set_tank(&mut self, pct: f64) {
        self.tank = pct.clamp(0.0, 100.0);
    }

    pub fn refill(&mut self, pct: f64) -> f64 {
        let before = self.tank;
        self.tank = (self.tank + pct.max(0.0)).min(100.0);
        self.tank - before
    }

    /// The tank uses coolant while the pump is in Low or High, in proportion to the heat it carries
    /// away (`heat`, the reactor's heat input), the mode's use factor and `stream`, the flow the
    /// pump would have at full speed (condition and power). Speed is not in it, so High drains
    /// `pump_use_high / pump_use_low` times as fast as Low at the same heat.
    fn use_coolant(&mut self, dt: f64, stream: f64, heat: f64, t: &RoomTuning) {
        if stream > 0.0 {
            let rate = (t.coolant_use_base + t.coolant_use_per_heat * heat.max(0.0)) * self.use_factor(t) * stream;
            self.tank = (self.tank - rate * dt).max(0.0);
        }
    }

    /// The leak out of the tank, tank fraction per second: none at half condition or better, then
    /// `pump_leak_max * (1 - c / 0.5)^2` (c = condition fraction). Running or not: the seals are worn.
    pub fn leak_rate(&self, t: &RoomTuning) -> f64 {
        let c = self.condition.fraction().clamp(0.0, 1.0);
        if c >= PUMP_LEAK_BELOW {
            0.0
        } else {
            t.pump_leak_max * (1.0 - c / PUMP_LEAK_BELOW).powi(2)
        }
    }

    /// Drains the tank by the leak over `dt` (the tank is in %, the rate in fractions).
    fn leak(&mut self, dt: f64, t: &RoomTuning) {
        let rate = self.leak_rate(t);
        if rate > 0.0 {
            self.tank = (self.tank - rate * 100.0 * dt).max(0.0);
        }
    }

    pub fn on(&self) -> bool {
        self.mode != PumpMode::Off
    }

    /// The screen's on/off switch: on is High, off is Off (`set_mode` for Low).
    pub fn set_on(&mut self, on: bool) {
        self.mode = if on { PumpMode::High } else { PumpMode::Off };
    }

    pub fn condition(&self) -> &Condition {
        &self.condition
    }

    pub fn condition_mut(&mut self) -> &mut Condition {
        &mut self.condition
    }

    pub fn factor(&self) -> f64 {
        self.condition.factor()
    }

    /// A running pump wears as overload while the reactor is above its optimal band.
    fn wear(&mut self, dt: f64, running: bool, excess_degrees: f64, t: &RoomTuning) -> Option<DeviceEvent> {
        let load = if running { 1.0 + excess_degrees.max(0.0) / t.heat_wear_degrees.max(1e-9) } else { 0.0 };
        self.condition.deteriorate(dt, load)
    }
}

/// The junction box's state as a save holds it (the tuning comes back from the room's values).
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct JunctionSave {
    pub condition: ConditionSave,
    pub rng: Rng,
    pub overvolt: bool,
    pub voltage: f64,
    pub cooldown: f64,
    /// The box broke and no fuse was fitted yet (#328). Old saves have none: false.
    #[serde(default)]
    pub blown: bool,
}

/// Why a repair of a junction box is refused (#328).
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub enum RepairRefusal {
    /// The box is blown: it needs a new fuse (`JunctionBox::fit_fuse`) before anyone repairs it.
    NeedsFuse,
}

/// The ship's junction boxes (#322): JB-1 engine room, JB-2 corridor, JB-3 turret room.
pub const JUNCTIONS: usize = 3;

#[derive(Clone, Debug)]
pub struct JunctionBox {
    /// Which box (0..`JUNCTIONS`): the source its events carry.
    index: usize,
    condition: Condition,
    rng: Rng,
    overvolt: bool,
    /// Delivered supply over the request, 1 with no request (last step).
    voltage: f64,
    /// Barotrauma's `overloadCooldownTimer`, s.
    cooldown: f64,
    /// It broke (the condition fell to the broken state) and has no new fuse yet (#328). Set when the
    /// box goes from working to broken, cleared by `fit_fuse`; a repair waits for that.
    blown: bool,
    /// Whether the condition worked at the last look, to see the moment it breaks.
    was_working: bool,
}

impl JunctionBox {
    pub fn new(tuning: &RoomTuning, index: usize, seed: u64) -> JunctionBox {
        JunctionBox {
            index,
            condition: Condition::new(tuning.junction, seed),
            rng: Rng::new(seed ^ 0x05ba_43e5),
            overvolt: false,
            voltage: 1.0,
            cooldown: 0.0,
            blown: false,
            was_working: true,
        }
    }

    pub fn to_save(&self) -> JunctionSave {
        JunctionSave { condition: self.condition.to_save(), rng: self.rng.clone(), overvolt: self.overvolt, voltage: self.voltage, cooldown: self.cooldown, blown: self.blown }
    }

    pub fn from_save(tuning: &RoomTuning, index: usize, s: &JunctionSave) -> JunctionBox {
        let condition = Condition::from_save(tuning.junction, &s.condition);
        let was_working = condition.functioning();
        JunctionBox { index, condition, rng: s.rng.clone(), overvolt: s.overvolt, voltage: s.voltage, cooldown: s.cooldown, blown: s.blown, was_working }
    }

    /// Broke and waits for a fuse (#328).
    pub fn blown(&self) -> bool {
        self.blown
    }

    /// Whether a repair may start: a blown box needs its fuse first.
    pub fn repair_allowed(&self) -> Result<(), RepairRefusal> {
        if self.blown { Err(RepairRefusal::NeedsFuse) } else { Ok(()) }
    }

    /// Fits a new fuse: true when the box was blown (the caller uses one fuse up), false and nothing
    /// changed when it was not.
    pub fn fit_fuse(&mut self) -> bool {
        std::mem::take(&mut self.blown)
    }

    /// Sees the moment the condition falls to broken, whoever damaged it (overvoltage, fire, a fault).
    fn sync_blown(&mut self) {
        let working = self.condition.functioning();
        if self.was_working && !working {
            self.blown = true;
        }
        self.was_working = working;
    }

    /// Whether the last step had overvoltage (the screen's OVERVOLT word).
    pub fn overvolted(&self) -> bool {
        self.overvolt
    }

    /// The last step's delivered supply over the request, 1 when nothing was asked for.
    pub fn voltage(&self) -> f64 {
        self.voltage
    }

    /// The grid got less than it asked for (the screen's LOW VOLTAGE word). Damages nothing.
    pub fn undervolted(&self) -> bool {
        self.voltage < 1.0
    }

    pub fn condition(&self) -> &Condition {
        &self.condition
    }

    pub fn condition_mut(&mut self) -> &mut Condition {
        &mut self.condition
    }

    /// Passes `supply_kw` on to the grid (0 when broken). Overvoltage damages the box and may
    /// throw sparks and start a fire.
    /// `bus_*` are the reactor's output and the load of all working boxes (overvoltage is the bus's,
    /// every box feels it); `own_*` are this box's share of the output and its groups' request.
    fn pass(&mut self, dt: f64, bus_supply_kw: f64, bus_demand_kw: f64, own_supply_kw: f64, own_demand_kw: f64, t: &RoomTuning) -> (f64, Vec<RoomEvent>) {
        let mut ev = Vec::new();
        self.sync_blown();
        let supply = bus_supply_kw.max(0.0);
        let demand = bus_demand_kw.max(0.0);
        let through = if self.condition.functioning() { own_supply_kw.max(0.0) } else { 0.0 };
        // Barotrauma `PowerTransfer.cs:250`: Overload = Voltage > max(OverloadVoltage, 1). Voltage is
        // supply / load, so a load of 0 with supply counts as overvoltage.
        self.overvolt = supply > 0.0 && supply > t.overvolt_ratio.max(1.0) * demand;
        if self.overvolt {
            ev.extend(self.overload(dt, t));
            if self.rng.unit() < t.sparks_per_s * dt {
                ev.push(RoomEvent::Sparks(self.index));
            }
        }
        self.sync_blown();
        let own_demand = own_demand_kw.max(0.0);
        self.voltage = if own_demand > 0.0 { through / own_demand } else { 1.0 };
        (through, ev)
    }

    /// Barotrauma `UpdateOvervoltage` (`PowerTransfer.cs:257-291`): while overloaded, random hits.
    fn overload(&mut self, dt: f64, t: &RoomTuning) -> Vec<RoomEvent> {
        let mut ev = Vec::new();
        if self.cooldown > 0.0 {
            self.cooldown -= dt;
            return ev;
        }
        // Barotrauma rolls `Rand.Range(0, 1) < 0.01` per 60 Hz frame; here a rate per second.
        if self.rng.unit() < t.overvolt_hits_per_s * dt {
            // Damaged boxes are more sensitive to overvoltage (Barotrauma `:270-272`).
            let sensitivity = 5.0 + (1.0 - 5.0) * self.condition.fraction();
            let amount = (10.0 + self.rng.unit() * 490.0) / 60.0 * sensitivity;
            if let Some(e) = self.condition.damage(amount) {
                let broke = e == DeviceEvent::Broke;
                ev.push(RoomEvent::Device { source: Source::Junction(self.index), event: e });
                if broke {
                    // Barotrauma `:276-290`: zap and sparks; a fire with `FireProbability`.
                    self.cooldown = OVERLOAD_COOLDOWN_S;
                    ev.push(RoomEvent::Sparks(self.index));
                    if self.rng.unit() < t.break_fire_chance {
                        ev.push(RoomEvent::Fire { size: t.spark_fire_size, source: Source::Junction(self.index) });
                    }
                }
            }
        }
        ev
    }
}

/// The oxygen generator (r37): makes the engine room's air from the life support's power
/// (`EngineRoom::oxygen_flow`, `fire_core::oxygen`). It wears only while it runs, i.e. while life
/// support gets at least `fire_core::oxygen::MIN_VOLTAGE`, as the pump wears only while it runs.
#[derive(Clone, Debug)]
pub struct OxygenGenerator {
    condition: Condition,
}

impl OxygenGenerator {
    pub fn new(tuning: &RoomTuning, seed: u64) -> OxygenGenerator {
        OxygenGenerator { condition: Condition::new(tuning.oxygen_generator, seed) }
    }

    pub fn condition(&self) -> &Condition {
        &self.condition
    }

    pub fn condition_mut(&mut self) -> &mut Condition {
        &mut self.condition
    }

    /// Normal wear while running; none while it has no power.
    fn wear(&mut self, dt: f64, running: bool) -> Option<DeviceEvent> {
        self.condition.deteriorate(dt, if running { 1.0 } else { 0.0 })
    }
}

/// Shield points one whole unit of a hit's structure damage costs (r40): a heavy hit (0.9) takes
/// 450 of the shield's 1000. Ours, joining PULSAR's shield points to Barotrauma's structure
/// damage. TODO(initiator).
const SHIELD_POINTS_PER_STRUCTURE: f64 = 500.0;

/// The engine room's state as a save holds it (r42, #128): the reactor and its canisters, the pump, the
/// junction box, the oxygen generator, the battery, the shield, the guns, the jump drive, the hull
/// and the grid's switches. Not in it yet: the engines' throttle and wear, the aux switches, the
/// emergency cooling's timers, the encounter, the graph history. TODO(initiator): the rest.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct RoomSave {
    pub reactor: ReactorSave,
    pub pump: PumpSave,
    /// The three junction boxes, JB-1 first (#322).
    #[serde(default)]
    pub junctions: Vec<JunctionSave>,
    /// The one box of a save from before #322: it is JB-1, the others start fresh. Never written.
    #[serde(default, skip_serializing)]
    pub junction: Option<JunctionSave>,
    pub oxygen_generator: ConditionSave,
    pub battery: BatterySave,
    pub shield: ShieldSave,
    pub weapons: WeaponsSave,
    pub jump: JumpSave,
    pub hull: Hull,
    pub grid: GridSave,
    /// The engine room's lamps are off by hand (#313). Absent in older saves: on.
    #[serde(default)]
    pub lamps_off: bool,
}

/// The engine room's air as a save holds it (the glue's `EngineAir` converts to and from it): each
/// room's oxygen in m³ (in the order engine room, corridor, airlock, outside, bridge), the vacuum flag, the
/// airlock, the cycle's air and the two airlock doors' openness.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct AirSave {
    /// Each room's oxygen in m³: engine room, corridor, airlock, outside, bridge (r44).
    pub oxygen: [f64; 5],
    pub vacuum: bool,
    pub lock: AirlockSave,
    pub cycle_air: f64,
    pub door_open: [f64; 2],
    /// The equipment room's oxygen in m³ (#309). Absent in older saves: it starts at the corridor's fraction.
    #[serde(default)]
    pub equipment: Option<f64>,
}

/// The engine room's save section (r42, #128): the room, its air, and the switches the host keeps
/// beside the room (vents, manual inputs, the director). Its own version; no section means the
/// start state (an older save).
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct EngineSave {
    pub room: RoomSave,
    pub air: AirSave,
    /// The three vents' valves: engine room, corridor, bridge (r44).
    pub vents: [bool; 3],
    pub manual: bool,
    pub injection: f64,
    pub converter: f64,
    pub director: DirectorSave,
}

impl EngineSave {
    pub const SECTION: &'static str = "engine_room";
    /// 2 (r44): three vents and the bridge's air; a version 1 section is refused, not read.
    pub const VERSION: u32 = 2;

    pub fn save(&self, env: &mut Envelope) {
        env.put(Self::SECTION, Self::VERSION, self);
    }

    pub fn load(env: &Envelope) -> Result<Option<EngineSave>, SaveError> {
        env.get(Self::SECTION, Self::VERSION)
    }
}

#[derive(Clone, Debug)]
pub struct EngineRoom {
    tuning: RoomTuning,
    /// The walls' numbers (`hull`) and the helm's wander (`helm`): other owners' values the room acts on.
    hull_t: HullTuning,
    helm_t: HelmTuning,
    reactor: Reactor,
    pump: Pump,
    junctions: [JunctionBox; JUNCTIONS],
    oxygen: OxygenGenerator,
    grid: Grid,
    level: AlarmLevel,
    engines_full_kw: f64,
    engine: Engine,
    /// The pilot's requested effort, 0..1 (the drive link's `feed`), before the engine's force
    /// lerp; the engine's target is what the grid is asked for via the force.
    drive_effort: f64,
    wander: bool,
    wander_rng: Rng,
    wander_target: f64,
    wander_left: f64,
    canisters: CanisterKinds,
    history: History,
    /// Seconds of emergency cooling left (0 when none runs).
    ecool_left: f64,
    /// Seconds until the emergency cooling can be pressed again (0 when ready).
    ecool_cd: f64,
    /// A press since the last step: the next step reports `RoomEvent::EmergencyCool`.
    ecool_pressed: bool,
    aux: bool,
    /// The aux switches of Life Support and Lights (indexed by `Group`; Engines is never aux-fed).
    aux_switch: [bool; Group::ALL.len()],
    /// The engine room's walls (`hull`): each section's damage is one leak in the glue.
    hull: Hull,
    /// The hit presets (`hull/hull.json` hits) and the rng of the random hits' points.
    hits: HitsTuning,
    hit_rng: Rng,
    /// The battery behind the reactor (`battery`): gives the grid's shortfall, takes its surplus.
    battery: Battery,
    /// The shield (`shield`, r40): fed by the Shields group, its demand is `shield_full_kw` times its share.
    shield: Shield,
    shield_full_kw: f64,
    /// The weapons' capacitor (`weapons`): the WEAPONS group charges it, a shot takes its energy.
    weapons: Weapons,
    /// The jump drive's charge (`jump`, r40 #252): it draws the JUMP group's demand while charging.
    jump: JumpDrive,
    /// The JUMP group's full demand, kW (the tuned value; the grid's own starts at 0).
    jump_full_kw: f64,
    /// The enemy ship's values (`enemy` in incidents/enemy.json, r41) and the encounter that runs, if any.
    enemy: EnemyTuning,
    encounter: Option<Encounter>,
    /// The rng of the enemy's shots (the hits' points and kinds): seeded with the room.
    enemy_rng: Rng,
    /// The reactor's start-up stand (#319): the stage and the trap, and what the stand shows (the host sets it each tick).
    start: ReactorStart,
    stand: Stand,
    /// Seconds the output has stayed at the demand during the run-up.
    reach_held: f64,
    /// The engine room's lamps are switched off by hand at the room panel (#313): plain dark, like the unpowered room but
    /// without the emergency glow. The host owns it; saved with the room.
    lamps_off: bool,
    /// Normal wear on (`set_wear`): off, running wears nothing (the dev area's start, the initiator
    /// 2026-10-15); heat, blasts, hits and overvoltage take condition either way.
    wears: bool,
}

impl EngineRoom {
    /// A cold room with the default values (two standard canisters). See `from_tuning`.
    pub fn new(tuning: RoomTuning, reactor_tuning: ReactorTuning, seed: u64) -> EngineRoom {
        EngineRoom::from_tuning(&Tuning { room: tuning, reactor: reactor_tuning, ..Tuning::default() }, seed)
    }

    /// A cold room from the loaded values: `start_canisters` standard canisters, the operator at skill 50,
    /// the grid's demands. Power is off: `set_power(true)` starts the reactor.
    pub fn from_tuning(t: &Tuning, seed: u64) -> EngineRoom {
        let mut reactor = Reactor::new(t.reactor, seed.wrapping_add(2));
        for _ in 0..t.start_canisters {
            let _ = reactor.insert_canister(Canister::standard());
        }
        let canisters = t.canisters.clone();
        reactor.set_operator_skill(50.0);
        EngineRoom {
            pump: Pump::new(&t.room, seed),
            junctions: std::array::from_fn(|i| JunctionBox::new(&t.room, i, seed.wrapping_add(if i == 0 { 1 } else { 0x10 + i as u64 }))),
            oxygen: OxygenGenerator::new(&t.room, seed.wrapping_add(3)),
            tuning: t.room,
            hull_t: t.hull,
            helm_t: t.helm,
            canisters,
            history: History::new(t.graph_points, t.graph_interval_s),
            reactor,
            grid: Grid::from_tuning(&t.grid),
            level: AlarmLevel::None,
            wears: true,
            engines_full_kw: t.grid.engines.demand_kw,
            engine: Engine::new(),
            drive_effort: 0.0,
            wander: t.helm.engine_wander,
            wander_rng: Rng::new(seed ^ 0x7a1d_e51a),
            wander_target: 1.0,
            wander_left: t.helm.wander_every_s,
            ecool_left: 0.0,
            ecool_cd: 0.0,
            ecool_pressed: false,
            aux: t.room.aux_enabled,
            aux_switch: [true; Group::ALL.len()],
            hull: Hull::default(),
            hits: t.hits,
            hit_rng: Rng::new(seed ^ 0x6a1f_0b17),
            battery: Battery::new(t.battery),
            shield: Shield::new(t.shield),
            shield_full_kw: t.grid.shields.demand_kw,
            weapons: Weapons::new(t.weapons, seed ^ 0x9e3a_5c71),
            jump: JumpDrive::new(t.jump),
            jump_full_kw: t.grid.jump_drive.demand_kw,
            enemy: t.enemy.clone(),
            encounter: None,
            enemy_rng: Rng::new(seed ^ 0x3e11_0a5b),
            start: ReactorStart::warm(t.startup),
            stand: Stand::warm(),
            reach_held: 0.0,
            lamps_off: false,
        }
    }

    pub fn to_save(&self) -> RoomSave {
        RoomSave {
            reactor: self.reactor.to_save(),
            pump: self.pump.to_save(),
            junctions: self.junctions.iter().map(JunctionBox::to_save).collect(),
            junction: None,
            oxygen_generator: self.oxygen.condition().to_save(),
            battery: self.battery.to_save(),
            shield: self.shield.to_save(),
            weapons: self.weapons.to_save(),
            jump: self.jump.to_save(),
            hull: self.hull,
            grid: self.grid.to_save(),
            lamps_off: self.lamps_off,
        }
    }

    /// The room of a save, with the values of `t`. The rngs a save does not hold (the wander, the
    /// enemy's shots) start from a fixed seed, so a loaded room is not the same room in those.
    pub fn from_save(t: &Tuning, s: &RoomSave) -> EngineRoom {
        let mut r = EngineRoom::from_tuning(t, 0);
        r.reactor = Reactor::from_save(t.reactor, &s.reactor);
        r.pump = Pump::from_save(&t.room, &s.pump);
        let saved: Vec<&JunctionSave> = if s.junctions.is_empty() { s.junction.iter().collect() } else { s.junctions.iter().collect() };
        for (i, js) in saved.into_iter().take(JUNCTIONS).enumerate() {
            r.junctions[i] = JunctionBox::from_save(&t.room, i, js);
        }
        r.oxygen = OxygenGenerator { condition: Condition::from_save(t.room.oxygen_generator, &s.oxygen_generator) };
        r.battery = Battery::from_save(t.battery, &s.battery);
        r.shield = Shield::from_save(t.shield, &s.shield);
        r.weapons = Weapons::from_save(t.weapons, &s.weapons);
        r.jump = JumpDrive::from_save(t.jump, &s.jump);
        r.hull = s.hull;
        r.grid.apply_save(&s.grid);
        r.lamps_off = s.lamps_off;
        r
    }

    /// PULSAR's emergency cooling, pressed by the operator: takes `ecool_tank_cost` of the tank at
    /// once and runs `ecool_duration_s` with `ecool_strength` extra cooling, then the cooldown of
    /// `ecool_cooldown_s` starts at the press. Refused (false, nothing taken) during the cooldown, with
    /// the tank below the cost, or with the pump broken.
    pub fn emergency_cool(&mut self) -> bool {
        if !self.ecool_allowed() {
            return false;
        }
        let t = self.tuning;
        self.pump.tank -= t.ecool_tank_cost;
        self.ecool_left = t.ecool_duration_s;
        self.ecool_cd = t.ecool_cooldown_s;
        self.ecool_pressed = true;
        true
    }

    /// A press would be taken now (`emergency_cool` returns true): off the cooldown, the tank holds the
    /// cost, the pump works.
    pub fn ecool_allowed(&self) -> bool {
        self.ecool_cd <= 0.0 && self.pump.condition.functioning() && self.pump.tank >= self.tuning.ecool_tank_cost
    }

    pub fn ecool_active(&self) -> bool {
        self.ecool_left > 0.0
    }

    /// Seconds until the emergency cooling can be pressed again (0 when it can).
    /// s left of the running emergency cooling, 0 when off.
    pub fn ecool_left_s(&self) -> f64 {
        self.ecool_left
    }

    pub fn ecool_ready_in_s(&self) -> f64 {
        self.ecool_cd
    }

    /// Normal wear of the reactor, the pump and the oxygen generator on or off.
    pub fn set_wear(&mut self, on: bool) {
        self.wears = on;
        self.reactor.set_wear(on);
    }

    /// Starts or stops the reactor. Refused while it is broken.
    pub fn set_power(&mut self, on: bool) -> bool {
        self.reactor.set_power(on)
    }

    /// The graph's history (newest first), fed by `step`.
    pub fn history(&self) -> &History {
        &self.history
    }

    pub fn set_operator_skill(&mut self, skill: f64) {
        self.reactor.set_operator_skill(skill);
    }

    pub fn tuning(&self) -> &RoomTuning {
        &self.tuning
    }

    /// A new canister of the loaded kind `id` (a `engineering/engineering.json` `canisters` key), or None for an unknown id.
    pub fn canister_of(&self, id: &str) -> Option<Canister> {
        self.canisters.canister(id)
    }

    pub fn reactor(&self) -> &Reactor {
        &self.reactor
    }

    pub fn reactor_mut(&mut self) -> &mut Reactor {
        &mut self.reactor
    }

    /// The coolant pump's leak, tank fraction per second (`Pump::leak_rate`): the screen's LEAK and
    /// the steam at the pump both read it. 0 with a sound pump.
    /// The engine room's walls (the glue's leaks and visuals read the sections).
    pub fn hull(&self) -> &Hull {
        &self.hull
    }

    /// The wrench's hold on section `i` from `side` (r43): `dt` seconds take its damage down at the
    /// pump's fix speed (`pump.fix_slow_s` for a whole section, 25 s), so a 0.6 section is mended in
    /// 15 s of hold. From inside the hold stops at the patch line; from outside it goes to 0.
    pub fn mend_section(&mut self, i: usize, dt: f64, side: Side) {
        let whole = self.tuning.pump.fix_slow_s.max(1e-6);
        self.hull.hold(i, dt.max(0.0) / whole, side);
    }

    /// A hit (r40, Barotrauma's damage as data): the walls take `structure` by the falloff, the
    /// machines in range lose `device_damage` by the same falloff, and the impact starts a fire with
    /// `fire_chance` when the hit reaches the room (a section or a machine in range; the roll is
    /// `rng`'s, so a seed gives the same fires). A hit out of range does nothing and draws nothing.
    pub fn apply_hit(&mut self, hit: Hit, rng: &mut Rng) -> Vec<RoomEvent> {
        let mut ev = Vec::new();
        let structure = hit.structure;
        let mut reached = self.hull.hit(hit.at, structure, hit.radius);
        for (source, at) in DEVICES {
            let d = ((at[0] - hit.at[0]).powi(2) + (at[1] - hit.at[1]).powi(2)).sqrt();
            if d >= hit.radius {
                continue;
            }
            reached = true;
            let amount = hit.device_damage * (1.0 - d / hit.radius);
            let condition = match source {
                Source::Pump => &mut self.pump.condition,
                Source::Junction(i) => &mut self.junctions[i].condition,
                _ => &mut self.oxygen.condition,
            };
            if let Some(e) = condition.damage(amount) {
                ev.push(RoomEvent::Device { source, event: e });
            }
        }
        if reached && rng.unit() < hit.fire_chance {
            ev.push(RoomEvent::HitFire { size: self.hull_t.hit_fire_size, at: hit.at });
        }
        ev
    }

    /// A hit from outside the ship (r40): the shield takes it first (`Shield::absorb`, PULSAR's
    /// shield before the hull), and what passes reaches the room as a weaker hit
    /// (`apply_hit`, the same share of its structure and device damage). A fully absorbed hit
    /// does nothing to the room. A implosion blast is inside the ship and does not come here.
    pub fn outside_hit(&mut self, hit: Hit, rng: &mut Rng) -> Vec<RoomEvent> {
        let points = hit.structure * SHIELD_POINTS_PER_STRUCTURE;
        let passed = self.shield.absorb(points);
        let share = if points > 0.0 { passed / points } else { 1.0 };
        if share <= 0.0 {
            return Vec::new();
        }
        self.apply_hit(Hit { structure: hit.structure * share, device_damage: hit.device_damage * share, ..hit }, rng)
    }

    pub fn pump_leak_rate(&self) -> f64 {
        self.pump.leak_rate(&self.tuning)
    }

    pub fn pump(&self) -> &Pump {
        &self.pump
    }

    pub fn pump_mut(&mut self) -> &mut Pump {
        &mut self.pump
    }

    /// Junction box `i` (0..`JUNCTIONS`): JB-1 engine room, JB-2 corridor, JB-3 turret room.
    pub fn junction(&self, i: usize) -> &JunctionBox {
        &self.junctions[i]
    }

    pub fn junction_mut(&mut self, i: usize) -> &mut JunctionBox {
        &mut self.junctions[i]
    }

    pub fn junctions(&self) -> &[JunctionBox; JUNCTIONS] {
        &self.junctions
    }

    /// An incident (#328): box `i` breaks at once, with sparks and, if `fire`, a small fire at its spark point. A box that is
    /// already broken is left alone (no events).
    pub fn blow_junction(&mut self, i: usize, fire: bool) -> Vec<RoomEvent> {
        let size = self.tuning.spark_fire_size;
        let b = &mut self.junctions[i];
        if !b.condition.functioning() {
            return Vec::new();
        }
        let to = (b.condition.tuning().broken_below - 1.0).max(0.0);
        let amount = (b.condition.value() - to).max(0.0);
        let mut ev: Vec<RoomEvent> = b.condition.damage(amount).map(|e| RoomEvent::Device { source: Source::Junction(i), event: e }).into_iter().collect();
        b.blown = true;
        b.was_working = false;
        ev.push(RoomEvent::Sparks(i));
        if fire {
            ev.push(RoomEvent::Fire { size, source: Source::Junction(i) });
        }
        ev
    }

    /// Whether box `i` gives its part of the ship power (#328): it works and at least one of its groups is switched on at its toggle.
    /// The room lights and the canister box ask this; the reactor's own screens and the airlock cycle do not.
    pub fn junction_passes(&self, i: usize) -> bool {
        self.junctions[i].condition.functioning() && Group::ALL.iter().any(|g| g.junction() == i && self.grid.breaker(*g))
    }

    /// The room panel's LIGHTS field (#313): switches the engine room's lamps off (`on` false) or on by hand. Refused (false,
    /// nothing changed) while JB-1 passes no power: the panel is dark then and the lamps are the grid's.
    pub fn set_engine_lamps(&mut self, on: bool) -> bool {
        if !self.junction_passes(0) {
            return false;
        }
        self.lamps_off = !on;
        true
    }

    /// The engine room's lamps were switched off by hand (`set_engine_lamps`).
    pub fn engine_lamps_off(&self) -> bool {
        self.lamps_off
    }

    /// Whether the box `g` hangs on passes power (a broken box cuts only its own groups).
    pub fn group_connected(&self, g: Group) -> bool {
        self.junctions[g.junction()].condition.functioning()
    }

    /// kW a group asks for: its breaker's request, 0 behind a broken box.
    fn request_of(&self, g: Group) -> f64 {
        if self.group_connected(g) { self.grid.request_of(g) } else { 0.0 }
    }

    /// The requests of all groups, a broken box's groups at 0.
    fn requests(&self) -> [f64; Group::ALL.len()] {
        std::array::from_fn(|i| self.request_of(Group::ALL[i]))
    }

    pub fn oxygen_generator(&self) -> &OxygenGenerator {
        &self.oxygen
    }

    pub fn oxygen_generator_mut(&mut self) -> &mut OxygenGenerator {
        &mut self.oxygen
    }

    /// The generator's air, m³ per second: `rate` at full life support power and condition, with
    /// the condition squared (`fire_core::generator_flow`). The power is the life support group's
    /// factor of the last step; nothing below `MIN_VOLTAGE`.
    pub fn oxygen_flow(&self, rate: f64) -> f64 {
        fire_core::oxygen::generator_flow(self.grid.factor(Group::LifeSupport), rate, self.oxygen.condition.fraction())
    }

    pub fn grid(&self) -> &Grid {
        &self.grid
    }

    pub fn grid_mut(&mut self) -> &mut Grid {
        &mut self.grid
    }

    pub fn battery(&self) -> &Battery {
        &self.battery
    }

    pub fn battery_mut(&mut self) -> &mut Battery {
        &mut self.battery
    }

    pub fn shield(&self) -> &Shield {
        &self.shield
    }

    /// A hit on the ship's shield (`Shield::absorb`): returns what passes to the hull.
    pub fn absorb_hit(&mut self, damage: f64) -> f64 {
        self.shield.absorb(damage)
    }

    pub fn weapons(&self) -> &Weapons {
        &self.weapons
    }

    /// The gun for the clearing hold (`Weapons::clear_jam`, `stop_clearing`).
    pub fn weapons_mut(&mut self) -> &mut Weapons {
        &mut self.weapons
    }

    /// A shot from the GN-01 screen (the FIRE button): true when the gun fired, false when refused
    /// (reloading, or not one shot's energy in the capacitor).
    pub fn fire_weapon(&mut self) -> bool {
        let fired = self.weapons.fire();
        if fired {
            if let Some(e) = self.encounter.as_mut() {
                let dmg = e.shot_damage();
                e.take_shot(dmg);
            }
        }
        fired
    }

    pub fn jump(&self) -> &JumpDrive {
        &self.jump
    }

    pub fn jump_mut(&mut self) -> &mut JumpDrive {
        &mut self.jump
    }

    /// The pilot's jump (`JumpDrive::jump`, r41): when it goes ACTIVE the running encounter ends
    /// Escaped. True when it jumped.
    pub fn jump_go(&mut self) -> bool {
        let jumped = self.jump.jump();
        if jumped {
            if let Some(e) = self.encounter.as_mut() {
                e.escape();
            }
        }
        jumped
    }

    /// The dev AMBUSH on (r41): a new encounter, unless one runs. True when it started.
    pub fn start_ambush(&mut self) -> bool {
        if self.encounter.as_ref().is_some_and(|e| e.outcome() == Outcome::None) {
            return false;
        }
        self.encounter = Some(Encounter::new(&self.enemy, &self.hits));
        true
    }

    /// The dev AMBUSH off (r41): the encounter is gone, whatever its state.
    pub fn stop_ambush(&mut self) {
        self.encounter = None;
    }

    /// The encounter, running or ended (None when there is none).
    pub fn encounter(&self) -> Option<&Encounter> {
        self.encounter.as_ref()
    }

    /// JB-1's voltage (the engine room's, where the engines hang): what the grid got over what it
    /// asked for, 0..1 (1 with no request). Below 1 the grid is short (`junction(0).undervolted()`).
    pub fn voltage(&self) -> f64 {
        self.junctions[0].voltage()
    }

    /// The crew's throttle (the engine's target), -100..100.
    pub fn engine_throttle(&self) -> f64 {
        self.engine.target()
    }

    /// Sets the engines' throttle, -100..100 (clamped). The force follows it over the next steps,
    /// and the Engines demand with the force. While wander is on, the next step moves the target on.
    pub fn set_engine_throttle(&mut self, pct: f64) {
        self.engine.set_target(pct);
    }

    pub fn engine(&self) -> &Engine {
        &self.engine
    }

    /// The thrust the engines give now, % (`Engine::thrust` at the junction box's voltage).
    pub fn engine_thrust(&self) -> f64 {
        self.engine.thrust(self.voltage())
    }

    /// kW the Engines group asks for at full force (the grid's start demand).
    pub fn engines_full_kw(&self) -> f64 {
        self.engines_full_kw
    }

    /// The pilot's requested effort of the last `drive_link::feed`, 0..1 (0 before the first).
    pub fn drive_effort(&self) -> f64 {
        self.drive_effort
    }

    pub(crate) fn set_drive_effort(&mut self, u: f64) {
        self.drive_effort = u.clamp(0.0, 1.0);
    }

    pub fn engine_wander(&self) -> bool {
        self.wander
    }

    /// The dev stand-in for a helm: while on, `step` moves the engines' target with a random walk.
    pub fn set_engine_wander(&mut self, on: bool) {
        self.wander = on;
    }

    /// The machines have power: the junction box works and the reactor delivers (output above 0).
    pub fn powered(&self) -> bool {
        self.junctions[0].condition.functioning() && self.reactor.output_kw() > 0.0
    }

    /// The coolant flow, 0..1: the pump's speed times `stream`. Off, it runs down; an empty tank
    /// or no power is no flow.
    pub fn flow(&self) -> f64 {
        self.pump.speed * self.stream()
    }

    /// The flow the pump would have at full speed, 0..1: its condition factor times the power
    /// factor, 0 with an empty tank.
    pub fn stream(&self) -> f64 {
        if self.pump.tank > 0.0 { self.pump.factor() * self.power_factor() } else { 0.0 }
    }

    /// The pump's power factor, 0..1 (Barotrauma `Pump.cs:152`, `powerFactor`). With the reactor
    /// delivering nothing (off, cold start, broken) the pump runs on its backup supply at 1.
    /// Otherwise it is the junction box's voltage of the last step, clamped to 0..1: a short grid
    /// slows the pump, and a broken box (which passes nothing) stops it.
    pub fn power_factor(&self) -> f64 {
        if self.reactor.output_kw() <= 0.0 { 1.0 } else { self.voltage().clamp(0.0, 1.0) }
    }

    /// Turns the aux reactor on or off. Off: the main grid carries every group and the boost is 0.
    pub fn set_aux(&mut self, on: bool) {
        self.aux = on;
        self.sync_aux();
    }

    pub fn aux_enabled(&self) -> bool {
        self.aux
    }

    /// Switches a group's aux switch. Life Support and Lights only; the Engines switch is ignored
    /// (Engines is always on the main reactor). Default on.
    pub fn set_aux_switch(&mut self, g: Group, on: bool) {
        if g != Group::Engines {
            self.aux_switch[g.index()] = on;
            self.sync_aux();
        }
    }

    /// The aux switch of a group (Life Support and Lights; Engines always reads on).
    pub fn aux_switch(&self, g: Group) -> bool {
        g == Group::Engines || self.aux_switch[g.index()]
    }

    fn aux_fed(&self, g: Group) -> bool {
        self.aux && g != Group::Engines && self.aux_switch[g.index()]
    }

    /// kW the main reactor gets from what the aux groups leave of the aux output (0 with aux off):
    /// `aux_output_kw` minus the demand of the aux groups that are switched on, at least 0.
    pub fn aux_boost_kw(&self) -> f64 {
        if !self.aux {
            return 0.0;
        }
        let used: f64 = Group::ALL.iter().filter(|&&g| self.aux_fed(g)).map(|&g| self.grid.group(g).demand_kw).sum();
        (self.tuning.aux_output_kw - used).max(0.0)
    }

    /// The load the main grid asks for, kW: with aux on, the Engines group only.
    pub fn main_load_kw(&self) -> f64 {
        if self.aux { self.request_of(Group::Engines) } else { self.requests().iter().sum() }
    }

    fn sync_aux(&mut self) {
        self.reactor.set_output_boost_kw(self.aux_boost_kw());
    }

    pub fn set_breaker(&mut self, g: Group, on: bool) {
        self.grid.set_breaker(g, on);
    }

    pub fn set_pump(&mut self, on: bool) {
        self.pump.set_on(on);
    }

    pub fn set_pump_mode(&mut self, mode: PumpMode) {
        self.pump.set_mode(mode);
    }

    /// The reactor's lamps for the load the grid asks for now (`Reactor::warnings`).
    pub fn warnings(&self) -> crate::reactor::Warnings {
        self.reactor.warnings(self.main_load_kw())
    }

    pub fn level(&self) -> AlarmLevel {
        self.level
    }

    /// Barotrauma's warm start (`Reactor.cs:613-624`, `PowerUpImmediately`): the power on, Auto on,
    /// then steps with Auto's speeds boosted by 100 (Barotrauma's `UpdateAutoTemp(100, …)`) until
    /// the reactor is settled: the heat inside its optimal band and the output within 2 %
    /// of the load, held for 5 s of sim time. Capped at 600 s. Barotrauma's first 5 s of a round
    /// (`Reactor.cs:253-258`) are the same rapid auto-heat, here made a start option.
    ///
    /// The coolant tank and the canisters' life are put back as they were: a warm start costs no
    /// supplies. The events of the warm-up are dropped (no fire or alarm reaches the game from it).
    /// The pump keeps its mode; a pump that is off does not settle. Returns the sim seconds taken;
    /// 0 with the reactor broken (it cannot be started, nothing runs).
    pub fn warm_start(&mut self) -> f64 {
        self.warm_start_events().0
    }

    /// `warm_start`, with the warm-up's events (for the tests).
    fn warm_start_events(&mut self) -> (f64, Vec<RoomEvent>) {
        let mut ev = Vec::new();
        if !self.set_power(true) {
            return (0.0, ev);
        }
        let tank = self.pump.tank;
        let lives = self.reactor.canister_lives();
        self.reactor.set_auto_boost(WARM_START_AUTO_BOOST);
        let hold_steps = (WARM_START_HOLD_S / WARM_START_DT).round() as usize;
        let cap_steps = (WARM_START_CAP_S / WARM_START_DT).round() as usize;
        let mut steps = 0;
        let mut held = 0;
        while steps < cap_steps {
            ev.extend(self.step(WARM_START_DT, Input::auto()));
            steps += 1;
            if self.settled() {
                held += 1;
                if held >= hold_steps {
                    break;
                }
            } else {
                held = 0;
            }
        }
        self.reactor.set_auto_boost(1.0);
        self.pump.tank = tank;
        self.reactor.set_canister_lives(&lives);
        (steps as f64 * WARM_START_DT, ev)
    }

    /// The heat inside its optimal band and the output within `WARM_START_TOLERANCE` of the
    /// load the grid asks for.
    pub fn settled(&self) -> bool {
        let load = self.main_load_kw();
        self.reactor.bands().heat_optimal.contains(self.reactor.heat())
            && (self.reactor.output_kw() - load).abs() <= WARM_START_TOLERANCE * load
    }

    /// Advances `dt` seconds. Returns the events of this step.
    pub fn step(&mut self, dt: f64, input: Input) -> Vec<RoomEvent> {
        let t = self.tuning;
        let mut ev = Vec::new();
        let mut input = input;
        let start_out = self.start_step(dt);
        match self.start.stage() {
            // The run-up is Auto's: the sliders are disabled.
            StartStage::RunUp => input.mode = Mode::Auto,
            // The orderly OFF: injection stops, the converter runs down, then the reactor is off.
            StartStage::ShutDown => input = Input::manual(0.0, 0.0),
            _ => {}
        }
        if start_out.power_off {
            self.reactor.set_power(false);
        }
        // The master off: the systems do not step their consumers and the grid gets nothing.
        let live = self.master_on();
        if std::mem::take(&mut self.ecool_pressed) {
            ev.push(RoomEvent::EmergencyCool);
        }
        // The emergency cooling runs for the whole step it is active at its start, then its timers run down.
        let cooling = self.ecool_left > 0.0;
        self.ecool_left = (self.ecool_left - dt).max(0.0);
        self.ecool_cd = (self.ecool_cd - dt).max(0.0);
        self.reactor.set_extra_cooling(if cooling { t.ecool_strength } else { 0.0 });

        self.reactor.set_mode(input.mode);
        if input.mode == Mode::Manual {
            self.reactor.set_targets(input.injection, input.converter);
        }
        self.pump.spin(dt, &t);
        let flow = self.flow();
        let stream = self.stream();
        self.reactor.set_coolant(flow);

        if self.wander {
            self.wander_step(dt);
        }
        // The voltage is the junction box's as the last step left it (Barotrauma's `prevVoltage`).
        if live {
            self.engine.step(dt, self.voltage());
        }
        self.grid.set_demand(Group::Engines, self.engine.demand_kw(self.engines_full_kw));
        // The shield asks its full demand while it is below max, the upkeep at max. Its regen runs on
        // the Shields factor of the last step (the same one-step lag as the engines' voltage).
        self.grid.set_demand(Group::Shields, self.shield_full_kw * self.shield.demand_share());
        if live {
            self.shield.step(dt, self.grid.factor(Group::Shields));
        }
        // The WEAPONS group asks for its recharge while the capacitor is not full: a full one asks for
        // nothing, so the grid's power goes to the other groups.
        self.grid.set_demand(Group::Weapons, self.weapons.tuning().recharge_kw * self.weapons.demand_share());
        // The jump drive steps at last step's power (the grid's factor, as the voltage above): a
        // drive armed this step has no power yet, so it is PAUSED for one step at most.
        if live {
            self.jump.step(dt, self.grid.factor(Group::JumpDrive));
        }
        self.grid.set_demand(Group::JumpDrive, self.jump.demand_kw(self.jump_full_kw));
        let load = self.main_load_kw();
        self.sync_aux();
        let charge_kw = self.charge_request(load);
        let reactor_ev = self.reactor.step(dt, load + charge_kw);
        // A broken or imploded core ends the run: the restart is the whole procedure again.
        if reactor_ev.iter().any(|e| matches!(e, ReactorEvent::Implosion | ReactorEvent::CoreEjected)) {
            self.start.emergency();
        }
        ev.extend(reactor_ev.iter().map(|e| RoomEvent::Reactor(*e)));
        ev.extend(self.blast_damage(&reactor_ev));
        self.pump.use_coolant(dt, stream, self.reactor.heat_input(), &t);
        self.pump.leak(dt, &t);

        // The enemy's turret (r41): each shot is an outside hit on the wall, the shield takes it first.
        let shot = match self.encounter.as_mut() {
            Some(e) => e.step(dt, &mut self.enemy_rng),
            None => None,
        };
        if let Some(hit) = shot {
            let section = self.encounter.as_ref().map_or(0, |e| e.last_section());
            ev.push(RoomEvent::EnemyShot { section });
            let mut rng = self.hit_rng.clone();
            ev.extend(self.outside_hit(hit, &mut rng));
            self.hit_rng = rng;
        }
        // The reactor's output goes through the boxes in proportion to what their groups ask for; a
        // broken box passes nothing (its groups ask for nothing, `requests`). `through` is what
        // gets past all of them.
        let reqs = self.requests();
        // With aux on the main load is the Engines group alone (`main_load_kw`), so the boxes' shares are too.
        let box_req: [f64; JUNCTIONS] = std::array::from_fn(|b| Group::ALL.iter().filter(|g| g.junction() == b).map(|g| if self.aux && *g != Group::Engines { 0.0 } else { self.grid.request_of(*g) }).sum());
        let live_req: f64 = (0..JUNCTIONS).filter(|&b| self.junctions[b].condition.functioning()).map(|b| box_req[b]).sum();
        let live_boxes = (0..JUNCTIONS).filter(|&b| self.junctions[b].condition.functioning()).count().max(1) as f64;
        let output = self.reactor.output_kw();
        let mut through = 0.0;
        for b in 0..JUNCTIONS {
            let share = if !self.junctions[b].condition.functioning() { 0.0 } else if live_req > 0.0 { box_req[b] / live_req } else { 1.0 / live_boxes };
            let (t_b, box_ev) = self.junctions[b].pass(dt, output, live_req, output * share, box_req[b], &t);
            through += t_b;
            ev.extend(box_ev);
        }
        // The battery sits behind the reactor: it gives what the main grid lacks, and takes the
        // surplus only when nothing was short (`load` is the main grid's request in both modes).
        let shortfall = (load - through).max(0.0);
        self.battery.clear_input();
        // With the master off the battery is cut off too: it neither gives nor takes.
        let supply = if live { through + self.battery.supply(shortfall, dt) } else { 0.0 };
        if self.aux {
            // The main grid: the Engines group only. The aux reactor: the aux groups that are switched on.
            // Only Life Support and Lights can go to the aux side; every other group stays on the main grid.
            let aux_side = |g: Group| matches!(g, Group::LifeSupport | Group::Lights);
            let main: [f64; Group::ALL.len()] = std::array::from_fn(|i| if aux_side(Group::ALL[i]) { 0.0 } else { reqs[i] });
            let main_write: [bool; Group::ALL.len()] = std::array::from_fn(|i| !aux_side(Group::ALL[i]));
            let left = self.grid.distribute_with(supply, main, main_write);
            if shortfall <= 0.0 {
                self.battery.absorb(left, dt);
            }
            let mut aux = [0.0; Group::ALL.len()];
            for g in [Group::LifeSupport, Group::Lights] {
                if self.aux_fed(g) && self.group_connected(g) {
                    aux[g.index()] = self.grid.group(g).demand_kw;
                }
            }
            let aux_write: [bool; Group::ALL.len()] = std::array::from_fn(|i| aux_side(Group::ALL[i]));
            let aux_supply = if live { self.tuning.aux_output_kw } else { 0.0 };
            self.grid.distribute_with(aux_supply, aux, aux_write);
        } else {
            let left = self.grid.distribute_with(supply, reqs, [true; Group::ALL.len()]);
            if shortfall <= 0.0 {
                self.battery.absorb(left, dt);
            }
        }

        // The capacitor takes the share of its demand the grid delivered this step (`factor`).
        if live {
            self.weapons.step(dt, self.grid.factor(Group::Weapons));
        }

        let excess = self.reactor.heat() - self.reactor.bands().heat_optimal.hi;
        if self.wears && let Some(e) = self.pump.wear(dt, self.pump.on() && self.reactor.power_on(), excess, &t) {
            ev.push(RoomEvent::Device { source: Source::Pump, event: e });
        }
        let running = self.grid.factor(Group::LifeSupport) >= fire_core::oxygen::MIN_VOLTAGE;
        if self.wears && let Some(e) = self.oxygen.wear(dt, running) {
            ev.push(RoomEvent::Device { source: Source::OxygenGenerator, event: e });
        }

        self.level = self.compute_level();
        self.history.push_sample(dt, self.reactor.output_kw(), load, self.reactor.heat());
        ev
    }

    /// The ship's master: live once the reactor's stand is awake (`ReactorStart::awake`, from Boot on). Off, the grid
    /// delivers nothing and the battery is cut off; the screens show OFF.
    pub fn master_on(&self) -> bool {
        self.start.awake()
    }

    /// The reactor's start-up stand (#319): the stage and the trap.
    pub fn start(&self) -> &ReactorStart {
        &self.start
    }

    /// New start-up values; the stage and the trap's charge stay.
    pub fn set_startup(&mut self, t: crate::startup::StartupTuning) {
        self.start.set_tuning(t);
    }

    pub fn stand(&self) -> &Stand {
        &self.stand
    }

    /// The host shows the stand's toggles and lever each tick.
    pub fn set_stand(&mut self, stand: Stand) {
        self.stand = stand;
    }

    /// What PRIME needs now: the best canister's fill and the battery's charge.
    pub fn supplies(&self) -> Supplies {
        let fill = self.reactor.canister_lives().into_iter().filter(|l| l.is_finite()).fold(0.0, f64::max);
        Supplies { fill, battery_kwmin: self.battery.charge_kwmin() }
    }

    /// May the START lever go to `detent` now (the kit's refusal is the negation).
    pub fn lever_allows(&self, detent: u8) -> bool {
        self.start.allows(detent, &self.stand, &self.supplies())
    }

    /// Fraction of the battery's capacity PRIME needs (the BOOT screen's BATTERY row).
    pub fn prime_need_fraction(&self) -> f64 {
        self.start.prime_need_kwmin() / self.battery.tuning().capacity_kwmin.max(1e-9)
    }

    /// kW the reactor makes on top of the demand to charge the battery (#319): only while it runs (stage Running, so never in
    /// PRIME or before the run-up has met the demand), never over its maximum output, never over the battery's capacity.
    /// The battery's recharge setting and `max_recharge_kw` set it; 0 with the setting at 0.
    pub fn charge_request(&self, load_kw: f64) -> f64 {
        if self.start.stage() != StartStage::Running || !self.reactor.power_on() || self.battery.fraction() >= 1.0 {
            return 0.0;
        }
        let want = self.battery.recharge() * self.battery.tuning().max_recharge_kw;
        let room = (self.reactor.tuning().max_output_kw + self.aux_boost_kw() - load_kw).max(0.0);
        let kw = want.min(room);
        if kw.is_finite() { kw.max(0.0) } else { 0.0 }
    }

    /// The reactor's output has reached what the grid asks, with the chamber heat in its optimal band (else the output falls
    /// back as soon as the run-up's faster Auto ends) (RUN-UP is over).
    fn output_reached(&self) -> bool {
        self.reactor.power_on() && self.reactor.output_kw() >= self.main_load_kw() - OUTPUT_SLACK_KW && self.reactor.bands().heat_optimal.contains(self.reactor.heat())
    }

    /// One step of the stand's stage machine; ignition, the trap's draw and the shutdown's end act on the reactor and the battery.
    fn start_step(&mut self, dt: f64) -> crate::startup::StartOut {
        let before = self.start.stage();
        let sup = self.supplies();
        self.reach_held = if self.output_reached() { self.reach_held + dt } else { 0.0 };
        let reached = self.reach_held >= RUN_UP_HOLD_S;
        let out = self.start.step(dt, &self.stand, &sup, reached);
        self.battery.draw_kwmin(out.draw_kwmin);
        if out.ignite {
            if self.reactor.set_power(true) {
                self.reactor.set_auto_boost(self.start.run_up_boost());
            } else {
                self.start.fail();
            }
        }
        if before == StartStage::RunUp && self.start.stage() != StartStage::RunUp {
            self.reactor.set_auto_boost(1.0);
        }
        out
    }

    /// The dev menu's "make it critical" (#325): `Reactor::make_critical`. The glue sets its manual input to match.
    pub fn make_critical(&mut self, timer: f64) -> bool {
        self.reactor.make_critical(timer)
    }

    /// The dev menu's cold start: the reactor off and dark, the stand off, the trap empty. The breakers stay as they are.
    pub fn cold_reactor(&mut self) {
        self.start.go_cold();
        self.stand = Stand::cold();
        self.reactor.set_power(false);
    }

    /// The warm start: running, toggles on and the lever at RUN.
    pub fn warm_reactor(&mut self) {
        self.start.go_warm();
        self.stand = Stand::warm();
    }

    /// Implodes the core now (`Reactor::force_implosion`), with the room's blast damage. The harness's
    /// forced implosion; the events are those of an implosion in `step`.
    pub fn implode_now(&mut self) -> Vec<RoomEvent> {
        let reactor_ev = self.reactor.force_implosion();
        let mut ev: Vec<RoomEvent> = reactor_ev.iter().map(|e| RoomEvent::Reactor(*e)).collect();
        ev.extend(self.blast_damage(&reactor_ev));
        ev
    }

    /// The physical SCRAM (#316): `Reactor::scram` (the chamber is vented, a share of the fill is lost). Returns the fill
    /// lost, None when the core is out already.
    pub fn scram(&mut self) -> Option<f64> {
        let lost = self.reactor.scram();
        if lost.is_some() {
            self.start.emergency();
        }
        lost
    }

    /// Throws the core out (`Reactor::eject`, PULSAR's core eject). The events are the reactor's:
    /// `CoreEjected` alone, or none when the core is out already. No blast: an ejected core cannot implode.
    pub fn eject_core(&mut self) -> Vec<RoomEvent> {
        let events: Vec<RoomEvent> = self.reactor.eject().into_iter().map(RoomEvent::Reactor).collect();
        if !events.is_empty() {
            self.start.emergency();
        }
        events
    }

    /// A blast in the reactor's events takes `device_damage` from the pump and the junction box:
    /// every device in the room is in range. Returns their device events.
    fn blast_damage(&mut self, reactor_ev: &[ReactorEvent]) -> Vec<RoomEvent> {
        let Some(blast) = reactor_ev.iter().find_map(|e| match e {
            ReactorEvent::Blast(b) => Some(*b),
            _ => None,
        }) else {
            return Vec::new();
        };
        // The blast tears the walls near the reactor open (Barotrauma's explosions damage the walls):
        // the same falloff as a hit, over the blast's range.
        self.hull.hit(REACTOR_AT, self.hull_t.blast_breach_damage, blast.range_m);
        let mut ev = Vec::new();
        if let Some(e) = self.pump.condition.damage(blast.device_damage) {
            ev.push(RoomEvent::Device { source: Source::Pump, event: e });
        }
        // The blast is in the engine room: it reaches JB-1 only.
        if let Some(e) = self.junctions[0].condition.damage(blast.device_damage) {
            ev.push(RoomEvent::Device { source: Source::Junction(0), event: e });
        }
        if let Some(e) = self.oxygen.condition.damage(blast.device_damage) {
            ev.push(RoomEvent::Device { source: Source::OxygenGenerator, event: e });
        }
        ev
    }

    pub fn trigger(&mut self, fault: Fault) -> Vec<RoomEvent> {
        match fault {
            Fault::PumpBreak => {
                let to = (self.pump.condition.tuning().broken_below - 1.0).max(0.0);
                let amount = (self.pump.condition.value() - to).max(0.0);
                self.pump.condition.damage(amount).map(|e| RoomEvent::Device { source: Source::Pump, event: e }).into_iter().collect()
            }
            Fault::OxygenGeneratorBreak => {
                let to = (self.oxygen.condition.tuning().broken_below - 1.0).max(0.0);
                let amount = (self.oxygen.condition.value() - to).max(0.0);
                self.oxygen.condition.damage(amount).map(|e| RoomEvent::Device { source: Source::OxygenGenerator, event: e }).into_iter().collect()
            }
            Fault::LoadDrop => {
                self.grid.set_breaker(Group::Engines, false);
                self.grid.set_breaker(Group::Lights, false);
                Vec::new()
            }
            Fault::Surge => {
                let amount = self.tuning.surge_damage;
                self.junctions[0].condition.damage(amount).map(|e| RoomEvent::Device { source: Source::Junction(0), event: e }).into_iter().collect()
            }
            Fault::HullBreach => {
                let i = self.hull.nearest(REACTOR_AT);
                self.hull.set(i, self.hull_t.blast_breach_damage);
                Vec::new()
            }
            Fault::HitLight | Fault::HitHeavy => {
                let preset = if fault == Fault::HitLight { self.hits.light } else { self.hits.heavy };
                // The point comes from a clone of the rng, so the room's own rng is kept as it is.
                let mut rng = self.hit_rng.clone();
                let at = Hull::wall_point(rng.unit());
                let ev = self.outside_hit(preset.at(at), &mut rng);
                self.hit_rng = rng;
                ev
            }
        }
    }

    /// One step of the wander: a new target every `wander_every_s`, in [wander_min, 1] of full
    /// throttle. The engine's force follows the target on its own.
    fn wander_step(&mut self, dt: f64) {
        let t = self.helm_t;
        let lo = t.wander_min.clamp(0.0, 1.0);
        self.wander_left -= dt;
        if self.wander_left <= 0.0 {
            self.wander_target = lo + self.wander_rng.unit() * (1.0 - lo);
            self.wander_left = t.wander_every_s;
            self.engine.set_target(100.0 * self.wander_target);
        }
    }

    fn compute_level(&self) -> AlarmLevel {
        if self.reactor.alarm(AlarmKind::HeatCritical) {
            AlarmLevel::Danger
        } else if self.reactor.alarm(AlarmKind::HeatHigh)
            || self.reactor.condition().needs_repair()
            || self.pump.condition.needs_repair()
            || self.junctions.iter().any(|j| j.condition.needs_repair())
            || self.oxygen.condition.needs_repair()
            || !self.hull.intact()
        {
            AlarmLevel::Warn
        } else {
            AlarmLevel::None
        }
    }
}
