//! #363 Automated gameplay observations (strictly read-only & opt-in).
//!
//! Records compact tick timelines, monotonic action/transition events, presentation first-cue
//! timestamps (kept separate from simulation ticks), pure per-run summaries, paired condition
//! comparisons, and machine-readable JSON + Markdown table artifacts.
//!
//! ## Read-only & zero-cost opt-in contract
//! - Never modifies simulation order, random draws, or game state.
//! - Systems run in `FixedUpdate` / `Fx::Effects` (after `Fx::Input`, `Fx::Drive`, `Fx::Ship`,
//!   `Fx::Walker`, `Fx::Cargo`) and are gated on `resource_exists::<LivingShipTrial>`.
//! - When `ObservationRecorder::enabled == false`, every system returns immediately with zero
//!   per-frame allocations.
//! - No fun score and no balance/feel pass-fail gates: reports facts, spreads, paired deltas,
//!   unknowns (`None` / `"unknown"` / `null`), unresolved windows, and impossible comparisons.
//!
//! ## Plugging in another scenario (without touching `home_run` or `#349`)
//! This module has zero coupling to `home_run` or `#349`. Any scenario can observe a run in
//! either of two ways:
//!
//! 1. **Pure Rust / headless feed** (no `LivingShipTrial` required):
//!    ```ignore
//!    use exo_app::living_ship::observe::{
//!        compare_conditions, write_artifacts, ObservedEvent, PresentationCuesSnapshot,
//!        RunSummary, RunTrace, TickSample,
//!    };
//!
//!    let mut trace = RunTrace::new(1, "baseline", "fire", 0x3581, "point", "scripted_controls", 0, 0.0, 0);
//!    trace.push_sample(sample);
//!    trace.record_event(event);
//!    trace.update_presentation_snapshot(PresentationCuesSnapshot { ..Default::default() });
//!    let summary = RunSummary::from_trace(&trace);
//!    let report = compare_conditions("baseline", &[summary]);
//!    let _ = write_artifacts(out_dir, &report);
//!    ```
//!
//! 2. **Live Bevy `ObservationRecorder` resource** (with `LivingShipTrial`):
//!    Enable with `world.resource_mut::<ObservationRecorder>().enable("my_condition");` before
//!    the run starts, optionally change labels between resets via `set_label("candidate")`, and
//!    call `build_report("baseline")` or `write_report(out_dir, "baseline")` when finished.

use crate::dev_area::hull::ShipAir as EngineAir;
use crate::dev_area::fire::{FireGrid, FireModel, EXTINGUISH};
use crate::dev_area::ship::ReactorSim;
use crate::health::HealthState;
use crate::items::{Items, LOCAL};
use crate::living_ship::contract::{
    ActionCue, ActionCueKind, DoorObserved, FireCueState, LivingShipReset, LivingShipTrial,
    PresentationCues, PumpControlState, RunIdentity,
};
use bevy::prelude::*;
use reactor_core::engine_room::PumpMode;
use serde_json::{json, Map, Value};
use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};

/// Output filename for the machine-readable JSON observation report.
pub const OBSERVATIONS_JSON_FILE: &str = "living_ship_observations.json";
/// Output filename for the human-readable Markdown observation summary.
pub const OBSERVATIONS_MD_FILE: &str = "living_ship_observations.md";

/// Pure Rust snapshot of presentation-side first-cue timestamps.
///
/// All ticks are relative to the run's `origin_tick`. Wall-clock timestamps (`wall_s`) are
/// stored separately from simulation ticks (`tick` / `sim_s`). `None` strictly means unknown /
/// not yet presented — never substitute `0`.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct PresentationCuesSnapshot {
    pub first_fire_visual_tick: Option<u64>,
    pub first_fire_visual_wall_s: Option<f64>,
    pub first_fire_audio_tick: Option<u64>,
    pub first_fire_audio_wall_s: Option<f64>,
    pub first_spray_visual_tick: Option<u64>,
    pub first_pump_lever_visual_tick: Option<u64>,
    pub first_pump_audio_tick: Option<u64>,
    pub first_recovery_visual_tick: Option<u64>,
}

impl PresentationCuesSnapshot {
    /// Captures presentation cues if and only if `cues.run_id == run_id`.
    /// Ticks strictly earlier than `origin_tick` are treated as stale and discarded (`None`).
    pub fn from_contract(run_id: u64, origin_tick: u64, cues: &PresentationCues) -> Option<Self> {
        if cues.run_id != run_id {
            return None;
        }
        let rel = |t: Option<u64>| t.and_then(|v| v.checked_sub(origin_tick));
        Some(Self {
            first_fire_visual_tick: rel(cues.first_fire_visual_tick),
            first_fire_visual_wall_s: finite_opt(cues.first_fire_visual_wall_s),
            first_fire_audio_tick: rel(cues.first_fire_audio_tick),
            first_fire_audio_wall_s: finite_opt(cues.first_fire_audio_wall_s),
            first_spray_visual_tick: rel(cues.first_spray_visual_tick),
            first_pump_lever_visual_tick: rel(cues.first_pump_lever_visual_tick),
            first_pump_audio_tick: rel(cues.first_pump_audio_tick),
            first_recovery_visual_tick: rel(cues.first_recovery_visual_tick),
        })
    }

    /// Merges newly reported presentation cues without overwriting previously observed ones.
    pub fn merge_first(&mut self, incoming: &PresentationCuesSnapshot) {
        if self.first_fire_visual_tick.is_none() {
            self.first_fire_visual_tick = incoming.first_fire_visual_tick;
        }
        if self.first_fire_visual_wall_s.is_none() {
            self.first_fire_visual_wall_s = incoming.first_fire_visual_wall_s;
        }
        if self.first_fire_audio_tick.is_none() {
            self.first_fire_audio_tick = incoming.first_fire_audio_tick;
        }
        if self.first_fire_audio_wall_s.is_none() {
            self.first_fire_audio_wall_s = incoming.first_fire_audio_wall_s;
        }
        if self.first_spray_visual_tick.is_none() {
            self.first_spray_visual_tick = incoming.first_spray_visual_tick;
        }
        if self.first_pump_lever_visual_tick.is_none() {
            self.first_pump_lever_visual_tick = incoming.first_pump_lever_visual_tick;
        }
        if self.first_pump_audio_tick.is_none() {
            self.first_pump_audio_tick = incoming.first_pump_audio_tick;
        }
        if self.first_recovery_visual_tick.is_none() {
            self.first_recovery_visual_tick = incoming.first_recovery_visual_tick;
        }
    }

    pub fn to_json(&self) -> Value {
        json!({
            "first_fire_visual_tick": self.first_fire_visual_tick,
            "first_fire_visual_wall_s": opt_f64_json(self.first_fire_visual_wall_s),
            "first_fire_audio_tick": self.first_fire_audio_tick,
            "first_fire_audio_wall_s": opt_f64_json(self.first_fire_audio_wall_s),
            "first_spray_visual_tick": self.first_spray_visual_tick,
            "first_pump_lever_visual_tick": self.first_pump_lever_visual_tick,
            "first_pump_audio_tick": self.first_pump_audio_tick,
            "first_recovery_visual_tick": self.first_recovery_visual_tick,
        })
    }

    pub fn from_json(v: &Value) -> Result<Self, String> {
        let obj = as_obj(v, "presentation")?;
        Ok(Self {
            first_fire_visual_tick: opt_u64(obj, "first_fire_visual_tick")?,
            first_fire_visual_wall_s: opt_f64(obj, "first_fire_visual_wall_s")?,
            first_fire_audio_tick: opt_u64(obj, "first_fire_audio_tick")?,
            first_fire_audio_wall_s: opt_f64(obj, "first_fire_audio_wall_s")?,
            first_spray_visual_tick: opt_u64(obj, "first_spray_visual_tick")?,
            first_pump_lever_visual_tick: opt_u64(obj, "first_pump_lever_visual_tick")?,
            first_pump_audio_tick: opt_u64(obj, "first_pump_audio_tick")?,
            first_recovery_visual_tick: opt_u64(obj, "first_recovery_visual_tick")?,
        })
    }
}

/// Compact per-tick snapshot relative to `RunIdentity::origin_tick` / `origin_sim_s`.
#[derive(Clone, Debug, PartialEq)]
pub struct TickSample {
    pub tick: u64,
    pub sim_s: f64,
    pub selected_pump_mode: String,
    pub measured_flow: f64,
    pub pump_speed: f64,
    pub tank_pct: f64,
    pub pump_condition: f64,
    pub reactor_condition: f64,
    pub junction_condition: f64,
    pub pump_stalled: bool,
    pub fire_model: String,
    pub active_fire_count: u32,
    pub fire_extent: f64,
    pub room_oxygen: f64,
    /// `None` if no extinguisher is currently held (or its charge is unknown); never `0.0` when unknown.
    pub extinguisher_charge_pct: Option<f64>,
    pub spray_active: bool,
    pub spray_hitting_fire: bool,
    pub spray_dry: bool,
    pub player_health_pct: f64,
    /// Accumulated burn affliction severity (`health_core::Health::strength("burn")`).
    pub player_burn: f64,
    pub door_openness: f64,
}

impl TickSample {
    pub fn to_json(&self) -> Value {
        json!({
            "tick": self.tick,
            "sim_s": f64_json(self.sim_s),
            "selected_pump_mode": self.selected_pump_mode,
            "measured_flow": f64_json(self.measured_flow),
            "pump_speed": f64_json(self.pump_speed),
            "tank_pct": f64_json(self.tank_pct),
            "pump_condition": f64_json(self.pump_condition),
            "reactor_condition": f64_json(self.reactor_condition),
            "junction_condition": f64_json(self.junction_condition),
            "pump_stalled": self.pump_stalled,
            "fire_model": self.fire_model,
            "active_fire_count": self.active_fire_count,
            "fire_extent": f64_json(self.fire_extent),
            "room_oxygen": f64_json(self.room_oxygen),
            "extinguisher_charge_pct": opt_f64_json(self.extinguisher_charge_pct),
            "spray_active": self.spray_active,
            "spray_hitting_fire": self.spray_hitting_fire,
            "spray_dry": self.spray_dry,
            "player_health_pct": f64_json(self.player_health_pct),
            "player_burn": f64_json(self.player_burn),
            "door_openness": f64_json(self.door_openness),
        })
    }

    pub fn from_json(v: &Value) -> Result<Self, String> {
        let obj = as_obj(v, "sample")?;
        Ok(Self {
            tick: req_u64(obj, "tick")?,
            sim_s: req_f64(obj, "sim_s")?,
            selected_pump_mode: req_str(obj, "selected_pump_mode")?,
            measured_flow: req_f64(obj, "measured_flow")?,
            pump_speed: req_f64(obj, "pump_speed")?,
            tank_pct: req_f64(obj, "tank_pct")?,
            pump_condition: req_f64(obj, "pump_condition")?,
            reactor_condition: req_f64(obj, "reactor_condition")?,
            junction_condition: req_f64(obj, "junction_condition")?,
            pump_stalled: req_bool(obj, "pump_stalled")?,
            fire_model: req_str(obj, "fire_model")?,
            active_fire_count: req_u64(obj, "active_fire_count")? as u32,
            fire_extent: req_f64(obj, "fire_extent")?,
            room_oxygen: req_f64(obj, "room_oxygen")?,
            extinguisher_charge_pct: opt_f64(obj, "extinguisher_charge_pct")?,
            spray_active: req_bool(obj, "spray_active")?,
            spray_hitting_fire: req_bool(obj, "spray_hitting_fire")?,
            spray_dry: req_bool(obj, "spray_dry")?,
            player_health_pct: req_f64(obj, "player_health_pct")?,
            player_burn: req_f64(obj, "player_burn")?,
            door_openness: req_f64(obj, "door_openness")?,
        })
    }
}

/// Monotonic, deduplicated transition event logged from `ActionCue` (or a direct scenario feed).
#[derive(Clone, Debug, PartialEq)]
pub struct ObservedEvent {
    pub run_id: u64,
    /// Relative to `RunIdentity::origin_tick`.
    pub tick: u64,
    /// Relative to `RunIdentity::origin_sim_s`.
    pub sim_s: f64,
    pub kind: String,
    pub category: String,
    pub accepted: bool,
    pub world_pos: Option<[f64; 3]>,
}

