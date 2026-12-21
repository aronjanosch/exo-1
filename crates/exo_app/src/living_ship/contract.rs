//! Shared kickoff contract for the Living Ship opt-in trial (#358–#364).
//!
//! Owned by integration (#364). Feature lanes (#359–#363) read and publish through these
//! types without editing shared app registration or each other's modules.

use bevy::math::DVec3;
use bevy::prelude::*;
use item_core::PlayerId;
use reactor_core::engine_room::PumpMode;
use reactor_core::Source;

/// Corridor start spot (area metres): player faces south (-y) toward the engine room door.
// In the long corridor of the reorganised dev area, 3 m north of the engine-room door ([-14, -7.2]
// lies in the bridge there now).
pub const CORRIDOR_START: [f64; 2] = [-14.0, -8.2];
/// Doorway observation point (area metres) inside corridor with clear view into the room.
pub const DOORWAY_VIEW: [f64; 2] = [-14.0, -10.3];
/// Physical coolant pump control housing mounted on top of `COOLANT_PUMP` (height 1.2 m),
/// facing north (+y) toward the doorway and clear of the existing `PUMP_ID` screen (z = 0.5..0.86).
pub const PUMP_CONTROLS_AT: [f64; 2] = [-10.5, -17.18];
pub const PUMP_CONTROLS_LIFT: f64 = 1.20;
/// Separate preview bench for non-pump physical kit parts (toggle, hinged guard + returning
/// button, keyed slot) along the east wall, clear of the rack and pump.
pub const PREVIEW_STAND_AT: [f64; 2] = [-9.25, -14.8];
pub const PREVIEW_STAND_TURN_DEG: f64 = -90.0;
/// Repeatable fire source away from the north exit door (`DOOR_AT = [-14.0, -11.15]`).
pub const DEFAULT_FIRE_SOURCE: Source = Source::Junction(0);
pub const DEFAULT_FIRE_SEED: u64 = 0x3581;
/// Deterministic local playback start inside the engine room, visible from the corridor doorway.
pub const PLAYBACK_ACTOR_START: [f64; 2] = [-13.6, -12.4];

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Default)]
pub enum LivingShipMode {
    #[default]
    Calm,
    Stalled,
    Fire,
    Playback,
    AbFlight,
}

impl LivingShipMode {
    pub fn parse(s: &str) -> Option<Self> {
        match s {
            "" | "calm" => Some(Self::Calm),
            "stalled" => Some(Self::Stalled),
            "fire" => Some(Self::Fire),
            "playback" => Some(Self::Playback),
            "ab_flight" | "ab-flight" => Some(Self::AbFlight),
            _ => None,
        }
    }

    pub fn as_str(self) -> &'static str {
        match self {
            Self::Calm => "calm",
            Self::Stalled => "stalled",
            Self::Fire => "fire",
            Self::Playback => "playback",
            Self::AbFlight => "ab_flight",
        }
    }

    pub fn next(self) -> Self {
        match self {
            Self::Calm => Self::Stalled,
            Self::Stalled => Self::Fire,
            Self::Fire => Self::Playback,
            Self::Playback => Self::Calm,
            Self::AbFlight => Self::Calm,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub enum InputSource {
    #[default]
    Interactive,
    ScriptedControls,
    DirectFixture,
    LocalPlayback,
}

impl InputSource {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Interactive => "interactive",
            Self::ScriptedControls => "scripted_controls",
            Self::DirectFixture => "direct_fixture",
            Self::LocalPlayback => "local_playback",
        }
    }
}

/// Unified run identity and tick origin shared across all Living Ship subsystems.
#[derive(Clone, Debug, PartialEq)]
pub struct RunIdentity {
    pub run_id: u64,
    pub mode: LivingShipMode,
    pub origin_tick: u64,
    pub current_tick: u64,
    pub origin_sim_s: f64,
    pub current_sim_s: f64,
    pub seed: u64,
    pub input_source: InputSource,
}

