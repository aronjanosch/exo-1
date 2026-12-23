//! #359 Dynamic Sound Design lane for the Living Ship trial (branch `r358/sound`).
//!
//! Single unified pure-Rust procedural DSP engine (`LivingShipMixer`, 44.1 kHz, zero new crates)
//! driving BOTH:
//! - Live playback via a single continuous `bevy::audio::Source` stream in `window_plugin`
//! - Offline 16-bit PCM `.wav` verification renders (`render_living_ship_wav_samples`)
//! - Headless scenario stepping so `PresentationCues` (`live_voices`, `peak_voices`,
//!   `first_fire_audio_tick`, `first_pump_audio_tick`, `audio_peak_db`) stay live without audio hardware.
//!
//! Only active when `LivingShipTrial` exists. Normal starts and existing scenarios are unchanged.
//! Note: mix balance and timbre choices are start values (`TODO(initiator)`) verified numerically
//! and via exported `.wav` samples; desktop listening confirmation is required on hardware with audio.

use crate::dev_area::hull::ShipAir as EngineAir;
use crate::dev_area::layout::{place_of, source_at, walker_place, COOLANT_PUMP_AT, DOOR_AT, Place, REACTOR_AT};
use crate::dev_area::fire::{FireGrid, Sprays};
use crate::dev_area::ship::ReactorSim;
use crate::dev_area::DevArea;
use crate::env::PlanetRes;
use crate::living_ship::contract::{
    ActionCue, ActionCueKind, DoorObserved, FireCueState, LivingShipReset, LivingShipTrial,
    PresentationCues, PumpControlState,
};
use crate::settings::Settings;
use crate::walker::Player;
use bevy::audio::{AddAudioSource, ChannelCount, Decodable, PlaybackMode, SampleRate, Source, Volume};
use bevy::math::DVec3;
use bevy::prelude::*;
use flight_core::audio::{LayerLevels, ThrusterAudio, ThrusterAudioTuning, ThrusterSignal};
use reactor_core::Source as RoomSource;
use std::io::Write;
use std::path::Path;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

pub const SAMPLE_RATE: u32 = 44_100;
/// Explicit bounded voice pool: up to 6 continuous loop slots + up to 6 one-shot voices.
pub const MAX_LOOP_VOICES: usize = 6;
pub const MAX_ONESHOT_VOICES: usize = 6;
pub const MAX_VOICES: usize = MAX_LOOP_VOICES + MAX_ONESHOT_VOICES;

/// Distance ranges (metres) for smooth squared attenuation.
pub const REACTOR_RANGE_M: f64 = 20.0;
pub const PUMP_RANGE_M: f64 = 12.0;
pub const FIRE_RANGE_M: f64 = 12.0;
pub const CUE_RANGE_M: f64 = 14.0;

const LIVE_THRESHOLD: f32 = 0.001;
const AUDIBLE_CUE_THRESHOLD: f32 = 0.004;
const STREAM_CHUNK_FRAMES: usize = 256;
const MAX_HEADLESS_SAMPLES_PER_TICK: usize = 1024;
const AB_CYCLE_LEN_S: f64 = 9.0;

// ---- DSP building blocks (pure Rust, zero allocations) ----

#[derive(Clone, Debug)]
struct XorShift {
    state: u32,
}

impl XorShift {
    fn new(seed: u32) -> Self {
        Self { state: if seed == 0 { 0x9E37_79B9 } else { seed } }
    }

    /// Uniform white noise in [-1, 1].
    #[inline]
    fn next_f32(&mut self) -> f32 {
        let mut x = self.state;
        x ^= x << 13;
        x ^= x >> 17;
        x ^= x << 5;
        self.state = x;
        x as f32 / u32::MAX as f32 * 2.0 - 1.0
    }

    /// Uniform float in [0, 1).
    #[inline]
    fn next_unit(&mut self) -> f32 {
        let mut x = self.state;
        x ^= x << 13;
        x ^= x >> 17;
        x ^= x << 5;
        self.state = x;
        x as f32 / (u32::MAX as f32 + 1.0)
    }
}

#[derive(Clone, Debug, Default)]
struct OnePoleLp {
    y: f32,
    alpha: f32,
}

impl OnePoleLp {
    fn new(cutoff_hz: f32) -> Self {
        let mut f = Self::default();
        f.set_cutoff(cutoff_hz);
        f
    }

    #[inline]
    fn set_cutoff(&mut self, cutoff_hz: f32) {
        let fc = cutoff_hz.clamp(15.0, SAMPLE_RATE as f32 * 0.42);
        self.alpha = 1.0 - (-std::f32::consts::TAU * fc / SAMPLE_RATE as f32).exp();
    }

    #[inline]
    fn process(&mut self, x: f32) -> f32 {
        self.y += (x - self.y) * self.alpha;
        self.y
    }

    fn reset(&mut self) {
        self.y = 0.0;
    }
}

/// Unconditionally stable difference band-pass (two cascaded/subtracted 1-pole low-passes).
#[derive(Clone, Debug)]
struct SoftBandPass {
    lp_hi: OnePoleLp,
    lp_lo: OnePoleLp,
}

impl SoftBandPass {
    fn new(lo_hz: f32, hi_hz: f32) -> Self {
        Self {
            lp_hi: OnePoleLp::new(hi_hz),
            lp_lo: OnePoleLp::new(lo_hz),
        }
    }

    #[inline]
    fn set_band(&mut self, lo_hz: f32, hi_hz: f32) {
        self.lp_lo.set_cutoff(lo_hz);
        self.lp_hi.set_cutoff(hi_hz.max(lo_hz + 20.0));
    }

    #[inline]
    fn process(&mut self, x: f32) -> f32 {
        let hi = self.lp_hi.process(x);
        hi - self.lp_lo.process(hi)
    }

    fn reset(&mut self) {
        self.lp_hi.reset();
        self.lp_lo.reset();
    }
}

/// Smooth soft headroom limiter: linear up to +/-0.62, smoothly limiting toward +/-0.99.
#[inline]
pub fn soft_limit(x: f32) -> f32 {
    if !x.is_finite() {
        return 0.0;
    }
    const THRESH: f32 = 0.62;
    const CEIL: f32 = 0.99;
    let ax = x.abs();
    if ax <= THRESH {
        x
    } else {
        let headroom = CEIL - THRESH;
        let shaped = THRESH + headroom * ((ax - THRESH) / headroom).tanh();
        shaped.copysign(x).clamp(-CEIL, CEIL)
    }
}

#[inline]
fn slew_coeff(tau_s: f32) -> f32 {
    if tau_s <= 0.0 {
        1.0
    } else {
        1.0 - (-1.0 / (tau_s * SAMPLE_RATE as f32)).exp()
    }
}

#[inline]
fn distance_falloff(dist_m: f64, range_m: f64) -> f32 {
    if !dist_m.is_finite() || range_m <= 0.0 || dist_m >= range_m {
        return 0.0;
    }
    (1.0 - (dist_m.max(0.0) / range_m)).powi(2) as f32
}

/// Linear amplitude to dBFS; returns `None` for silence.
#[inline]
pub fn amp_to_db(amp: f32) -> Option<f32> {
    if amp <= 1e-6 || !amp.is_finite() {
        None
    } else {
        Some(20.0 * amp.log10())
    }
}

/// Compute door occlusion (0 = open/direct inside room, 1 = fully muffled outside) and
/// room-presence gain multiplier from `Place` and `door_openness` (0 = shut, 1 = open).
pub fn occlusion_params(place: Place, door_openness: f64) -> (f32, f32, f32) {
    let open = if door_openness.is_finite() {
        door_openness.clamp(0.0, 1.0) as f32
    } else {
        0.0
    };
    match place {
        Place::Engine => (0.0, 1.0, 4200.0),
        // The side rooms off the corridor sit behind the same door as the corridor.
        Place::Corridor | Place::Equipment | Place::Airlock | Place::Bridge => {
            // Even open door gives a slight room-boundary step; closed door seals behind bulkhead.
            let occl = (1.0 - open) * 0.92;
            let gain = 0.20 + 0.56 * open;
            let cutoff = 240.0 + 1950.0 * open.powf(1.3);
            (occl, gain, cutoff)
        }
        Place::Outside => (1.0, 0.055, 220.0),
    }
}

// ---- Mixer input snapshot & one-shots ----

#[derive(Clone, Debug)]
pub struct MixTarget {
    pub master: f32,
    pub place: Place,
    pub door_openness: f64,
    // Reactor
    pub reactor_power_on: bool,
    pub reactor_fission: f64,
    pub reactor_temp: f64,
    pub reactor_dist_m: f64,
    // Coolant pump (motor speed separate from actual liquid flow!)
    pub pump_powered: bool,
    pub pump_speed: f64,
    pub pump_actual_flow: f64,
    pub pump_stalled: bool,
    pub pump_dist_m: f64,
    // Fire (never driven by residual smoke!)
    pub fire_active: bool,
    pub fire_intensity: f64,
    pub fire_dist_m: f64,
    // Pressurized spray (only continuous when not dry)
    pub spray_active: bool,
    pub spray_hitting_fire: bool,
    pub spray_dry: bool,
    pub spray_dist_m: f64,
    // Isolated Flight A/B audition
    pub ab_flight_active: bool,
    pub ab_flight_gentle: bool,
}

impl Default for MixTarget {
    fn default() -> Self {
        Self {
            master: 0.5,
            place: Place::Corridor,
            door_openness: 0.0,
            reactor_power_on: false,
            reactor_fission: 0.0,
            reactor_temp: 50.0,
            reactor_dist_m: 10.0,
            pump_powered: true,
            pump_speed: 0.0,
            pump_actual_flow: 0.0,
            pump_stalled: false,
            pump_dist_m: 10.0,
            fire_active: false,
            fire_intensity: 0.0,
            fire_dist_m: 10.0,
            spray_active: false,
            spray_hitting_fire: false,
            spray_dry: false,
            spray_dist_m: 1.0,
            ab_flight_active: false,
            ab_flight_gentle: false,
        }
    }
}

#[derive(Clone, Debug)]
struct OneShotVoice {
    kind: ActionCueKind,
    n: u32,
    len: u32,
    gain: f32,
    phase: f32,
    phase2: f32,
    lp: OnePoleLp,
    lp2: OnePoleLp,
    rng: XorShift,
}

impl OneShotVoice {
    fn new(kind: ActionCueKind, gain: f32, seed: u32) -> Option<Self> {
        let dur_s = match kind {
            ActionCueKind::LeverDetent { .. } => 0.14,
            ActionCueKind::LeverRefused { .. } => 0.22,
            ActionCueKind::ToggleFlipped { .. } => 0.065,
            ActionCueKind::GuardMoved { .. } => 0.095,
            ActionCueKind::ButtonPressed => 0.055,
            ActionCueKind::ButtonBlockedByGuard => 0.14,
            ActionCueKind::SlotInserted => 0.16,
            ActionCueKind::SlotRemoved => 0.13,
            ActionCueKind::SlotRefused => 0.20,
            ActionCueKind::SprayStarted => 0.11,
            ActionCueKind::SprayStopped => 0.08,
            ActionCueKind::SprayDryClick => 0.09,
            ActionCueKind::SprayHitFire => 0.34,
            ActionCueKind::FireIgnited => 0.38,
            ActionCueKind::FireExtinguished => 0.55,
            ActionCueKind::DoorMoved { .. } => 0.65,
        };
        let len = (dur_s * SAMPLE_RATE as f32).ceil() as u32;
        if len == 0 || gain <= 0.0005 {
            return None;
        }
        Some(Self {
            kind,
            n: 0,
            len,
            gain: gain.clamp(0.0, 1.0),
            phase: 0.0,
            phase2: 0.0,
            lp: OnePoleLp::new(900.0),
            lp2: OnePoleLp::new(220.0),
            rng: XorShift::new(seed),
        })
    }