impl ObservedEvent {
    /// Converts a contract `ActionCue` if it belongs to `run_id` and is at or after `origin_tick`.
    pub fn from_action_cue(run_id: u64, origin_tick: u64, origin_sim_s: f64, cue: &ActionCue) -> Option<Self> {
        if cue.run_id != run_id {
            return None;
        }
        let rel_tick = cue.tick.checked_sub(origin_tick)?;
        let rel_sim_s = (cue.sim_s - origin_sim_s).max(0.0);
        let (category, kind) = action_cue_key(cue.kind);
        let world_pos = cue
            .world_pos
            .filter(|p| p.is_finite())
            .map(|p| [p.x, p.y, p.z]);
        Some(Self {
            run_id,
            tick: rel_tick,
            sim_s: if rel_sim_s.is_finite() { rel_sim_s } else { 0.0 },
            kind,
            category: category.to_string(),
            accepted: cue.accepted,
            world_pos,
        })
    }

    pub fn to_json(&self) -> Value {
        let pos = self.world_pos.map(|[x, y, z]| json!([f64_json(x), f64_json(y), f64_json(z)]));
        json!({
            "run_id": self.run_id,
            "tick": self.tick,
            "sim_s": f64_json(self.sim_s),
            "kind": self.kind,
            "category": self.category,
            "accepted": self.accepted,
            "world_pos": pos.unwrap_or(Value::Null),
        })
    }

    pub fn from_json(v: &Value) -> Result<Self, String> {
        let obj = as_obj(v, "event")?;
        let world_pos = match obj.get("world_pos") {
            None | Some(Value::Null) => None,
            Some(Value::Array(arr)) if arr.len() == 3 => Some([
                val_f64(&arr[0], "world_pos[0]")?,
                val_f64(&arr[1], "world_pos[1]")?,
                val_f64(&arr[2], "world_pos[2]")?,
            ]),
            Some(_) => return Err("event.world_pos must be null or [x, y, z]".into()),
        };
        Ok(Self {
            run_id: req_u64(obj, "run_id")?,
            tick: req_u64(obj, "tick")?,
            sim_s: req_f64(obj, "sim_s")?,
            kind: req_str(obj, "kind")?,
            category: req_str(obj, "category")?,
            accepted: req_bool(obj, "accepted")?,
            world_pos,
        })
    }
}

/// Canonical `(category, kind)` encoding for `ActionCueKind` used in deduplication and summaries.
pub fn action_cue_key(kind: ActionCueKind) -> (&'static str, String) {
    match kind {
        ActionCueKind::LeverDetent { from, to } => ("lever", format!("lever_detent:{from}->{to}")),
        ActionCueKind::LeverRefused { attempted } => ("lever", format!("lever_refused:{attempted}")),
        ActionCueKind::ToggleFlipped { on } => ("toggle", format!("toggle_flipped:{on}")),
        ActionCueKind::GuardMoved { open } => ("guard", format!("guard_moved:{open}")),
        ActionCueKind::ButtonPressed => ("button", "button_pressed".to_string()),
        ActionCueKind::ButtonBlockedByGuard => ("button", "button_blocked_by_guard".to_string()),
        ActionCueKind::SlotInserted => ("slot", "slot_inserted".to_string()),
        ActionCueKind::SlotRemoved => ("slot", "slot_removed".to_string()),
        ActionCueKind::SlotRefused => ("slot", "slot_refused".to_string()),
        ActionCueKind::SprayStarted => ("spray", "spray_started".to_string()),
        ActionCueKind::SprayStopped => ("spray", "spray_stopped".to_string()),
        ActionCueKind::SprayDryClick => ("spray", "spray_dry_click".to_string()),
        ActionCueKind::SprayHitFire => ("spray", "spray_hit_fire".to_string()),
        ActionCueKind::FireIgnited => ("fire", "fire_ignited".to_string()),
        ActionCueKind::FireExtinguished => ("fire", "fire_extinguished".to_string()),
        ActionCueKind::DoorMoved { open } => ("door", format!("door_moved:{open}")),
    }
}

/// Full observed timeline for one isolated `run_id`.
#[derive(Clone, Debug)]
pub struct RunTrace {
    pub run_id: u64,
    pub label: String,
    pub mode: String,
    pub seed: u64,
    pub fire_model: String,
    pub input_source: String,
    pub origin_tick: u64,
    pub origin_sim_s: f64,
    pub retries: u32,
    pub samples: Vec<TickSample>,
    pub events: Vec<ObservedEvent>,
    pub presentation: PresentationCuesSnapshot,
    seen_event_keys: BTreeSet<(u64, u64, String)>,
}

impl PartialEq for RunTrace {
    fn eq(&self, other: &Self) -> bool {
        self.run_id == other.run_id
            && self.label == other.label
            && self.mode == other.mode
            && self.seed == other.seed
            && self.fire_model == other.fire_model
            && self.input_source == other.input_source
            && self.origin_tick == other.origin_tick
            && self.origin_sim_s == other.origin_sim_s
            && self.retries == other.retries
            && self.samples == other.samples
            && self.events == other.events
            && self.presentation == other.presentation
    }
}

impl RunTrace {
    #[allow(clippy::too_many_arguments)]
    pub fn new(
        run_id: u64,
        label: impl Into<String>,
        mode: impl Into<String>,
        seed: u64,
        fire_model: impl Into<String>,
        input_source: impl Into<String>,
        origin_tick: u64,
        origin_sim_s: f64,
        retries: u32,
    ) -> Self {
        Self {
            run_id,
            label: label.into(),
            mode: mode.into(),
            seed,
            fire_model: fire_model.into(),
            input_source: input_source.into(),
            origin_tick,
            origin_sim_s,
            retries,
            samples: Vec::new(),
            events: Vec::new(),
            presentation: PresentationCuesSnapshot::default(),
            seen_event_keys: BTreeSet::new(),
        }
    }

    pub fn from_identity(
        run: &RunIdentity,
        label: impl Into<String>,
        fire_model: &str,
        retries: u32,
    ) -> Self {
        Self::new(
            run.run_id,
            label,
            run.mode.as_str(),
            run.seed,
            fire_model,
            run.input_source.as_str(),
            run.origin_tick,
            run.origin_sim_s,
            retries,
        )
    }

    /// Appends a tick sample, keeping `samples` monotonically non-decreasing in `tick`.
    /// Duplicate samples for the exact same `tick` replace the previous snapshot.
    pub fn push_sample(&mut self, sample: TickSample) {
        if let Some(last) = self.samples.last_mut() {
            if sample.tick == last.tick {
                *last = sample;
                return;
            }
            if sample.tick < last.tick {
                let idx = self.samples.partition_point(|s| s.tick < sample.tick);
                if idx < self.samples.len() && self.samples[idx].tick == sample.tick {
                    self.samples[idx] = sample;
                } else {
                    self.samples.insert(idx, sample);
                }
                return;
            }
        }
        self.samples.push(sample);
    }

    /// Records an event if it belongs to this `run_id` and its `(run_id, tick, kind)` key has not
    /// already been recorded. Keeps `events` monotonically non-decreasing by `tick`.
    pub fn record_event(&mut self, event: ObservedEvent) -> bool {
        if event.run_id != self.run_id {
            return false;
        }
        let key = (event.run_id, event.tick, event.kind.clone());
        if !self.seen_event_keys.insert(key) {
            return false;
        }
        let idx = self.events.partition_point(|e| e.tick <= event.tick);
        self.events.insert(idx, event);
        true
    }

    /// Converts and records a contract `ActionCue`, rejecting wrong `run_id`, pre-origin ticks,
    /// and duplicate `(run_id, tick, kind)` entries.
    pub fn record_action_cue(&mut self, cue: &ActionCue) -> bool {
        let Some(event) = ObservedEvent::from_action_cue(self.run_id, self.origin_tick, self.origin_sim_s, cue) else {
            return false;
        };
        self.record_event(event)
    }

    /// Updates presentation first-cue timestamps from contract `PresentationCues` when `run_id` matches.
    pub fn update_presentation(&mut self, cues: &PresentationCues) {
        if let Some(snap) = PresentationCuesSnapshot::from_contract(self.run_id, self.origin_tick, cues) {
            self.presentation.merge_first(&snap);
        }
    }

    /// Updates presentation first-cue timestamps directly from a pure Rust snapshot.
    pub fn update_presentation_snapshot(&mut self, snapshot: &PresentationCuesSnapshot) {
        self.presentation.merge_first(snapshot);
    }

    /// Looks up the simulation time (seconds relative to `origin_sim_s`) for a given relative tick.
    pub fn sim_s_at_tick(&self, tick: u64) -> Option<f64> {
        if let Ok(idx) = self.samples.binary_search_by_key(&tick, |s| s.tick) {
            return finite_opt(Some(self.samples[idx].sim_s));
        }
        if let Some(ev) = self.events.iter().find(|e| e.tick == tick) {
            return finite_opt(Some(ev.sim_s));
        }
        None
    }

    pub fn to_json(&self) -> Value {
        json!({
            "run_id": self.run_id,
            "label": self.label,
            "mode": self.mode,
            "seed": self.seed,
            "fire_model": self.fire_model,
            "input_source": self.input_source,
            "origin_tick": self.origin_tick,
            "origin_sim_s": f64_json(self.origin_sim_s),
            "retries": self.retries,
            "presentation": self.presentation.to_json(),
            "samples": self.samples.iter().map(TickSample::to_json).collect::<Vec<_>>(),
            "events": self.events.iter().map(ObservedEvent::to_json).collect::<Vec<_>>(),
        })
    }

    pub fn from_json(v: &Value) -> Result<Self, String> {
        let obj = as_obj(v, "trace")?;
        let mut trace = Self::new(
            req_u64(obj, "run_id")?,
            req_str(obj, "label")?,
            req_str(obj, "mode")?,
            req_u64(obj, "seed")?,
            req_str(obj, "fire_model")?,
            req_str(obj, "input_source")?,
            req_u64(obj, "origin_tick")?,
            req_f64(obj, "origin_sim_s")?,
            req_u64(obj, "retries")? as u32,
        );
        if let Some(p) = obj.get("presentation") {
            trace.presentation = PresentationCuesSnapshot::from_json(p)?;
        }
        if let Some(Value::Array(arr)) = obj.get("samples") {
            for s in arr {
                trace.push_sample(TickSample::from_json(s)?);
            }
        }
        if let Some(Value::Array(arr)) = obj.get("events") {
            for e in arr {
                trace.record_event(ObservedEvent::from_json(e)?);
            }
        }
        Ok(trace)
    }
}

/// Pure factual summary of a single `RunTrace`.
///
/// Missing/unreported values stay `None` (never `0.0`). Unresolved fires report
/// `suppression_time_s: None`, `resolved: false`, and an explicit `unresolved_reason`.
#[derive(Clone, Debug, PartialEq)]
pub struct RunSummary {
    pub run_id: u64,
    pub label: String,
    pub mode: String,
    pub seed: u64,
    pub fire_model: String,
    pub input_source: String,
    pub observed_duration_s: f64,
    pub ignition_tick: Option<u64>,
    pub first_fire_visual_tick: Option<u64>,
    pub first_fire_visual_wall_s: Option<f64>,
    pub first_fire_audio_tick: Option<u64>,
    pub first_fire_audio_wall_s: Option<f64>,
    pub first_spray_tick: Option<u64>,
    pub suppression_tick: Option<u64>,
    pub suppression_time_s: Option<f64>,
    pub resolved: bool,
    pub unresolved_reason: Option<String>,
    /// `sim_s(first_spray_tick) - sim_s(earliest perceivable fire cue tick)`.
    /// Strictly `None` when no player-perceivable cue (visual or audio) or no spray was observed;
    /// hidden internal `ignition_tick` is never substituted as a cue.
    pub cue_to_action_margin_s: Option<f64>,
    /// Total charge consumed across observed samples where an extinguisher was held.
    /// `None` if no sample had a known extinguisher charge.
    pub extinguisher_used_pct: Option<f64>,
    pub coolant_tank_used_pct: f64,
    pub peak_fire_extent: f64,
    pub min_room_oxygen: f64,
    pub pump_condition_delta: f64,
    pub junction_condition_delta: f64,
    pub player_damage_taken: f64,
    /// Mean `measured_flow` across samples where `selected_pump_mode == "high"`.
    /// `None` when zero samples were observed in `"high"` mode.
    pub mean_flow_high: Option<f64>,
    pub stalled_ticks: u64,
    pub accepted_actions: u32,
    pub refused_actions: u32,
    pub dry_spray_attempts: u32,
    pub retries: u32,
}