impl Default for RunIdentity {
    fn default() -> Self {
        Self {
            run_id: 1,
            mode: LivingShipMode::Calm,
            origin_tick: 0,
            current_tick: 0,
            origin_sim_s: 0.0,
            current_sim_s: 0.0,
            seed: DEFAULT_FIRE_SEED,
            input_source: InputSource::Interactive,
        }
    }
}

impl RunIdentity {
    pub fn elapsed_ticks(&self) -> u64 {
        self.current_tick.saturating_sub(self.origin_tick)
    }

    pub fn elapsed_sim_s(&self) -> f64 {
        (self.current_sim_s - self.origin_sim_s).max(0.0)
    }
}

/// Presence of this resource enables all opt-in Living Ship trial hooks.
/// Normal starts and existing scenarios never insert this resource.
#[derive(Resource, Clone, Debug)]
pub struct LivingShipTrial {
    pub run: RunIdentity,
    pub reset_count: u64,
    pub fire_seed: u64,
    pub fire_source: Source,
    /// Separate flight A/B audition toggle (#359).
    pub ab_flight_active: bool,
    pub ab_flight_gentle: bool,
    /// True once initial start preset has been applied after `DevArea` spawned.
    pub initialized: bool,
}

impl LivingShipTrial {
    pub fn new(mode: LivingShipMode, input_source: InputSource) -> Self {
        Self {
            run: RunIdentity {
                run_id: 1,
                mode,
                origin_tick: 0,
                current_tick: 0,
                origin_sim_s: 0.0,
                current_sim_s: 0.0,
                seed: DEFAULT_FIRE_SEED,
                input_source,
            },
            reset_count: 0,
            fire_seed: DEFAULT_FIRE_SEED,
            fire_source: DEFAULT_FIRE_SOURCE,
            ab_flight_active: mode == LivingShipMode::AbFlight,
            ab_flight_gentle: false,
            initialized: false,
        }
    }
}

/// Request a clean reset (optionally switching mode). Processed by integration (#364).
#[derive(Message, Clone, Debug)]
pub struct LivingShipResetRequest {
    pub next_mode: Option<LivingShipMode>,
    pub input_source: Option<InputSource>,
    pub seed: Option<u64>,
    pub reason: String,
}

/// Broadcast by integration once a reset has restored authoritative state and incremented `run_id`.
/// Every lane clears loops, particles, stale actions, playback actors and observations on receipt.
#[derive(Message, Clone, Debug)]
pub struct LivingShipReset {
    pub new_run: RunIdentity,
}

/// Authoritative door state observed by sound, fire and telemetry.
#[derive(Resource, Default, Clone, Copy, Debug)]
pub struct DoorObserved {
    pub open: bool,
    /// 0.0 = shut, 1.0 = fully open (from `Slab::progress`).
    pub openness: f64,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub enum PumpLampState {
    #[default]
    Off,
    RunningLow,
    RunningHigh,
    StalledFault,
    Unpowered,
}

/// Authoritative + physical presentation state of the coolant pump (#360 supplies transforms/lever,
/// #359 reads mode/speed/flow/stalled, #363 observes read-only).
#[derive(Resource, Clone, Debug)]
pub struct PumpControlState {
    pub selected_mode: PumpMode,
    /// 0 = OFF, 1 = LOW, 2 = HIGH.
    pub lever_detent: u8,
    pub lever_angle_rad: f32,
    /// Mechanical needle target (0.0..1.0) strictly following simulated flow.
    pub needle_flow: f32,
    pub actual_flow: f64,
    pub pump_speed: f64,
    pub tank_pct: f64,
    pub condition: f64,
    pub powered: bool,
    pub stalled: bool,
    pub lamp_state: PumpLampState,
    pub handle_world_pos: Option<DVec3>,
    pub operator: Option<PlayerId>,
}

impl Default for PumpControlState {
    fn default() -> Self {
        Self {
            selected_mode: PumpMode::Low,
            lever_detent: 1,
            lever_angle_rad: 0.0,
            needle_flow: 0.0,
            actual_flow: 0.0,
            pump_speed: 0.0,
            tank_pct: 100.0,
            condition: 100.0,
            powered: true,
            stalled: false,
            lamp_state: PumpLampState::RunningLow,
            handle_world_pos: None,
            operator: None,
        }
    }
}

/// One-shot transition cues emitted once on accepted/refused state changes.
/// Audio (#359) is the sole action sound owner; Observations (#363) logs them read-only.
/// Readers must ignore cues whose `run_id != trial.run.run_id`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ActionCueKind {
    LeverDetent { from: u8, to: u8 },
    LeverRefused { attempted: u8 },
    ToggleFlipped { on: bool },
    GuardMoved { open: bool },
    ButtonPressed,
    ButtonBlockedByGuard,
    SlotInserted,
    SlotRemoved,
    SlotRefused,
    SprayStarted,
    SprayStopped,
    SprayDryClick,
    SprayHitFire,
    FireIgnited,
    FireExtinguished,
    DoorMoved { open: bool },
}