    #[inline]
    fn is_done(&self) -> bool {
        self.n >= self.len
    }

    /// Estimate remaining energy for voice stealing.
    fn priority_score(&self) -> f32 {
        let rem = 1.0 - (self.n as f32 / self.len as f32);
        self.gain * rem
    }

    #[inline]
    fn next_sample(&mut self) -> f32 {
        if self.n >= self.len {
            return 0.0;
        }
        let sr = SAMPLE_RATE as f32;
        let t = self.n as f32 / sr;
        let dur = self.len as f32 / sr;
        let tau = std::f32::consts::TAU;
        self.n += 1;
        // Global gentle edge fade prevents any start/end click.
        let fade_in = (t / 0.0025).min(1.0);
        let fade_out = ((dur - t) / 0.008).clamp(0.0, 1.0);

        let raw = match self.kind {
            ActionCueKind::LeverDetent { from, to } => {
                // Crisp mechanical latch tick + warm low detent clunk (slightly brighter going up).
                let up = if to >= from { 1.0 } else { -1.0 };
                let f_click = 1350.0 + 180.0 * up;
                let f_body = (195.0 + 25.0 * up) * (1.0 - 0.35 * (t / dur));
                self.phase += tau * f_click / sr;
                self.phase2 += tau * f_body / sr;
                let click = (-t * 145.0).exp() * (0.55 * self.phase.sin());
                let body = (-t * 36.0).exp() * (0.68 * self.phase2.sin());
                let w = self.rng.next_f32();
                self.lp.set_cutoff(1600.0);
                let mech = (-t * 95.0).exp() * self.lp.process(w) * 0.45;
                (click + body + mech) * 0.46
            }
            ActionCueKind::LeverRefused { .. } | ActionCueKind::SlotRefused => {
                // Soft muted double-knock refusal: warm rounded low bumps, clearly NOT a detent click.
                let bump = |tt: f32, f: f32| -> f32 {
                    if tt < 0.0 {
                        0.0
                    } else {
                        (-tt * 38.0).exp() * (tau * f * tt).sin()
                    }
                };
                let s = 0.72 * bump(t, 142.0) + 0.56 * bump(t - 0.075, 112.0);
                self.lp.set_cutoff(300.0);
                self.lp.process(s) * 0.44
            }
            ActionCueKind::ToggleFlipped { on } => {
                let f = if on { 1650.0 } else { 1120.0 };
                self.phase += tau * f / sr;
                self.phase2 += tau * (if on { 420.0 } else { 310.0 }) / sr;
                let snap = (-t * 190.0).exp() * self.phase.sin() * 0.65;
                let body = (-t * 90.0).exp() * self.phase2.sin() * 0.45;
                (snap + body) * 0.36
            }
            ActionCueKind::GuardMoved { open } => {
                let f = if open { 880.0 } else { 620.0 };
                self.phase += tau * f / sr;
                let w = self.rng.next_f32();
                self.lp.set_cutoff(if open { 1400.0 } else { 900.0 });
                let tick = (-t * 110.0).exp() * self.phase.sin() * 0.45;
                let clack = (-t * 60.0).exp() * self.lp.process(w) * 0.45;
                (tick + clack) * 0.34
            }
            ActionCueKind::ButtonPressed => {
                self.phase += tau * 980.0 / sr;
                self.phase2 += tau * 280.0 / sr;
                let s = (-t * 180.0).exp() * self.phase.sin() * 0.5
                    + (-t * 85.0).exp() * self.phase2.sin() * 0.4;
                s * 0.34
            }
            ActionCueKind::ButtonBlockedByGuard => {
                // Single dull muted tap on closed cover.
                self.phase += tau * 175.0 / sr;
                let s = (-t * 42.0).exp() * self.phase.sin();
                self.lp.set_cutoff(420.0);
                self.lp.process(s) * 0.38
            }
            ActionCueKind::SlotInserted => {
                // Firm seat click followed by low latch lock.
                let slide = (t / 0.06).min(1.0) * (-t * 32.0).exp();
                let w = self.rng.next_f32();
                self.lp.set_cutoff(750.0);
                let body = self.lp.process(w) * slide * 0.55;
                let t2 = (t - 0.055).max(0.0);
                let lock = if t >= 0.055 {
                    (-t2 * 48.0).exp()
                        * (0.65 * (tau * 210.0 * t2).sin() + 0.35 * (tau * 1180.0 * t2).sin())
                } else {
                    0.0
                };
                (body + lock) * 0.42
            }
            ActionCueKind::SlotRemoved => {
                self.phase += tau * 540.0 / sr;
                let click = (-t * 110.0).exp() * self.phase.sin() * 0.5;
                let w = self.rng.next_f32();
                self.lp.set_cutoff(950.0);
                let pull = (t / dur * std::f32::consts::PI).sin() * self.lp.process(w) * 0.42;
                (click + pull) * 0.36
            }
            ActionCueKind::SprayStarted => {
                let env = (t / 0.012).min(1.0) * (-t * 28.0).exp();
                let w = self.rng.next_f32();
                self.lp.set_cutoff(2400.0);
                self.lp2.set_cutoff(500.0);
                let hi = self.lp.process(w);
                env * (hi - self.lp2.process(hi)) * 0.55
            }
            ActionCueKind::SprayStopped => {
                let env = (-t * 48.0).exp();
                let w = self.rng.next_f32();
                self.lp.set_cutoff(1500.0);
                self.lp2.set_cutoff(350.0);
                let hi = self.lp.process(w);
                env * (hi - self.lp2.process(hi)) * 0.40
            }
            ActionCueKind::SprayDryClick => {
                // Crisp empty mechanical trigger click + tiny hollow puff (no pressurized stream).
                self.phase += tau * 2100.0 / sr;
                self.phase2 += tau * 460.0 / sr;
                let snap = (-t * 210.0).exp() * self.phase.sin() * 0.65;
                let hollow = (-t * 95.0).exp() * self.phase2.sin() * 0.32;
                let w = self.rng.next_f32();
                self.lp.set_cutoff(1800.0);
                self.lp2.set_cutoff(900.0);
                let puff = (t / 0.008).min(1.0) * (-t * 65.0).exp() * (self.lp.process(w) - self.lp2.process(w)) * 0.45;
                (snap + hollow + puff) * 0.40
            }
            ActionCueKind::SprayHitFire => {
                // Soft boiling steam response.
                let env = (t / 0.035).min(1.0) * (1.0 - t / dur).powf(1.5);
                let w = self.rng.next_f32();
                self.lp.set_cutoff(3400.0);
                self.lp2.set_cutoff(1100.0);
                let hi = self.lp.process(w);
                env * (hi - self.lp2.process(hi)) * 0.48
            }
            ActionCueKind::FireIgnited => {
                let env = (t / 0.04).min(1.0) * (1.0 - t / dur).powf(1.6);
                let f = 105.0 - 45.0 * (t / dur);
                self.phase += tau * f / sr;
                let w = self.rng.next_f32();
                self.lp.set_cutoff(420.0);
                env * (0.55 * self.phase.sin() + 0.65 * self.lp.process(w)) * 0.42
            }
            ActionCueKind::FireExtinguished => {
                let env = (t / 0.08).min(1.0) * (1.0 - t / dur).powf(1.8);
                let w = self.rng.next_f32();
                self.lp.set_cutoff(1900.0);
                self.lp2.set_cutoff(480.0);
                let hi = self.lp.process(w);
                env * (hi - self.lp2.process(hi)) * 0.30
            }
            ActionCueKind::DoorMoved { open } => {
                // Clean pneumatic bulkhead slide + subtle latch release/seal thump.
                let x = (t / dur).clamp(0.0, 1.0);
                let env = (x * std::f32::consts::PI).sin().powi(2);
                let w = self.rng.next_f32();
                let cutoff = if open {
                    260.0 + 480.0 * env
                } else {
                    580.0 - 300.0 * x
                };
                self.lp.set_cutoff(cutoff);
                self.lp2.set_cutoff(95.0);
                let lo = self.lp.process(w);
                let slide = (lo - self.lp2.process(lo)) * env * 0.72;
                let latch_t = if open { t } else { t - (dur - 0.14) };
                let latch = if latch_t >= 0.0 {
                    (-latch_t * 36.0).exp() * (tau * (if open { 210.0 } else { 115.0 }) * latch_t).sin() * 0.42
                } else {
                    0.0
                };
                (slide + latch) * 0.44
            }
        };

        raw * self.gain * fade_in * fade_out
    }
}

// ---- Core DSP Mixer Engine ----

/// Complete pure-Rust procedural mixer for Living Ship (#359).
/// Thread-shared between live Bevy audio stream and `Update`, and driven directly by
/// `render_living_ship_wav_samples` and unit tests.
pub struct LivingShipMixer {
    run_id: u64,
    target: MixTarget,
    rng: XorShift,

    // Smoothed control parameters (no zipper noise!)
    master_s: f32,
    occl_gain_s: f32,
    occl_cutoff_s: f32,
    reactor_gain_s: f32,
    reactor_temp_s: f32,
    motor_gain_s: f32,
    motor_speed_s: f32,
    strain_mix_s: f32,
    flow_gain_s: f32,
    flow_rate_s: f32,
    fire_gain_s: f32,
    fire_level_s: f32,
    spray_gain_s: f32,
    steam_mix_s: f32,
    ab_gain_s: f32,

    // Continuous oscillator phases (click-free across every change!)
    p_reactor: f32,
    p_reactor_lfo: f32,
    p_motor: f32,
    p_strain_lfo: f32,
    p_flow_lfo1: f32,
    p_flow_lfo2: f32,
    p_fire_lfo: f32,
    p_ab_hum: f32,
    p_ab_sub: f32,

    // Active micro-events inside continuous loops (bubble pings, fire pops)
    bubble_env: f32,
    bubble_phase: f32,
    bubble_freq: f32,
    pop_env: f32,
    pop_phase: f32,
    pop_freq: f32,

    // Filters
    reactor_lp: OnePoleLp,
    motor_lp: OnePoleLp,
    motor_dc: OnePoleLp,
    flow_body: SoftBandPass,
    flow_rush: SoftBandPass,
    fire_roar: SoftBandPass,
    fire_pop_bp: SoftBandPass,
    spray_bp: SoftBandPass,
    steam_bp: SoftBandPass,
    room_occl_lp1: OnePoleLp,
    room_occl_lp2: OnePoleLp,
    spray_occl_lp: OnePoleLp,
    ab_rumble_lp1: OnePoleLp,
    ab_rumble_lp2: OnePoleLp,
    ab_hiss_bp: SoftBandPass,
    ab_roar_lp: OnePoleLp,
    ab_gentle_lp: OnePoleLp,

    // Flight A/B audition sequencer using flight_core::audio::ThrusterAudio
    ab_baseline_engine: ThrusterAudio,
    ab_gentle_engine: ThrusterAudio,
    ab_time_s: f64,
    ab_step_accum: u32,
    ab_levels: LayerLevels,

    // Bounded one-shot voice pool
    oneshots: Vec<OneShotVoice>,

