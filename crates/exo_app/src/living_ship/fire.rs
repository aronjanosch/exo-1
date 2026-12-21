//! #361 Fire response & damage visuals for the opt-in Living Ship trial (#358).
//!
//! Runs alongside existing `dev_area::fire` simulation rules without modifying fire growth,
//! health, oxygen, damage, or either fire model (`FireModel::Point` and `FireModel::Grid`).
//! When `LivingShipTrial` is present, `dev_area::fire`'s old cones/blocks/jets and `effects.rs`'s
//! smoke/steam yield to this bounded, shared-mesh/shared-material presentation layer.

use crate::controls::Controls;
use crate::dev_area::hull::ShipAir as EngineAir;
use crate::dev_area::layout::{
    place_of, Place, COOLANT_PUMP_AT, CORRIDOR, DOOR_AT, DOOR_SIZE, junction_centre,
    JUNCTION_BOX_SIZE, REACTOR_AT, REACTOR_SIZE, ROOM, ROOM_HEIGHT,
};
use crate::dev_area::fire::{
    flame_view, glow_radius, ignite, jet_phase, jet_point, jet_spin, landing_of, nozzle_of,
    FireConfig, FireGrid, FireModel, EXTINGUISH,
};
use crate::dev_area::ship::ReactorSim;
use crate::dev_area::{area_of, DevArea};
use crate::displays::ActiveDisplay;
use crate::effects::{flame_flicker, flame_range, noise, smoke_every, smoke_level, Smoke};
use crate::env::PlanetRes;
use crate::items::Items;
use crate::living_ship::contract::{
    ActionCue, ActionCueKind, DoorObserved, FireCueState, LivingShipReset, LivingShipTrial,
    ObservedActors, PresentationCues,
};
use crate::origin::RenderOrigin;
use crate::walker::{Player, EYE_HEIGHT};
use bevy::math::DVec3;
use bevy::prelude::*;
use item_core::wire::{FireNew, SprayNew};
use reactor_core::Source;
use std::f64::consts::TAU;
use walker_core::Frame as WalkFrame;

// ---------- Bounded pool caps & tuning ----------

/// Maximum simultaneous stylized flame clusters (point fires or clustered burning grid cells).
pub const MAX_FIRE_EMITTERS: usize = 12;
/// Animated stylized flame tongues per active cluster.
pub const FLAME_LOBES: usize = 3;
/// Strictly at most 2 pooled `PointLight`s for all fires (never one light per burning cell).
pub const MAX_FIRE_LIGHTS: usize = 2;
/// Bounded warm dark-soot / orange-lit combustion plume puffs rising from active flames.
pub const MAX_COMBUSTION_PUFFS: usize = 36;
/// Bounded cooler blue-grey / ash puffs rising from damaged machines.
pub const MAX_DAMAGED_PUFFS: usize = 18;
/// Bounded gentle residual haze wisps after suppression (fades to zero, never restarts fire).
pub const MAX_RESIDUAL_PUFFS: usize = 14;
/// Maximum simultaneous spray streams rendered (local player + remote / observed playback actors).
pub const MAX_SPRAY_ACTORS: usize = 4;
/// Frothy foam/CO2 particles connecting each nozzle to its target or wall/floor hit point.
pub const SPRAY_PARTICLES_PER_ACTOR: usize = 12;
/// Bounded suppression steam, dry bounce foam, and empty-bottle sputter puffs.
pub const MAX_STEAM_PUFFS: usize = 16;

/// Seconds of fading residual haze after all active flames go out.
pub const RESIDUAL_SMOKE_DURATION_S: f64 = 3.5;
/// Seconds a single dusty sputter puff lasts on a dry-bottle trigger pull.
pub const DRY_SPUTTER_DURATION_S: f64 = 0.30;
/// Minimum seconds between repeated `ActionCueKind::SprayHitFire` cues while spraying a fire.
pub const SPRAY_HIT_CUE_INTERVAL_S: f64 = 0.45;
/// Door openness threshold below which smoke/flame particles are clipped inside the closed room.
pub const DOOR_OPEN_THRESHOLD: f64 = 0.1;

/// Smoke puff pool classification so combustion, damaged-machine, and residual smoke stay distinct.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SmokeCategory {
    ActiveCombustion,
    DamagedMachine,
    ResidualHaze,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PuffKind {
    SteamHit,
    FoamMiss,
    DrySputter,
}

/// Pure representation of one active fire or grid cell before clustering.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct FireSample {
    pub id: u64,
    pub area_pos: [f64; 2],
    /// Effective diameter (m) from point fire size or grid cell size.
    pub size: f64,
    /// Normalized intensity (0..1 for grid cells, scaled from size for point fires).
    pub intensity: f64,
    pub in_engine_room: bool,
}

/// Clustered flame emitter (<= `MAX_FIRE_EMITTERS` active simultaneously).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct FireCluster {
    pub id: u64,
    pub area_pos: [f64; 2],
    pub size: f64,
    pub intensity: f64,
    pub cell_count: u32,
    pub in_engine_room: bool,
}

impl FireCluster {
    pub fn strength(&self) -> f64 {
        (self.intensity * self.size).max(0.0)
    }
}