#[derive(Message, Clone, Debug)]
pub struct ActionCue {
    pub run_id: u64,
    pub tick: u64,
    pub sim_s: f64,
    pub kind: ActionCueKind,
    pub world_pos: Option<DVec3>,
    pub accepted: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub enum CrewPoseKind {
    #[default]
    Idle,
    Walk,
    Turn,
    LiftExtinguisher,
    AimExtinguisher,
    BraceSpray,
    ReleaseReturn,
    NeutralUnknown,
}

/// Observed state for a remote crew member or deterministic local playback actor (#362).
/// Fire presentation (#361) reads `nozzle_world_pos` / `nozzle_world_dir` when present.
#[derive(Clone, Debug)]
pub struct ObservedActorState {
    pub actor_id: u32,
    pub is_local_playback: bool,
    pub label: String,
    pub world_pos: DVec3,
    pub forward: DVec3,
    pub velocity_local: DVec3,
    pub pose: CrewPoseKind,
    pub nozzle_world_pos: Option<DVec3>,
    pub nozzle_world_dir: Option<DVec3>,
    pub spraying: bool,
    pub spray_dry: bool,
    /// `None` when live path cannot observe held item (must render neutral pose).
    pub has_extinguisher: Option<bool>,
}

#[derive(Resource, Default, Clone, Debug)]
pub struct ObservedActors {
    pub actors: Vec<ObservedActorState>,
}

/// Fire presentation summary published by #361 and read by #359 Audio and #363 Observations.
#[derive(Resource, Default, Clone, Debug)]
pub struct FireCueState {
    pub run_id: u64,
    pub active_flames: u32,
    pub total_intensity: f64,
    pub nearest_flame_world: Option<DVec3>,
    pub active_combustion_smoke: f32,
    pub damaged_machine_smoke: f32,
    pub residual_smoke: f32,
    pub spray_active: bool,
    pub spray_hitting_fire: bool,
    pub spray_dry: bool,
    pub spray_origin_world: Option<DVec3>,
    pub spray_landing_world: Option<DVec3>,
}

/// Presentation-side first-cue timestamps and live effect/voice counts.
/// Owned as shared write-back fields by each presentation owner; read-only for #363 and perf reports.
/// `None` explicitly means unknown / not yet presented (never zero).
#[derive(Resource, Default, Clone, Debug)]
pub struct PresentationCues {
    pub run_id: u64,
    pub first_fire_visual_tick: Option<u64>,
    pub first_fire_visual_wall_s: Option<f64>,
    pub first_fire_audio_tick: Option<u64>,
    pub first_fire_audio_wall_s: Option<f64>,
    pub first_spray_visual_tick: Option<u64>,
    pub first_pump_lever_visual_tick: Option<u64>,
    pub first_pump_audio_tick: Option<u64>,
    pub first_recovery_visual_tick: Option<u64>,
    pub live_voices: u32,
    pub peak_voices: u32,
    pub active_fire_emitters: u32,
    pub active_smoke_particles: u32,
    pub active_spray_particles: u32,
    pub active_fire_lights: u32,
    pub audio_peak_db: Option<f32>,
    pub crew_render_meshes: u32,
}

impl PresentationCues {
    pub fn reset(&mut self, run_id: u64) {
        *self = Self {
            run_id,
            ..Default::default()
        };
    }
}