    // Telemetry / PresentationCues state
    pub live_voices: u32,
    pub peak_voices: u32,
    pub max_abs_sample: f32,
    pub fire_audible_now: bool,
    pub pump_audible_now: bool,
    pub total_samples: u64,
}

/// Gentle living-ship tuning for A/B flight audition (does NOT modify `flight_core` defaults).
pub fn gentle_flight_tuning() -> ThrusterAudioTuning {
    ThrusterAudioTuning {
        rumble_attack: 0.14,
        rumble_release: 0.85,
        idle: 0.035,
        rumble_forward: 0.48,
        rumble_share: 0.18,
        hiss_attack: 0.09,
        hiss_release: 0.55,
        spool_up: 0.90,
        spool_down: 1.05,
    }
}

/// Audition cycle: idle/hover -> forward thrust -> coast -> boost -> settle.
pub fn flight_ab_signal(cycle_t_s: f64) -> ThrusterSignal {
    let t = cycle_t_s.rem_euclid(AB_CYCLE_LEN_S);
    if t < 1.5 {
        ThrusterSignal { thrust: [0.0, 0.0, -0.15], boost: false, parked: false }
    } else if t < 4.0 {
        ThrusterSignal { thrust: [0.0, 0.0, -0.85], boost: false, parked: false }
    } else if t < 5.5 {
        ThrusterSignal { thrust: [0.0, 0.0, 0.0], boost: false, parked: false }
    } else if t < 7.5 {
        ThrusterSignal { thrust: [0.0, 0.0, -1.0], boost: true, parked: false }
    } else {
        ThrusterSignal { thrust: [0.0, 0.0, 0.0], boost: false, parked: false }
    }
}

impl LivingShipMixer {
    pub fn new(run_id: u64) -> Self {
        Self {
            run_id,
            target: MixTarget::default(),
            rng: XorShift::new(0x3590_0001 ^ (run_id as u32)),
            master_s: 0.5,
            occl_gain_s: 0.14,
            occl_cutoff_s: 300.0,
            reactor_gain_s: 0.0,
            reactor_temp_s: 50.0,
            motor_gain_s: 0.0,
            motor_speed_s: 0.0,
            strain_mix_s: 0.0,
            flow_gain_s: 0.0,
            flow_rate_s: 0.0,
            fire_gain_s: 0.0,
            fire_level_s: 0.0,
            spray_gain_s: 0.0,
            steam_mix_s: 0.0,
            ab_gain_s: 0.0,
            p_reactor: 0.0,
            p_reactor_lfo: 0.0,
            p_motor: 0.0,
            p_strain_lfo: 0.0,
            p_flow_lfo1: 0.0,
            p_flow_lfo2: 0.0,
            p_fire_lfo: 0.0,
            p_ab_hum: 0.0,
            p_ab_sub: 0.0,
            bubble_env: 0.0,
            bubble_phase: 0.0,
            bubble_freq: 420.0,
            pop_env: 0.0,
            pop_phase: 0.0,
            pop_freq: 1400.0,
            reactor_lp: OnePoleLp::new(260.0),
            motor_lp: OnePoleLp::new(780.0),
            motor_dc: OnePoleLp::new(18.0),
            flow_body: SoftBandPass::new(210.0, 560.0),
            flow_rush: SoftBandPass::new(500.0, 1280.0),
            fire_roar: SoftBandPass::new(120.0, 480.0),
            fire_pop_bp: SoftBandPass::new(850.0, 2200.0),
            spray_bp: SoftBandPass::new(620.0, 2100.0),
            steam_bp: SoftBandPass::new(1450.0, 3600.0),
            room_occl_lp1: OnePoleLp::new(300.0),
            room_occl_lp2: OnePoleLp::new(300.0),
            spray_occl_lp: OnePoleLp::new(3400.0),
            ab_rumble_lp1: OnePoleLp::new(110.0),
            ab_rumble_lp2: OnePoleLp::new(110.0),
            ab_hiss_bp: SoftBandPass::new(450.0, 2900.0),
            ab_roar_lp: OnePoleLp::new(260.0),
            ab_gentle_lp: OnePoleLp::new(820.0),
            ab_baseline_engine: ThrusterAudio::new(ThrusterAudioTuning::default()),
            ab_gentle_engine: ThrusterAudio::new(gentle_flight_tuning()),
            ab_time_s: 0.0,
            ab_step_accum: 0,
            ab_levels: LayerLevels::default(),
            oneshots: Vec::with_capacity(MAX_ONESHOT_VOICES),
            live_voices: 0,
            peak_voices: 0,
            max_abs_sample: 0.0,
            fire_audible_now: false,
            pump_audible_now: false,
            total_samples: 0,
        }
    }

    pub fn run_id(&self) -> u64 {
        self.run_id
    }

    pub fn set_target(&mut self, target: MixTarget) {
        self.target = target;
    }

    /// Snap smoothed values directly to current target (used for deterministic offline WAV renders).
    pub fn snap_to_target(&mut self) {
        let t = &self.target;
        let (_occl, gain, cutoff) = occlusion_params(t.place, t.door_openness);
        self.master_s = t.master.clamp(0.0, 1.0);
        self.occl_gain_s = gain;
        self.occl_cutoff_s = cutoff;
        self.room_occl_lp1.set_cutoff(cutoff);
        self.room_occl_lp2.set_cutoff(cutoff);
        let (rg, rt, mg, ms, sm, fg, fr, fire_g, fire_l, sg, stm, abg) = self.compute_layer_targets();
        self.reactor_gain_s = rg;
        self.reactor_temp_s = rt;
        self.motor_gain_s = mg;
        self.motor_speed_s = ms;
        self.strain_mix_s = sm;
        self.flow_gain_s = fg;
        self.flow_rate_s = fr;
        self.fire_gain_s = fire_g;
        self.fire_level_s = fire_l;
        self.spray_gain_s = sg;
        self.steam_mix_s = stm;
        self.ab_gain_s = abg;
    }

    /// Cleanly silence all active loops, drop all one-shots, reset telemetry, and adopt `new_run_id`.
    pub fn reset(&mut self, new_run_id: u64) {
        self.run_id = new_run_id;
        self.oneshots.clear();
        self.reactor_gain_s = 0.0;
        self.motor_gain_s = 0.0;
        self.strain_mix_s = 0.0;
        self.flow_gain_s = 0.0;
        self.fire_gain_s = 0.0;
        self.spray_gain_s = 0.0;
        self.steam_mix_s = 0.0;
        self.ab_gain_s = 0.0;
        self.bubble_env = 0.0;
        self.pop_env = 0.0;
        self.reactor_lp.reset();
        self.motor_lp.reset();
        self.motor_dc.reset();
        self.flow_body.reset();
        self.flow_rush.reset();
        self.fire_roar.reset();
        self.fire_pop_bp.reset();
        self.spray_bp.reset();
        self.steam_bp.reset();
        self.room_occl_lp1.reset();
        self.room_occl_lp2.reset();
        self.spray_occl_lp.reset();
        self.ab_rumble_lp1.reset();
        self.ab_rumble_lp2.reset();
        self.ab_hiss_bp.reset();
        self.ab_roar_lp.reset();
        self.ab_gentle_lp.reset();
        self.ab_baseline_engine = ThrusterAudio::new(ThrusterAudioTuning::default());
        self.ab_gentle_engine = ThrusterAudio::new(gentle_flight_tuning());
        self.ab_time_s = 0.0;
        self.ab_step_accum = 0;
        self.ab_levels = LayerLevels::default();
        self.target.fire_active = false;
        self.target.fire_intensity = 0.0;
        self.target.spray_active = false;
        self.target.spray_hitting_fire = false;
        self.target.ab_flight_active = false;
        self.live_voices = 0;
        self.peak_voices = 0;
        self.max_abs_sample = 0.0;
        self.fire_audible_now = false;
        self.pump_audible_now = false;
    }

    pub fn active_oneshots(&self) -> usize {
        self.oneshots.len()
    }

    /// Trigger an action cue only if `cue_run_id == self.run_id`. Returns `true` if spawned.
    pub fn trigger_cue(&mut self, cue_run_id: u64, kind: ActionCueKind, dist_m: f64) -> bool {
        if cue_run_id != self.run_id {
            return false;
        }
        let dist_gain = distance_falloff(dist_m, CUE_RANGE_M);
        // Door moves and local hand interactions should remain audible cleanly across doorway.
        let base_gain = match kind {
            ActionCueKind::DoorMoved { .. } => 0.58 * dist_gain.max(0.32),
            ActionCueKind::SprayDryClick | ActionCueKind::SprayStarted | ActionCueKind::SprayStopped => {
                0.62 * dist_gain.max(0.45)
            }
            ActionCueKind::SprayHitFire => 0.52 * dist_gain.max(0.28),
            ActionCueKind::FireIgnited | ActionCueKind::FireExtinguished => {
                let (_, occ_g, _) = occlusion_params(self.target.place, self.target.door_openness);
                0.55 * dist_gain.max(0.2) * occ_g.max(0.22)
            }
            _ => 0.65 * dist_gain.max(0.35),
        };
        let seed = self.rng.state ^ (self.total_samples as u32);
        let Some(voice) = OneShotVoice::new(kind, base_gain, seed) else {
            return false;
        };
        // Enforce bounded one-shot voice cap; evict lowest-energy voice when full.
        if self.oneshots.len() >= MAX_ONESHOT_VOICES {
            if let Some((idx, _)) = self
                .oneshots
                .iter()
                .enumerate()
                .min_by(|a, b| a.1.priority_score().total_cmp(&b.1.priority_score()))
            {
                self.oneshots.remove(idx);
            }
        }
        self.oneshots.push(voice);
        self.update_voice_counts();
        true
    }

    fn compute_layer_targets(&self) -> (f32, f32, f32, f32, f32, f32, f32, f32, f32, f32, f32, f32) {
        let t = &self.target;
        let reactor_f = distance_falloff(t.reactor_dist_m, REACTOR_RANGE_M);
        let pump_f = distance_falloff(t.pump_dist_m, PUMP_RANGE_M);
        let fire_f = distance_falloff(t.fire_dist_m, FIRE_RANGE_M);
        let spray_f = distance_falloff(t.spray_dist_m, 10.0);

        let reactor_gain = if t.reactor_power_on {
            0.16 * (t.reactor_fission / 100.0).clamp(0.0, 1.0) as f32 * reactor_f
        } else {
            0.0
        };
        let reactor_temp = t.reactor_temp.clamp(20.0, 150.0) as f32;

        let speed = if t.pump_speed.is_finite() { t.pump_speed.clamp(0.0, 1.5) } else { 0.0 };
        let flow = if t.pump_actual_flow.is_finite() { t.pump_actual_flow.clamp(0.0, 1.0) } else { 0.0 };

        let (motor_gain, strain_mix) = if !t.pump_powered {
            (0.0, 0.0)
        } else if t.pump_stalled {
            // Unmistakable strained lugging motor when HIGH selected with little/no real flow.
            (0.22 * pump_f, 1.0)
        } else if speed > 0.01 || flow > 0.01 {
            let norm = (speed / 1.2).clamp(0.0, 1.2) as f32;
            (0.14 * (0.28 + 0.72 * norm) * pump_f, 0.0)
        } else {
            (0.0, 0.0)
        };

        // Coolant liquid flow is driven STRICTLY by actual_flow (silent when stalled at flow=0!).
        let flow_gain = if flow > 0.005 {
            0.25 * (flow as f32).powf(0.85) * pump_f
        } else {
            0.0
        };

        // Fire crackle driven strictly by active flame intensity (never residual smoke!).
        let (fire_gain, fire_level) = if t.fire_active && t.fire_intensity > 0.001 {
            let norm = (t.fire_intensity / 2.0).clamp(0.05, 1.0) as f32;
            (0.32 * (0.30 + 0.70 * norm) * fire_f, norm)
        } else {
            (0.0, 0.0)
        };

        // Working pressurized spray (dry empty click never runs continuous spray loop).
        let (spray_gain, steam_mix) = if t.spray_active && !t.spray_dry {
            (0.23 * spray_f.max(0.15), if t.spray_hitting_fire { 1.0 } else { 0.0 })
        } else {
            (0.0, 0.0)
        };

        let ab_gain = if t.ab_flight_active { 1.0 } else { 0.0 };

        (
            reactor_gain,
            reactor_temp,
            motor_gain,
            speed as f32,
            strain_mix,
            flow_gain,
            flow as f32,
            fire_gain,
            fire_level,
            spray_gain,
            steam_mix,
            ab_gain,
        )
    }