/// One pooled light target computed from the strongest fire clusters.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct FireLightTarget {
    pub area_pos: [f64; 2],
    pub lift: f64,
    pub intensity: f32,
    pub range: f32,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum LocalSprayTrigger {
    Off,
    Working,
    DryEmpty,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SprayVisualMode {
    Off,
    WorkingHit,
    WorkingMiss,
    DryEmpty,
}

/// Repeatable fire ignition helper using the existing `dev_area::fire::ignite` path.
/// Returns the ignition point in area metres (away from the north exit door for standard sources).
pub fn ignite_repeatable_fire(
    air: &mut EngineAir,
    grid: &mut FireGrid,
    model: FireModel,
    source: Source,
    size: f64,
) -> [f64; 2] {
    ignite(air, grid, model, source, size);
    crate::dev_area::layout::ignition_at(source)
}

// ---------- Pure visual & state helpers ----------

/// Bounds fire samples into at most `MAX_FIRE_EMITTERS` weighted-centroid clusters.
/// When `samples.len() <= MAX_FIRE_EMITTERS`, every fire stays at its exact authoritative origin.
pub fn cluster_fires(samples: &[FireSample], max_emitters: usize) -> Vec<FireCluster> {
    if samples.is_empty() || max_emitters == 0 {
        return Vec::new();
    }
    if samples.len() <= max_emitters {
        let mut out: Vec<FireCluster> = samples
            .iter()
            .map(|s| FireCluster {
                id: s.id,
                area_pos: s.area_pos,
                size: s.size.max(0.1),
                intensity: s.intensity.clamp(0.05, 1.5),
                cell_count: 1,
                in_engine_room: s.in_engine_room,
            })
            .collect();
        out.sort_by(|a, b| b.strength().total_cmp(&a.strength()));
        return out;
    }

    // Greedy spatial clustering with escalating radius until within `max_emitters`, preserving
    // separate room clusters (engine room vs corridor) so smoke clipping respects the doorway.
    let mut radius = 1.6_f64;
    let mut clusters = Vec::new();
    for _ in 0..4 {
        clusters.clear();
        let mut ordered: Vec<&FireSample> = samples.iter().collect();
        ordered.sort_by(|a, b| {
            (b.intensity * b.size)
                .total_cmp(&(a.intensity * a.size))
                .then_with(|| a.id.cmp(&b.id))
        });
        for s in ordered {
            let w = (s.intensity * s.size).max(0.05);
            if let Some(c) = clusters.iter_mut().find(|c: &&mut FireCluster| {
                c.in_engine_room == s.in_engine_room
                    && (c.area_pos[0] - s.area_pos[0]).hypot(c.area_pos[1] - s.area_pos[1]) <= radius
            }) {
                let prev_w = c.intensity.max(0.05);
                let total_w = prev_w + w;
                c.area_pos = [
                    (c.area_pos[0] * prev_w + s.area_pos[0] * w) / total_w,
                    (c.area_pos[1] * prev_w + s.area_pos[1] * w) / total_w,
                ];
                c.size = (c.size * c.size + s.size * s.size).sqrt().min(3.5);
                c.intensity = (c.intensity + s.intensity * 0.45).min(1.5);
                c.cell_count += 1;
            } else {
                clusters.push(FireCluster {
                    id: s.id,
                    area_pos: s.area_pos,
                    size: s.size.max(0.1),
                    intensity: s.intensity.clamp(0.05, 1.5),
                    cell_count: 1,
                    in_engine_room: s.in_engine_room,
                });
            }
        }
        if clusters.len() <= max_emitters {
            break;
        }
        radius *= 1.45;
    }

    clusters.sort_by(|a, b| b.strength().total_cmp(&a.strength()));
    clusters.truncate(max_emitters);
    clusters
}

/// Computes at most `MAX_FIRE_LIGHTS` pooled local lights at the strongest distinct fire clusters.
pub fn select_fire_lights(clusters: &[FireCluster], t: f64) -> Vec<FireLightTarget> {
    if clusters.is_empty() {
        return Vec::new();
    }
    let mut picked: Vec<&FireCluster> = Vec::with_capacity(MAX_FIRE_LIGHTS);
    picked.push(&clusters[0]);
    for c in clusters.iter().skip(1) {
        if picked.len() >= MAX_FIRE_LIGHTS {
            break;
        }
        let d = (c.area_pos[0] - picked[0].area_pos[0]).hypot(c.area_pos[1] - picked[0].area_pos[1]);
        if d >= 0.45 {
            picked.push(c);
        }
    }

    let total_strength: f64 = clusters.iter().map(|c| c.strength()).sum();
    let mut lights = Vec::with_capacity(picked.len());
    for (i, c) in picked.iter().enumerate() {
        let weight = if picked.len() == 1 {
            total_strength.clamp(0.25, 3.0)
        } else {
            (c.strength() * 1.15).clamp(0.25, 2.5)
        };
        let wave = 0.90 + 0.06 * (t * 9.3 + i as f64 * 2.1).sin() + 0.04 * (t * 17.7 + c.id as f64).sin();
        let noise_k = flame_flicker((t * 18.0) as u64 ^ c.id.wrapping_mul(0x9E37_79B9));
        let intensity = (28_000.0 * weight as f32 * (wave as f32 * 0.65 + noise_k * 0.35)).max(0.0);
        let range = flame_range(weight).min(10.5);
        lights.push(FireLightTarget {
            area_pos: c.area_pos,
            lift: (0.85 + 0.25 * c.intensity).clamp(0.7, 1.5),
            intensity,
            range,
        });
    }
    lights
}

/// Visual height & half-width of a stylized flame cluster from authoritative simulation state.
/// Never shrinks monotonically over time — flicker oscillates around mean 1.0 (±8%).
pub fn cluster_flame_dims(c: &FireCluster, is_grid: bool, t: f64) -> (f64, f64) {
    let (base_hw, base_h) = if is_grid {
        let norm = c.intensity.clamp(0.05, 1.0);
        let hw = (0.28 + 0.26 * norm + 0.06 * (c.cell_count.saturating_sub(1) as f64).sqrt()).min(0.95);
        let h = (0.45 + 1.15 * norm).min(1.9);
        (hw, h)
    } else {
        flame_view(c.size)
    };
    let flicker = 1.0 + 0.08 * (t * 13.0 + c.id as f64 * 1.37).sin();
    (base_hw * (0.96 + 0.04 * flicker), base_h * flicker)
}

/// Computes the 3 animated flame lobes' local offsets and scales relative to the cluster origin.
/// Returns `(local_offset_x, local_offset_y, local_offset_z_area, tilt_x, tilt_z, width_mul, height_mul)`.
pub fn flame_lobe_spec(lobe_idx: usize, t: f64, seed: u64) -> (f32, f32, f32, f32, f32, f32, f32) {
    let ph = t * (6.2 + lobe_idx as f64 * 1.9) + (seed % 97) as f64 * 0.41 + lobe_idx as f64 * 2.094;
    match lobe_idx {
        // Central tall bright core tongue
        0 => (
            (ph.sin() * 0.04) as f32,
            0.0,
            (ph.cos() * 0.03) as f32,
            (ph.cos() * 0.12) as f32,
            (ph.sin() * 0.14) as f32,
            0.88,
            1.04 + 0.08 * (ph * 1.7).sin() as f32,
        ),
        // Left/front goofy leaning tongue
        1 => (
            (-0.24 + ph.sin() * 0.05) as f32,
            -0.06,
            (0.08 + ph.cos() * 0.05) as f32,
            (0.18 + ph.sin() * 0.16) as f32,
            (-0.24 + ph.cos() * 0.15) as f32,
            0.66,
            0.78 + 0.12 * (ph * 1.3).sin() as f32,
        ),
        // Right/back dancing tongue
        _ => (
            (0.22 + ph.cos() * 0.05) as f32,
            -0.05,
            (-0.10 + ph.sin() * 0.05) as f32,
            (-0.16 + ph.cos() * 0.18) as f32,
            (0.26 + ph.sin() * 0.14) as f32,
            0.62,
            0.72 + 0.14 * (ph * 1.5).cos() as f32,
        ),
    }
}

/// Classifies damaged-machine smoke from condition shares (0..1) using existing `effects::smoke_level`.
pub fn max_damaged_smoke_share(reactor_share: f64, pump_share: f64, junction_share: f64) -> f32 {
    let level_val = |s: f64| match smoke_level(s) {
        Smoke::None => 0.0_f32,
        Smoke::Thin => 0.45_f32,
        Smoke::Heavy => 1.0_f32,
    };
    level_val(reactor_share)
        .max(level_val(pump_share))
        .max(level_val(junction_share))
}

/// Distinct visual kinematics for combustion vs damaged-machine vs residual haze puffs.
pub fn smoke_rise_speed(category: SmokeCategory, heavy: bool) -> f64 {
    match category {
        SmokeCategory::ActiveCombustion => 1.25,
        SmokeCategory::DamagedMachine if heavy => 0.85,
        SmokeCategory::DamagedMachine => 0.58,
        SmokeCategory::ResidualHaze => 0.42,
    }
}

pub fn smoke_life_s(category: SmokeCategory, heavy: bool) -> f32 {
    match category {
        SmokeCategory::ActiveCombustion => 1.9,
        SmokeCategory::DamagedMachine if heavy => 2.5,
        SmokeCategory::DamagedMachine => 2.8,
        SmokeCategory::ResidualHaze => 2.2,
    }
}

/// Clamps an area-space particle position `(x, y, z_above_floor)` to stay inside room walls and
/// ceiling when `door_openness < DOOR_OPEN_THRESHOLD`, while allowing natural doorway drift when
/// the door is open.
pub fn clamp_particle_area(
    xy: [f64; 2],
    z: f64,
    origin_in_engine: bool,
    door_openness: f64,
) -> ([f64; 2], f64) {
    let margin = 0.22;
    let r_min_x = ROOM.centre[0] - ROOM.half[0] + margin;
    let r_max_x = ROOM.centre[0] + ROOM.half[0] - margin;
    let r_min_y = ROOM.centre[1] - ROOM.half[1] + margin;
    let r_max_y = ROOM.centre[1] + ROOM.half[1] - margin;

    let c_min_x = CORRIDOR.centre[0] - CORRIDOR.half[0] + margin;
    let c_max_x = CORRIDOR.centre[0] + CORRIDOR.half[0] - margin;
    let c_min_y = CORRIDOR.centre[1] - CORRIDOR.half[1] + margin;
    let c_max_y = CORRIDOR.centre[1] + CORRIDOR.half[1] - margin;

    let door_min_x = DOOR_AT[0] - DOOR_SIZE[0] * 0.5 + 0.16;
    let door_max_x = DOOR_AT[0] + DOOR_SIZE[0] * 0.5 - 0.16;
    let door_open = door_openness >= DOOR_OPEN_THRESHOLD;

    let z_clamped = z.clamp(0.05, ROOM_HEIGHT - margin);
    let in_door_x = xy[0] >= door_min_x && xy[0] <= door_max_x;

    let (x, y) = if origin_in_engine {
        if door_open && xy[1] > r_max_y && in_door_x {
            (xy[0].clamp(c_min_x, c_max_x), xy[1].clamp(r_min_y, c_max_y))
        } else {
            let x = xy[0].clamp(r_min_x, r_max_x);
            let max_y = if door_open && x >= door_min_x && x <= door_max_x {
                c_max_y
            } else {
                r_max_y
            };
            (x, xy[1].clamp(r_min_y, max_y))
        }
    } else if door_open && xy[1] < c_min_y && in_door_x {
        (xy[0].clamp(r_min_x, r_max_x), xy[1].clamp(r_min_y, c_max_y))
    } else {
        let x = xy[0].clamp(c_min_x, c_max_x);
        let min_y = if door_open && x >= door_min_x && x <= door_max_x {
            r_min_y
        } else {
            c_min_y
        };
        (x, xy[1].clamp(min_y, c_max_y))
    };

    ([x, y], z_clamped)
}

/// Ray-vs-engine-room interior box clip in area coords `(x east, y north, z up)` so a missed
/// spray stops visibly at the floor, ceiling, walls, or closed door rather than passing through.
pub fn ray_room_distance(
    origin_xy: [f64; 2],
    origin_z: f64,
    dir_xy: [f64; 2],
    dir_z: f64,
    max_dist: f64,
    door_openness: f64,
) -> f64 {
    let mut best = max_dist.max(0.1);
    let in_engine = origin_xy[1] <= ROOM.centre[1] + ROOM.half[1] + 0.05;
    let r_min_x = ROOM.centre[0] - ROOM.half[0] + 0.05;
    let r_max_x = ROOM.centre[0] + ROOM.half[0] - 0.05;
    let r_min_y = ROOM.centre[1] - ROOM.half[1] + 0.05;
    let r_max_y = ROOM.centre[1] + ROOM.half[1] - 0.05;
    let door_min_x = DOOR_AT[0] - DOOR_SIZE[0] * 0.5;
    let door_max_x = DOOR_AT[0] + DOOR_SIZE[0] * 0.5;
    let door_open = door_openness >= DOOR_OPEN_THRESHOLD;

    // Floor & ceiling
    if dir_z < -1e-6 {
        let d = (0.03 - origin_z) / dir_z;
        if d > 0.05 && d < best {
            best = d;
        }
    } else if dir_z > 1e-6 {
        let d = (ROOM_HEIGHT - 0.05 - origin_z) / dir_z;
        if d > 0.05 && d < best {
            best = d;
        }
    }

    if in_engine {
        if dir_xy[0] < -1e-6 {
            let d = (r_min_x - origin_xy[0]) / dir_xy[0];
            if d > 0.05 && d < best {
                best = d;
            }
        } else if dir_xy[0] > 1e-6 {
            let d = (r_max_x - origin_xy[0]) / dir_xy[0];
            if d > 0.05 && d < best {
                best = d;
            }
        }
        if dir_xy[1] < -1e-6 {
            let d = (r_min_y - origin_xy[1]) / dir_xy[1];
            if d > 0.05 && d < best {
                best = d;
            }
        } else if dir_xy[1] > 1e-6 {
            let d = (r_max_y - origin_xy[1]) / dir_xy[1];
            if d > 0.05 && d < best {
                let hit_x = origin_xy[0] + dir_xy[0] * d;
                if !door_open || hit_x < door_min_x || hit_x > door_max_x {
                    best = d;
                }
            }
        }
    } else {
        // Corridor walls
        let c_min_x = CORRIDOR.centre[0] - CORRIDOR.half[0] + 0.05;
        let c_max_x = CORRIDOR.centre[0] + CORRIDOR.half[0] - 0.05;
        if dir_xy[0] < -1e-6 {
            let d = (c_min_x - origin_xy[0]) / dir_xy[0];
            if d > 0.05 && d < best {
                best = d;
            }
        } else if dir_xy[0] > 1e-6 {
            let d = (c_max_x - origin_xy[0]) / dir_xy[0];
            if d > 0.05 && d < best {
                best = d;
            }
        }
        if dir_xy[1] < -1e-6 && !door_open {
            let d = (r_max_y + 0.05 - origin_xy[1]) / dir_xy[1];
            if d > 0.05 && d < best {
                best = d;
            }
        }
    }

    best.clamp(0.15, max_dist.max(0.15))
}

/// Pure classifier for the local player's extinguisher trigger state (working vs empty vs off).
pub fn classify_local_spray_trigger(
    primary_held: bool,
    free_cursor: bool,
    using_display: bool,
    blocked_by_posture: bool,
    holding_extinguisher: bool,
    condition: Option<f64>,
) -> LocalSprayTrigger {
    if !primary_held || free_cursor || using_display || blocked_by_posture || !holding_extinguisher {
        return LocalSprayTrigger::Off;
    }
    if condition.is_some_and(|c| c > 0.0) {
        LocalSprayTrigger::Working
    } else {
        LocalSprayTrigger::DryEmpty
    }
}

/// Edge detector & residual smoke decay state machine (pure, resettable cleanly on `LivingShipReset`).
#[derive(Clone, Debug, Default)]
pub struct FireEdgeTracker {
    pub had_fire_this_run: bool,
    pub was_any_fire_active: bool,
    pub last_flame_area_pos: Option<[f64; 2]>,
    pub residual_remaining_s: f64,
    pub was_local_working: bool,
    pub was_local_dry: bool,
    pub hit_cue_cooldown_s: f64,
    pub dry_sputter_remaining_s: f64,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FireCueEvent {
    SprayStarted,
    SprayStopped,
    SprayDryClick,
    SprayHitFire,
    FireExtinguished,
}

impl FireEdgeTracker {
    pub fn reset(&mut self) {
        *self = Self::default();
    }

    /// Residual smoke level in 0..1 while fading after suppression (strictly 0 while fire burns).
    pub fn residual_level(&self) -> f32 {
        if self.was_any_fire_active {
            0.0
        } else {
            (self.residual_remaining_s / RESIDUAL_SMOKE_DURATION_S).clamp(0.0, 1.0) as f32
        }
    }

    /// Steps edge detectors and residual haze timer. Never re-ignites or emits fire audio cues
    /// during residual decay.
    pub fn step(
        &mut self,
        dt: f64,
        active_flames: u32,
        nearest_flame_area: Option<[f64; 2]>,
        local_trigger: LocalSprayTrigger,
        any_spray_hitting_fire: bool,
    ) -> Vec<FireCueEvent> {
        let mut events = Vec::new();
        let has_fire = active_flames > 0;

        if has_fire {
            self.had_fire_this_run = true;
            self.residual_remaining_s = 0.0;
            if let Some(p) = nearest_flame_area {
                self.last_flame_area_pos = Some(p);
            }
        } else if self.was_any_fire_active && self.had_fire_this_run {
            self.residual_remaining_s = RESIDUAL_SMOKE_DURATION_S;
            events.push(FireCueEvent::FireExtinguished);
        } else if self.residual_remaining_s > 0.0 {
            self.residual_remaining_s = (self.residual_remaining_s - dt.max(0.0)).max(0.0);
        }
        self.was_any_fire_active = has_fire;

        let local_working = local_trigger == LocalSprayTrigger::Working;
        let local_dry = local_trigger == LocalSprayTrigger::DryEmpty;

        if local_working && !self.was_local_working {
            events.push(FireCueEvent::SprayStarted);
        } else if !local_working && self.was_local_working {
            events.push(FireCueEvent::SprayStopped);
        }

        // Dry click fires ONCE per trigger pull (edge-triggered).
        if local_dry && !self.was_local_dry {
            self.dry_sputter_remaining_s = DRY_SPUTTER_DURATION_S;
            events.push(FireCueEvent::SprayDryClick);
        } else if self.dry_sputter_remaining_s > 0.0 {
            self.dry_sputter_remaining_s = (self.dry_sputter_remaining_s - dt.max(0.0)).max(0.0);
        }

        self.was_local_working = local_working;
        self.was_local_dry = local_dry;

        if self.hit_cue_cooldown_s > 0.0 {
            self.hit_cue_cooldown_s = (self.hit_cue_cooldown_s - dt.max(0.0)).max(0.0);
        }
        if any_spray_hitting_fire && has_fire && self.hit_cue_cooldown_s <= 0.0 {
            self.hit_cue_cooldown_s = SPRAY_HIT_CUE_INTERVAL_S;
            events.push(FireCueEvent::SprayHitFire);
        }

        events
    }
}

/// Converts active `FireNews` / authoritative simulation fires into `FireSample`s.
fn collect_fire_samples(
    model: FireModel,
    air: &EngineAir,
    grid: &FireGrid,
    items: &Items,
) -> (Vec<FireSample>, Vec<FireNew>, bool) {
    // Prefer host snapshot when available (keeps client/host identical), else read directly from sim.
    if let Some(news) = items.fire.as_ref() {
        let mut samples = Vec::with_capacity(news.fires.len());
        if news.grid {
            let cell_m = grid.0.tuning().cell_m;
            for c in &news.cells {
                let id = ((c.room as u64) << 32) | c.cell as u64;
                if let Some(f) = news.fires.iter().find(|f| f.id == id) {
                    let intensity = (c.heat as f64 / 1000.0).clamp(0.0, 1.0);
                    if intensity > 0.0 {
                        samples.push(FireSample {
                            id,
                            area_pos: f.pos,
                            size: cell_m,
                            intensity,
                            in_engine_room: place_of(f.pos) == Place::Engine,
                        });
                    }
                }
            }
        } else {
            for f in &news.fires {
                samples.push(FireSample {
                    id: f.id,
                    area_pos: f.pos,
                    size: f.size,
                    intensity: (f.size / 1.4).clamp(0.25, 1.0),
                    in_engine_room: place_of(f.pos) == Place::Engine,
                });
            }
        }
        return (samples, news.fires.clone(), news.grid);
    }

    match model {
        FireModel::Point => {
            let fires: Vec<FireNew> = air
                .deck
                .fires()
                .iter()
                .map(|f| FireNew { id: f.id.0, pos: [f.pos.x, f.pos.y], size: f.size })
                .collect();
            let samples = air
                .deck
                .fires()
                .iter()
                .map(|f| FireSample {
                    id: f.id.0,
                    area_pos: [f.pos.x, f.pos.y],
                    size: f.size,
                    intensity: (f.size / 1.4).clamp(0.25, 1.0),
                    in_engine_room: place_of([f.pos.x, f.pos.y]) == Place::Engine,
                })
                .collect();
            (samples, fires, false)
        }
        FireModel::Grid => {
            let cell_m = grid.0.tuning().cell_m;
            let mut fires = Vec::new();
            let mut samples = Vec::new();
            for c in grid.0.burning() {
                let id = ((c.room.0 as u64) << 32) | c.index as u64;
                let pos = [c.centre.x, c.centre.y];
                fires.push(FireNew { id, pos, size: cell_m });
                samples.push(FireSample {
                    id,
                    area_pos: pos,
                    size: cell_m,
                    intensity: c.intensity.clamp(0.0, 1.0),
                    in_engine_room: place_of(pos) == Place::Engine,
                });
            }
            (samples, fires, true)
        }
    }
}

fn local_trigger_and_aim(
    controls: &Controls,
    active: &ActiveDisplay,
    players: &Query<&Player>,
    items: &Items,
) -> (LocalSprayTrigger, Option<(DVec3, DVec3, DVec3)>) {
    let Ok(pl) = players.single() else {
        return (LocalSprayTrigger::Off, None);
    };
    let blocked = pl.ship.is_some() || pl.seated || pl.fly;
    let v = &items.client.view;
    let stack = v.slot(v.selected);
    let holding_ext = stack
        .and_then(|s| items.defs.of(s))
        .is_some_and(|d| d.use_effect.as_deref() == Some(EXTINGUISH));
    let condition = stack.and_then(|s| s.item.condition);
    let trigger = classify_local_spray_trigger(
        controls.primary_held,
        controls.free_cursor,
        active.using().is_some(),
        blocked,
        holding_ext,
        condition,
    );
    if trigger == LocalSprayTrigger::Off {
        return (trigger, None);
    }
    let eye = pl.w.pos + pl.up * EYE_HEIGHT;
    let dir = pl.world_look(WalkFrame::IDENTITY).normalize_or_zero();
    (trigger, Some((eye, dir, pl.up)))
}

#[derive(Clone, Debug)]
struct ResolvedSprayStream {
    origin_world: DVec3,
    dir_world: DVec3,
    landing_world: DVec3,
    hitting_fire: bool,
    dry: bool,
    is_local: bool,
}

#[allow(clippy::too_many_arguments)]
fn resolve_spray_streams(
    area: &DevArea,
    frame: &crate::town::Frame,
    planet: &PlanetRes,
    cfg: &FireConfig,
    door_openness: f64,
    items: &Items,
    observed: &ObservedActors,
    local_trigger: LocalSprayTrigger,
    local_aim: Option<(DVec3, DVec3, DVec3)>,
    all_fires: &[FireNew],
) -> Vec<ResolvedSprayStream> {
    let mut out = Vec::new();
    let reach = cfg.0.spray_reach;

    let resolve_end = |origin: DVec3, eye_for_cone: DVec3, dir: DVec3| -> (DVec3, bool) {
        if let Some(hit) = landing_of(area, planet, &cfg.0, &SprayNew { eye: eye_for_cone.to_array(), dir: dir.to_array() }, all_fires) {
            return (hit, true);
        }
        let origin_xy = area_of(frame, planet, origin);
        let (ground, up) = frame.ground(planet, origin_xy[0], origin_xy[1], 0.0);
        let origin_z = (origin - ground).dot(up);
        let dir_xy = [dir.dot(frame.east), dir.dot(frame.north)];
        let dir_z = dir.dot(up);
        let d = ray_room_distance(origin_xy, origin_z, dir_xy, dir_z, reach, door_openness);
        (origin + dir * d, false)
    };

    // 1. Local player first (immediate responsive origin using existing `nozzle_of`).
    let mut local_eye_used = None;
    if let Some((eye, dir, up)) = local_aim
        && dir != DVec3::ZERO
    {
        let nozzle = nozzle_of(eye, dir, up);
        let dry = local_trigger == LocalSprayTrigger::DryEmpty;
        let (landing, hitting) = if dry {
            (nozzle + dir * 0.45, false)
        } else {
            resolve_end(nozzle, eye, dir)
        };
        out.push(ResolvedSprayStream {
            origin_world: nozzle,
            dir_world: dir,
            landing_world: landing,
            hitting_fire: hitting,
            dry,
            is_local: true,
        });
        local_eye_used = Some(eye);
    }

    // 2. Observed/playback actors (#362): coordinate spray origin with exact nozzle transform.
    for actor in &observed.actors {
        if !actor.spraying || out.len() >= MAX_SPRAY_ACTORS {
            continue;
        }
        let dir = actor
            .nozzle_world_dir
            .unwrap_or(actor.forward)
            .normalize_or_zero();
        if dir == DVec3::ZERO {
            continue;
        }
        let origin = actor.nozzle_world_pos.unwrap_or_else(|| {
            let up = area
                .ground(planet, area_of(frame, planet, actor.world_pos), 0.0)
                .map_or(DVec3::Y, |g| g.1);
            nozzle_of(actor.world_pos + up * 1.4, dir, up)
        });
        let (landing, hitting) = if actor.spray_dry {
            (origin + dir * 0.45, false)
        } else {
            resolve_end(origin, origin, dir)
        };
        out.push(ResolvedSprayStream {
            origin_world: origin,
            dir_world: dir,
            landing_world: landing,
            hitting_fire: hitting,
            dry: actor.spray_dry,
            is_local: false,
        });
    }

    // 3. Any remaining snapshot sprays from remote players not covered by local/observed actors.
    if let Some(news) = items.fire.as_ref() {
        for s in &news.sprays {
            if out.len() >= MAX_SPRAY_ACTORS {
                break;
            }
            let eye = DVec3::from_array(s.eye);
            if local_eye_used.is_some_and(|le| le.distance(eye) < 0.5) {
                continue;
            }
            let dir = DVec3::from_array(s.dir).normalize_or_zero();
            if dir == DVec3::ZERO {
                continue;
            }
            let up = area
                .ground(planet, area_of(frame, planet, eye), 0.0)
                .map_or(DVec3::Y, |g| g.1);
            let nozzle = nozzle_of(eye, dir, up);
            if out.iter().any(|existing| existing.origin_world.distance(nozzle) < 0.45) {
                continue;
            }
            let (landing, hitting) = resolve_end(nozzle, eye, dir);
            out.push(ResolvedSprayStream {
                origin_world: nozzle,
                dir_world: dir,
                landing_world: landing,
                hitting_fire: hitting,
                dry: false,
                is_local: false,
            });
        }
    }

    out
}

// ---------- Resources & plugins ----------

#[derive(Resource, Default)]
struct FireCueRuntime {
    run_id: u64,
    edges: FireEdgeTracker,
    last_local_nozzle: Option<DVec3>,
}

pub fn plugin(app: &mut App) {
    app.init_resource::<FireCueRuntime>();
    app.add_systems(
        FixedUpdate,
        fire_cue_step
            .run_if(resource_exists::<LivingShipTrial>)
            .in_set(crate::phases::Fx::Effects),
    );
}

#[allow(clippy::too_many_arguments)]
fn fire_cue_step(
    time: Res<Time>,
    trial: Res<LivingShipTrial>,
    mut resets: MessageReader<LivingShipReset>,
    planet: Res<PlanetRes>,
    area: Option<Res<DevArea>>,
    (air, grid, model, cfg, sim): (
        Res<EngineAir>,
        Res<FireGrid>,
        Res<FireModel>,
        Res<FireConfig>,
        Res<ReactorSim>,
    ),
    (controls, active, players, items): (
        Res<Controls>,
        Res<ActiveDisplay>,
        Query<&Player>,
        Res<Items>,
    ),
    (door_obs, observed): (Res<DoorObserved>, Res<ObservedActors>),
    mut runtime: ResMut<FireCueRuntime>,
    mut fire_cue: ResMut<FireCueState>,
    mut cues_out: MessageWriter<ActionCue>,
) {
    let did_reset = resets.read().last().is_some() || runtime.run_id != trial.run.run_id;
    if did_reset {
        runtime.edges.reset();
        runtime.last_local_nozzle = None;
        runtime.run_id = trial.run.run_id;
        *fire_cue = FireCueState {
            run_id: trial.run.run_id,
            ..Default::default()
        };
    }

    let dt = time.delta_secs_f64();
    let (samples, all_fires, _is_grid) = collect_fire_samples(*model, &air, &grid, &items);
    let active_flames = samples.len() as u32;
    let total_intensity: f64 = samples.iter().map(|s| s.intensity).sum();

    let player_xy = area
        .as_deref()
        .and_then(|a| a.frame)
        .and_then(|frame| players.single().ok().map(|pl| area_of(&frame, &planet, pl.w.pos)));
    let nearest_sample = samples.iter().min_by(|a, b| {
        let da = player_xy.map_or(0.0, |p| (a.area_pos[0] - p[0]).hypot(a.area_pos[1] - p[1]));
        let db = player_xy.map_or(0.0, |p| (b.area_pos[0] - p[0]).hypot(b.area_pos[1] - p[1]));
        da.total_cmp(&db)
    });
    let nearest_area = nearest_sample.map(|s| s.area_pos);
    let nearest_world = area
        .as_deref()
        .zip(nearest_area)
        .and_then(|(a, p)| a.ground(&planet, p, 0.35).map(|(w, _)| w));

    let (local_trigger, local_aim) = local_trigger_and_aim(&controls, &active, &players, &items);
    let streams = match (area.as_deref(), area.as_deref().and_then(|a| a.frame)) {
        (Some(a), Some(frame)) => resolve_spray_streams(
            a,
            &frame,
            &planet,
            &cfg,
            door_obs.openness,
            &items,
            &observed,
            local_trigger,
            local_aim,
            &all_fires,
        ),
        _ => Vec::new(),
    };

    if let Some(s) = streams.iter().find(|s| s.is_local) {
        runtime.last_local_nozzle = Some(s.origin_world);
    }

    let primary_stream = streams.iter().find(|s| s.hitting_fire).or_else(|| streams.first());
    let spray_active = streams.iter().any(|s| !s.dry);
    let spray_hitting_fire = streams.iter().any(|s| s.hitting_fire && !s.dry);
    let spray_dry = streams.iter().any(|s| s.dry) && !spray_active;

    let emitted = runtime
        .edges
        .step(dt, active_flames, nearest_area, local_trigger, spray_hitting_fire);

    let last_flame_world = area
        .as_deref()
        .zip(runtime.edges.last_flame_area_pos)
        .and_then(|(a, p)| a.ground(&planet, p, 0.35).map(|(w, _)| w));

    for ev in emitted {
        let (kind, world_pos, accepted) = match ev {
            FireCueEvent::SprayStarted => (
                ActionCueKind::SprayStarted,
                primary_stream.map(|s| s.origin_world),
                true,
            ),
            FireCueEvent::SprayStopped => (
                ActionCueKind::SprayStopped,
                runtime.last_local_nozzle,
                true,
            ),
            FireCueEvent::SprayDryClick => (
                ActionCueKind::SprayDryClick,
                streams.iter().find(|s| s.dry).map(|s| s.origin_world),
                false,
            ),
            FireCueEvent::SprayHitFire => (
                ActionCueKind::SprayHitFire,
                streams.iter().find(|s| s.hitting_fire).map(|s| s.landing_world),
                true,
            ),
            FireCueEvent::FireExtinguished => (
                ActionCueKind::FireExtinguished,
                last_flame_world,
                true,
            ),
        };
        cues_out.write(ActionCue {
            run_id: trial.run.run_id,
            tick: trial.run.current_tick,
            sim_s: trial.run.current_sim_s,
            kind,
            world_pos,
            accepted,
        });
    }

    let (reactor_share, pump_share, junction_share) = if let Some(r) = items.reactor.as_ref() {
        (r.reactor.share, r.pump.share, r.junctions[0].share)
    } else {
        (
            sim.room.reactor().condition().fraction(),
            sim.room.pump().condition().fraction(),
            sim.room.junction(0).condition().fraction(),
        )
    };
    let damaged_machine_smoke = max_damaged_smoke_share(reactor_share, pump_share, junction_share);
    let active_combustion_smoke = (total_intensity as f32 * 0.65).clamp(0.0, 1.0);
    let residual_smoke = runtime.edges.residual_level();

    *fire_cue = FireCueState {
        run_id: trial.run.run_id,
        active_flames,
        total_intensity,
        nearest_flame_world: nearest_world,
        active_combustion_smoke,
        damaged_machine_smoke,
        residual_smoke,
        spray_active,
        spray_hitting_fire,
        spray_dry,
        spray_origin_world: primary_stream.map(|s| s.origin_world),
        spray_landing_world: primary_stream.map(|s| s.landing_world),
    };
}

// ---------- Window presentation (bounded pools, shared meshes & materials) ----------

#[derive(Component)]
struct LsFirePart;

#[derive(Clone, Copy)]
struct SmokePuffState {
    entity: Entity,
    alive: bool,
    category: SmokeCategory,
    heavy: bool,
    area_xy: [f64; 2],
    z: f64,
    vel_xy: [f64; 2],
    vel_z: f64,
    origin_in_engine: bool,
    age: f32,
    life: f32,
    base_scale: f32,
    spin: f64,
}

#[derive(Clone, Copy)]
struct SteamPuffState {
    entity: Entity,
    alive: bool,
    kind: PuffKind,
    world_pos: DVec3,
    vel_world: DVec3,
    age: f32,
    life: f32,
    base_scale: f32,
}

#[derive(Resource, Default)]
struct FireVisualPool {
    built: bool,
    run_id: u64,
    first_fire_recorded: bool,
    first_spray_recorded: bool,
    first_recovery_recorded: bool,
    ember_rings: Vec<Entity>,
    flame_lobes: Vec<[Entity; FLAME_LOBES]>,
    lights: Vec<Entity>,
    combustion_puffs: Vec<SmokePuffState>,
    damaged_puffs: Vec<SmokePuffState>,
    residual_puffs: Vec<SmokePuffState>,
    spray_particles: Vec<Entity>,
    steam_puffs: Vec<SteamPuffState>,
    combustion_spawn_t: f64,
    damaged_spawn_t: [f64; 3],
    residual_spawn_t: f64,
    steam_spawn_t: f64,
    dry_sputter_fired_for_pull: bool,
    spawn_seq: u64,
    last_cluster_positions: Vec<([f64; 2], bool)>,
    mat_steam_hit: Handle<StandardMaterial>,
    mat_foam_miss: Handle<StandardMaterial>,
    mat_dry_sputter: Handle<StandardMaterial>,
    mat_spray_foam: Handle<StandardMaterial>,
    mat_spray_dry: Handle<StandardMaterial>,
}

pub fn window_plugin(app: &mut App) {
    app.init_resource::<FireVisualPool>();
    app.add_systems(
        Update,
        fire_visuals_sync
            .run_if(resource_exists::<LivingShipTrial>)
            .in_set(crate::phases::Frame::Sync),
    );
}

fn ensure_pool_built(
    commands: &mut Commands,
    pool: &mut FireVisualPool,
    meshes: &mut Assets<Mesh>,
    mats: &mut Assets<StandardMaterial>,
) {
    if pool.built {
        return;
    }
    pool.built = true;

    let mesh_cone = meshes.add(Cone::new(0.5, 1.0));
    let mesh_ring = meshes.add(Circle::new(1.0));
    let mesh_puff = meshes.add(Sphere::new(0.5));

    // Shared flame materials: goofy bright-yellow core + orange/red-orange flanking lobes.
    let mat_core = mats.add(StandardMaterial {
        base_color: Color::srgba(1.0, 0.88, 0.25, 0.92),
        emissive: LinearRgba::rgb(4.5, 2.6, 0.35),
        alpha_mode: AlphaMode::Blend,
        unlit: true,
        ..default()
    });
    let mat_mid = mats.add(StandardMaterial {
        base_color: Color::srgba(1.0, 0.48, 0.08, 0.82),
        emissive: LinearRgba::rgb(3.4, 1.05, 0.12),
        alpha_mode: AlphaMode::Blend,
        unlit: true,
        ..default()
    });
    let mat_outer = mats.add(StandardMaterial {
        base_color: Color::srgba(0.92, 0.22, 0.05, 0.72),
        emissive: LinearRgba::rgb(2.4, 0.42, 0.06),
        alpha_mode: AlphaMode::Blend,
        unlit: true,
        ..default()
    });
    let mat_ember = mats.add(StandardMaterial {
        base_color: Color::srgba(1.0, 0.34, 0.06, 0.50),
        emissive: LinearRgba::rgb(2.6, 0.72, 0.10),
        alpha_mode: AlphaMode::Blend,
        unlit: true,
        ..default()
    });

    // Warm dark-soot / ember-lit combustion smoke (distinct from cooler blue-grey damaged smoke).
    let mat_combustion = mats.add(StandardMaterial {
        base_color: Color::srgba(0.16, 0.11, 0.08, 0.62),
        emissive: LinearRgba::rgb(0.18, 0.06, 0.01),
        alpha_mode: AlphaMode::Blend,
        perceptual_roughness: 1.0,
        ..default()
    });
    // Cooler blue-grey ash smoke from damaged machines.
    let mat_damaged = mats.add(StandardMaterial {
        base_color: Color::srgba(0.46, 0.52, 0.60, 0.46),
        alpha_mode: AlphaMode::Blend,
        perceptual_roughness: 1.0,
        ..default()
    });
    // Pale wispy residual haze after extinguishment.
    let mat_residual = mats.add(StandardMaterial {
        base_color: Color::srgba(0.68, 0.66, 0.64, 0.26),
        alpha_mode: AlphaMode::Blend,
        perceptual_roughness: 1.0,
        ..default()
    });

    pool.mat_spray_foam = mats.add(StandardMaterial {
        base_color: Color::srgba(0.84, 0.96, 1.0, 0.72),
        emissive: LinearRgba::rgb(0.45, 0.75, 0.85),
        alpha_mode: AlphaMode::Blend,
        unlit: true,
        ..default()
    });
    pool.mat_spray_dry = mats.add(StandardMaterial {
        base_color: Color::srgba(0.75, 0.72, 0.65, 0.42),
        alpha_mode: AlphaMode::Blend,
        perceptual_roughness: 1.0,
        ..default()
    });
    pool.mat_steam_hit = mats.add(StandardMaterial {
        base_color: Color::srgba(0.95, 0.98, 1.0, 0.62),
        emissive: LinearRgba::rgb(0.35, 0.45, 0.52),
        alpha_mode: AlphaMode::Blend,
        perceptual_roughness: 1.0,
        ..default()
    });
    pool.mat_foam_miss = mats.add(StandardMaterial {
        base_color: Color::srgba(0.82, 0.94, 0.98, 0.45),
        alpha_mode: AlphaMode::Blend,
        perceptual_roughness: 1.0,
        ..default()
    });
    pool.mat_dry_sputter = mats.add(StandardMaterial {
        base_color: Color::srgba(0.68, 0.64, 0.58, 0.42),
        alpha_mode: AlphaMode::Blend,
        perceptual_roughness: 1.0,
        ..default()
    });

    for _ in 0..MAX_FIRE_EMITTERS {
        let ring = commands
            .spawn((
                LsFirePart,
                Mesh3d(mesh_ring.clone()),
                MeshMaterial3d(mat_ember.clone()),
                Transform::default(),
                Visibility::Hidden,
            ))
            .id();
        pool.ember_rings.push(ring);

        let l0 = commands
            .spawn((
                LsFirePart,
                Mesh3d(mesh_cone.clone()),
                MeshMaterial3d(mat_core.clone()),
                Transform::default(),
                Visibility::Hidden,
            ))
            .id();
        let l1 = commands
            .spawn((
                LsFirePart,
                Mesh3d(mesh_cone.clone()),
                MeshMaterial3d(mat_mid.clone()),
                Transform::default(),
                Visibility::Hidden,
            ))
            .id();
        let l2 = commands
            .spawn((
                LsFirePart,
                Mesh3d(mesh_cone.clone()),
                MeshMaterial3d(mat_outer.clone()),
                Transform::default(),
                Visibility::Hidden,
            ))
            .id();
        pool.flame_lobes.push([l0, l1, l2]);
    }

    for _ in 0..MAX_FIRE_LIGHTS {
        let l = commands
            .spawn((
                LsFirePart,
                PointLight {
                    color: Color::srgb(1.0, 0.64, 0.28),
                    intensity: 0.0,
                    range: 8.0,
                    shadow_maps_enabled: false,
                    ..default()
                },
                Transform::default(),
                Visibility::Hidden,
            ))
            .id();
        pool.lights.push(l);
    }

    let spawn_smoke_slot = |commands: &mut Commands, mat: Handle<StandardMaterial>, category: SmokeCategory| -> SmokePuffState {
        let entity = commands
            .spawn((
                LsFirePart,
                Mesh3d(mesh_puff.clone()),
                MeshMaterial3d(mat),
                Transform::default(),
                Visibility::Hidden,
            ))
            .id();
        SmokePuffState {
            entity,
            alive: false,
            category,
            heavy: false,
            area_xy: [0.0, 0.0],
            z: 0.0,
            vel_xy: [0.0, 0.0],
            vel_z: 0.0,
            origin_in_engine: true,
            age: 0.0,
            life: 1.0,
            base_scale: 0.3,
            spin: 0.0,
        }
    };

    for _ in 0..MAX_COMBUSTION_PUFFS {
        pool.combustion_puffs
            .push(spawn_smoke_slot(commands, mat_combustion.clone(), SmokeCategory::ActiveCombustion));
    }
    for _ in 0..MAX_DAMAGED_PUFFS {
        pool.damaged_puffs
            .push(spawn_smoke_slot(commands, mat_damaged.clone(), SmokeCategory::DamagedMachine));
    }
    for _ in 0..MAX_RESIDUAL_PUFFS {
        pool.residual_puffs
            .push(spawn_smoke_slot(commands, mat_residual.clone(), SmokeCategory::ResidualHaze));
    }

    for _ in 0..MAX_SPRAY_ACTORS * SPRAY_PARTICLES_PER_ACTOR {
        let e = commands
            .spawn((
                LsFirePart,
                Mesh3d(mesh_puff.clone()),
                MeshMaterial3d(pool.mat_spray_foam.clone()),
                Transform::default(),
                Visibility::Hidden,
            ))
            .id();
        pool.spray_particles.push(e);
    }

    for _ in 0..MAX_STEAM_PUFFS {
        let entity = commands
            .spawn((
                LsFirePart,
                Mesh3d(mesh_puff.clone()),
                MeshMaterial3d(pool.mat_steam_hit.clone()),
                Transform::default(),
                Visibility::Hidden,
            ))
            .id();
        pool.steam_puffs.push(SteamPuffState {
            entity,
            alive: false,
            kind: PuffKind::SteamHit,
            world_pos: DVec3::ZERO,
            vel_world: DVec3::ZERO,
            age: 0.0,
            life: 1.0,
            base_scale: 0.25,
        });
    }
}

fn hide_all_pool(
    pool: &mut FireVisualPool,
    transforms: &mut Query<(&mut Transform, &mut Visibility), (With<LsFirePart>, With<Mesh3d>)>,
    lights: &mut Query<(&mut Transform, &mut PointLight, &mut Visibility), (With<LsFirePart>, Without<Mesh3d>)>,
) {
    for &e in &pool.ember_rings {
        if let Ok((_, mut v)) = transforms.get_mut(e) {
            *v = Visibility::Hidden;
        }
    }
    for lobes in &pool.flame_lobes {
        for &e in lobes {
            if let Ok((_, mut v)) = transforms.get_mut(e) {
                *v = Visibility::Hidden;
            }
        }
    }
    for &e in &pool.lights {
        if let Ok((_, mut l, mut v)) = lights.get_mut(e) {
            l.intensity = 0.0;
            *v = Visibility::Hidden;
        }
    }
    for p in pool
        .combustion_puffs
        .iter_mut()
        .chain(pool.damaged_puffs.iter_mut())
        .chain(pool.residual_puffs.iter_mut())
    {
        p.alive = false;
        if let Ok((_, mut v)) = transforms.get_mut(p.entity) {
            *v = Visibility::Hidden;
        }
    }
    for &e in &pool.spray_particles {
        if let Ok((_, mut v)) = transforms.get_mut(e) {
            *v = Visibility::Hidden;
        }
    }
    for p in &mut pool.steam_puffs {
        p.alive = false;
        if let Ok((_, mut v)) = transforms.get_mut(p.entity) {
            *v = Visibility::Hidden;
        }
    }
    pool.combustion_spawn_t = 0.0;
    pool.damaged_spawn_t = [0.0; 3];
    pool.residual_spawn_t = 0.0;
    pool.steam_spawn_t = 0.0;
    pool.dry_sputter_fired_for_pull = false;
    pool.last_cluster_positions.clear();
    pool.first_fire_recorded = false;
    pool.first_spray_recorded = false;
    pool.first_recovery_recorded = false;
}

#[allow(clippy::too_many_arguments)]
fn fire_visuals_sync(
    mut commands: Commands,
    time: Res<Time>,
    trial: Res<LivingShipTrial>,
    planet: Res<PlanetRes>,
    area: Option<Res<DevArea>>,
    origin: Res<RenderOrigin>,
    (air, grid, model, cfg, sim): (
        Res<EngineAir>,
        Res<FireGrid>,
        Res<FireModel>,
        Res<FireConfig>,
        Res<ReactorSim>,
    ),
    (controls, active, players, items): (
        Res<Controls>,
        Res<ActiveDisplay>,
        Query<&Player>,
        Res<Items>,
    ),
    (door_obs, observed, fire_cue): (Res<DoorObserved>, Res<ObservedActors>, Res<FireCueState>),
    mut pres: ResMut<PresentationCues>,
    mut pool: ResMut<FireVisualPool>,
    (mut meshes, mut mats): (ResMut<Assets<Mesh>>, ResMut<Assets<StandardMaterial>>),
    mut parts: Query<(&mut Transform, &mut Visibility), (With<LsFirePart>, With<Mesh3d>)>,
    mut mat_q: Query<&mut MeshMaterial3d<StandardMaterial>, With<LsFirePart>>,
    mut lights: Query<(&mut Transform, &mut PointLight, &mut Visibility), (With<LsFirePart>, Without<Mesh3d>)>,
) {
    ensure_pool_built(&mut commands, &mut pool, &mut meshes, &mut mats);

    if pool.run_id != trial.run.run_id {
        pool.run_id = trial.run.run_id;
        hide_all_pool(&mut pool, &mut parts, &mut lights);
        pres.active_fire_emitters = 0;
        pres.active_smoke_particles = 0;
        pres.active_spray_particles = 0;
        pres.active_fire_lights = 0;
    }
    let pool = &mut *pool;

    let (Some(area), Some(frame)) = (area.as_deref(), area.as_deref().and_then(|a| a.frame)) else {
        return;
    };
    let dt = time.delta_secs_f64();
    let t = time.elapsed_secs_f64();
    let to_render = |w: DVec3| (w - origin.origin).as_vec3();

    // 1. Collect & cluster flames (supports both Point and Grid models, bounded <= MAX_FIRE_EMITTERS).
    let (samples, all_fires, is_grid) = collect_fire_samples(*model, &air, &grid, &items);
    let clusters = cluster_fires(&samples, MAX_FIRE_EMITTERS);
    if !clusters.is_empty() {
        pool.last_cluster_positions = clusters.iter().map(|c| (c.area_pos, c.in_engine_room)).collect();
    }

    for i in 0..MAX_FIRE_EMITTERS {
        if let Some(c) = clusters.get(i) {
            let Some((ground, up)) = area.ground(&planet, c.area_pos, 0.0) else {
                if let Ok((_, mut v)) = parts.get_mut(pool.ember_rings[i]) {
                    *v = Visibility::Hidden;
                }
                for &le in &pool.flame_lobes[i] {
                    if let Ok((_, mut v)) = parts.get_mut(le) {
                        *v = Visibility::Hidden;
                    }
                }
                continue;
            };
            let rot = frame.rotation(up, 0.0).as_quat();
            let (hw, h) = cluster_flame_dims(c, is_grid, t);
            let ring_r = (glow_radius(c.size).max(hw * 1.65) * (0.95 + 0.05 * (t * 8.0 + c.id as f64).sin())) as f32;

            if let Ok((mut tr, mut v)) = parts.get_mut(pool.ember_rings[i]) {
                tr.translation = to_render(ground + up * 0.032);
                tr.rotation = rot * Quat::from_rotation_x(-std::f32::consts::FRAC_PI_2);
                tr.scale = Vec3::splat(ring_r.min(1.8));
                *v = Visibility::Inherited;
            }

            for (li, &le) in pool.flame_lobes[i].iter().enumerate() {
                let (ox, oy, oz, tx, tz, wm, hm) = flame_lobe_spec(li, t, c.id);
                let lobe_h = (h as f32 * hm).clamp(0.18, 2.15);
                let lobe_w = (2.0 * hw as f32 * wm).clamp(0.16, 1.5);
                let world_off = frame.east * (ox * hw as f32) as f64
                    + frame.north * (oz * hw as f32) as f64
                    + up * ((lobe_h * 0.44 + oy * lobe_h) as f64).max(0.08);
                let lobe_rot = rot * Quat::from_euler(EulerRot::XZY, tx, (li as f32) * 1.1, tz);
                if let Ok((mut tr, mut v)) = parts.get_mut(le) {
                    tr.translation = to_render(ground + world_off);
                    tr.rotation = lobe_rot;
                    tr.scale = Vec3::new(lobe_w, lobe_h, lobe_w * 0.85);
                    *v = Visibility::Inherited;
                }
            }
        } else {
            if let Ok((_, mut v)) = parts.get_mut(pool.ember_rings[i]) {
                *v = Visibility::Hidden;
            }
            for &le in &pool.flame_lobes[i] {
                if let Ok((_, mut v)) = parts.get_mut(le) {
                    *v = Visibility::Hidden;
                }
            }
        }
    }

    // 2. Bounded local light response (<= MAX_FIRE_LIGHTS = 2, shadows disabled).
    let light_targets = select_fire_lights(&clusters, t);
    for i in 0..MAX_FIRE_LIGHTS {
        if let Some(lt) = light_targets.get(i)
            && let Some((w, _)) = area.ground(&planet, lt.area_pos, lt.lift)
        {
            if let Ok((mut tr, mut l, mut v)) = lights.get_mut(pool.lights[i]) {
                tr.translation = to_render(w);
                l.intensity = lt.intensity;
                l.range = lt.range;
                l.shadow_maps_enabled = false;
                *v = Visibility::Inherited;
            }
        } else if let Ok((_, mut l, mut v)) = lights.get_mut(pool.lights[i]) {
            l.intensity = 0.0;
            *v = Visibility::Hidden;
        }
    }

    // 3. Emit & step bounded smoke pools (combustion, damaged-machine, residual haze).
    let spawn_in_pool = |puffs: &mut Vec<SmokePuffState>,
                         seq: &mut u64,
                         category: SmokeCategory,
                         heavy: bool,
                         area_xy: [f64; 2],
                         z: f64,
                         origin_in_engine: bool,
                         base_scale: f32,
                         side: f64| {
        if let Some(slot) = puffs.iter_mut().find(|p| !p.alive) {
            *seq = seq.wrapping_add(1);
            let s = *seq ^ (t * 1000.0) as u64;
            let ang = noise(s) * TAU;
            let spd = noise(s.wrapping_add(13)) * side;
            slot.alive = true;
            slot.category = category;
            slot.heavy = heavy;
            slot.area_xy = area_xy;
            slot.z = z;
            slot.vel_xy = [ang.cos() * spd, ang.sin() * spd];
            slot.vel_z = smoke_rise_speed(category, heavy);
            slot.origin_in_engine = origin_in_engine;
            slot.age = 0.0;
            slot.life = smoke_life_s(category, heavy);
            slot.base_scale = base_scale;
            slot.spin = noise(s.wrapping_add(29)) * TAU;
        }
    };

    // 3a. Active combustion plume (warm dark-soot/orange-lit).
    if !clusters.is_empty() {
        let cadence = (0.14 / (clusters.len() as f64).sqrt()).max(0.055);
        pool.combustion_spawn_t += dt;
        if pool.combustion_spawn_t >= cadence {
            pool.combustion_spawn_t = 0.0;
            pool.spawn_seq = pool.spawn_seq.wrapping_add(1);
            let ci = (pool.spawn_seq as usize) % clusters.len();
            let c = &clusters[ci];
            let (_, h) = cluster_flame_dims(c, is_grid, t);
            let jitter_x = (noise(pool.spawn_seq.wrapping_mul(31)) - 0.5) * 0.25 * c.size.min(1.2);
            let jitter_y = (noise(pool.spawn_seq.wrapping_mul(47)) - 0.5) * 0.25 * c.size.min(1.2);
            spawn_in_pool(
                &mut pool.combustion_puffs,
                &mut pool.spawn_seq,
                SmokeCategory::ActiveCombustion,
                c.intensity > 0.65,
                [c.area_pos[0] + jitter_x, c.area_pos[1] + jitter_y],
                (h * 0.72).clamp(0.45, 1.8),
                c.in_engine_room,
                (0.28 + 0.16 * c.intensity.min(1.2)) as f32,
                0.24,
            );
        }
    } else {
        pool.combustion_spawn_t = 0.0;
    }

    // 3b. Damaged-machine smoke (cooler blue-grey ash, slower wider cadence).
    let (reactor_share, pump_share, junction_share) = if let Some(r) = items.reactor.as_ref() {
        (r.reactor.share, r.pump.share, r.junctions[0].share)
    } else {
        (
            sim.room.reactor().condition().fraction(),
            sim.room.pump().condition().fraction(),
            sim.room.junction(0).condition().fraction(),
        )
    };
    let machines = [
        (REACTOR_AT, REACTOR_SIZE[1] + 0.08, reactor_share),
        (COOLANT_PUMP_AT, 1.26, pump_share),
        (junction_centre(0), JUNCTION_BOX_SIZE[1] + 0.08, junction_share),
    ];
    for (i, (at, z, share)) in machines.into_iter().enumerate() {
        let lvl = smoke_level(share);
        let Some(every) = smoke_every(lvl) else {
            pool.damaged_spawn_t[i] = 0.0;
            continue;
        };
        pool.damaged_spawn_t[i] += dt;
        if pool.damaged_spawn_t[i] >= every {
            pool.damaged_spawn_t[i] = 0.0;
            let heavy = lvl == Smoke::Heavy;
            spawn_in_pool(
                &mut pool.damaged_puffs,
                &mut pool.spawn_seq,
                SmokeCategory::DamagedMachine,
                heavy,
                at,
                z,
                true,
                if heavy { 0.34 } else { 0.24 },
                0.34,
            );
        }
    }

    // 3c. Residual fading haze after extinguishment (never restarts fire or flame visuals).
    if clusters.is_empty() && fire_cue.residual_smoke > 0.02 && !pool.last_cluster_positions.is_empty() {
        let every = (0.22 / fire_cue.residual_smoke.max(0.2) as f64).min(0.65);
        pool.residual_spawn_t += dt;
        if pool.residual_spawn_t >= every {
            pool.residual_spawn_t = 0.0;
            pool.spawn_seq = pool.spawn_seq.wrapping_add(1);
            let idx = (pool.spawn_seq as usize) % pool.last_cluster_positions.len();
            let (xy, in_eng) = pool.last_cluster_positions[idx];
            spawn_in_pool(
                &mut pool.residual_puffs,
                &mut pool.spawn_seq,
                SmokeCategory::ResidualHaze,
                false,
                xy,
                0.35,
                in_eng,
                0.22 + 0.24 * fire_cue.residual_smoke,
                0.28,
            );
        }
    } else {
        pool.residual_spawn_t = 0.0;
    }

    // Step all smoke puffs with room-wall / ceiling / door-state clamping.
    let mut active_smoke_particles = 0u32;
    let door_open = door_obs.openness >= DOOR_OPEN_THRESHOLD;
    for p in pool
        .combustion_puffs
        .iter_mut()
        .chain(pool.damaged_puffs.iter_mut())
        .chain(pool.residual_puffs.iter_mut())
    {
        if !p.alive {
            continue;
        }
        p.age += dt as f32;
        if p.age >= p.life {
            p.alive = false;
            if let Ok((_, mut v)) = parts.get_mut(p.entity) {
                *v = Visibility::Hidden;
            }
            continue;
        }
        let sway = (t * 2.2 + p.spin).sin() * match p.category {
            SmokeCategory::ActiveCombustion => 0.12,
            SmokeCategory::DamagedMachine => 0.20,
            SmokeCategory::ResidualHaze => 0.18,
        };
        let mut next_xy = [
            p.area_xy[0] + (p.vel_xy[0] + sway) * dt,
            p.area_xy[1] + p.vel_xy[1] * dt,
        ];
        // When door is open and puff is near the north doorway, gently bias drift toward corridor.
        if door_open
            && p.origin_in_engine
            && (p.area_xy[0] - DOOR_AT[0]).abs() < 1.15
            && p.area_xy[1] > -13.2
        {
            next_xy[1] += 0.22 * dt;
        }
        let next_z = p.z + p.vel_z * dt;
        let (clamped_xy, clamped_z) =
            clamp_particle_area(next_xy, next_z, p.origin_in_engine, door_obs.openness);
        // If hitting the ceiling, spread horizontally slowly instead of piling onto one point.
        if clamped_z < next_z - 0.001 {
            p.vel_z *= 0.2;
        }
        p.area_xy = clamped_xy;
        p.z = clamped_z;

        let u = (p.age / p.life).clamp(0.0, 1.0);
        let env = (u * 5.0).min(1.0) * (1.0 - u * u);
        let scale = match p.category {
            SmokeCategory::ActiveCombustion => p.base_scale * (0.65 + 1.05 * u) * env,
            SmokeCategory::DamagedMachine => p.base_scale * (0.55 + 1.35 * u) * env,
            SmokeCategory::ResidualHaze => {
                p.base_scale * (0.75 + 1.1 * u) * env * fire_cue.residual_smoke.max(0.15)
            }
        }
        .max(0.001);

        if let Some((w, _)) = area.ground(&planet, p.area_xy, p.z)
            && let Ok((mut tr, mut v)) = parts.get_mut(p.entity)
        {
            tr.translation = to_render(w);
            tr.scale = Vec3::splat(scale);
            *v = Visibility::Inherited;
            active_smoke_particles += 1;
        }
    }

    // 4. Spray streams (local + ObservedActors #362 exact nozzle + snapshot remotes).
    let (local_trigger, local_aim) = local_trigger_and_aim(&controls, &active, &players, &items);
    let streams = resolve_spray_streams(
        area,
        &frame,
        &planet,
        &cfg,
        door_obs.openness,
        &items,
        &observed,
        local_trigger,
        local_aim,
        &all_fires,
    );
    let half = cfg.0.spray_half_angle_deg.to_radians();
    let mut shown = [false; MAX_SPRAY_ACTORS * SPRAY_PARTICLES_PER_ACTOR];
    let mut active_spray_particles = 0u32;

    for (si, s) in streams.iter().take(MAX_SPRAY_ACTORS).enumerate() {
        let count = if s.dry { 4 } else { SPRAY_PARTICLES_PER_ACTOR };
        let cone_half = if s.dry { 0.08 } else { half * 0.65 };
        for i in 0..count {
            let idx = si * SPRAY_PARTICLES_PER_ACTOR + i;
            let phase = jet_phase(t * if s.dry { 1.9 } else { 1.25 }, i % 8)
                .clamp(0.0, 1.0);
            let p = jet_point(s.origin_world, s.landing_world, cone_half, phase, jet_spin(i));
            let e = pool.spray_particles[idx];
            if let Ok(mut m) = mat_q.get_mut(e) {
                m.0 = if s.dry {
                    pool.mat_spray_dry.clone()
                } else {
                    pool.mat_spray_foam.clone()
                };
            }
            if let Ok((mut tr, mut v)) = parts.get_mut(e) {
                let sz = if s.dry {
                    0.04 + 0.04 * phase
                } else {
                    0.045 + 0.11 * phase
                };
                tr.translation = to_render(p);
                tr.scale = Vec3::splat(sz as f32);
                *v = Visibility::Inherited;
                shown[idx] = true;
                active_spray_particles += 1;
            }
        }
    }
    for (i, &e) in pool.spray_particles.iter().enumerate() {
        if !shown[i]
            && let Ok((_, mut v)) = parts.get_mut(e)
        {
            *v = Visibility::Hidden;
        }
    }

    // 5. Suppression steam (hit), dry foam bounce (miss), and brief dusty sputter (empty bottle).
    let spawn_steam_puff = |puffs: &mut Vec<SteamPuffState>,
                            mat_q: &mut Query<&mut MeshMaterial3d<StandardMaterial>, With<LsFirePart>>,
                            mat: &Handle<StandardMaterial>,
                            kind: PuffKind,
                            pos: DVec3,
                            vel: DVec3,
                            base_scale: f32,
                            life: f32| {
        if let Some(slot) = puffs.iter_mut().find(|p| !p.alive) {
            slot.alive = true;
            slot.kind = kind;
            slot.world_pos = pos;
            slot.vel_world = vel;
            slot.age = 0.0;
            slot.life = life;
            slot.base_scale = base_scale;
            if let Ok(mut m) = mat_q.get_mut(slot.entity) {
                m.0 = mat.clone();
            }
        }
    };

    pool.steam_spawn_t += dt;
    if pool.steam_spawn_t >= 0.085 {
        pool.steam_spawn_t = 0.0;
        for (si, s) in streams.iter().enumerate() {
            if s.dry {
                continue;
            }
            pool.spawn_seq = pool.spawn_seq.wrapping_add(1);
            let seed = pool.spawn_seq.wrapping_add(si as u64 * 977);
            let up = frame.dir;
            let lat_a = noise(seed) * TAU;
            let lat_r = noise(seed.wrapping_add(5)) * 0.22;
            let jitter = (frame.east * lat_a.cos() + frame.north * lat_a.sin()) * lat_r;
            if s.hitting_fire {
                spawn_steam_puff(
                    &mut pool.steam_puffs,
                    &mut mat_q,
                    &pool.mat_steam_hit,
                    PuffKind::SteamHit,
                    s.landing_world + jitter,
                    up * 0.85 + jitter * 1.4,
                    0.34,
                    0.95,
                );
            } else {
                spawn_steam_puff(
                    &mut pool.steam_puffs,
                    &mut mat_q,
                    &pool.mat_foam_miss,
                    PuffKind::FoamMiss,
                    s.landing_world + jitter * 0.35,
                    up * 0.35 - s.dir_world * 0.22 + jitter,
                    0.16,
                    0.50,
                );
            }
        }
    }

    let any_dry_now = streams.iter().any(|s| s.dry);
    if any_dry_now && !pool.dry_sputter_fired_for_pull {
        pool.dry_sputter_fired_for_pull = true;
        for s in streams.iter().filter(|s| s.dry) {
            spawn_steam_puff(
                &mut pool.steam_puffs,
                &mut mat_q,
                &pool.mat_dry_sputter,
                PuffKind::DrySputter,
                s.origin_world + s.dir_world * 0.18,
                s.dir_world * 0.85 + frame.dir * 0.15,
                0.18,
                DRY_SPUTTER_DURATION_S as f32,
            );
        }
    } else if !any_dry_now {
        pool.dry_sputter_fired_for_pull = false;
    }

    for p in &mut pool.steam_puffs {
        if !p.alive {
            continue;
        }
        p.age += dt as f32;
        if p.age >= p.life {
            p.alive = false;
            if let Ok((_, mut v)) = parts.get_mut(p.entity) {
                *v = Visibility::Hidden;
            }
            continue;
        }
        p.world_pos += p.vel_world * dt;
        let u = (p.age / p.life).clamp(0.0, 1.0);
        let env = (u * 6.0).min(1.0) * (1.0 - u);
        let s = (p.base_scale * (0.55 + 0.9 * u) * env).max(0.001);
        if let Ok((mut tr, mut v)) = parts.get_mut(p.entity) {
            tr.translation = to_render(p.world_pos);
            tr.scale = Vec3::splat(s);
            *v = Visibility::Inherited;
            active_smoke_particles += 1;
        }
    }

    // 6. Publish presentation counts and first-cue timestamps.
    let active_fire_emitters = clusters.len() as u32;
    let active_fire_lights = light_targets.len() as u32;
    pres.run_id = trial.run.run_id;
    pres.active_fire_emitters = active_fire_emitters;
    pres.active_smoke_particles = active_smoke_particles;
    pres.active_spray_particles = active_spray_particles;
    pres.active_fire_lights = active_fire_lights;

    if active_fire_emitters > 0 && !pool.first_fire_recorded {
        pool.first_fire_recorded = true;
        pres.first_fire_visual_tick = Some(trial.run.current_tick);
        pres.first_fire_visual_wall_s = Some(time.elapsed_secs_f64());
    }
    if active_spray_particles > 0 && !pool.first_spray_recorded {
        pool.first_spray_recorded = true;
        pres.first_spray_visual_tick = Some(trial.run.current_tick);
    }
    if active_fire_emitters == 0
        && fire_cue.residual_smoke > 0.0
        && pool.first_fire_recorded
        && !pool.first_recovery_recorded
    {
        pool.first_recovery_recorded = true;
        pres.first_recovery_visual_tick = Some(trial.run.current_tick);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sample_cell(id: u64, x: f64, y: f64, intensity: f64) -> FireSample {
        FireSample {
            id,
            area_pos: [x, y],
            size: 1.0,
            intensity,
            in_engine_room: place_of([x, y]) == Place::Engine,
        }
    }

    #[test]
    fn twenty_five_burning_grid_cells_respect_emitter_and_light_caps() {
        let mut cells = Vec::new();
        for r in 0..5 {
            for c in 0..5 {
                let x = -16.5 + c as f64 * 1.0;
                let y = -17.5 + r as f64 * 1.0;
                cells.push(sample_cell((r * 5 + c) as u64, x, y, 0.4 + 0.12 * (r as f64)));
            }
        }
        assert_eq!(cells.len(), 25);

        let clusters = cluster_fires(&cells, MAX_FIRE_EMITTERS);
        assert!(!clusters.is_empty());
        assert!(
            clusters.len() <= MAX_FIRE_EMITTERS,
            "emitters {} must not exceed {}",
            clusters.len(),
            MAX_FIRE_EMITTERS
        );
        let lights = select_fire_lights(&clusters, 1.25);
        assert!(
            lights.len() <= MAX_FIRE_LIGHTS,
            "lights {} must not exceed {}",
            lights.len(),
            MAX_FIRE_LIGHTS
        );
        assert!(lights.iter().all(|l| l.intensity.is_finite() && l.intensity > 0.0 && l.range.is_finite()));
    }

    #[test]
    fn single_fire_keeps_exact_origin_and_one_light() {
        let one = [sample_cell(7, -17.0, -18.0, 0.7)];
        let clusters = cluster_fires(&one, MAX_FIRE_EMITTERS);
        assert_eq!(clusters.len(), 1);
        assert_eq!(clusters[0].area_pos, [-17.0, -18.0]);
        let lights = select_fire_lights(&clusters, 0.5);
        assert_eq!(lights.len(), 1);
        assert!(select_fire_lights(&[], 0.5).is_empty());
    }

    #[test]
    fn damaged_machine_smoke_is_distinct_from_combustion_and_residual_decays_without_reigniting() {
        assert_eq!(max_damaged_smoke_share(1.0, 1.0, 1.0), 0.0);
        assert!(max_damaged_smoke_share(1.0, 0.40, 1.0) > 0.0);
        assert!(max_damaged_smoke_share(1.0, 0.10, 1.0) > max_damaged_smoke_share(1.0, 0.40, 1.0));
        assert!(
            smoke_rise_speed(SmokeCategory::ActiveCombustion, true)
                > smoke_rise_speed(SmokeCategory::DamagedMachine, true)
        );
        assert!(
            smoke_rise_speed(SmokeCategory::DamagedMachine, true)
                > smoke_rise_speed(SmokeCategory::ResidualHaze, false)
        );

        let mut tracker = FireEdgeTracker::default();
        let ev = tracker.step(0.1, 1, Some([-17.0, -18.0]), LocalSprayTrigger::Off, false);
        assert!(ev.is_empty());
        assert_eq!(tracker.residual_level(), 0.0);

        let ev_out = tracker.step(0.1, 0, None, LocalSprayTrigger::Off, false);
        assert_eq!(ev_out, vec![FireCueEvent::FireExtinguished]);
        let r0 = tracker.residual_level();
        assert!((r0 - 1.0).abs() < 1e-6);

        // Residual decays smoothly to 0 and never emits FireExtinguished again or restarts flames.
        let mut saw_extra = false;
        for _ in 0..40 {
            let e = tracker.step(0.1, 0, None, LocalSprayTrigger::Off, false);
            if !e.is_empty() {
                saw_extra = true;
            }
        }
        assert!(!saw_extra, "residual smoke decay must not emit repeat fire events");
        assert_eq!(tracker.residual_level(), 0.0);
    }

    #[test]
    fn room_boundary_clamping_respects_closed_vs_open_door() {
        let wall_y = ROOM.centre[1] + ROOM.half[1];
        // Closed door: puff trying to leave engine room through doorway stays inside wall + ceiling.
        let (closed_xy, closed_z) = clamp_particle_area([DOOR_AT[0], wall_y + 1.5], 5.0, true, 0.0);
        assert!(closed_xy[1] <= wall_y, "closed door must clip smoke inside engine room: {closed_xy:?}");
        assert!(closed_z < ROOM_HEIGHT, "ceiling must clip smoke below ROOM_HEIGHT: {closed_z}");

        // Open door: puff inside doorway X span may drift naturally into corridor.
        let (open_xy, _) = clamp_particle_area([DOOR_AT[0], wall_y + 1.5], 1.5, true, 0.9);
        assert!(open_xy[1] > wall_y, "open door must allow doorway drift into corridor: {open_xy:?}");

        // Open door: puff far east of doorway still clips against solid north wall.
        let (side_xy, _) = clamp_particle_area([-10.0, wall_y + 1.5], 1.5, true, 0.9);
        assert!(side_xy[1] <= wall_y, "solid north wall outside doorway must stay clipped: {side_xy:?}");
    }

    #[test]
    fn dry_bottle_detection_edge_trigger_and_clean_reset() {
        assert_eq!(
            classify_local_spray_trigger(true, false, false, false, true, Some(50.0)),
            LocalSprayTrigger::Working
        );
        assert_eq!(
            classify_local_spray_trigger(true, false, false, false, true, Some(0.0)),
            LocalSprayTrigger::DryEmpty
        );
        assert_eq!(
            classify_local_spray_trigger(true, false, false, false, false, Some(0.0)),
            LocalSprayTrigger::Off
        );

        let mut tracker = FireEdgeTracker::default();
        // Holding dry bottle fires SprayDryClick ONCE per pull.
        let e1 = tracker.step(0.05, 1, Some([-17.0, -18.0]), LocalSprayTrigger::DryEmpty, false);
        let e2 = tracker.step(0.05, 1, Some([-17.0, -18.0]), LocalSprayTrigger::DryEmpty, false);
        assert_eq!(e1, vec![FireCueEvent::SprayDryClick]);
        assert!(e2.is_empty(), "held dry trigger must not spam clicks");

        // Release and pull again -> fires once more.
        let _ = tracker.step(0.05, 1, Some([-17.0, -18.0]), LocalSprayTrigger::Off, false);
        let e3 = tracker.step(0.05, 1, Some([-17.0, -18.0]), LocalSprayTrigger::DryEmpty, false);
        assert_eq!(e3, vec![FireCueEvent::SprayDryClick]);

        // Extinguish -> residual active -> reset clears everything cleanly.
        let _ = tracker.step(0.05, 0, None, LocalSprayTrigger::Off, false);
        assert!(tracker.residual_level() > 0.0);
        tracker.reset();
        assert_eq!(tracker.residual_level(), 0.0);
        assert!(!tracker.had_fire_this_run);
        assert!(!tracker.was_any_fire_active);
        assert!(!tracker.was_local_dry);
        assert!(!tracker.was_local_working);
    }

    #[test]
    fn spray_ray_clips_at_closed_door_and_passes_when_open() {
        let closed_d = ray_room_distance([DOOR_AT[0], -13.0], 1.3, [0.0, 1.0], 0.0, 4.0, 0.0);
        let open_d = ray_room_distance([DOOR_AT[0], -13.0], 1.3, [0.0, 1.0], 0.0, 4.0, 1.0);
        assert!(closed_d < 2.2, "closed door should clip missed spray: {closed_d}");
        assert!(open_d > closed_d + 1.0, "open door should allow spray through doorway: {open_d}");
    }
}