impl RunSummary {
    pub fn from_trace(trace: &RunTrace) -> Self {
        let mut min_t: Option<f64> = None;
        let mut max_t: Option<f64> = None;
        for s in &trace.samples {
            if s.sim_s.is_finite() {
                min_t = Some(min_t.map_or(s.sim_s, |m| m.min(s.sim_s)));
                max_t = Some(max_t.map_or(s.sim_s, |m| m.max(s.sim_s)));
            }
        }
        for e in &trace.events {
            if e.sim_s.is_finite() {
                min_t = Some(min_t.map_or(e.sim_s, |m| m.min(e.sim_s)));
                max_t = Some(max_t.map_or(e.sim_s, |m| m.max(e.sim_s)));
            }
        }
        let observed_duration_s = match (min_t, max_t) {
            (Some(a), Some(b)) => (b - a).max(0.0),
            _ => 0.0,
        };

        let event_ignition = trace
            .events
            .iter()
            .find(|e| e.kind == "fire_ignited")
            .map(|e| e.tick);
        let sample_ignition = trace
            .samples
            .iter()
            .find(|s| s.active_fire_count > 0 || s.fire_extent > 0.0)
            .map(|s| s.tick);
        let ignition_tick = opt_min_u64(event_ignition, sample_ignition);

        let event_spray = trace
            .events
            .iter()
            .find(|e| e.kind == "spray_started" || e.kind == "spray_hit_fire")
            .map(|e| e.tick);
        let sample_spray = trace
            .samples
            .iter()
            .find(|s| s.spray_active)
            .map(|s| s.tick);
        let first_spray_tick = opt_min_u64(event_spray, sample_spray);

        let suppression_tick = ignition_tick.and_then(|ign| {
            let ev_ext = trace
                .events
                .iter()
                .find(|e| e.kind == "fire_extinguished" && e.tick >= ign)
                .map(|e| e.tick);
            let sample_ext = trace
                .samples
                .iter()
                .find(|s| s.tick > ign && s.active_fire_count == 0 && s.fire_extent <= 0.0)
                .map(|s| s.tick);
            opt_min_u64(ev_ext, sample_ext)
        });

        let (resolved, unresolved_reason, suppression_time_s) = match (ignition_tick, suppression_tick) {
            (Some(ign), Some(sup)) => {
                let dt = match (trace.sim_s_at_tick(ign), trace.sim_s_at_tick(sup)) {
                    (Some(t0), Some(t1)) => Some((t1 - t0).max(0.0)),
                    _ => None,
                };
                (true, None, dt)
            }
            (Some(_), None) => (
                false,
                Some("fire_not_extinguished_within_observed_window".to_string()),
                None,
            ),
            (None, _) if trace.mode == "fire" => (
                false,
                Some("no_ignition_observed".to_string()),
                None,
            ),
            (None, _) => (true, None, None),
        };

        let first_perceivable_cue_tick = opt_min_u64(
            trace.presentation.first_fire_visual_tick,
            trace.presentation.first_fire_audio_tick,
        );
        let cue_to_action_margin_s = match (first_perceivable_cue_tick, first_spray_tick) {
            (Some(cue_t), Some(spray_t)) => match (trace.sim_s_at_tick(cue_t), trace.sim_s_at_tick(spray_t)) {
                (Some(t_cue), Some(t_spray)) => Some(t_spray - t_cue),
                _ => None,
            },
            _ => None,
        };

        let mut ext_seen = false;
        let mut ext_prev: Option<f64> = None;
        let mut ext_used = 0.0;
        let mut peak_fire_extent = 0.0_f64;
        let mut min_room_oxygen = f64::INFINITY;
        let mut player_damage_taken = 0.0_f64;
        let mut prev_health: Option<f64> = None;
        let mut high_flow_sum = 0.0_f64;
        let mut high_flow_count = 0_u64;
        let mut stalled_ticks = 0_u64;

        for s in &trace.samples {
            if let Some(c) = s.extinguisher_charge_pct.filter(|v| v.is_finite()) {
                ext_seen = true;
                if let Some(prev) = ext_prev {
                    ext_used += (prev - c).max(0.0);
                }
                ext_prev = Some(c);
            }
            if s.fire_extent.is_finite() {
                peak_fire_extent = peak_fire_extent.max(s.fire_extent);
            }
            if s.room_oxygen.is_finite() {
                min_room_oxygen = min_room_oxygen.min(s.room_oxygen);
            }
            if s.player_health_pct.is_finite() {
                if let Some(prev) = prev_health {
                    player_damage_taken += (prev - s.player_health_pct).max(0.0);
                }
                prev_health = Some(s.player_health_pct);
            }
            if s.selected_pump_mode == "high" && s.measured_flow.is_finite() {
                high_flow_sum += s.measured_flow;
                high_flow_count += 1;
            }
            if s.pump_stalled {
                stalled_ticks += 1;
            }
        }

        let extinguisher_used_pct = ext_seen.then_some(ext_used);
        let (coolant_tank_used_pct, pump_condition_delta, junction_condition_delta) =
            match (trace.samples.first(), trace.samples.last()) {
                (Some(first), Some(last)) => (
                    (first.tank_pct - last.tank_pct).max(0.0),
                    last.pump_condition - first.pump_condition,
                    last.junction_condition - first.junction_condition,
                ),
                _ => (0.0, 0.0, 0.0),
            };
        let min_room_oxygen = if min_room_oxygen.is_finite() {
            min_room_oxygen
        } else {
            0.0
        };
        let mean_flow_high = (high_flow_count > 0).then_some(high_flow_sum / high_flow_count as f64);

        let accepted_actions = trace.events.iter().filter(|e| e.accepted).count() as u32;
        let refused_actions = trace.events.iter().filter(|e| !e.accepted).count() as u32;
        let dry_spray_attempts = trace
            .events
            .iter()
            .filter(|e| e.kind == "spray_dry_click")
            .count() as u32;

        Self {
            run_id: trace.run_id,
            label: trace.label.clone(),
            mode: trace.mode.clone(),
            seed: trace.seed,
            fire_model: trace.fire_model.clone(),
            input_source: trace.input_source.clone(),
            observed_duration_s,
            ignition_tick,
            first_fire_visual_tick: trace.presentation.first_fire_visual_tick,
            first_fire_visual_wall_s: trace.presentation.first_fire_visual_wall_s,
            first_fire_audio_tick: trace.presentation.first_fire_audio_tick,
            first_fire_audio_wall_s: trace.presentation.first_fire_audio_wall_s,
            first_spray_tick,
            suppression_tick,
            suppression_time_s,
            resolved,
            unresolved_reason,
            cue_to_action_margin_s,
            extinguisher_used_pct,
            coolant_tank_used_pct,
            peak_fire_extent,
            min_room_oxygen,
            pump_condition_delta,
            junction_condition_delta,
            player_damage_taken,
            mean_flow_high,
            stalled_ticks,
            accepted_actions,
            refused_actions,
            dry_spray_attempts,
            retries: trace.retries,
        }
    }

    pub fn to_json(&self) -> Value {
        json!({
            "run_id": self.run_id,
            "label": self.label,
            "mode": self.mode,
            "seed": self.seed,
            "fire_model": self.fire_model,
            "input_source": self.input_source,
            "observed_duration_s": f64_json(self.observed_duration_s),
            "ignition_tick": self.ignition_tick,
            "first_fire_visual_tick": self.first_fire_visual_tick,
            "first_fire_visual_wall_s": opt_f64_json(self.first_fire_visual_wall_s),
            "first_fire_audio_tick": self.first_fire_audio_tick,
            "first_fire_audio_wall_s": opt_f64_json(self.first_fire_audio_wall_s),
            "first_spray_tick": self.first_spray_tick,
            "suppression_tick": self.suppression_tick,
            "suppression_time_s": opt_f64_json(self.suppression_time_s),
            "resolved": self.resolved,
            "unresolved_reason": self.unresolved_reason,
            "cue_to_action_margin_s": opt_f64_json(self.cue_to_action_margin_s),
            "extinguisher_used_pct": opt_f64_json(self.extinguisher_used_pct),
            "coolant_tank_used_pct": f64_json(self.coolant_tank_used_pct),
            "peak_fire_extent": f64_json(self.peak_fire_extent),
            "min_room_oxygen": f64_json(self.min_room_oxygen),
            "pump_condition_delta": f64_json(self.pump_condition_delta),
            "junction_condition_delta": f64_json(self.junction_condition_delta),
            "player_damage_taken": f64_json(self.player_damage_taken),
            "mean_flow_high": opt_f64_json(self.mean_flow_high),
            "stalled_ticks": self.stalled_ticks,
            "accepted_actions": self.accepted_actions,
            "refused_actions": self.refused_actions,
            "dry_spray_attempts": self.dry_spray_attempts,
            "retries": self.retries,
        })
    }

    pub fn from_json(v: &Value) -> Result<Self, String> {
        let obj = as_obj(v, "run_summary")?;
        Ok(Self {
            run_id: req_u64(obj, "run_id")?,
            label: req_str(obj, "label")?,
            mode: req_str(obj, "mode")?,
            seed: req_u64(obj, "seed")?,
            fire_model: req_str(obj, "fire_model")?,
            input_source: req_str(obj, "input_source")?,
            observed_duration_s: req_f64(obj, "observed_duration_s")?,
            ignition_tick: opt_u64(obj, "ignition_tick")?,
            first_fire_visual_tick: opt_u64(obj, "first_fire_visual_tick")?,
            first_fire_visual_wall_s: opt_f64(obj, "first_fire_visual_wall_s")?,
            first_fire_audio_tick: opt_u64(obj, "first_fire_audio_tick")?,
            first_fire_audio_wall_s: opt_f64(obj, "first_fire_audio_wall_s")?,
            first_spray_tick: opt_u64(obj, "first_spray_tick")?,
            suppression_tick: opt_u64(obj, "suppression_tick")?,
            suppression_time_s: opt_f64(obj, "suppression_time_s")?,
            resolved: req_bool(obj, "resolved")?,
            unresolved_reason: opt_str(obj, "unresolved_reason")?,
            cue_to_action_margin_s: opt_f64(obj, "cue_to_action_margin_s")?,
            extinguisher_used_pct: opt_f64(obj, "extinguisher_used_pct")?,
            coolant_tank_used_pct: req_f64(obj, "coolant_tank_used_pct")?,
            peak_fire_extent: req_f64(obj, "peak_fire_extent")?,
            min_room_oxygen: req_f64(obj, "min_room_oxygen")?,
            pump_condition_delta: req_f64(obj, "pump_condition_delta")?,
            junction_condition_delta: req_f64(obj, "junction_condition_delta")?,
            player_damage_taken: req_f64(obj, "player_damage_taken")?,
            mean_flow_high: opt_f64(obj, "mean_flow_high")?,
            stalled_ticks: req_u64(obj, "stalled_ticks")?,
            accepted_actions: req_u64(obj, "accepted_actions")? as u32,
            refused_actions: req_u64(obj, "refused_actions")? as u32,
            dry_spray_attempts: req_u64(obj, "dry_spray_attempts")? as u32,
            retries: req_u64(obj, "retries")? as u32,
        })
    }
}

/// Descriptive spread (`min`, `median`, `max`) across `n` runs of the same condition.
#[derive(Clone, Debug, PartialEq)]
pub struct MetricSpread {
    pub n: usize,
    pub is_single_trace: bool,
    pub min: f64,
    pub median: f64,
    pub max: f64,
}

impl MetricSpread {
    pub fn from_values(values: &[f64]) -> Option<Self> {
        let mut clean: Vec<f64> = values.iter().copied().filter(|v| v.is_finite()).collect();
        if clean.is_empty() {
            return None;
        }
        clean.sort_by(f64::total_cmp);
        let n = clean.len();
        let median = if n % 2 == 1 {
            clean[n / 2]
        } else {
            (clean[n / 2 - 1] + clean[n / 2]) * 0.5
        };
        Some(Self {
            n,
            is_single_trace: n == 1,
            min: clean[0],
            median,
            max: clean[n - 1],
        })
    }

    pub fn to_json(&self) -> Value {
        json!({
            "n": self.n,
            "is_single_trace": self.is_single_trace,
            "min": f64_json(self.min),
            "median": f64_json(self.median),
            "max": f64_json(self.max),
        })
    }

    pub fn from_json(v: &Value) -> Result<Self, String> {
        let obj = as_obj(v, "spread")?;
        Ok(Self {
            n: req_u64(obj, "n")? as usize,
            is_single_trace: req_bool(obj, "is_single_trace")?,
            min: req_f64(obj, "min")?,
            median: req_f64(obj, "median")?,
            max: req_f64(obj, "max")?,
        })
    }
}