    fn update_voice_counts(&mut self) {
        let mut loops = 0u32;
        if self.reactor_gain_s > LIVE_THRESHOLD {
            loops += 1;
        }
        if self.motor_gain_s > LIVE_THRESHOLD {
            loops += 1;
        }
        if self.flow_gain_s > LIVE_THRESHOLD {
            loops += 1;
        }
        if self.fire_gain_s > LIVE_THRESHOLD {
            loops += 1;
        }
        if self.spray_gain_s > LIVE_THRESHOLD {
            loops += 1;
        }
        if self.ab_gain_s > LIVE_THRESHOLD {
            loops += 1;
        }
        let oneshots = self.oneshots.len().min(MAX_ONESHOT_VOICES) as u32;
        let total = (loops + oneshots).min(MAX_VOICES as u32);
        self.live_voices = total;
        if total > self.peak_voices {
            self.peak_voices = total;
        }
    }

    #[inline]
    pub fn next_sample(&mut self) -> f32 {
        let sr = SAMPLE_RATE as f32;
        let tau = std::f32::consts::TAU;
        self.total_samples = self.total_samples.saturating_add(1);

        let (_, occ_gain_t, occ_cut_t) = occlusion_params(self.target.place, self.target.door_openness);
        let (rg_t, rt_t, mg_t, ms_t, sm_t, fg_t, fr_t, fire_g_t, fire_l_t, sg_t, stm_t, abg_t) =
            self.compute_layer_targets();

        // Smooth per-sample parameter slewing (zero zipper clicks).
        let k_fast = slew_coeff(0.035);
        let k_med = slew_coeff(0.085);
        let k_fire = slew_coeff(if fire_g_t > self.fire_gain_s { 0.055 } else { 0.16 });
        let k_spray = slew_coeff(if sg_t > self.spray_gain_s { 0.03 } else { 0.09 });
        let k_master = slew_coeff(0.02);

        let master_t = if self.target.master.is_finite() {
            self.target.master.clamp(0.0, 1.0)
        } else {
            0.0
        };
        // Mute immediately snaps to exact silence once target is 0 (no lingering faint tail in tests/mute).
        self.master_s = if master_t == 0.0 {
            0.0
        } else {
            self.master_s + (master_t - self.master_s) * k_master
        };
        self.occl_gain_s += (occ_gain_t - self.occl_gain_s) * k_med;
        self.occl_cutoff_s += (occ_cut_t - self.occl_cutoff_s) * k_med;
        self.reactor_gain_s += (rg_t - self.reactor_gain_s) * k_med;
        self.reactor_temp_s += (rt_t - self.reactor_temp_s) * k_med;
        self.motor_gain_s += (mg_t - self.motor_gain_s) * k_med;
        self.motor_speed_s += (ms_t - self.motor_speed_s) * k_med;
        self.strain_mix_s += (sm_t - self.strain_mix_s) * k_med;
        self.flow_gain_s += (fg_t - self.flow_gain_s) * k_med;
        self.flow_rate_s += (fr_t - self.flow_rate_s) * k_med;
        self.fire_gain_s += (fire_g_t - self.fire_gain_s) * k_fire;
        self.fire_level_s += (fire_l_t - self.fire_level_s) * k_med;
        self.spray_gain_s += (sg_t - self.spray_gain_s) * k_spray;
        self.steam_mix_s += (stm_t - self.steam_mix_s) * k_fast;
        self.ab_gain_s += (abg_t - self.ab_gain_s) * k_fast;

        // 1. Warm reactor hum (50–68 Hz fundamental + gentle harmonics, preserves speech space).
        let reactor_sample = if self.reactor_gain_s > LIVE_THRESHOLD {
            let temp_norm = ((self.reactor_temp_s - 50.0) / 50.0).clamp(0.0, 1.0);
            let f0 = 50.0 + 18.0 * temp_norm;
            self.p_reactor = (self.p_reactor + tau * f0 / sr).rem_euclid(tau * 2.0);
            self.p_reactor_lfo = (self.p_reactor_lfo + tau * 0.34 / sr).rem_euclid(tau);
            let breathe = 0.92 + 0.08 * self.p_reactor_lfo.sin();
            let raw = 0.60 * self.p_reactor.sin()
                + 0.24 * (self.p_reactor * 2.0).sin()
                + 0.14 * (self.p_reactor * 0.5).sin()
                + 0.06 * (self.p_reactor * 3.0).sin();
            self.reactor_lp.process(raw) * breathe * self.reactor_gain_s
        } else {
            self.reactor_lp.reset();
            0.0
        };

        // 2. Coolant pump motor (smooth running harmonic bed vs labored stalled torque struggle).
        let motor_sample = if self.motor_gain_s > LIVE_THRESHOLD {
            let norm_spd = (self.motor_speed_s / 1.2).clamp(0.0, 1.25);
            let f_run = 64.0 + 74.0 * norm_spd;
            self.p_strain_lfo = (self.p_strain_lfo + tau * 3.6 / sr).rem_euclid(tau);
            let strain_wave = 0.5 + 0.5 * self.p_strain_lfo.sin();
            let f_stall = 76.0 + 6.5 * self.p_strain_lfo.sin();
            let f_eff = f_run + (f_stall - f_run) * self.strain_mix_s;
            self.p_motor = (self.p_motor + tau * f_eff / sr).rem_euclid(tau);

            let run_wave = 0.62 * self.p_motor.sin()
                + 0.24 * (self.p_motor * 2.0).sin()
                + 0.08 * (self.p_motor * 3.0).sin()
                + 0.04 * self.rng.next_f32();
            // Asymmetric soft-saturated strain waveform + pulsing torque struggle (non-screechy!).
            let stall_raw = (self.p_motor.sin()
                + 0.42 * (self.p_motor * 2.0).sin()
                + 0.28 * (self.p_motor * 3.0).sin()
                + 0.14)
                * 1.45;
            let stall_wave =
                (stall_raw.tanh() + 0.12 * self.rng.next_f32()) * (0.48 + 0.52 * strain_wave * strain_wave);
            let dc_free_stall = stall_wave - self.motor_dc.process(stall_wave);
            let blend = run_wave + (dc_free_stall - run_wave) * self.strain_mix_s;
            self.motor_lp.set_cutoff(680.0 + 270.0 * self.strain_mix_s);
            self.motor_lp.process(blend) * self.motor_gain_s
        } else {
            self.motor_lp.reset();
            0.0
        };

        // 3. Separate coolant liquid flow layer (strictly follows actual_flow; silent when stalled!).
        let flow_sample = if self.flow_gain_s > LIVE_THRESHOLD {
            self.p_flow_lfo1 = (self.p_flow_lfo1 + tau * 0.73 / sr).rem_euclid(tau);
            self.p_flow_lfo2 = (self.p_flow_lfo2 + tau * 1.37 / sr).rem_euclid(tau);
            let w = self.rng.next_f32();
            self.flow_body.set_band(200.0 + 60.0 * self.flow_rate_s, 540.0 + 180.0 * self.flow_rate_s);
            self.flow_rush.set_band(520.0 + 140.0 * self.flow_rate_s, 1150.0 + 480.0 * self.flow_rate_s);
            let body = self.flow_body.process(w) * (0.76 + 0.24 * self.p_flow_lfo1.sin()) * 2.1;
            let rush = self.flow_rush.process(w) * (0.68 + 0.32 * self.p_flow_lfo2.sin()) * 1.65;

            // Gentle fluid bubble pings scale with flow rate.
            if self.bubble_env < 0.002 && self.rng.next_unit() < (0.00018 + 0.00065 * self.flow_rate_s) {
                self.bubble_env = 0.22 + 0.18 * self.rng.next_unit();
                self.bubble_freq = 360.0 + 260.0 * self.rng.next_unit();
                self.bubble_phase = 0.0;
            }
            let bubble = if self.bubble_env > 0.001 {
                self.bubble_freq += 1200.0 / sr;
                self.bubble_phase += tau * self.bubble_freq / sr;
                self.bubble_env *= 0.9975;
                self.bubble_phase.sin() * self.bubble_env
            } else {
                0.0
            };
            (body + rush + bubble * 0.45) * self.flow_gain_s
        } else {
            self.flow_body.reset();
            self.flow_rush.reset();
            self.bubble_env = 0.0;
            0.0
        };

        // 4. Locatable fire crackle (active flame only — never residual smoke!).
        let fire_sample = if self.fire_gain_s > LIVE_THRESHOLD {
            self.p_fire_lfo = (self.p_fire_lfo + tau * 2.1 / sr).rem_euclid(tau);
            let w = self.rng.next_f32();
            let flicker = 0.72 + 0.28 * self.p_fire_lfo.sin();
            let roar = self.fire_roar.process(w) * flicker * 2.3;

            // Sparse crisp crackle pops scaled by active flame intensity.
            let pop_prob = (0.00008 + 0.00042 * self.fire_level_s) * self.fire_level_s.max(0.2);
            if self.pop_env < 0.01 && self.rng.next_unit() < pop_prob {
                self.pop_env = 0.45 + 0.55 * self.rng.next_unit();
                self.pop_freq = 950.0 + 1100.0 * self.rng.next_unit();
                self.pop_phase = 0.0;
            }
            let pop = if self.pop_env > 0.001 {
                self.pop_phase += tau * self.pop_freq / sr;
                self.pop_env *= 0.986;
                let imp = (self.pop_phase.sin() * 0.65 + self.rng.next_f32() * 0.35) * self.pop_env;
                self.fire_pop_bp.process(imp) * 2.2
            } else {
                0.0
            };
            (roar * 0.85 + pop * 0.95) * self.fire_gain_s
        } else {
            self.fire_roar.reset();
            self.fire_pop_bp.reset();
            self.pop_env = 0.0;
            0.0
        };

        // Engine-room acoustic bus with smooth 2-pole door occlusion filter!
        let room_raw = reactor_sample + motor_sample + flow_sample + fire_sample;
        self.room_occl_lp1.set_cutoff(self.occl_cutoff_s);
        self.room_occl_lp2.set_cutoff(self.occl_cutoff_s);
        let room_bus = if self.occl_cutoff_s >= 3800.0 {
            self.room_occl_lp1.process(room_raw) * self.occl_gain_s
        } else {
            self.room_occl_lp2.process(self.room_occl_lp1.process(room_raw)) * self.occl_gain_s
        };

        // 5. Working pressurized spray + soft boiling steam when hitting fire.
        let spray_sample = if self.spray_gain_s > LIVE_THRESHOLD {
            let w = self.rng.next_f32();
            let rush = self.spray_bp.process(w) * 1.9;
            let steam = self.steam_bp.process(w) * 1.5 * self.steam_mix_s;
            let cut = 1200.0 + 2400.0 * self.occl_gain_s.clamp(0.0, 1.0);
            self.spray_occl_lp.set_cutoff(cut);
            self.spray_occl_lp.process(rush + steam) * self.spray_gain_s
        } else {
            self.spray_bp.reset();
            self.steam_bp.reset();
            0.0
        };

        // 6. Isolated Flight A/B Audition Bus using flight_core::audio::ThrusterAudio.
        let ab_sample = if self.ab_gain_s > LIVE_THRESHOLD {
            // Update ThrusterAudio at 60 Hz equivalent inside DSP clock.
            self.ab_step_accum += 1;
            let step_samples = SAMPLE_RATE / 60;
            if self.ab_step_accum >= step_samples {
                let dt = self.ab_step_accum as f64 / SAMPLE_RATE as f64;
                self.ab_step_accum = 0;
                self.ab_time_s = (self.ab_time_s + dt).rem_euclid(AB_CYCLE_LEN_S);
                let sig = flight_ab_signal(self.ab_time_s);
                self.ab_levels = if self.target.ab_flight_gentle {
                    self.ab_gentle_engine.step(sig, dt)
                } else {
                    self.ab_baseline_engine.step(sig, dt)
                };
            }
            let lv = self.ab_levels;
            let hiss_sum = (lv.hiss[0] + lv.hiss[1] + lv.hiss[2] + lv.hiss[3] + lv.hiss[4] + lv.hiss[5]) as f32;
            let w = self.rng.next_f32();
            let s = if self.target.ab_flight_gentle {
                // B: Gentler living-ship sound set (warm turbine body, sculpted air hiss, controlled swell).
                let f_turb = 62.0 + 38.0 * lv.rumble as f32 + 24.0 * lv.boost as f32;
                self.p_ab_hum = (self.p_ab_hum + tau * f_turb / sr).rem_euclid(tau);
                self.p_ab_sub = (self.p_ab_sub + tau * (f_turb * 0.5) / sr).rem_euclid(tau);
                let hum = (0.58 * self.p_ab_hum.sin() + 0.25 * self.p_ab_sub.sin() + 0.10 * (2.0 * self.p_ab_hum).sin())
                    * (lv.rumble as f32)
                    * 0.14;
                self.ab_hiss_bp.set_band(340.0, 1450.0);
                let hiss = self.ab_hiss_bp.process(w) * hiss_sum * 0.11;
                let roar = self.ab_roar_lp.process(w) * (lv.boost as f32) * 0.16
                    + (0.35 * self.p_ab_hum.sin()) * (lv.boost as f32) * 0.08;
                self.ab_gentle_lp.process(hum + hiss + roar)
            } else {
                // A: Baseline broadband noise-heavy thruster character scaled safely for audition.
                self.ab_rumble_lp1.set_cutoff(130.0);
                self.ab_rumble_lp2.set_cutoff(130.0);
                let rumble = self.ab_rumble_lp2.process(self.ab_rumble_lp1.process(w)) * 4.2 * (lv.rumble as f32) * 0.20;
                self.ab_hiss_bp.set_band(650.0, 3800.0);
                let hiss = self.ab_hiss_bp.process(w) * hiss_sum * 0.30;
                self.ab_roar_lp.set_cutoff(420.0);
                self.p_ab_hum = (self.p_ab_hum + tau * 55.0 / sr).rem_euclid(tau);
                let roar = (self.ab_roar_lp.process(w) * 2.2 + 0.25 * self.p_ab_hum.sin()) * (lv.boost as f32) * 0.26;
                rumble + hiss + roar
            };
            s * self.ab_gain_s
        } else {
            self.ab_time_s = 0.0;
            self.ab_step_accum = 0;
            self.ab_rumble_lp1.reset();
            self.ab_rumble_lp2.reset();
            self.ab_hiss_bp.reset();
            self.ab_roar_lp.reset();
            self.ab_gentle_lp.reset();
            0.0
        };

        // 7. Bounded one-shot voices.
        let mut oneshot_sum = 0.0f32;
        self.oneshots.retain_mut(|v| {
            let s = v.next_sample();
            oneshot_sum += s;
            !v.is_done()
        });

        // Update audibility latches for PresentationCues.
        let fire_eff = (self.fire_gain_s * self.occl_gain_s * self.master_s).abs();
        let pump_eff = ((self.motor_gain_s + self.flow_gain_s) * self.occl_gain_s * self.master_s).abs();
        self.fire_audible_now = fire_eff > AUDIBLE_CUE_THRESHOLD;
        self.pump_audible_now = pump_eff > AUDIBLE_CUE_THRESHOLD;
        self.update_voice_counts();

        if self.master_s == 0.0 {
            return 0.0;
        }
        let mixed = (room_bus + spray_sample + ab_sample + oneshot_sum) * self.master_s;
        let out = soft_limit(mixed);
        let a = out.abs();
        if a > self.max_abs_sample {
            self.max_abs_sample = a;
        }
        out
    }

    /// Render `n` samples directly (used by headless stepping, WAV export, and tests).
    pub fn render_into(&mut self, buf: &mut [f32]) {
        for s in buf.iter_mut() {
            *s = self.next_sample();
        }
    }

    /// Advance internal DSP state without allocating (used in headless scenarios).
    pub fn advance_headless(&mut self, count: usize) {
        for _ in 0..count {
            let _ = self.next_sample();
        }
    }
}

// ---- Bevy audio source adapter ----

#[derive(Asset, TypePath, Clone)]
pub struct LivingShipAudio {
    mixer: Arc<Mutex<LivingShipMixer>>,
    attached: Arc<AtomicBool>,
}

pub struct MixerStream {
    mixer: Arc<Mutex<LivingShipMixer>>,
    buf: [f32; STREAM_CHUNK_FRAMES],
    idx: usize,
    len: usize,
}

impl Iterator for MixerStream {
    type Item = f32;

    fn next(&mut self) -> Option<f32> {
        if self.idx >= self.len {
            self.idx = 0;
            self.len = STREAM_CHUNK_FRAMES;
            if let Ok(mut guard) = self.mixer.try_lock() {
                guard.render_into(&mut self.buf);
            } else {
                // Non-blocking fallback avoids stalling audio thread on brief Update lock.
                self.buf.fill(0.0);
            }
        }
        let s = self.buf[self.idx];
        self.idx += 1;
        Some(s)
    }
}

impl Source for MixerStream {
    fn current_span_len(&self) -> Option<usize> {
        None
    }

    fn channels(&self) -> ChannelCount {
        ChannelCount::new(1).unwrap()
    }

    fn sample_rate(&self) -> SampleRate {
        SampleRate::new(SAMPLE_RATE).unwrap()
    }

    fn total_duration(&self) -> Option<Duration> {
        None
    }
}

impl Decodable for LivingShipAudio {
    type Decoder = MixerStream;

    fn decoder(&self) -> MixerStream {
        self.attached.store(true, Ordering::Relaxed);
        MixerStream {
            mixer: self.mixer.clone(),
            buf: [0.0; STREAM_CHUNK_FRAMES],
            idx: 0,
            len: 0,
        }
    }
}

// ---- Bevy ECS resources & systems ----

#[derive(Resource)]
pub struct LivingShipAudioState {
    mixer: Arc<Mutex<LivingShipMixer>>,
    attached: Arc<AtomicBool>,
    fire_cue_recorded_run: Option<u64>,
    pump_cue_recorded_run: Option<u64>,
    last_spray_event_on: bool,
}

impl Default for LivingShipAudioState {
    fn default() -> Self {
        Self {
            mixer: Arc::new(Mutex::new(LivingShipMixer::new(1))),
            attached: Arc::new(AtomicBool::new(false)),
            fire_cue_recorded_run: None,
            pump_cue_recorded_run: None,
            last_spray_event_on: false,
        }
    }
}

impl LivingShipAudioState {
    pub fn snapshot_stats(&self) -> (u32, u32, Option<f32>) {
        if let Ok(m) = self.mixer.lock() {
            (m.live_voices, m.peak_voices, amp_to_db(m.max_abs_sample))
        } else {
            (0, 0, None)
        }
    }
}

#[derive(Component)]
struct LivingShipMixPlayer;

fn setup_window_audio(
    mut commands: Commands,
    mut assets: ResMut<Assets<LivingShipAudio>>,
    state: Res<LivingShipAudioState>,
) {
    let handle = assets.add(LivingShipAudio {
        mixer: state.mixer.clone(),
        attached: state.attached.clone(),
    });
    commands.spawn((
        AudioPlayer(handle),
        PlaybackSettings {
            mode: PlaybackMode::Loop,
            volume: Volume::Linear(1.0),
            ..default()
        },
        LivingShipMixPlayer,
    ));
}

fn handle_resets(
    mut resets: MessageReader<LivingShipReset>,
    mut state: ResMut<LivingShipAudioState>,
    mut pres: ResMut<PresentationCues>,
) {
    let Some(last) = resets.read().last() else { return };
    let new_run_id = last.new_run.run_id;
    state.fire_cue_recorded_run = None;
    state.pump_cue_recorded_run = None;
    state.last_spray_event_on = false;
    if let Ok(mut mixer) = state.mixer.lock() {
        mixer.reset(new_run_id);
    }
    pres.run_id = new_run_id;
    pres.first_fire_audio_tick = None;
    pres.first_fire_audio_wall_s = None;
    pres.first_pump_audio_tick = None;
    pres.live_voices = 0;
    pres.peak_voices = 0;
    pres.audio_peak_db = None;
}

/// Authoritative active fire intensity and nearest flame world position.
/// Uses `FireCueState` when published for the current run, falling back cleanly to `EngineAir` + `FireGrid`.
/// Residual smoke NEVER activates fire crackle.
fn resolve_active_fire(
    run_id: u64,
    fire_cue: Option<&FireCueState>,
    air: Option<&EngineAir>,
    grid: Option<&FireGrid>,
    area: Option<&DevArea>,
    planet: Option<&PlanetRes>,
    listener_pos: Option<DVec3>,
) -> (bool, f64, f64) {
    if let Some(fc) = fire_cue {
        if fc.run_id == run_id {
            if fc.active_flames > 0 && fc.total_intensity > 0.001 {
                let dist = match (listener_pos, fc.nearest_flame_world) {
                    (Some(me), Some(at)) => (at - me).length(),
                    _ => 4.0,
                };
                return (true, fc.total_intensity, dist);
            }
            // If #361 published zero active flames for this run, residual smoke must NOT crackle.
            if fc.residual_smoke > 0.0 && air.is_none_or(|a| a.deck.fires().is_empty()) {
                return (false, 0.0, FIRE_RANGE_M);
            }
        }
    }

    let mut total_intensity = 0.0f64;
    let mut best_dist = FIRE_RANGE_M + 1.0;
    let mut any_active = false;

    if let Some(air) = air {
        for f in air.deck.fires() {
            if f.size > 0.005 {
                any_active = true;
                total_intensity += f.size;
                let dist = match (listener_pos, area, planet) {
                    (Some(me), Some(a), Some(p)) => {
                        a.ground(p, [f.pos.x, f.pos.y], 0.3).map_or(6.0, |(w, _)| (w - me).length())
                    }
                    _ => 4.0,
                };
                if dist < best_dist {
                    best_dist = dist;
                }
            }
        }
    }

    if let Some(grid) = grid {
        for c in grid.0.burning() {
            if c.intensity > 0.005 {
                any_active = true;
                total_intensity += c.intensity;
                let dist = match (listener_pos, area, planet) {
                    (Some(me), Some(a), Some(p)) => {
                        a.ground(p, [c.centre.x, c.centre.y], 0.3).map_or(6.0, |(w, _)| (w - me).length())
                    }
                    _ => 4.0,
                };
                if dist < best_dist {
                    best_dist = dist;
                }
            }
        }
    }

    if any_active {
        (true, total_intensity, best_dist)
    } else {
        (false, 0.0, FIRE_RANGE_M)
    }
}