/// Aggregated statistics for one condition label (separating single traces from repeats).
#[derive(Clone, Debug, PartialEq)]
pub struct ConditionSummary {
    pub label: String,
    pub mode: String,
    pub input_source: String,
    pub n_runs: usize,
    pub is_single_trace: bool,
    pub unresolved_count: usize,
    pub seeds: Vec<u64>,
    pub fire_models: Vec<String>,
    pub observed_duration_s: MetricSpread,
    pub suppression_time_s: Option<MetricSpread>,
    pub cue_to_action_margin_s: Option<MetricSpread>,
    pub extinguisher_used_pct: Option<MetricSpread>,
    pub coolant_tank_used_pct: MetricSpread,
    pub peak_fire_extent: MetricSpread,
    pub min_room_oxygen: MetricSpread,
    pub player_damage_taken: MetricSpread,
    pub mean_flow_high: Option<MetricSpread>,
    pub stalled_ticks: MetricSpread,
    pub accepted_actions_total: u32,
    pub refused_actions_total: u32,
    pub dry_spray_attempts_total: u32,
    pub retries_total: u32,
}

impl ConditionSummary {
    pub fn to_json(&self) -> Value {
        json!({
            "label": self.label,
            "mode": self.mode,
            "input_source": self.input_source,
            "n_runs": self.n_runs,
            "is_single_trace": self.is_single_trace,
            "unresolved_count": self.unresolved_count,
            "seeds": self.seeds,
            "fire_models": self.fire_models,
            "observed_duration_s": self.observed_duration_s.to_json(),
            "suppression_time_s": self.suppression_time_s.as_ref().map_or(Value::Null, MetricSpread::to_json),
            "cue_to_action_margin_s": self.cue_to_action_margin_s.as_ref().map_or(Value::Null, MetricSpread::to_json),
            "extinguisher_used_pct": self.extinguisher_used_pct.as_ref().map_or(Value::Null, MetricSpread::to_json),
            "coolant_tank_used_pct": self.coolant_tank_used_pct.to_json(),
            "peak_fire_extent": self.peak_fire_extent.to_json(),
            "min_room_oxygen": self.min_room_oxygen.to_json(),
            "player_damage_taken": self.player_damage_taken.to_json(),
            "mean_flow_high": self.mean_flow_high.as_ref().map_or(Value::Null, MetricSpread::to_json),
            "stalled_ticks": self.stalled_ticks.to_json(),
            "accepted_actions_total": self.accepted_actions_total,
            "refused_actions_total": self.refused_actions_total,
            "dry_spray_attempts_total": self.dry_spray_attempts_total,
            "retries_total": self.retries_total,
        })
    }

    pub fn from_json(v: &Value) -> Result<Self, String> {
        let obj = as_obj(v, "condition")?;
        let opt_spread = |k: &str| -> Result<Option<MetricSpread>, String> {
            match obj.get(k) {
                None | Some(Value::Null) => Ok(None),
                Some(x) => Ok(Some(MetricSpread::from_json(x)?)),
            }
        };
        let seeds = match obj.get("seeds") {
            Some(Value::Array(arr)) => arr.iter().map(|x| val_u64(x, "seed")).collect::<Result<Vec<_>, _>>()?,
            _ => return Err("condition.seeds must be an array".into()),
        };
        let fire_models = match obj.get("fire_models") {
            Some(Value::Array(arr)) => arr.iter().map(|x| val_str(x, "fire_model")).collect::<Result<Vec<_>, _>>()?,
            _ => return Err("condition.fire_models must be an array".into()),
        };
        Ok(Self {
            label: req_str(obj, "label")?,
            mode: req_str(obj, "mode")?,
            input_source: req_str(obj, "input_source")?,
            n_runs: req_u64(obj, "n_runs")? as usize,
            is_single_trace: req_bool(obj, "is_single_trace")?,
            unresolved_count: req_u64(obj, "unresolved_count")? as usize,
            seeds,
            fire_models,
            observed_duration_s: MetricSpread::from_json(req_val(obj, "observed_duration_s")?)?,
            suppression_time_s: opt_spread("suppression_time_s")?,
            cue_to_action_margin_s: opt_spread("cue_to_action_margin_s")?,
            extinguisher_used_pct: opt_spread("extinguisher_used_pct")?,
            coolant_tank_used_pct: MetricSpread::from_json(req_val(obj, "coolant_tank_used_pct")?)?,
            peak_fire_extent: MetricSpread::from_json(req_val(obj, "peak_fire_extent")?)?,
            min_room_oxygen: MetricSpread::from_json(req_val(obj, "min_room_oxygen")?)?,
            player_damage_taken: MetricSpread::from_json(req_val(obj, "player_damage_taken")?)?,
            mean_flow_high: opt_spread("mean_flow_high")?,
            stalled_ticks: MetricSpread::from_json(req_val(obj, "stalled_ticks")?)?,
            accepted_actions_total: req_u64(obj, "accepted_actions_total")? as u32,
            refused_actions_total: req_u64(obj, "refused_actions_total")? as u32,
            dry_spray_attempts_total: req_u64(obj, "dry_spray_attempts_total")? as u32,
            retries_total: req_u64(obj, "retries_total")? as u32,
        })
    }
}

/// Paired difference (`candidate - baseline`) matched strictly on `(seed, fire_model)`.
#[derive(Clone, Debug, PartialEq)]
pub struct PairedDelta {
    pub baseline_label: String,
    pub candidate_label: String,
    pub baseline_run_id: u64,
    pub candidate_run_id: u64,
    pub seed: u64,
    pub fire_model: String,
    pub suppression_time_s_delta: Option<f64>,
    /// `(candidate - baseline) / baseline * 100.0`; `None` if missing or `baseline == 0.0`.
    pub suppression_time_rel_pct: Option<f64>,
    pub extinguisher_used_pct_delta: Option<f64>,
    pub coolant_tank_used_pct_delta: f64,
    /// `(candidate - baseline) / baseline * 100.0`; `None` if `baseline == 0.0`.
    pub coolant_tank_rel_pct: Option<f64>,
    pub peak_fire_extent_delta: f64,
    pub min_room_oxygen_delta: f64,
    pub pump_condition_delta_diff: f64,
    pub junction_condition_delta_diff: f64,
    pub player_damage_taken_delta: f64,
    pub mean_flow_high_delta: Option<f64>,
    pub stalled_ticks_delta: i64,
    pub accepted_actions_delta: i64,
    pub refused_actions_delta: i64,
    pub dry_spray_attempts_delta: i64,
    pub is_single_trace_pair: bool,
}

impl PairedDelta {
    pub fn to_json(&self) -> Value {
        json!({
            "baseline_label": self.baseline_label,
            "candidate_label": self.candidate_label,
            "baseline_run_id": self.baseline_run_id,
            "candidate_run_id": self.candidate_run_id,
            "seed": self.seed,
            "fire_model": self.fire_model,
            "suppression_time_s_delta": opt_f64_json(self.suppression_time_s_delta),
            "suppression_time_rel_pct": opt_f64_json(self.suppression_time_rel_pct),
            "extinguisher_used_pct_delta": opt_f64_json(self.extinguisher_used_pct_delta),
            "coolant_tank_used_pct_delta": f64_json(self.coolant_tank_used_pct_delta),
            "coolant_tank_rel_pct": opt_f64_json(self.coolant_tank_rel_pct),
            "peak_fire_extent_delta": f64_json(self.peak_fire_extent_delta),
            "min_room_oxygen_delta": f64_json(self.min_room_oxygen_delta),
            "pump_condition_delta_diff": f64_json(self.pump_condition_delta_diff),
            "junction_condition_delta_diff": f64_json(self.junction_condition_delta_diff),
            "player_damage_taken_delta": f64_json(self.player_damage_taken_delta),
            "mean_flow_high_delta": opt_f64_json(self.mean_flow_high_delta),
            "stalled_ticks_delta": self.stalled_ticks_delta,
            "accepted_actions_delta": self.accepted_actions_delta,
            "refused_actions_delta": self.refused_actions_delta,
            "dry_spray_attempts_delta": self.dry_spray_attempts_delta,
            "is_single_trace_pair": self.is_single_trace_pair,
        })
    }

    pub fn from_json(v: &Value) -> Result<Self, String> {
        let obj = as_obj(v, "paired_delta")?;
        Ok(Self {
            baseline_label: req_str(obj, "baseline_label")?,
            candidate_label: req_str(obj, "candidate_label")?,
            baseline_run_id: req_u64(obj, "baseline_run_id")?,
            candidate_run_id: req_u64(obj, "candidate_run_id")?,
            seed: req_u64(obj, "seed")?,
            fire_model: req_str(obj, "fire_model")?,
            suppression_time_s_delta: opt_f64(obj, "suppression_time_s_delta")?,
            suppression_time_rel_pct: opt_f64(obj, "suppression_time_rel_pct")?,
            extinguisher_used_pct_delta: opt_f64(obj, "extinguisher_used_pct_delta")?,
            coolant_tank_used_pct_delta: req_f64(obj, "coolant_tank_used_pct_delta")?,
            coolant_tank_rel_pct: opt_f64(obj, "coolant_tank_rel_pct")?,
            peak_fire_extent_delta: req_f64(obj, "peak_fire_extent_delta")?,
            min_room_oxygen_delta: req_f64(obj, "min_room_oxygen_delta")?,
            pump_condition_delta_diff: req_f64(obj, "pump_condition_delta_diff")?,
            junction_condition_delta_diff: req_f64(obj, "junction_condition_delta_diff")?,
            player_damage_taken_delta: req_f64(obj, "player_damage_taken_delta")?,
            mean_flow_high_delta: opt_f64(obj, "mean_flow_high_delta")?,
            stalled_ticks_delta: req_i64(obj, "stalled_ticks_delta")?,
            accepted_actions_delta: req_i64(obj, "accepted_actions_delta")?,
            refused_actions_delta: req_i64(obj, "refused_actions_delta")?,
            dry_spray_attempts_delta: req_i64(obj, "dry_spray_attempts_delta")?,
            is_single_trace_pair: req_bool(obj, "is_single_trace_pair")?,
        })
    }
}

/// Explicit flag for impossible comparisons, missing cues, zero denominators, or single traces.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ComparisonFlag {
    pub code: String,
    pub label: String,
    pub baseline_run_id: Option<u64>,
    pub candidate_run_id: Option<u64>,
    pub detail: String,
}

impl ComparisonFlag {
    pub fn to_json(&self) -> Value {
        json!({
            "code": self.code,
            "label": self.label,
            "baseline_run_id": self.baseline_run_id,
            "candidate_run_id": self.candidate_run_id,
            "detail": self.detail,
        })
    }

    pub fn from_json(v: &Value) -> Result<Self, String> {
        let obj = as_obj(v, "comparison_flag")?;
        Ok(Self {
            code: req_str(obj, "code")?,
            label: req_str(obj, "label")?,
            baseline_run_id: opt_u64(obj, "baseline_run_id")?,
            candidate_run_id: opt_u64(obj, "candidate_run_id")?,
            detail: req_str(obj, "detail")?,
        })
    }
}

/// Paired comparison report ready for Markdown display and JSON export.
#[derive(Clone, Debug, PartialEq)]
pub struct ComparisonReport {
    pub baseline_label: String,
    pub conditions: Vec<ConditionSummary>,
    pub paired_deltas: Vec<PairedDelta>,
    pub impossible_comparisons: Vec<ComparisonFlag>,
    pub runs: Vec<RunSummary>,
}