#[allow(clippy::too_many_arguments)]
fn update_mixer(
    time: Res<Time>,
    trial: Res<LivingShipTrial>,
    settings: Res<Settings>,
    door_obs: Res<DoorObserved>,
    pump: Res<PumpControlState>,
    fire_cue: Option<Res<FireCueState>>,
    (sim, air, grid, sprays): (
        Option<Res<ReactorSim>>,
        Option<Res<EngineAir>>,
        Option<Res<FireGrid>>,
        Option<Res<Sprays>>,
    ),
    (area, planet, players): (
        Option<Res<DevArea>>,
        Option<Res<PlanetRes>>,
        Query<&Player>,
    ),
    mut cues: MessageReader<ActionCue>,
    mut state: ResMut<LivingShipAudioState>,
    mut pres: ResMut<PresentationCues>,
) {
    let run_id = trial.run.run_id;
    let listener_pos = players.single().ok().map(|p| p.w.pos);

    let place = match (listener_pos, area.as_deref(), planet.as_deref()) {
        (Some(me), Some(a), Some(p)) => walker_place(a, p, me).unwrap_or(Place::Corridor),
        _ => place_of(crate::living_ship::contract::CORRIDOR_START),
    };

    let dist_to_area = |xy: [f64; 2]| -> f64 {
        match (listener_pos, area.as_deref(), planet.as_deref()) {
            (Some(me), Some(a), Some(p)) => {
                a.ground(p, xy, 0.8).map_or(6.0, |(w, _)| (w - me).length())
            }
            _ => 6.0,
        }
    };

    let reactor_dist_m = dist_to_area(REACTOR_AT);
    let pump_dist_m = match (listener_pos, pump.handle_world_pos) {
        (Some(me), Some(hp)) => (hp - me).length(),
        _ => dist_to_area(COOLANT_PUMP_AT),
    };

    let (reactor_power_on, reactor_fission, reactor_temp) = sim.as_ref().map_or(
        (pump.powered, 0.0, 50.0),
        |s| (s.room.reactor().power_on(), s.room.reactor().injection(), s.room.reactor().heat()),
    );

    let (fire_active, fire_intensity, fire_dist_m) = resolve_active_fire(
        run_id,
        fire_cue.as_deref(),
        air.as_deref(),
        grid.as_deref(),
        area.as_deref(),
        planet.as_deref(),
        listener_pos,
    );

    // Spray active either from #361 FireCueState (current run), ActionCue SprayStarted/Stopped, or Sprays resource.
    let (spray_active, spray_hitting_fire, spray_dry, spray_dist_m) =
        if let Some(fc) = fire_cue.as_deref().filter(|fc| fc.run_id == run_id && (fc.spray_active || fc.spray_dry)) {
            let d = match (listener_pos, fc.spray_origin_world) {
                (Some(me), Some(o)) => (o - me).length(),
                _ => 1.0,
            };
            (fc.spray_active && !fc.spray_dry, fc.spray_hitting_fire, fc.spray_dry, d)
        } else if sprays.as_deref().is_some_and(|sp| !sp.0.is_empty()) {
            let d = listener_pos
                .and_then(|me| {
                    sprays
                        .as_deref()
                        .and_then(|sp| sp.0.values().map(|s| (DVec3::from_array(s.eye) - me).length()).min_by(f64::total_cmp))
                })
                .unwrap_or(1.0);
            (true, fire_active, false, d)
        } else {
            (state.last_spray_event_on, false, false, 1.0)
        };

    // Consume cues strictly matching current run_id (late/reset cues are discarded).
    let pending_cues: Vec<ActionCue> = cues.read().cloned().collect();
    let mut spray_on = state.last_spray_event_on;

    let (did_reset, live_voices, peak_voices, peak_db, fire_audible, pump_audible) = {
        let Ok(mut mixer) = state.mixer.lock() else { return };
        let mut did_reset = false;
        if mixer.run_id() != run_id {
            mixer.reset(run_id);
            spray_on = false;
            did_reset = true;
        }

        for cue in pending_cues {
            if cue.run_id != run_id {
                continue;
            }
            match cue.kind {
                ActionCueKind::SprayStarted => spray_on = true,
                ActionCueKind::SprayStopped | ActionCueKind::SprayDryClick => spray_on = false,
                _ => {}
            }
            let dist = match (listener_pos, cue.world_pos) {
                (Some(me), Some(w)) => (w - me).length(),
                (_, _) => match cue.kind {
                    ActionCueKind::DoorMoved { .. } => dist_to_area(DOOR_AT),
                    ActionCueKind::LeverDetent { .. } | ActionCueKind::LeverRefused { .. } => pump_dist_m,
                    ActionCueKind::FireIgnited | ActionCueKind::FireExtinguished => {
                        dist_to_area(source_at(RoomSource::Junction(0)))
                    }
                    _ => 1.2,
                },
            };
            mixer.trigger_cue(cue.run_id, cue.kind, dist);
        }

        let target = MixTarget {
            master: settings.master(),
            place,
            door_openness: door_obs.openness,
            reactor_power_on,
            reactor_fission,
            reactor_temp,
            reactor_dist_m,
            pump_powered: pump.powered,
            pump_speed: pump.pump_speed,
            pump_actual_flow: pump.actual_flow,
            pump_stalled: pump.stalled,
            pump_dist_m,
            fire_active,
            fire_intensity,
            fire_dist_m,
            spray_active: spray_active || spray_on,
            spray_hitting_fire,
            spray_dry,
            spray_dist_m,
            ab_flight_active: trial.ab_flight_active,
            ab_flight_gentle: trial.ab_flight_gentle,
        };
        mixer.set_target(target);

        // In headless mode (no audio thread pulling MixerStream), step the exact DSP mixer
        // directly so PresentationCues reflect real voice counts, cue latencies, and peak dB.
        if !state.attached.load(Ordering::Relaxed) {
            let n = ((time.delta_secs_f64().clamp(0.0, 0.05) * SAMPLE_RATE as f64).round() as usize)
                .min(MAX_HEADLESS_SAMPLES_PER_TICK)
                .max(64);
            mixer.advance_headless(n);
        }

        (
            did_reset,
            mixer.live_voices,
            mixer.peak_voices,
            amp_to_db(mixer.max_abs_sample),
            mixer.fire_audible_now,
            mixer.pump_audible_now,
        )
    };

    if did_reset {
        state.fire_cue_recorded_run = None;
        state.pump_cue_recorded_run = None;
    }
    state.last_spray_event_on = spray_on;

    // Write back PresentationCues cleanly (never reset another lane's fields).
    pres.run_id = run_id;
    pres.live_voices = live_voices;
    pres.peak_voices = pres.peak_voices.max(peak_voices);
    pres.audio_peak_db = peak_db;
    if fire_audible && state.fire_cue_recorded_run != Some(run_id) {
        state.fire_cue_recorded_run = Some(run_id);
        pres.first_fire_audio_tick = Some(trial.run.current_tick);
        pres.first_fire_audio_wall_s = Some(time.elapsed_secs_f64());
    }
    if pump_audible && state.pump_cue_recorded_run != Some(run_id) {
        state.pump_cue_recorded_run = Some(run_id);
        pres.first_pump_audio_tick = Some(trial.run.current_tick);
    }
}

pub fn plugin(app: &mut App) {
    app.init_resource::<LivingShipAudioState>();
    app.add_systems(
        Update,
        (handle_resets, update_mixer)
            .chain()
            .in_set(crate::phases::Frame::Input),
    );
}

pub fn window_plugin(app: &mut App) {
    app.add_audio_source::<LivingShipAudio>();
    app.add_systems(Startup, setup_window_audio);
}

// ---- Offline WAV export & DSP verification (pure Rust, zero new crates) ----

#[derive(Clone, Debug)]
pub struct SampleStats {
    pub file: String,
    pub duration_s: f32,
    pub samples: usize,
    pub rms: f32,
    pub rms_db: Option<f32>,
    pub peak: f32,
    pub peak_db: Option<f32>,
    pub low_band_rms: f32,
    pub mid_band_rms: f32,
    pub high_band_rms: f32,
    pub clip_count: usize,
}

#[derive(Clone, Debug)]
pub struct AudioVerificationReport {
    pub sample_rate: u32,
    pub max_voices: usize,
    pub samples: Vec<SampleStats>,
}

/// Write mono 16-bit PCM RIFF/WAVE file from float samples in [-1, 1].
pub fn write_wav_mono_i16(path: &Path, sample_rate: u32, samples: &[f32]) -> std::io::Result<()> {
    let data_bytes = (samples.len() * 2) as u32;
    let riff_size = 36u32.saturating_add(data_bytes);
    let byte_rate = sample_rate * 2;
    let mut f = std::fs::File::create(path)?;
    f.write_all(b"RIFF")?;
    f.write_all(&riff_size.to_le_bytes())?;
    f.write_all(b"WAVE")?;
    f.write_all(b"fmt ")?;
    f.write_all(&16u32.to_le_bytes())?; // PCM fmt chunk size
    f.write_all(&1u16.to_le_bytes())?; // audio format: PCM
    f.write_all(&1u16.to_le_bytes())?; // channels: mono
    f.write_all(&sample_rate.to_le_bytes())?;
    f.write_all(&byte_rate.to_le_bytes())?;
    f.write_all(&2u16.to_le_bytes())?; // block align
    f.write_all(&16u16.to_le_bytes())?; // bits per sample
    f.write_all(b"data")?;
    f.write_all(&data_bytes.to_le_bytes())?;
    for &s in samples {
        let clamped = s.clamp(-0.9999, 0.9999);
        let q = (clamped * i16::MAX as f32).round() as i16;
        f.write_all(&q.to_le_bytes())?;
    }
    Ok(())
}

/// Measure broadband + 3-band RMS (low < 250 Hz, mid 250–1800 Hz, high > 1800 Hz) and clipping.
pub fn measure_samples(file: &str, samples: &[f32]) -> SampleStats {
    let n = samples.len().max(1) as f32;
    let mut sum_sq = 0.0f64;
    let mut peak = 0.0f32;
    let mut clips = 0usize;
    let mut lp_low = OnePoleLp::new(250.0);
    let mut lp_mid = OnePoleLp::new(1800.0);
    let mut low_sq = 0.0f64;
    let mut mid_sq = 0.0f64;
    let mut high_sq = 0.0f64;

    for &s in samples {
        let fs = s as f64;
        sum_sq += fs * fs;
        let a = s.abs();
        if a > peak {
            peak = a;
        }
        if a > 0.99 {
            clips += 1;
        }
        let lo = lp_low.process(s);
        let lo_mid = lp_mid.process(s);
        let mid = lo_mid - lo;
        let hi = s - lo_mid;
        low_sq += (lo as f64) * (lo as f64);
        mid_sq += (mid as f64) * (mid as f64);
        high_sq += (hi as f64) * (hi as f64);
    }
    let rms = (sum_sq / n as f64).sqrt() as f32;
    SampleStats {
        file: file.to_string(),
        duration_s: samples.len() as f32 / SAMPLE_RATE as f32,
        samples: samples.len(),
        rms,
        rms_db: amp_to_db(rms),
        peak,
        peak_db: amp_to_db(peak),
        low_band_rms: (low_sq / n as f64).sqrt() as f32,
        mid_band_rms: (mid_sq / n as f64).sqrt() as f32,
        high_band_rms: (high_sq / n as f64).sqrt() as f32,
        clip_count: clips,
    }
}