/// Compares observed runs grouped by `label`, pairing each candidate against `baseline_label`
/// strictly by `(seed, fire_model)`.
pub fn compare_conditions(baseline_label: &str, runs: &[RunSummary]) -> ComparisonReport {
    let mut order: Vec<String> = Vec::new();
    let mut groups: BTreeMap<String, Vec<&RunSummary>> = BTreeMap::new();
    for r in runs {
        if !groups.contains_key(&r.label) {
            order.push(r.label.clone());
        }
        groups.entry(r.label.clone()).or_default().push(r);
    }

    let mut impossible_comparisons: Vec<ComparisonFlag> = Vec::new();
    let mut conditions: Vec<ConditionSummary> = Vec::new();

    for label in &order {
        let grp = &groups[label];
        let n_runs = grp.len();
        let is_single_trace = n_runs == 1;
        let unresolved_count = grp.iter().filter(|r| !r.resolved).count();

        let mut seeds: Vec<u64> = grp.iter().map(|r| r.seed).collect();
        seeds.sort_unstable();
        seeds.dedup();
        let mut fire_models: Vec<String> = grp.iter().map(|r| r.fire_model.clone()).collect();
        fire_models.sort();
        fire_models.dedup();

        let mode = if grp.iter().all(|r| r.mode == grp[0].mode) {
            grp[0].mode.clone()
        } else {
            "mixed".to_string()
        };
        let input_source = if grp.iter().all(|r| r.input_source == grp[0].input_source) {
            grp[0].input_source.clone()
        } else {
            "mixed".to_string()
        };

        if is_single_trace {
            impossible_comparisons.push(ComparisonFlag {
                code: "single_trace_caveat".to_string(),
                label: label.clone(),
                baseline_run_id: None,
                candidate_run_id: Some(grp[0].run_id),
                detail: "single trace only (n=1); spread and repeatability are unknown".to_string(),
            });
        }

        for r in grp {
            if !r.resolved {
                impossible_comparisons.push(ComparisonFlag {
                    code: "unresolved_endpoint".to_string(),
                    label: label.clone(),
                    baseline_run_id: None,
                    candidate_run_id: Some(r.run_id),
                    detail: format!(
                        "run #{} unresolved after {:.2} s observed ({})",
                        r.run_id,
                        r.observed_duration_s,
                        r.unresolved_reason.as_deref().unwrap_or("unknown"),
                    ),
                });
            }
            if r.observed_duration_s == 0.0 {
                impossible_comparisons.push(ComparisonFlag {
                    code: "zero_denominator".to_string(),
                    label: label.clone(),
                    baseline_run_id: None,
                    candidate_run_id: Some(r.run_id),
                    detail: format!("run #{} observed_duration_s is 0.0 s (rate ratios undefined)", r.run_id),
                });
            }
            if r.mode == "fire"
                && r.first_fire_visual_tick.is_none()
                && r.first_fire_audio_tick.is_none()
            {
                impossible_comparisons.push(ComparisonFlag {
                    code: "missing_cue".to_string(),
                    label: label.clone(),
                    baseline_run_id: None,
                    candidate_run_id: Some(r.run_id),
                    detail: format!(
                        "run #{} has no reported visual or audio fire cue; cue-to-action margin is unknown",
                        r.run_id
                    ),
                });
            }
        }

        let durations: Vec<f64> = grp.iter().map(|r| r.observed_duration_s).collect();
        let supp: Vec<f64> = grp.iter().filter_map(|r| r.suppression_time_s).collect();
        let margins: Vec<f64> = grp.iter().filter_map(|r| r.cue_to_action_margin_s).collect();
        let ext: Vec<f64> = grp.iter().filter_map(|r| r.extinguisher_used_pct).collect();
        let tank: Vec<f64> = grp.iter().map(|r| r.coolant_tank_used_pct).collect();
        let peak_fire: Vec<f64> = grp.iter().map(|r| r.peak_fire_extent).collect();
        let min_o2: Vec<f64> = grp.iter().map(|r| r.min_room_oxygen).collect();
        let dmg: Vec<f64> = grp.iter().map(|r| r.player_damage_taken).collect();
        let high_flow: Vec<f64> = grp.iter().filter_map(|r| r.mean_flow_high).collect();
        let stalled: Vec<f64> = grp.iter().map(|r| r.stalled_ticks as f64).collect();

        conditions.push(ConditionSummary {
            label: label.clone(),
            mode,
            input_source,
            n_runs,
            is_single_trace,
            unresolved_count,
            seeds,
            fire_models,
            observed_duration_s: MetricSpread::from_values(&durations).unwrap(),
            suppression_time_s: MetricSpread::from_values(&supp),
            cue_to_action_margin_s: MetricSpread::from_values(&margins),
            extinguisher_used_pct: MetricSpread::from_values(&ext),
            coolant_tank_used_pct: MetricSpread::from_values(&tank).unwrap(),
            peak_fire_extent: MetricSpread::from_values(&peak_fire).unwrap(),
            min_room_oxygen: MetricSpread::from_values(&min_o2).unwrap(),
            player_damage_taken: MetricSpread::from_values(&dmg).unwrap(),
            mean_flow_high: MetricSpread::from_values(&high_flow),
            stalled_ticks: MetricSpread::from_values(&stalled).unwrap(),
            accepted_actions_total: grp.iter().map(|r| r.accepted_actions).sum(),
            refused_actions_total: grp.iter().map(|r| r.refused_actions).sum(),
            dry_spray_attempts_total: grp.iter().map(|r| r.dry_spray_attempts).sum(),
            retries_total: grp.iter().map(|r| r.retries).sum(),
        });
    }

    let baselines: Vec<&RunSummary> = runs.iter().filter(|r| r.label == baseline_label).collect();
    let baseline_n = baselines.len();
    let mut base_by_key: BTreeMap<(u64, String), Vec<&RunSummary>> = BTreeMap::new();
    for b in &baselines {
        base_by_key
            .entry((b.seed, b.fire_model.clone()))
            .or_default()
            .push(b);
    }

    let mut paired_deltas: Vec<PairedDelta> = Vec::new();
    let mut pair_cursor: BTreeMap<(String, u64, String), usize> = BTreeMap::new();

    for cand in runs.iter().filter(|r| r.label != baseline_label) {
        let key = (cand.seed, cand.fire_model.clone());
        let Some(matching) = base_by_key.get(&key) else {
            let same_seed = baselines.iter().any(|b| b.seed == cand.seed);
            let same_model = baselines.iter().any(|b| b.fire_model == cand.fire_model);
            let (code, detail) = if same_seed && !same_model {
                (
                    "mismatched_fire_model",
                    format!(
                        "no baseline '{baseline_label}' run with fire_model='{}' for seed={:#x}",
                        cand.fire_model, cand.seed
                    ),
                )
            } else if same_model && !same_seed {
                (
                    "mismatched_seed",
                    format!(
                        "no baseline '{baseline_label}' run with seed={:#x} for fire_model='{}'",
                        cand.seed, cand.fire_model
                    ),
                )
            } else {
                (
                    "no_matching_baseline",
                    format!(
                        "no baseline '{baseline_label}' run matches (seed={:#x}, fire_model='{}')",
                        cand.seed, cand.fire_model
                    ),
                )
            };
            impossible_comparisons.push(ComparisonFlag {
                code: code.to_string(),
                label: cand.label.clone(),
                baseline_run_id: None,
                candidate_run_id: Some(cand.run_id),
                detail,
            });
            continue;
        };

        let cursor_key = (cand.label.clone(), cand.seed, cand.fire_model.clone());
        let idx = pair_cursor.entry(cursor_key).or_insert(0);
        let base = matching[(*idx).min(matching.len() - 1)];
        *idx += 1;

        let suppression_time_s_delta = match (base.suppression_time_s, cand.suppression_time_s) {
            (Some(b), Some(c)) => Some(c - b),
            _ => None,
        };
        let suppression_time_rel_pct = match (base.suppression_time_s, cand.suppression_time_s) {
            (Some(b), Some(c)) if b != 0.0 => Some((c - b) / b * 100.0),
            (Some(0.0), Some(_)) => {
                impossible_comparisons.push(ComparisonFlag {
                    code: "zero_denominator".to_string(),
                    label: cand.label.clone(),
                    baseline_run_id: Some(base.run_id),
                    candidate_run_id: Some(cand.run_id),
                    detail: format!(
                        "baseline run #{} suppression_time_s is 0.0 s; relative % undefined",
                        base.run_id
                    ),
                });
                None
            }
            _ => None,
        };

        let coolant_tank_used_pct_delta = cand.coolant_tank_used_pct - base.coolant_tank_used_pct;
        let coolant_tank_rel_pct = if base.coolant_tank_used_pct != 0.0 {
            Some(coolant_tank_used_pct_delta / base.coolant_tank_used_pct * 100.0)
        } else {
            if cand.coolant_tank_used_pct != 0.0 {
                impossible_comparisons.push(ComparisonFlag {
                    code: "zero_denominator".to_string(),
                    label: cand.label.clone(),
                    baseline_run_id: Some(base.run_id),
                    candidate_run_id: Some(cand.run_id),
                    detail: format!(
                        "baseline run #{} coolant_tank_used_pct is 0.0 %; relative % undefined",
                        base.run_id
                    ),
                });
            }
            None
        };

        if !base.resolved || !cand.resolved {
            impossible_comparisons.push(ComparisonFlag {
                code: "unresolved_endpoint".to_string(),
                label: cand.label.clone(),
                baseline_run_id: Some(base.run_id),
                candidate_run_id: Some(cand.run_id),
                detail: format!(
                    "paired delta incomplete: baseline resolved={}, candidate resolved={}",
                    base.resolved, cand.resolved
                ),
            });
        }

        let cand_n = groups[&cand.label].len();
        paired_deltas.push(PairedDelta {
            baseline_label: base.label.clone(),
            candidate_label: cand.label.clone(),
            baseline_run_id: base.run_id,
            candidate_run_id: cand.run_id,
            seed: cand.seed,
            fire_model: cand.fire_model.clone(),
            suppression_time_s_delta,
            suppression_time_rel_pct,
            extinguisher_used_pct_delta: match (base.extinguisher_used_pct, cand.extinguisher_used_pct) {
                (Some(b), Some(c)) => Some(c - b),
                _ => None,
            },
            coolant_tank_used_pct_delta,
            coolant_tank_rel_pct,
            peak_fire_extent_delta: cand.peak_fire_extent - base.peak_fire_extent,
            min_room_oxygen_delta: cand.min_room_oxygen - base.min_room_oxygen,
            pump_condition_delta_diff: cand.pump_condition_delta - base.pump_condition_delta,
            junction_condition_delta_diff: cand.junction_condition_delta - base.junction_condition_delta,
            player_damage_taken_delta: cand.player_damage_taken - base.player_damage_taken,
            mean_flow_high_delta: match (base.mean_flow_high, cand.mean_flow_high) {
                (Some(b), Some(c)) => Some(c - b),
                _ => None,
            },
            stalled_ticks_delta: cand.stalled_ticks as i64 - base.stalled_ticks as i64,
            accepted_actions_delta: cand.accepted_actions as i64 - base.accepted_actions as i64,
            refused_actions_delta: cand.refused_actions as i64 - base.refused_actions as i64,
            dry_spray_attempts_delta: cand.dry_spray_attempts as i64 - base.dry_spray_attempts as i64,
            is_single_trace_pair: baseline_n == 1 || cand_n == 1,
        });
    }

    ComparisonReport {
        baseline_label: baseline_label.to_string(),
        conditions,
        paired_deltas,
        impossible_comparisons,
        runs: runs.to_vec(),
    }
}

impl ComparisonReport {
    /// Renders a crisp Markdown summary matching the `playtest-review.md` style.
    /// Unknown values render literally as `unknown`; unresolved runs include observed duration.
    pub fn render_markdown_table(&self) -> String {
        let mut out = String::new();
        out.push_str("# Living Ship Observations\n\n");
        out.push_str(&format!(
            "Baseline: `{}` | Runs: {} | Conditions: {} | Flags: {}\n\n",
            self.baseline_label,
            self.runs.len(),
            self.conditions.len(),
            self.impossible_comparisons.len(),
        ));

        out.push_str("## Conditions\n\n");
        out.push_str("| Label | Mode | Source | n | Trace | Duration (s) | Suppression (s) | Cue->Action (s) | Ext. Used (%) | Tank Used (%) | Peak Fire | Min O2 | Damage | Mean Flow (HIGH) | Stalled Ticks | Acc/Ref/Dry | Retries |\n");
        out.push_str("|---|---|---|---:|---|---:|---:|---:|---:|---:|---:|---:|---:|---:|---:|---|---:|\n");
        for c in &self.conditions {
            let trace_kind = if c.is_single_trace { "single" } else { "repeated" };
            let supp = if c.unresolved_count == c.n_runs && c.suppression_time_s.is_none() {
                format!("unresolved ({:.2} s obs)", c.observed_duration_s.max)
            } else if c.unresolved_count > 0 {
                format!(
                    "{} ({} unresolved, {:.2} s obs)",
                    fmt_opt_spread(&c.suppression_time_s, 2),
                    c.unresolved_count,
                    c.observed_duration_s.max,
                )
            } else {
                fmt_opt_spread(&c.suppression_time_s, 2)
            };
            out.push_str(&format!(
                "| {} | {} | {} | {} | {} | {} | {} | {} | {} | {} | {} | {} | {} | {} | {} | {}/{}/{} | {} |\n",
                c.label,
                c.mode,
                c.input_source,
                c.n_runs,
                trace_kind,
                fmt_spread(&c.observed_duration_s, 2),
                supp,
                fmt_opt_spread(&c.cue_to_action_margin_s, 2),
                fmt_opt_spread(&c.extinguisher_used_pct, 1),
                fmt_spread(&c.coolant_tank_used_pct, 1),
                fmt_spread(&c.peak_fire_extent, 2),
                fmt_spread(&c.min_room_oxygen, 2),
                fmt_spread(&c.player_damage_taken, 1),
                fmt_opt_spread(&c.mean_flow_high, 3),
                fmt_spread(&c.stalled_ticks, 0),
                c.accepted_actions_total,
                c.refused_actions_total,
                c.dry_spray_attempts_total,
                c.retries_total,
            ));
        }

        out.push_str("\n## Per-Run Timeline & Presentation Cues\n\n");
        out.push_str("| Run | Label | Seed | Model | Source | Ign. tick | 1st Vis (tick / wall_s) | 1st Aud (tick / wall_s) | 1st Spray tick | Supp. tick | Status |\n");
        out.push_str("|---:|---|---|---|---|---:|---|---|---:|---:|---|\n");
        for r in &self.runs {
            let status = if r.resolved {
                "resolved".to_string()
            } else {
                format!(
                    "unresolved ({:.2} s obs: {})",
                    r.observed_duration_s,
                    r.unresolved_reason.as_deref().unwrap_or("unknown"),
                )
            };
            out.push_str(&format!(
                "| {} | {} | {:#x} | {} | {} | {} | {} | {} | {} | {} | {} |\n",
                r.run_id,
                r.label,
                r.seed,
                r.fire_model,
                r.input_source,
                fmt_opt_u64(r.ignition_tick),
                fmt_cue_pair(r.first_fire_visual_tick, r.first_fire_visual_wall_s),
                fmt_cue_pair(r.first_fire_audio_tick, r.first_fire_audio_wall_s),
                fmt_opt_u64(r.first_spray_tick),
                fmt_opt_u64(r.suppression_tick),
                status,
            ));
        }

        out.push_str(&format!("\n## Paired Deltas (vs `{}`)\n\n", self.baseline_label));
        if self.paired_deltas.is_empty() {
            out.push_str("No matched `(seed, fire_model)` pairs available.\n");
        } else {
            out.push_str("| Candidate | Pair | Seed | Model | Supp. Δ (s) | Supp. Δ (%) | Ext. Δ (%) | Tank Δ (%) | Peak Fire Δ | Min O2 Δ | Pump Δ | Junc. Δ | Damage Δ | Flow HIGH Δ | Stalled Δ | Acc/Ref/Dry Δ | Trace |\n");
            out.push_str("|---|---|---|---|---:|---:|---:|---:|---:|---:|---:|---:|---:|---:|---:|---|---|\n");
            for d in &self.paired_deltas {
                out.push_str(&format!(
                    "| {} | #{} -> #{} | {:#x} | {} | {} | {} | {} | {:+.1} | {:+.2} | {:+.2} | {:+.1} | {:+.1} | {:+.1} | {} | {:+} | {:+}/{:+}/{:+} | {} |\n",
                    d.candidate_label,
                    d.baseline_run_id,
                    d.candidate_run_id,
                    d.seed,
                    d.fire_model,
                    fmt_opt_signed(d.suppression_time_s_delta, 2),
                    fmt_opt_signed(d.suppression_time_rel_pct, 1),
                    fmt_opt_signed(d.extinguisher_used_pct_delta, 1),
                    d.coolant_tank_used_pct_delta,
                    d.peak_fire_extent_delta,
                    d.min_room_oxygen_delta,
                    d.pump_condition_delta_diff,
                    d.junction_condition_delta_diff,
                    d.player_damage_taken_delta,
                    fmt_opt_signed(d.mean_flow_high_delta, 3),
                    d.stalled_ticks_delta,
                    d.accepted_actions_delta,
                    d.refused_actions_delta,
                    d.dry_spray_attempts_delta,
                    if d.is_single_trace_pair { "single" } else { "repeated" },
                ));
            }
        }

        out.push_str("\n## Comparison Flags & Caveats\n\n");
        if self.impossible_comparisons.is_empty() {
            out.push_str("None.\n");
        } else {
            for f in &self.impossible_comparisons {
                let ids = match (f.baseline_run_id, f.candidate_run_id) {
                    (Some(b), Some(c)) => format!(" [base #{b}, cand #{c}]"),
                    (None, Some(c)) => format!(" [run #{c}]"),
                    (Some(b), None) => format!(" [base #{b}]"),
                    (None, None) => String::new(),
                };
                out.push_str(&format!("- `{}` ({}){}: {}\n", f.code, f.label, ids, f.detail));
            }
        }
        out
    }

    pub fn to_json(&self) -> Value {
        json!({
            "baseline_label": self.baseline_label,
            "conditions": self.conditions.iter().map(ConditionSummary::to_json).collect::<Vec<_>>(),
            "paired_deltas": self.paired_deltas.iter().map(PairedDelta::to_json).collect::<Vec<_>>(),
            "impossible_comparisons": self.impossible_comparisons.iter().map(ComparisonFlag::to_json).collect::<Vec<_>>(),
            "runs": self.runs.iter().map(RunSummary::to_json).collect::<Vec<_>>(),
        })
    }

    pub fn from_json(v: &Value) -> Result<Self, String> {
        let obj = as_obj(v, "comparison_report")?;
        let conditions = match obj.get("conditions") {
            Some(Value::Array(arr)) => arr.iter().map(ConditionSummary::from_json).collect::<Result<Vec<_>, _>>()?,
            _ => return Err("comparison_report.conditions must be an array".into()),
        };
        let paired_deltas = match obj.get("paired_deltas") {
            Some(Value::Array(arr)) => arr.iter().map(PairedDelta::from_json).collect::<Result<Vec<_>, _>>()?,
            _ => return Err("comparison_report.paired_deltas must be an array".into()),
        };
        let impossible_comparisons = match obj.get("impossible_comparisons") {
            Some(Value::Array(arr)) => arr.iter().map(ComparisonFlag::from_json).collect::<Result<Vec<_>, _>>()?,
            _ => return Err("comparison_report.impossible_comparisons must be an array".into()),
        };
        let runs = match obj.get("runs") {
            Some(Value::Array(arr)) => arr.iter().map(RunSummary::from_json).collect::<Result<Vec<_>, _>>()?,
            _ => return Err("comparison_report.runs must be an array".into()),
        };
        Ok(Self {
            baseline_label: req_str(obj, "baseline_label")?,
            conditions,
            paired_deltas,
            impossible_comparisons,
            runs,
        })
    }

    pub fn to_json_pretty(&self) -> String {
        serde_json::to_string_pretty(&self.to_json()).unwrap_or_else(|_| "{}".to_string())
    }
}

/// Writes `living_ship_observations.json` and `living_ship_observations.md` into `out_dir`.
pub fn write_artifacts(out_dir: &Path, report: &ComparisonReport) -> std::io::Result<(PathBuf, PathBuf)> {
    std::fs::create_dir_all(out_dir)?;
    let json_path = out_dir.join(OBSERVATIONS_JSON_FILE);
    let md_path = out_dir.join(OBSERVATIONS_MD_FILE);
    std::fs::write(&json_path, report.to_json_pretty())?;
    std::fs::write(&md_path, report.render_markdown_table())?;
    Ok((json_path, md_path))
}

/// Opt-in, strictly read-only recorder resource.
///
/// Defaults to `enabled: false`, performing zero per-frame allocations when disabled.
#[derive(Resource, Clone, Debug, Default)]
pub struct ObservationRecorder {
    pub enabled: bool,
    pub next_label: String,
    pub active: Option<RunTrace>,
    pub archived: Vec<RunTrace>,
}

impl ObservationRecorder {
    pub fn enable(&mut self, label: impl Into<String>) {
        self.enabled = true;
        self.next_label = label.into();
    }

    pub fn disable(&mut self) {
        self.enabled = false;
    }

    pub fn set_label(&mut self, label: impl Into<String>) {
        let label = label.into();
        self.next_label = label.clone();
        if let Some(active) = &mut self.active {
            active.label = label;
        }
    }

    /// Archives the active trace (if any) without colliding with previous `run_id` entries.
    pub fn archive_active(&mut self) {
        if let Some(trace) = self.active.take() {
            if let Some(existing) = self.archived.iter_mut().find(|t| t.run_id == trace.run_id) {
                *existing = trace;
            } else {
                self.archived.push(trace);
            }
        }
    }

    /// Handles a run reset: archives the completed trace and starts a clean trace for `new_run`.
    pub fn on_reset(&mut self, new_run: &RunIdentity, fire_model: &str, retries: u32) {
        self.archive_active();
        let label = if self.next_label.is_empty() {
            format!("{}_{}", new_run.mode.as_str(), fire_model)
        } else {
            self.next_label.clone()
        };
        self.active = Some(RunTrace::from_identity(new_run, label, fire_model, retries));
    }

    fn ensure_active(&mut self, run: &RunIdentity, fire_model: &str, retries: u32) -> &mut RunTrace {
        if self.active.as_ref().is_some_and(|t| t.run_id != run.run_id) {
            self.archive_active();
        }
        if self.active.is_none() {
            let label = if self.next_label.is_empty() {
                format!("{}_{}", run.mode.as_str(), fire_model)
            } else {
                self.next_label.clone()
            };
            self.active = Some(RunTrace::from_identity(run, label, fire_model, retries));
        }
        self.active.as_mut().unwrap()
    }

    /// Returns all completed + active traces ordered by `run_id`.
    pub fn all_traces(&self) -> Vec<&RunTrace> {
        let mut out: Vec<&RunTrace> = self.archived.iter().collect();
        if let Some(active) = &self.active {
            out.push(active);
        }
        out.sort_by_key(|t| t.run_id);
        out
    }

    pub fn summaries(&self) -> Vec<RunSummary> {
        self.all_traces().into_iter().map(RunSummary::from_trace).collect()
    }

    pub fn build_report(&self, baseline_label: &str) -> ComparisonReport {
        compare_conditions(baseline_label, &self.summaries())
    }

    pub fn write_report(&self, out_dir: &Path, baseline_label: &str) -> std::io::Result<(PathBuf, PathBuf)> {
        write_artifacts(out_dir, &self.build_report(baseline_label))
    }
}

/// Registers the opt-in, read-only Living Ship observation systems in `FixedUpdate` / `Fx::Effects`.
pub fn plugin(app: &mut App) {
    app.init_resource::<ObservationRecorder>().add_systems(
        FixedUpdate,
        (
            handle_reset_events,
            record_tick_sample,
            record_action_cues,
            sync_presentation_cues,
        )
            .chain()
            .in_set(crate::phases::Fx::Effects)
            .run_if(resource_exists::<LivingShipTrial>),
    );
}

fn fire_model_str(model: Option<&FireModel>) -> &'static str {
    match model.copied().unwrap_or_default() {
        FireModel::Point => "point",
        FireModel::Grid => "grid",
    }
}

fn pump_mode_str(mode: PumpMode) -> &'static str {
    match mode {
        PumpMode::Off => "off",
        PumpMode::Low => "low",
        PumpMode::High => "high",
    }
}

fn held_extinguisher_charge_pct(items: &Items) -> Option<f64> {
    let stack = items.client.view.in_hand(&items.defs, 0)?;
    let is_ext = items
        .defs
        .of(stack)
        .is_some_and(|d| d.use_effect.as_deref() == Some(EXTINGUISH));
    if !is_ext {
        return None;
    }
    finite_opt(stack.item.condition)
}

fn handle_reset_events(
    mut recorder: ResMut<ObservationRecorder>,
    trial: Res<LivingShipTrial>,
    fire_model: Option<Res<FireModel>>,
    mut resets: MessageReader<LivingShipReset>,
) {
    if !recorder.enabled {
        return;
    }
    let model = fire_model_str(fire_model.as_deref());
    for ev in resets.read() {
        recorder.on_reset(&ev.new_run, model, trial.reset_count as u32);
    }
}