fn render_steady(target: MixTarget, duration_s: f32) -> Vec<f32> {
    let mut mixer = LivingShipMixer::new(1);
    mixer.set_target(target);
    mixer.snap_to_target();
    let n = (duration_s * SAMPLE_RATE as f32) as usize;
    let mut out = vec![0.0f32; n];
    mixer.render_into(&mut out);
    out
}

/// Render all 11 Living Ship listening & verification `.wav` samples from the EXACT live DSP mixer.
pub fn render_living_ship_wav_samples(out_dir: &Path) -> std::io::Result<AudioVerificationReport> {
    std::fs::create_dir_all(out_dir)?;
    let mut stats = Vec::with_capacity(11);

    let mut push = |name: &str, buf: &[f32]| -> std::io::Result<()> {
        write_wav_mono_i16(&out_dir.join(name), SAMPLE_RATE, buf)?;
        stats.push(measure_samples(name, buf));
        Ok(())
    };

    let calm_inside = MixTarget {
        master: 1.0,
        place: Place::Engine,
        door_openness: 0.0,
        reactor_power_on: true,
        reactor_fission: 45.0,
        reactor_temp: 58.0,
        reactor_dist_m: 3.5,
        pump_powered: true,
        pump_speed: 0.55,
        pump_actual_flow: 0.42,
        pump_stalled: false,
        pump_dist_m: 3.0,
        ..Default::default()
    };

    // 01: Inside calm LOW
    push("01_inside_calm_low.wav", &render_steady(calm_inside.clone(), 4.0))?;

    // 02: Inside HIGH running (motor fast + strong liquid flow)
    let high_running = MixTarget {
        reactor_fission: 78.0,
        reactor_temp: 74.0,
        pump_speed: 1.15,
        pump_actual_flow: 0.96,
        pump_stalled: false,
        ..calm_inside.clone()
    };
    push("02_inside_high_running.wav", &render_steady(high_running, 4.0))?;

    // 03: Inside HIGH stalled (strained lugging motor + ZERO liquid flow)
    let high_stalled = MixTarget {
        reactor_fission: 78.0,
        reactor_temp: 84.0,
        pump_speed: 0.0,
        pump_actual_flow: 0.0,
        pump_stalled: true,
        ..calm_inside.clone()
    };
    push("03_inside_high_stalled.wav", &render_steady(high_stalled, 4.0))?;

    // 04: Corridor door open
    let corridor_open = MixTarget {
        place: Place::Corridor,
        door_openness: 1.0,
        reactor_dist_m: 7.5,
        pump_dist_m: 8.0,
        ..calm_inside.clone()
    };
    push("04_corridor_door_open.wav", &render_steady(corridor_open, 4.0))?;

    // 05: Corridor door closed
    let corridor_closed = MixTarget {
        place: Place::Corridor,
        door_openness: 0.0,
        reactor_dist_m: 7.5,
        pump_dist_m: 8.0,
        ..calm_inside.clone()
    };
    push("05_corridor_door_closed.wav", &render_steady(corridor_closed, 4.0))?;

    // 06: Active fire crackle inside room
    let fire_active = MixTarget {
        fire_active: true,
        fire_intensity: 1.25,
        fire_dist_m: 2.5,
        ..calm_inside.clone()
    };
    push("06_fire_active_crackle.wav", &render_steady(fire_active, 4.5))?;

    // 07: Working pressurized spray vs dry empty click
    {
        let mut m = LivingShipMixer::new(1);
        m.set_target(MixTarget {
            master: 1.0,
            place: Place::Engine,
            door_openness: 1.0,
            reactor_power_on: true,
            reactor_fission: 35.0,
            reactor_dist_m: 4.5,
            pump_powered: true,
            pump_speed: 0.45,
            pump_actual_flow: 0.35,
            pump_dist_m: 4.0,
            fire_active: true,
            fire_intensity: 0.9,
            fire_dist_m: 2.5,
            spray_active: true,
            spray_hitting_fire: true,
            spray_dry: false,
            spray_dist_m: 1.0,
            ..Default::default()
        });
        m.snap_to_target();
        let n = (4.5 * SAMPLE_RATE as f32) as usize;
        let mut buf = vec![0.0f32; n];
        m.trigger_cue(1, ActionCueKind::SprayStarted, 0.8);
        m.trigger_cue(1, ActionCueKind::SprayHitFire, 2.2);
        let split1 = (1.9 * SAMPLE_RATE as f32) as usize;
        m.render_into(&mut buf[..split1]);
        // Stop spray & drop fire
        m.target.spray_active = false;
        m.target.spray_hitting_fire = false;
        m.target.fire_active = false;
        m.target.fire_intensity = 0.0;
        m.trigger_cue(1, ActionCueKind::SprayStopped, 0.8);
        let split2 = (2.7 * SAMPLE_RATE as f32) as usize;
        m.render_into(&mut buf[split1..split2]);
        // Dry clicks
        m.target.spray_dry = true;
        m.trigger_cue(1, ActionCueKind::SprayDryClick, 0.8);
        let split3 = (3.4 * SAMPLE_RATE as f32) as usize;
        m.render_into(&mut buf[split2..split3]);
        m.trigger_cue(1, ActionCueKind::SprayDryClick, 0.8);
        m.render_into(&mut buf[split3..]);
        push("07_spray_working_vs_dry.wav", &buf)?;
    }

    // 08: Lever detent clicks vs soft muted refusal cues
    {
        let mut m = LivingShipMixer::new(1);
        m.set_target(MixTarget { master: 1.0, place: Place::Engine, ..Default::default() });
        m.snap_to_target();
        let n = (3.6 * SAMPLE_RATE as f32) as usize;
        let mut buf = vec![0.0f32; n];
        let seg = (0.72 * SAMPLE_RATE as f32) as usize;
        m.trigger_cue(1, ActionCueKind::LeverDetent { from: 0, to: 1 }, 0.9);
        m.render_into(&mut buf[..seg]);
        m.trigger_cue(1, ActionCueKind::LeverDetent { from: 1, to: 2 }, 0.9);
        m.render_into(&mut buf[seg..seg * 2]);
        m.trigger_cue(1, ActionCueKind::LeverRefused { attempted: 2 }, 0.9);
        m.render_into(&mut buf[seg * 2..seg * 3]);
        m.trigger_cue(1, ActionCueKind::ButtonBlockedByGuard, 0.9);
        m.render_into(&mut buf[seg * 3..seg * 4]);
        m.trigger_cue(1, ActionCueKind::ToggleFlipped { on: true }, 0.9);
        m.render_into(&mut buf[seg * 4..]);
        push("08_lever_detent_vs_refused.wav", &buf)?;
    }

    // 09: Recovery after fire (active fire -> extinguished -> calm residual smoke silence)
    {
        let mut m = LivingShipMixer::new(1);
        m.set_target(MixTarget {
            fire_active: true,
            fire_intensity: 1.1,
            fire_dist_m: 2.5,
            ..calm_inside.clone()
        });
        m.snap_to_target();
        let n = (5.0 * SAMPLE_RATE as f32) as usize;
        let mut buf = vec![0.0f32; n];
        let split1 = (1.8 * SAMPLE_RATE as f32) as usize;
        m.render_into(&mut buf[..split1]);
        m.target.fire_active = false;
        m.target.fire_intensity = 0.0;
        m.trigger_cue(1, ActionCueKind::FireExtinguished, 2.5);
        m.render_into(&mut buf[split1..]);
        push("09_recovery_after_fire.wav", &buf)?;
    }

    // 10: Isolated Flight A/B — Baseline (A)
    {
        let target = MixTarget {
            master: 1.0,
            place: Place::Engine,
            door_openness: 1.0,
            ab_flight_active: true,
            ab_flight_gentle: false,
            ..Default::default()
        };
        push("10_flight_ab_baseline.wav", &render_steady(target, AB_CYCLE_LEN_S as f32))?;
    }

    // 11: Isolated Flight A/B — Gentle Living-Ship (B)
    {
        let target = MixTarget {
            master: 1.0,
            place: Place::Engine,
            door_openness: 1.0,
            ab_flight_active: true,
            ab_flight_gentle: true,
            ..Default::default()
        };
        push("11_flight_ab_gentle.wav", &render_steady(target, AB_CYCLE_LEN_S as f32))?;
    }

    Ok(AudioVerificationReport {
        sample_rate: SAMPLE_RATE,
        max_voices: MAX_VOICES,
        samples: stats,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn rms(buf: &[f32]) -> f32 {
        (buf.iter().map(|s| s * s).sum::<f32>() / buf.len().max(1) as f32).sqrt()
    }

    #[test]
    fn door_occlusion_attenuates_machinery_from_corridor_closed_vs_open_vs_inside() {
        let base = MixTarget {
            master: 1.0,
            reactor_power_on: true,
            reactor_fission: 75.0,
            reactor_temp: 70.0,
            reactor_dist_m: 4.5,
            pump_powered: true,
            pump_speed: 1.0,
            pump_actual_flow: 0.85,
            pump_dist_m: 4.5,
            ..Default::default()
        };
        let inside = render_steady(MixTarget { place: Place::Engine, door_openness: 0.0, ..base.clone() }, 1.5);
        let open = render_steady(MixTarget { place: Place::Corridor, door_openness: 1.0, reactor_dist_m: 7.0, pump_dist_m: 7.0, ..base.clone() }, 1.5);
        let closed = render_steady(MixTarget { place: Place::Corridor, door_openness: 0.0, reactor_dist_m: 7.0, pump_dist_m: 7.0, ..base }, 1.5);

        let (r_in, r_open, r_closed) = (rms(&inside), rms(&open), rms(&closed));
        assert!(r_in > r_open, "inside RMS ({r_in:.4}) should exceed corridor open ({r_open:.4})");
        assert!(
            r_open > r_closed * 3.0,
            "corridor open RMS ({r_open:.4}) should be >3x closed ({r_closed:.4})"
        );
        // Mid and high-band share should drop sharply when door closes (2-pole low-pass muffle).
        let s_open = measure_samples("open", &open);
        let s_closed = measure_samples("closed", &closed);
        let mid_ratio_open = s_open.mid_band_rms / s_open.rms.max(1e-6);
        let mid_ratio_closed = s_closed.mid_band_rms / s_closed.rms.max(1e-6);
        let hi_ratio_open = s_open.high_band_rms / s_open.rms.max(1e-6);
        let hi_ratio_closed = s_closed.high_band_rms / s_closed.rms.max(1e-6);
        assert!(
            mid_ratio_open > mid_ratio_closed * 1.30 && hi_ratio_open > hi_ratio_closed * 2.5,
            "closed door should muffle mids/highs: mid open={mid_ratio_open:.3} closed={mid_ratio_closed:.3}, hi open={hi_ratio_open:.3} closed={hi_ratio_closed:.3}"
        );
    }

    #[test]
    fn high_running_is_distinct_from_high_stalled() {
        let common = MixTarget {
            master: 1.0,
            place: Place::Engine,
            reactor_power_on: false,
            pump_powered: true,
            pump_dist_m: 2.5,
            ..Default::default()
        };
        let running = render_steady(
            MixTarget {
                pump_speed: 1.15,
                pump_actual_flow: 0.96,
                pump_stalled: false,
                ..common.clone()
            },
            2.5,
        );
        let stalled = render_steady(
            MixTarget {
                pump_speed: 0.0,
                pump_actual_flow: 0.0,
                pump_stalled: true,
                ..common
            },
            2.5,
        );
        let sr = measure_samples("running", &running);
        let ss = measure_samples("stalled", &stalled);
        // Running has strong liquid flow energy in mid/high bands; stalled is concentrated in low-mid lugging.
        assert!(
            sr.high_band_rms > ss.high_band_rms * 2.0,
            "running should have much more liquid rush high-band energy: run={:.5} vs stall={:.5}",
            sr.high_band_rms,
            ss.high_band_rms
        );
        assert!(sr.mid_band_rms > 0.008 && ss.rms > 0.015, "both running and stalled must be clearly audible");
        assert!(
            (sr.low_band_rms / sr.rms - ss.low_band_rms / ss.rms).abs() > 0.12,
            "running vs stalled spectral balance must differ clearly: run_low_ratio={:.3}, stall_low_ratio={:.3}",
            sr.low_band_rms / sr.rms,
            ss.low_band_rms / ss.rms
        );
    }

    #[test]
    fn active_fire_crackle_dies_cleanly_and_ignores_residual_smoke() {
        let mut m = LivingShipMixer::new(1);
        m.set_target(MixTarget {
            master: 1.0,
            place: Place::Engine,
            fire_active: true,
            fire_intensity: 1.2,
            fire_dist_m: 2.0,
            ..Default::default()
        });
        m.snap_to_target();
        let mut active = vec![0.0f32; SAMPLE_RATE as usize];
        m.render_into(&mut active);
        assert!(rms(&active) > 0.02, "active fire must be clearly audible");

        // Fire extinguished -> residual smoke check via resolve_active_fire.
        let fc = FireCueState {
            run_id: 1,
            active_flames: 0,
            total_intensity: 0.0,
            residual_smoke: 0.9,
            ..Default::default()
        };
        let (is_active, intensity, _) = resolve_active_fire(1, Some(&fc), None, None, None, None, None);
        assert!(!is_active && intensity == 0.0, "residual smoke must NEVER keep fire active");

        m.target.fire_active = false;
        m.target.fire_intensity = 0.0;
        let mut tail = vec![0.0f32; SAMPLE_RATE as usize * 2];
        m.render_into(&mut tail);
        let end_rms = rms(&tail[tail.len() - 4410..]);
        assert!(end_rms < 0.0005, "fire crackle must decay to silence, got tail RMS {end_rms:.6}");
    }

    #[test]
    fn dry_spray_differs_from_working_spray_and_refused_differs_from_detent() {
        // Working spray vs dry click
        let mut mw = LivingShipMixer::new(1);
        mw.set_target(MixTarget {
            master: 1.0,
            place: Place::Engine,
            spray_active: true,
            spray_dry: false,
            spray_dist_m: 1.0,
            ..Default::default()
        });
        mw.snap_to_target();
        let mut work_buf = vec![0.0f32; SAMPLE_RATE as usize / 2];
        mw.render_into(&mut work_buf);

        let mut md = LivingShipMixer::new(1);
        md.set_target(MixTarget {
            master: 1.0,
            place: Place::Engine,
            spray_active: false,
            spray_dry: true,
            spray_dist_m: 1.0,
            ..Default::default()
        });
        md.snap_to_target();
        md.trigger_cue(1, ActionCueKind::SprayDryClick, 1.0);
        let mut dry_buf = vec![0.0f32; SAMPLE_RATE as usize / 2];
        md.render_into(&mut dry_buf);

        let rw = rms(&work_buf[work_buf.len() / 2..]);
        let rd = rms(&dry_buf[dry_buf.len() / 2..]);
        assert!(rw > 0.02, "working spray must sustain");
        assert!(rd < 0.001, "dry spray must not sustain pressurized hiss, got {rd:.5}");

        // Detent vs refused cue
        let mut m_det = LivingShipMixer::new(1);
        m_det.set_target(MixTarget { master: 1.0, place: Place::Engine, ..Default::default() });
        m_det.snap_to_target();
        m_det.trigger_cue(1, ActionCueKind::LeverDetent { from: 0, to: 1 }, 0.8);
        let mut det_buf = vec![0.0f32; (0.25 * SAMPLE_RATE as f32) as usize];
        m_det.render_into(&mut det_buf);

        let mut m_ref = LivingShipMixer::new(1);
        m_ref.set_target(MixTarget { master: 1.0, place: Place::Engine, ..Default::default() });
        m_ref.snap_to_target();
        m_ref.trigger_cue(1, ActionCueKind::LeverRefused { attempted: 2 }, 0.8);
        let mut ref_buf = vec![0.0f32; (0.25 * SAMPLE_RATE as f32) as usize];
        m_ref.render_into(&mut ref_buf);

        let sd = measure_samples("detent", &det_buf);
        let sr = measure_samples("refused", &ref_buf);
        assert!(sd.rms > 0.01 && sr.rms > 0.01, "both cues must be audible");
        assert!(
            sd.high_band_rms > sr.high_band_rms * 2.0,
            "detent click must have crisper high-frequency snap than soft muted refusal: det_hi={:.5}, ref_hi={:.5}",
            sd.high_band_rms,
            sr.high_band_rms
        );
    }

    #[test]
    fn bounded_voices_no_clipping_loop_smoothness_mute_and_reset_isolation() {
        let mut m = LivingShipMixer::new(10);
        m.set_target(MixTarget {
            master: 1.0,
            place: Place::Engine,
            door_openness: 1.0,
            reactor_power_on: true,
            reactor_fission: 100.0,
            reactor_temp: 100.0,
            reactor_dist_m: 1.0,
            pump_powered: true,
            pump_speed: 1.4,
            pump_actual_flow: 1.0,
            pump_dist_m: 1.0,
            fire_active: true,
            fire_intensity: 2.0,
            fire_dist_m: 1.0,
            spray_active: true,
            spray_hitting_fire: true,
            spray_dist_m: 1.0,
            ab_flight_active: true,
            ab_flight_gentle: false,
            ..Default::default()
        });
        m.snap_to_target();

        // Spam 20 cues — voice pool MUST stay strictly bounded at MAX_VOICES (12).
        for i in 0..20 {
            m.trigger_cue(10, ActionCueKind::LeverDetent { from: i % 3, to: (i + 1) % 3 }, 0.5);
            assert!(m.live_voices as usize <= MAX_VOICES);
            assert!(m.peak_voices as usize <= MAX_VOICES);
            assert!(m.active_oneshots() <= MAX_ONESHOT_VOICES);
        }

        let mut buf = vec![0.0f32; SAMPLE_RATE as usize];
        m.render_into(&mut buf);
        assert!(buf.iter().all(|s| s.is_finite() && s.abs() <= 0.99), "zero clipping allowed");

        // Loop continuity check: max sample-to-sample delta in steady hum+pump is small (no seam clicks).
        let mut smooth_m = LivingShipMixer::new(1);
        smooth_m.set_target(MixTarget {
            master: 1.0,
            place: Place::Engine,
            reactor_power_on: true,
            reactor_fission: 60.0,
            reactor_dist_m: 3.0,
            pump_powered: true,
            pump_speed: 0.9,
            pump_actual_flow: 0.7,
            pump_dist_m: 3.0,
            ..Default::default()
        });
        smooth_m.snap_to_target();
        let mut sbuf = vec![0.0f32; SAMPLE_RATE as usize * 2];
        smooth_m.render_into(&mut sbuf);
        let max_delta = sbuf.windows(2).map(|w| (w[1] - w[0]).abs()).fold(0.0f32, f32::max);
        assert!(max_delta < 0.12, "steady loop must be click-free, max_delta={max_delta:.4}");

        // Mute yields exact silence.
        m.target.master = 0.0;
        let mut mbuf = vec![1.0f32; 1024];
        m.render_into(&mut mbuf);
        assert!(mbuf.iter().all(|&s| s == 0.0), "mute must produce exact silence");

        // Reset clears all voices, rejects stale run_id cues, accepts new run_id cues.
        m.reset(11);
        assert_eq!(m.live_voices, 0);
        assert_eq!(m.active_oneshots(), 0);
        assert!(!m.trigger_cue(10, ActionCueKind::ToggleFlipped { on: true }, 1.0), "stale run_id rejected");
        assert!(m.trigger_cue(11, ActionCueKind::ToggleFlipped { on: true }, 1.0), "current run_id accepted");
        assert_eq!(m.active_oneshots(), 1);
    }

    #[test]
    fn wav_export_writes_valid_riff_headers_and_non_empty_audio() {
        let dir = std::env::temp_dir().join(format!("exo-living-ship-wav-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let report = render_living_ship_wav_samples(&dir).expect("render wav samples");
        assert_eq!(report.samples.len(), 11);
        assert_eq!(report.max_voices, MAX_VOICES);

        for st in &report.samples {
            let p = dir.join(&st.file);
            let bytes = std::fs::read(&p).expect("read wav");
            assert!(bytes.len() > 44, "{} too small", st.file);
            assert_eq!(&bytes[0..4], b"RIFF", "{} missing RIFF", st.file);
            assert_eq!(&bytes[8..12], b"WAVE", "{} missing WAVE", st.file);
            assert_eq!(&bytes[12..16], b"fmt ", "{} missing fmt", st.file);
            assert_eq!(&bytes[36..40], b"data", "{} missing data", st.file);
            let data_len = u32::from_le_bytes(bytes[40..44].try_into().unwrap()) as usize;
            assert_eq!(data_len, st.samples * 2, "{} data size mismatch", st.file);
            assert_eq!(st.clip_count, 0, "{} clipped {} samples", st.file, st.clip_count);
            assert!(st.rms > 0.001, "{} unexpectedly silent (rms={:.5})", st.file, st.rms);
            assert!(st.peak <= 0.99, "{} peak {:.4} > 0.99", st.file, st.peak);
            println!(
                "wav {} dur={:.2}s rms={:.5} ({:.1} dB) peak={:.4} ({:.1} dB) lo={:.5} mid={:.5} hi={:.5}",
                st.file,
                st.duration_s,
                st.rms,
                st.rms_db.unwrap_or(-99.9),
                st.peak,
                st.peak_db.unwrap_or(-99.9),
                st.low_band_rms,
                st.mid_band_rms,
                st.high_band_rms
            );
        }

        // Verify gentle flight B is softer than baseline A.
        let base = report.samples.iter().find(|s| s.file == "10_flight_ab_baseline.wav").unwrap();
        let gentle = report.samples.iter().find(|s| s.file == "11_flight_ab_gentle.wav").unwrap();
        assert!(
            gentle.rms < base.rms,
            "gentle flight B ({:.4}) should be gentler than baseline A ({:.4})",
            gentle.rms,
            base.rms
        );

        let _ = std::fs::remove_dir_all(&dir);
    }
}