#[allow(clippy::too_many_arguments)]
fn record_tick_sample(
    mut recorder: ResMut<ObservationRecorder>,
    trial: Res<LivingShipTrial>,
    pump: Res<PumpControlState>,
    door: Res<DoorObserved>,
    fire_cue: Res<FireCueState>,
    (sim, air, grid, fire_model): (
        Option<Res<ReactorSim>>,
        Option<Res<EngineAir>>,
        Option<Res<FireGrid>>,
        Option<Res<FireModel>>,
    ),
    (items, health): (Option<Res<Items>>, Option<Res<HealthState>>),
) {
    if !recorder.enabled {
        return;
    }
    let model_enum = fire_model.as_deref().copied().unwrap_or_default();
    let model = match model_enum {
        FireModel::Point => "point",
        FireModel::Grid => "grid",
    };

    let (active_fire_count, fire_extent) = match model_enum {
        FireModel::Point => match air.as_deref() {
            Some(a) => {
                let fires = a.deck.fires();
                (fires.len() as u32, fires.iter().map(|f| f.size).sum())
            }
            None => (0, 0.0),
        },
        FireModel::Grid => match grid.as_deref() {
            Some(g) => {
                let mut count = 0_u32;
                let mut total = 0.0_f64;
                for c in g.0.burning() {
                    count += 1;
                    total += c.intensity;
                }
                (count, total)
            }
            None => (0, 0.0),
        },
    };
    let room_oxygen = air
        .as_deref()
        .map_or(0.0, |a| a.deck.room(a.engine).oxygen);
    let (reactor_condition, junction_condition) = sim.as_deref().map_or((0.0, 0.0), |s| {
        (
            s.room.reactor().condition().value(),
            s.room.junction(0).condition().value(),
        )
    });
    let extinguisher_charge_pct = items.as_deref().and_then(held_extinguisher_charge_pct);
    let (player_health_pct, player_burn) = health
        .as_deref()
        .and_then(|h| h.bodies.get(&LOCAL))
        .map_or((0.0, 0.0), |b| {
            let max_v = b.health.max_vitality();
            let pct = if max_v > 0.0 {
                (b.health.vitality() / max_v).clamp(0.0, 1.0) * 100.0
            } else {
                0.0
            };
            (pct, b.health.strength("burn"))
        });

    let same_fire_run = fire_cue.run_id == trial.run.run_id;
    let sample = TickSample {
        tick: trial.run.elapsed_ticks(),
        sim_s: trial.run.elapsed_sim_s(),
        selected_pump_mode: pump_mode_str(pump.selected_mode).to_string(),
        measured_flow: pump.actual_flow,
        pump_speed: pump.pump_speed,
        tank_pct: pump.tank_pct,
        pump_condition: pump.condition,
        reactor_condition,
        junction_condition,
        pump_stalled: pump.stalled,
        fire_model: model.to_string(),
        active_fire_count,
        fire_extent,
        room_oxygen,
        extinguisher_charge_pct,
        spray_active: same_fire_run && fire_cue.spray_active,
        spray_hitting_fire: same_fire_run && fire_cue.spray_hitting_fire,
        spray_dry: same_fire_run && fire_cue.spray_dry,
        player_health_pct,
        player_burn,
        door_openness: door.openness,
    };

    let trace = recorder.ensure_active(&trial.run, model, trial.reset_count as u32);
    trace.push_sample(sample);
}

fn record_action_cues(
    mut recorder: ResMut<ObservationRecorder>,
    trial: Res<LivingShipTrial>,
    fire_model: Option<Res<FireModel>>,
    mut cues: MessageReader<ActionCue>,
) {
    if !recorder.enabled {
        return;
    }
    let model = fire_model_str(fire_model.as_deref());
    let trace = recorder.ensure_active(&trial.run, model, trial.reset_count as u32);
    for cue in cues.read() {
        trace.record_action_cue(cue);
    }
}

fn sync_presentation_cues(
    mut recorder: ResMut<ObservationRecorder>,
    trial: Res<LivingShipTrial>,
    fire_model: Option<Res<FireModel>>,
    pres: Res<PresentationCues>,
) {
    if !recorder.enabled {
        return;
    }
    let model = fire_model_str(fire_model.as_deref());
    let trace = recorder.ensure_active(&trial.run, model, trial.reset_count as u32);
    trace.update_presentation(&pres);
}

// ---------- small formatting & JSON helpers (zero extra deps) ----------

fn opt_min_u64(a: Option<u64>, b: Option<u64>) -> Option<u64> {
    match (a, b) {
        (Some(x), Some(y)) => Some(x.min(y)),
        (Some(x), None) => Some(x),
        (None, Some(y)) => Some(y),
        (None, None) => None,
    }
}

fn finite_opt(v: Option<f64>) -> Option<f64> {
    v.filter(|x| x.is_finite())
}

fn f64_json(v: f64) -> Value {
    serde_json::Number::from_f64(v).map_or(Value::Null, Value::Number)
}

fn opt_f64_json(v: Option<f64>) -> Value {
    v.and_then(serde_json::Number::from_f64)
        .map_or(Value::Null, Value::Number)
}

fn fmt_opt_u64(v: Option<u64>) -> String {
    v.map_or_else(|| "unknown".to_string(), |x| x.to_string())
}

fn fmt_cue_pair(tick: Option<u64>, wall_s: Option<f64>) -> String {
    let t = tick.map_or_else(|| "unknown".to_string(), |x| x.to_string());
    let w = wall_s.map_or_else(|| "unknown".to_string(), |x| format!("{x:.2}"));
    format!("{t} / {w}")
}

fn fmt_spread(s: &MetricSpread, prec: usize) -> String {
    if s.is_single_trace {
        format!("{:.prec$}", s.median, prec = prec)
    } else {
        format!(
            "{:.prec$} ({:.prec$}..{:.prec$})",
            s.median,
            s.min,
            s.max,
            prec = prec
        )
    }
}

fn fmt_opt_spread(s: &Option<MetricSpread>, prec: usize) -> String {
    s.as_ref()
        .map_or_else(|| "unknown".to_string(), |sp| fmt_spread(sp, prec))
}

fn fmt_opt_signed(v: Option<f64>, prec: usize) -> String {
    v.map_or_else(|| "unknown".to_string(), |x| format!("{x:+.prec$}", prec = prec))
}

fn as_obj<'a>(v: &'a Value, ctx: &str) -> Result<&'a Map<String, Value>, String> {
    v.as_object().ok_or_else(|| format!("{ctx} must be a JSON object"))
}

fn req_val<'a>(obj: &'a Map<String, Value>, key: &str) -> Result<&'a Value, String> {
    obj.get(key).ok_or_else(|| format!("missing field '{key}'"))
}

fn val_u64(v: &Value, key: &str) -> Result<u64, String> {
    v.as_u64().ok_or_else(|| format!("field '{key}' must be u64"))
}

fn val_str(v: &Value, key: &str) -> Result<String, String> {
    v.as_str()
        .map(ToString::to_string)
        .ok_or_else(|| format!("field '{key}' must be string"))
}

fn val_f64(v: &Value, key: &str) -> Result<f64, String> {
    v.as_f64().ok_or_else(|| format!("field '{key}' must be number"))
}

fn req_u64(obj: &Map<String, Value>, key: &str) -> Result<u64, String> {
    val_u64(req_val(obj, key)?, key)
}

fn opt_u64(obj: &Map<String, Value>, key: &str) -> Result<Option<u64>, String> {
    match obj.get(key) {
        None | Some(Value::Null) => Ok(None),
        Some(v) => Ok(Some(val_u64(v, key)?)),
    }
}

fn req_i64(obj: &Map<String, Value>, key: &str) -> Result<i64, String> {
    req_val(obj, key)?
        .as_i64()
        .ok_or_else(|| format!("field '{key}' must be i64"))
}

fn req_f64(obj: &Map<String, Value>, key: &str) -> Result<f64, String> {
    val_f64(req_val(obj, key)?, key)
}

fn opt_f64(obj: &Map<String, Value>, key: &str) -> Result<Option<f64>, String> {
    match obj.get(key) {
        None | Some(Value::Null) => Ok(None),
        Some(v) => Ok(Some(val_f64(v, key)?)),
    }
}

fn req_bool(obj: &Map<String, Value>, key: &str) -> Result<bool, String> {
    req_val(obj, key)?
        .as_bool()
        .ok_or_else(|| format!("field '{key}' must be bool"))
}

fn req_str(obj: &Map<String, Value>, key: &str) -> Result<String, String> {
    val_str(req_val(obj, key)?, key)
}

fn opt_str(obj: &Map<String, Value>, key: &str) -> Result<Option<String>, String> {
    match obj.get(key) {
        None | Some(Value::Null) => Ok(None),
        Some(v) => Ok(Some(val_str(v, key)?)),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::living_ship::contract::{InputSource, LivingShipMode};
    use bevy::math::DVec3;

    fn sample(tick: u64, sim_s: f64) -> TickSample {
        TickSample {
            tick,
            sim_s,
            selected_pump_mode: "high".to_string(),
            measured_flow: 0.75,
            pump_speed: 0.8,
            tank_pct: 100.0,
            pump_condition: 100.0,
            reactor_condition: 100.0,
            junction_condition: 100.0,
            pump_stalled: false,
            fire_model: "point".to_string(),
            active_fire_count: 0,
            fire_extent: 0.0,
            room_oxygen: 20.0,
            extinguisher_charge_pct: Some(100.0),
            spray_active: false,
            spray_hitting_fire: false,
            spray_dry: false,
            player_health_pct: 100.0,
            player_burn: 0.0,
            door_openness: 0.0,
        }
    }

    fn cue(run_id: u64, tick: u64, sim_s: f64, kind: ActionCueKind, accepted: bool) -> ActionCue {
        ActionCue {
            run_id,
            tick,
            sim_s,
            kind,
            world_pos: Some(DVec3::new(1.0, 2.0, 3.0)),
            accepted,
        }
    }

    fn make_resolved_fire_trace(run_id: u64, label: &str, seed: u64, model: &str, end_s: f64, ext_end: f64, tank_end: f64) -> RunTrace {
        let mut t = RunTrace::new(run_id, label, "fire", seed, model, "scripted_controls", 10, 1.0, 0);
        let mut s0 = sample(0, 0.0);
        s0.fire_model = model.to_string();
        s0.active_fire_count = 1;
        s0.fire_extent = 0.45;
        s0.room_oxygen = 19.5;
        s0.extinguisher_charge_pct = Some(100.0);
        s0.tank_pct = 100.0;
        t.push_sample(s0);

        let mut s1 = sample(60, 1.0);
        s1.fire_model = model.to_string();
        s1.active_fire_count = 1;
        s1.fire_extent = 0.9;
        s1.room_oxygen = 18.2;
        s1.spray_active = true;
        s1.spray_hitting_fire = true;
        s1.extinguisher_charge_pct = Some(85.0);
        s1.tank_pct = (100.0 + tank_end) * 0.5;
        s1.pump_condition = 95.0;
        s1.junction_condition = 92.0;
        s1.player_health_pct = 90.0;
        t.push_sample(s1);

        let mut s2 = sample((end_s * 60.0) as u64, end_s);
        s2.fire_model = model.to_string();
        s2.active_fire_count = 0;
        s2.fire_extent = 0.0;
        s2.room_oxygen = 18.8;
        s2.extinguisher_charge_pct = Some(ext_end);
        s2.tank_pct = tank_end;
        s2.pump_condition = 92.0;
        s2.junction_condition = 88.0;
        s2.player_health_pct = 86.0;
        t.push_sample(s2);

        t.record_action_cue(&cue(run_id, 10, 1.0, ActionCueKind::FireIgnited, true));
        t.record_action_cue(&cue(run_id, 70, 2.0, ActionCueKind::SprayStarted, true));
        t.record_action_cue(&cue(run_id, 10 + (end_s * 60.0) as u64, 1.0 + end_s, ActionCueKind::FireExtinguished, true));
        t.update_presentation_snapshot(&PresentationCuesSnapshot {
            first_fire_visual_tick: Some(5),
            first_fire_visual_wall_s: Some(0.12),
            first_fire_audio_tick: Some(12),
            first_fire_audio_wall_s: Some(0.24),
            first_spray_visual_tick: Some(61),
            first_pump_lever_visual_tick: None,
            first_pump_audio_tick: None,
            first_recovery_visual_tick: Some((end_s * 60.0) as u64),
        });
        // Add a sample at tick 5 so cue_to_action_margin_s resolves cleanly.
        let mut s_cue = sample(5, 0.08);
        s_cue.fire_model = model.to_string();
        s_cue.active_fire_count = 1;
        s_cue.fire_extent = 0.5;
        t.push_sample(s_cue);
        t
    }

    #[test]
    fn monotonic_events_and_duplicate_suppression() {
        let mut trace = RunTrace::new(7, "cand", "fire", 0x3581, "point", "scripted_controls", 100, 10.0, 0);

        // Wrong run_id and pre-origin tick must be rejected.
        assert!(!trace.record_action_cue(&cue(6, 105, 10.5, ActionCueKind::FireIgnited, true)));
        assert!(!trace.record_action_cue(&cue(7, 99, 9.9, ActionCueKind::FireIgnited, true)));

        // Out-of-order accepted events must stay monotonic, and exact (run_id, tick, kind) duplicates dropped.
        assert!(trace.record_action_cue(&cue(7, 120, 12.0, ActionCueKind::SprayStarted, true)));
        assert!(!trace.record_action_cue(&cue(7, 120, 12.0, ActionCueKind::SprayStarted, true)));
        assert!(trace.record_action_cue(&cue(7, 100, 10.0, ActionCueKind::FireIgnited, true)));
        assert!(trace.record_action_cue(&cue(7, 110, 11.0, ActionCueKind::LeverRefused { attempted: 2 }, false)));
        assert!(!trace.record_action_cue(&cue(7, 110, 11.0, ActionCueKind::LeverRefused { attempted: 2 }, false)));
        assert!(trace.record_action_cue(&cue(7, 110, 11.0, ActionCueKind::SprayDryClick, false)));

        assert_eq!(trace.events.len(), 4);
        let ticks: Vec<u64> = trace.events.iter().map(|e| e.tick).collect();
        assert_eq!(ticks, vec![0, 10, 10, 20]);

        let sum = RunSummary::from_trace(&trace);
        assert_eq!(sum.accepted_actions, 2);
        assert_eq!(sum.refused_actions, 2);
        assert_eq!(sum.dry_spray_attempts, 1);
    }

    #[test]
    fn missing_and_unresolved_endpoints_never_become_zero() {
        let mut trace = RunTrace::new(1, "unres", "fire", 0x3581, "grid", "interactive", 0, 0.0, 0);
        let mut s0 = sample(0, 0.0);
        s0.selected_pump_mode = "low".to_string();
        s0.extinguisher_charge_pct = None;
        s0.active_fire_count = 2;
        s0.fire_extent = 1.1;
        trace.push_sample(s0);

        let mut s1 = sample(300, 5.0);
        s1.selected_pump_mode = "low".to_string();
        s1.extinguisher_charge_pct = None;
        s1.active_fire_count = 3;
        s1.fire_extent = 2.4;
        trace.push_sample(s1);

        let sum = RunSummary::from_trace(&trace);
        assert!(!sum.resolved);
        assert_eq!(sum.suppression_tick, None);
        assert_eq!(sum.suppression_time_s, None);
        assert_eq!(sum.first_fire_visual_tick, None);
        assert_eq!(sum.first_fire_audio_tick, None);
        assert_eq!(sum.cue_to_action_margin_s, None);
        assert_eq!(sum.extinguisher_used_pct, None);
        assert_eq!(sum.mean_flow_high, None);
        assert!((sum.observed_duration_s - 5.0).abs() < 1e-9);

        let report = compare_conditions("unres", &[sum]);
        let md = report.render_markdown_table();
        assert!(md.contains("unknown"));
        assert!(md.contains("unresolved (5.00 s obs)"));
        assert!(report.impossible_comparisons.iter().any(|f| f.code == "unresolved_endpoint"));
        assert!(report.impossible_comparisons.iter().any(|f| f.code == "missing_cue"));
        let j = report.to_json();
        assert!(j["runs"][0]["suppression_time_s"].is_null());
        assert!(j["runs"][0]["extinguisher_used_pct"].is_null());
        assert!(j["runs"][0]["first_fire_visual_tick"].is_null());
        assert!(j["runs"][0]["first_fire_audio_tick"].is_null());
        assert!(j["runs"][0]["mean_flow_high"].is_null());
    }

    #[test]
    fn retry_separation_across_run_id_resets() {
        let mut rec = ObservationRecorder::default();
        rec.enable("attempt");

        let run1 = RunIdentity {
            run_id: 1,
            mode: LivingShipMode::Fire,
            origin_tick: 0,
            current_tick: 10,
            origin_sim_s: 0.0,
            current_sim_s: 0.5,
            seed: 0x1111,
            input_source: InputSource::Interactive,
        };
        rec.on_reset(&run1, "point", 0);
        rec.active.as_mut().unwrap().record_action_cue(&cue(1, 5, 0.2, ActionCueKind::SprayDryClick, false));

        // Second run reset must archive run 1 and reject stale run 1 events.
        let run2 = RunIdentity {
            run_id: 2,
            mode: LivingShipMode::Fire,
            origin_tick: 100,
            current_tick: 100,
            origin_sim_s: 10.0,
            current_sim_s: 10.0,
            seed: 0x1111,
            input_source: InputSource::Interactive,
        };
        rec.on_reset(&run2, "point", 1);
        assert!(!rec.active.as_mut().unwrap().record_action_cue(&cue(1, 105, 10.5, ActionCueKind::FireExtinguished, true)));
        rec.active.as_mut().unwrap().record_action_cue(&cue(2, 102, 10.2, ActionCueKind::FireIgnited, true));

        assert_eq!(rec.archived.len(), 1);
        assert_eq!(rec.archived[0].run_id, 1);
        assert_eq!(rec.archived[0].events.len(), 1);
        assert_eq!(rec.archived[0].retries, 0);

        let active = rec.active.as_ref().unwrap();
        assert_eq!(active.run_id, 2);
        assert_eq!(active.events.len(), 1);
        assert_eq!(active.events[0].kind, "fire_ignited");
        assert_eq!(active.retries, 1);
    }

    #[test]
    fn zero_denominator_and_impossible_comparison_flags() {
        let mut base = make_resolved_fire_trace(1, "base", 0x3581, "point", 0.0, 100.0, 100.0);
        // Collapse timestamps so observed_duration_s and suppression_time_s are both 0.0.
        base.samples.clear();
        base.events.clear();
        base.push_sample(sample(0, 0.0));
        base.record_action_cue(&cue(1, 10, 1.0, ActionCueKind::FireIgnited, true));
        base.record_action_cue(&cue(1, 10, 1.0, ActionCueKind::FireExtinguished, true));

        let cand_zero = make_resolved_fire_trace(2, "same_key", 0x3581, "point", 4.0, 70.0, 90.0);
        let cand_seed = make_resolved_fire_trace(3, "bad_seed", 0x9999, "point", 4.0, 70.0, 90.0);
        let cand_model = make_resolved_fire_trace(4, "bad_model", 0x3581, "grid", 4.0, 70.0, 90.0);

        let summaries: Vec<RunSummary> = [base, cand_zero, cand_seed, cand_model]
            .iter()
            .map(RunSummary::from_trace)
            .collect();
        let report = compare_conditions("base", &summaries);

        assert_eq!(report.paired_deltas.len(), 1);
        let d = &report.paired_deltas[0];
        assert_eq!(d.suppression_time_rel_pct, None);
        assert_eq!(d.coolant_tank_rel_pct, None);

        let codes: Vec<&str> = report.impossible_comparisons.iter().map(|f| f.code.as_str()).collect();
        assert!(codes.contains(&"zero_denominator"));
        assert!(codes.contains(&"mismatched_seed"));
        assert!(codes.contains(&"mismatched_fire_model"));
        assert!(codes.contains(&"single_trace_caveat"));
    }

    #[test]
    fn single_trace_vs_repeated_spread_calculation() {
        let base_1 = make_resolved_fire_trace(1, "base", 0x1, "point", 10.0, 80.0, 95.0);
        let base_2 = make_resolved_fire_trace(2, "base", 0x2, "point", 12.0, 70.0, 90.0);
        let base_3 = make_resolved_fire_trace(3, "base", 0x3, "point", 14.0, 60.0, 85.0);
        let solo = make_resolved_fire_trace(4, "solo", 0x1, "point", 8.0, 75.0, 92.0);

        let summaries: Vec<RunSummary> = [base_1, base_2, base_3, solo]
            .iter()
            .map(RunSummary::from_trace)
            .collect();
        let report = compare_conditions("base", &summaries);

        let base_cond = report.conditions.iter().find(|c| c.label == "base").unwrap();
        assert_eq!(base_cond.n_runs, 3);
        assert!(!base_cond.is_single_trace);
        let supp = base_cond.suppression_time_s.as_ref().unwrap();
        assert_eq!(supp.min, 10.0);
        assert_eq!(supp.median, 12.0);
        assert_eq!(supp.max, 14.0);

        let solo_cond = report.conditions.iter().find(|c| c.label == "solo").unwrap();
        assert_eq!(solo_cond.n_runs, 1);
        assert!(solo_cond.is_single_trace);

        let md = report.render_markdown_table();
        assert!(md.contains("repeated"));
        assert!(md.contains("single"));
        assert!(md.contains("12.00 (10.00..14.00)"));
    }

    #[test]
    fn observation_enabled_vs_disabled_preserves_simulation_state() {
        #[derive(Resource, Clone, PartialEq, Debug)]
        struct DummySim {
            tick: u64,
            value: f64,
        }

        fn step_dummy(
            mut sim: ResMut<DummySim>,
            mut trial: ResMut<LivingShipTrial>,
            mut pump: ResMut<PumpControlState>,
            mut cues: MessageWriter<ActionCue>,
        ) {
            sim.tick += 1;
            sim.value = (sim.value * 1.03125 + 0.125).sin();
            trial.run.current_tick = sim.tick;
            trial.run.current_sim_s = sim.tick as f64 / 60.0;
            pump.actual_flow = (sim.value.abs()).clamp(0.0, 1.0);
            pump.selected_mode = PumpMode::High;
            if sim.tick == 5 {
                cues.write(ActionCue {
                    run_id: trial.run.run_id,
                    tick: sim.tick,
                    sim_s: trial.run.current_sim_s,
                    kind: ActionCueKind::LeverDetent { from: 1, to: 2 },
                    world_pos: None,
                    accepted: true,
                });
            }
        }

        fn run_with(enabled: bool) -> (DummySim, usize) {
            let mut app = App::new();
            app.add_plugins(MinimalPlugins)
                .add_message::<LivingShipReset>()
                .add_message::<ActionCue>()
                .insert_resource(LivingShipTrial::new(LivingShipMode::Calm, InputSource::ScriptedControls))
                .init_resource::<DoorObserved>()
                .init_resource::<PumpControlState>()
                .init_resource::<FireCueState>()
                .init_resource::<PresentationCues>()
                .insert_resource(DummySim { tick: 0, value: 0.42 });
            crate::phases::plugin(&mut app);
            plugin(&mut app);
            app.add_systems(FixedUpdate, step_dummy.in_set(crate::phases::Fx::Drive));
            if enabled {
                app.world_mut().resource_mut::<ObservationRecorder>().enable("det_test");
            }
            for _ in 0..20 {
                app.world_mut().run_schedule(FixedUpdate);
            }
            let sim = app.world().resource::<DummySim>().clone();
            let sample_count = app
                .world()
                .resource::<ObservationRecorder>()
                .active
                .as_ref()
                .map_or(0, |t| t.samples.len());
            (sim, sample_count)
        }

        let (off_sim, off_samples) = run_with(false);
        let (on_sim, on_samples) = run_with(true);
        assert_eq!(off_sim, on_sim);
        assert_eq!(off_samples, 0);
        assert_eq!(on_samples, 20);
    }

    #[test]
    fn json_roundtrip_and_artifact_export() {
        let base = make_resolved_fire_trace(1, "base", 0x3581, "point", 10.0, 80.0, 96.0);
        let cand = make_resolved_fire_trace(2, "cand", 0x3581, "point", 7.0, 88.0, 92.0);
        let trace_json = base.to_json();
        let trace_back = RunTrace::from_json(&trace_json).expect("trace roundtrip");
        assert_eq!(trace_back, base);

        let report = compare_conditions("base", &[RunSummary::from_trace(&base), RunSummary::from_trace(&cand)]);
        let pretty = report.to_json_pretty();
        let parsed: Value = serde_json::from_str(&pretty).expect("valid JSON");
        let report_back = ComparisonReport::from_json(&parsed).expect("report roundtrip");
        assert_eq!(report_back, report);

        let dir = std::env::temp_dir().join(format!("exo1_observe_test_{}", std::process::id()));
        let (json_path, md_path) = write_artifacts(&dir, &report).expect("write artifacts");
        assert!(json_path.exists());
        assert!(md_path.exists());
        let md = std::fs::read_to_string(&md_path).expect("read md");
        assert!(md.contains("# Living Ship Observations"));
        assert!(md.contains("## Paired Deltas"));
        let _ = std::fs::remove_dir_all(&dir);
    }
}
