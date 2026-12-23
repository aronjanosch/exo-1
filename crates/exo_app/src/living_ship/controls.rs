//! #360 Physical controls adapter for the Living Ship opt-in trial.
//!
//! Binds pure `device_core::controls` state machines to the authored `pump_panel.glb`
//! and `preview_kit.glb` assemblies without modifying `interact.rs`.

use crate::precision::Wide;
use crate::controls::{Actions, Bindings, Tap};
/// The old pump housing's hit-box id (gone since round/all has no pump housing): the lever's
/// ray test ignores it, which is a no-op now.
const COOLANT_PUMP: &str = "engine_coolant_pump";
use crate::dev_area::ship::{wire_pump, ReactorSim};
use crate::dev_area::{DevArea, DevBox};
use crate::displays::ActiveDisplay;
use crate::grab::Grab;
use crate::interact::{key_cap, key_label, Interaction, Target};
use crate::items::{Items, LOCAL};
use crate::living_ship::contract::{
    ActionCue, ActionCueKind, LivingShipReset, LivingShipTrial, PresentationCues,
    PumpControlState, PumpLampState, PREVIEW_STAND_AT, PREVIEW_STAND_TURN_DEG, PUMP_CONTROLS_AT,
    PUMP_CONTROLS_LIFT,
};
use crate::origin::WorldPos;
use crate::town::Frame as AreaFrame;
use crate::walker::{Player, EYE_HEIGHT};
use crate::Layer;
use avian3d::prelude::{Collider, CollisionLayers, LayerMask, Position, RigidBody, Rotation};
use bevy::gltf::GltfAssetLabel;
use bevy::math::{DQuat, DVec3};
use bevy::prelude::*;
use device_core::controls::{
    ButtonOutcome, DetentedLever, FlowNeedle, GuardedButton, KeyedSlot, LeverOutcome, LeverVisual,
    LockOutcome, PartId, PartLocks, SlotItem, SlotOutcome, ToggleSwitch,
};
use display_core::hud::{PromptKind, PromptView};
use display_core::Tone;
use item_core::wire::ReactorAsk;
use reactor_core::engine_room::PumpMode;
use walker_core::Frame;

pub const PUMP_PANEL_GLB: &str = "physical_controls/pump_panel.glb";
pub const PREVIEW_KIT_GLB: &str = "physical_controls/preview_kit.glb";
pub const PREVIEW_STAND_ID: &str = "living_ship_preview_stand";

/// Orientation of the pump control panel: front (+Z in glTF) faces north (+y) toward doorway.
pub const PUMP_PANEL_TURN_DEG: f64 = 180.0;
pub const REACH_M: f64 = 2.4;
pub const CONE_HALF_RAD: f64 = 0.24;

/// Lever swing angles around local glTF +Z (viewer-facing: + = LEFT/OFF, 0 = UP/LOW, - = RIGHT/HIGH).
pub const LEVER_ANGLE_OFF_RAD: f64 = 0.58;
pub const LEVER_ANGLE_HIGH_RAD: f64 = -0.58;

/// Flow needle sweep angles around local glTF +Z (0.0 = bottom-left, 1.0 = bottom-right).
pub const NEEDLE_ANGLE_ZERO_RAD: f64 = 2.094_395_102_393_195_3;
pub const NEEDLE_ANGLE_FULL_RAD: f64 = -2.094_395_102_393_195_3;

/// Toggle switch angles around local glTF +X (+ = down/OFF, - = up/ON).
pub const TOGGLE_ANGLE_OFF_RAD: f32 = 0.55;
pub const TOGGLE_ANGLE_ON_RAD: f32 = -0.55;

/// Hinged safety guard angles around local glTF +X (0 = shut, -1.85 = open forward & up).
pub const GUARD_ANGLE_CLOSED_RAD: f32 = 0.0;
pub const GUARD_ANGLE_OPEN_RAD: f32 = -1.85;

/// Momentary plunger travel inward along local glTF -Z when depressed.
pub const BUTTON_REST_Z: f32 = 0.215;
pub const BUTTON_PRESS_TRAVEL: f32 = 0.032;

/// Keyed slot item local position matching `preview_kit.glb`.
pub const SLOT_KEY_KIND: &str = "fixture_key";
pub const SLOT_ITEM_INSERTED_Z: f32 = 0.240;

/// Per-part lock IDs (independent locks; never machine-wide).
pub const PART_PUMP_LEVER: PartId = PartId(1);
pub const PART_TOGGLE: PartId = PartId(2);
pub const PART_GUARD: PartId = PartId(3);
pub const PART_BUTTON: PartId = PartId(4);
pub const PART_SLOT: PartId = PartId(5);

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ControlPart {
    PumpLever,
    Toggle,
    Guard,
    GuardedButton,
    KeyedSlot,
}

#[derive(Clone, Debug)]
pub struct AimedControl {
    pub part: ControlPart,
    pub world_pos: DVec3,
    pub distance: f64,
}

#[derive(Clone, Debug)]
pub struct ControlTargetBox {
    pub part: ControlPart,
    pub center: DVec3,
    pub rot: DQuat,
    pub half: DVec3,
    pub ignore_box_id: &'static str,
}

#[derive(Clone, Debug)]
pub struct OccluderBox {
    pub id: String,
    pub center: DVec3,
    pub rot: DQuat,
    pub half: DVec3,
}

#[derive(Resource, Debug)]
pub struct PhysicalControlsState {
    pub pump_lever: DetentedLever,
    pub pump_lever_visual: LeverVisual,
    pub pump_needle: FlowNeedle,
    pub pending_pump_mode: Option<(PumpMode, u8)>,
    pub toggle: ToggleSwitch,
    pub toggle_angle_rad: f32,
    pub guarded: GuardedButton,
    pub guard_angle_rad: f32,
    pub slot: KeyedSlot,
    pub next_key_id: u64,
    pub locks: PartLocks,
    pub aimed: Option<AimedControl>,
}

impl Default for PhysicalControlsState {
    fn default() -> Self {
        let pump_lever = DetentedLever::new(3, 1);
        let init_angle = lever_angle_for(pump_lever.detent());
        Self {
            pump_lever,
            pump_lever_visual: LeverVisual::new(init_angle),
            pump_needle: FlowNeedle::new(0.0, 5.0),
            pending_pump_mode: None,
            toggle: ToggleSwitch::new(false),
            toggle_angle_rad: TOGGLE_ANGLE_OFF_RAD,
            guarded: GuardedButton::new(false),
            guard_angle_rad: GUARD_ANGLE_CLOSED_RAD,
            slot: KeyedSlot::new(SLOT_KEY_KIND),
            next_key_id: 1,
            locks: PartLocks::new(),
            aimed: None,
        }
    }
}

impl PhysicalControlsState {
    pub fn reset_from_pump(&mut self, mode: PumpMode, actual_flow: f64) {
        let detent = detent_of(mode);
        self.pump_lever.reconstruct(detent);
        self.pump_lever_visual.reconstruct(lever_angle_for(detent));
        self.pump_needle.reconstruct(actual_flow);
        self.pending_pump_mode = None;
        self.toggle.reconstruct(false);
        self.toggle_angle_rad = TOGGLE_ANGLE_OFF_RAD;
        self.guarded.reset();
        self.guard_angle_rad = GUARD_ANGLE_CLOSED_RAD;
        self.slot.reconstruct(None);
        self.locks.clear();
        self.aimed = None;
    }
}

#[derive(Component)]
struct PumpPanelRoot;

#[derive(Component)]
struct PreviewStandRoot;

#[derive(Component)]
struct PreviewStandCollider;

#[derive(Resource, Default)]
struct ControlVisualHandles {
    pump_root: Option<Entity>,
    lever_pivot: Option<Entity>,
    needle_pivot: Option<Entity>,
    status_lamp: Option<Entity>,
    lamp_material: Option<Handle<StandardMaterial>>,
    preview_root: Option<Entity>,
    toggle_pivot: Option<Entity>,
    guard_pivot: Option<Entity>,
    button_plunger: Option<Entity>,
    slot_item: Option<Entity>,
    for_planet: Option<warp_core::PlanetId>,
}

pub fn plugin(app: &mut App) {
    app.init_resource::<PhysicalControlsState>();
    app.add_systems(
        Update,
        spawn_stand_collider
            .in_set(crate::phases::Frame::World)
            .run_if(resource_exists::<LivingShipTrial>),
    );
    app.add_systems(
        FixedUpdate,
        handle_reset
            .in_set(crate::phases::Fx::Input)
            .run_if(resource_exists::<LivingShipTrial>),
    );
    app.add_systems(
        FixedUpdate,
        controls_pre_interact
            .before(crate::interact::interaction)
            .in_set(crate::phases::Fx::Walker)
            .run_if(resource_exists::<LivingShipTrial>),
    );
    app.add_systems(
        FixedUpdate,
        controls_post_interact
            .after(crate::interact::interaction)
            .before(crate::walker::walker_step)
            .in_set(crate::phases::Fx::Walker)
            .run_if(resource_exists::<LivingShipTrial>),
    );
    app.add_systems(
        FixedUpdate,
        step_controls_and_sync
            .in_set(crate::phases::Fx::Effects)
            .run_if(resource_exists::<LivingShipTrial>),
    );
}

pub fn window_plugin(app: &mut App) {
    app.init_resource::<ControlVisualHandles>();
    app.add_systems(
        Update,
        (spawn_control_models, bind_control_nodes, animate_control_models)
            .chain()
            .in_set(crate::phases::Frame::World)
            .run_if(resource_exists::<LivingShipTrial>),
    );
}

fn detent_of(mode: PumpMode) -> u8 {
    match mode {
        PumpMode::Off => 0,
        PumpMode::Low => 1,
        PumpMode::High => 2,
    }
}

fn mode_of_detent(detent: u8) -> PumpMode {
    match detent {
        0 => PumpMode::Off,
        1 => PumpMode::Low,
        _ => PumpMode::High,
    }
}

fn mode_label(mode: PumpMode) -> &'static str {
    match mode {
        PumpMode::Off => "OFF",
        PumpMode::Low => "LOW",
        PumpMode::High => "HIGH",
    }
}

fn lever_angle_for(detent: u8) -> f64 {
    let span = 2.0;
    let t = (detent.min(2) as f64 / span).clamp(0.0, 1.0);
    LEVER_ANGLE_OFF_RAD + (LEVER_ANGLE_HIGH_RAD - LEVER_ANGLE_OFF_RAD) * t
}

fn assembly_pose(
    frame: &AreaFrame,
    planet: &crate::env::PlanetRes,
    at: [f64; 2],
    lift: f64,
    turn_deg: f64,
) -> (DVec3, DQuat) {
    let (ground, up) = frame.ground(planet, at[0], at[1], lift);
    let rot = frame.rotation(up, turn_deg);
    (ground, rot)
}

fn part_targets(
    frame: &AreaFrame,
    planet: &crate::env::PlanetRes,
) -> [ControlTargetBox; 5] {
    let (pump_pos, pump_rot) = assembly_pose(
        frame,
        planet,
        PUMP_CONTROLS_AT,
        PUMP_CONTROLS_LIFT,
        PUMP_PANEL_TURN_DEG,
    );
    let (stand_pos, stand_rot) = assembly_pose(
        frame,
        planet,
        PREVIEW_STAND_AT,
        0.0,
        PREVIEW_STAND_TURN_DEG,
    );
    [
        ControlTargetBox {
            part: ControlPart::PumpLever,
            center: pump_pos + pump_rot * DVec3::new(-0.22, 0.50, 0.22),
            rot: pump_rot,
            half: DVec3::new(0.22, 0.26, 0.14),
            ignore_box_id: COOLANT_PUMP,
        },
        ControlTargetBox {
            part: ControlPart::Toggle,
            center: stand_pos + stand_rot * DVec3::new(-0.39, 1.04, 0.26),
            rot: stand_rot,
            half: DVec3::new(0.11, 0.14, 0.12),
            ignore_box_id: PREVIEW_STAND_ID,
        },
        ControlTargetBox {
            part: ControlPart::Guard,
            center: stand_pos + stand_rot * DVec3::new(0.0, 1.155, 0.25),
            rot: stand_rot,
            half: DVec3::new(0.13, 0.08, 0.10),
            ignore_box_id: PREVIEW_STAND_ID,
        },
        ControlTargetBox {
            part: ControlPart::GuardedButton,
            center: stand_pos + stand_rot * DVec3::new(0.0, 1.01, 0.25),
            rot: stand_rot,
            half: DVec3::new(0.11, 0.09, 0.10),
            ignore_box_id: PREVIEW_STAND_ID,
        },
        ControlTargetBox {
            part: ControlPart::KeyedSlot,
            center: stand_pos + stand_rot * DVec3::new(0.39, 1.04, 0.24),
            rot: stand_rot,
            half: DVec3::new(0.12, 0.13, 0.11),
            ignore_box_id: PREVIEW_STAND_ID,
        },
    ]
}

/// Returns distance `t >= 0` where ray `(origin, dir)` enters an oriented box within `max_dist`.
pub fn ray_box_distance(
    origin: DVec3,
    dir: DVec3,
    box_center: DVec3,
    box_rot: DQuat,
    half: DVec3,
    max_dist: f64,
) -> Option<f64> {
    if !origin.is_finite() || !dir.is_finite() || !box_center.is_finite() || !half.is_finite() {
        return None;
    }
    let inv = box_rot.inverse();
    let o = inv * (origin - box_center);
    let d = inv * dir;
    let mut lo = 0.0_f64;
    let mut hi = max_dist;
    let oa = [o.x, o.y, o.z];
    let da = [d.x, d.y, d.z];
    let ha = [half.x, half.y, half.z];
    for i in 0..3 {
        if da[i].abs() < 1e-12 {
            if oa[i].abs() > ha[i] {
                return None;
            }
        } else {
            let a = (-ha[i] - oa[i]) / da[i];
            let b = (ha[i] - oa[i]) / da[i];
            lo = lo.max(a.min(b));
            hi = hi.min(a.max(b));
            if lo > hi {
                return None;
            }
        }
    }
    (lo <= max_dist && hi >= 0.0).then_some(lo.max(0.0))
}

/// Picks the best visible, unoccluded, front-facing physical control within `reach`.
pub fn pick_control(
    eye: DVec3,
    look: DVec3,
    reach: f64,
    cone_half_rad: f64,
    targets: &[ControlTargetBox],
    occluders: &[OccluderBox],
) -> Option<AimedControl> {
    if !eye.is_finite() || !look.is_finite() {
        return None;
    }
    let dir = look.normalize_or_zero();
    if dir == DVec3::ZERO {
        return None;
    }
    let mut best: Option<(f64, f64, AimedControl)> = None;
    for t in targets {
        let to = t.center - eye;
        let dist = to.length();
        if !dist.is_finite() || dist > reach + t.half.length() || dist < 1e-4 {
            continue;
        }
        // Only interactable from the front side of the panel.
        let front = t.rot * DVec3::Z;
        if (eye - t.center).dot(front) <= -0.02 {
            continue;
        }
        let direct = ray_box_distance(eye, dir, t.center, t.rot, t.half, reach);
        let cone_hit = if direct.is_none() {
            grab_core::in_cone(eye, dir, t.center, cone_half_rad, reach)
        } else {
            None
        };
        if direct.is_none() && cone_hit.is_none() {
            continue;
        }
        let score_angle = if direct.is_some() { 0.0 } else { to.angle_between(dir) };
        let target_dist = direct.unwrap_or(dist);
        let to_dir = to / dist;
        // Occlusion check along the sightline to the control centre.
        let occluded = occluders.iter().any(|occ| {
            if occ.id == t.ignore_box_id {
                return false;
            }
            if let Some(hit_d) = ray_box_distance(eye, to_dir, occ.center, occ.rot, occ.half, dist) {
                hit_d + 0.06 < dist
            } else {
                false
            }
        });
        if occluded {
            continue;
        }
        let cand = AimedControl {
            part: t.part,
            world_pos: t.center,
            distance: target_dist,
        };
        if best.as_ref().is_none_or(|(ba, bd, _)| {
            score_angle < *ba - 1e-4 || ((score_angle - *ba).abs() <= 1e-4 && target_dist < *bd)
        }) {
            best = Some((score_angle, target_dist, cand));
        }
    }
    best.map(|(_, _, a)| a)
}

fn spawn_stand_collider(
    mut commands: Commands,
    planet: Res<crate::env::PlanetRes>,
    mut area: ResMut<DevArea>,
    existing: Query<Entity, With<PreviewStandCollider>>,
    mut done: Local<Option<warp_core::PlanetId>>,
) {
    if *done == Some(planet.id) && !existing.is_empty() {
        return;
    }
    let Some(frame) = area.frame else { return };
    for e in &existing {
        commands.entity(e).despawn();
    }
    *done = Some(planet.id);
    let (ground, up) = frame.ground(&planet, PREVIEW_STAND_AT[0], PREVIEW_STAND_AT[1], 0.0);
    let rot = frame.rotation(up, PREVIEW_STAND_TURN_DEG);
    let size = DVec3::new(1.18, 1.42, 0.40);
    let centre = ground + up * (size.y * 0.5);
    let e = commands
        .spawn((
            RigidBody::Static,
            Collider::cuboid(size.x as f32, size.y as f32, size.z as f32),
            Position(centre),
            Rotation(rot.as_quat()),
            CollisionLayers::new(Layer::World, LayerMask::ALL),
            DevBox {
                id: PREVIEW_STAND_ID.into(),
                colour: [0.22, 0.25, 0.29],
                size,
            },
            PreviewStandCollider,
        ))
        .id();
    area.entities.push(e);
}

fn handle_reset(
    mut resets: MessageReader<LivingShipReset>,
    sim: Res<ReactorSim>,
    mut state: ResMut<PhysicalControlsState>,
) {
    if resets.read().last().is_some() {
        state.reset_from_pump(sim.room.pump().mode(), sim.room.flow());
    }
}

#[allow(clippy::too_many_arguments)]
fn controls_pre_interact(
    trial: Res<LivingShipTrial>,
    area: Res<DevArea>,
    planet: Res<crate::env::PlanetRes>,
    active: Res<ActiveDisplay>,
    grab: Res<Grab>,
    gp: Res<crate::gameplay::Gameplay>,
    players: Query<&Player>,
    boxes: Query<(&DevBox, &Position, &Rotation)>,
    mut actions: ResMut<Actions>,
    mut items: ResMut<Items>,
    sim: Res<ReactorSim>,
    mut state: ResMut<PhysicalControlsState>,
    mut pres: ResMut<PresentationCues>,
    mut cues: MessageWriter<ActionCue>,
) {
    state.aimed = None;
    let Some(frame) = area.frame else { return };
    let Ok(pl) = players.single() else { return };
    let on_foot = pl.ship.is_none() && !pl.seated && !pl.fly;
    if !on_foot || active.using().is_some() || grab.held.is_some() || gp.panel.is_some() {
        return;
    }
    let eye = pl.world_pos(Frame::IDENTITY) + pl.world_up(Frame::IDENTITY) * EYE_HEIGHT;
    let look = pl.world_look(Frame::IDENTITY);
    let targets = part_targets(&frame, &planet);
    let occluders: Vec<OccluderBox> = boxes
        .iter()
        .map(|(b, p, r)| OccluderBox {
            id: b.id.clone(),
            center: p.0,
            rot: r.0.wide(),
            half: b.size * 0.5,
        })
        .collect();
    let Some(aimed) = pick_control(eye, look, REACH_M, CONE_HALF_RAD, &targets, &occluders) else {
        return;
    };
    state.aimed = Some(aimed.clone());
    if !actions.take_tap(Tap::Interact) {
        return;
    }

    let run_id = trial.run.run_id;
    let tick = trial.run.current_tick;
    let sim_s = trial.run.current_sim_s;
    let world_pos = Some(aimed.world_pos);
    let mut emit = |kind: ActionCueKind, accepted: bool| {
        cues.write(ActionCue {
            run_id,
            tick,
            sim_s,
            kind,
            world_pos,
            accepted,
        });
    };

    match aimed.part {
        ControlPart::PumpLever => {
            let op = u64::from(LOCAL);
            let powered = sim.room.powered();
            let lock_ok = state.locks.try_acquire(PART_PUMP_LEVER, op);
            let allowed = powered && matches!(lock_ok, LockOutcome::Acquired | LockOutcome::AlreadyHeld);
            let outcome = state.pump_lever.cycle_next(|_| allowed);
            match outcome {
                LeverOutcome::Moved { from, to } => {
                    let next_mode = mode_of_detent(to);
                    items.ask_reactor(ReactorAsk::SetPumpMode(wire_pump(next_mode)));
                    state.pending_pump_mode = Some((next_mode, 12));
                    pres.first_pump_lever_visual_tick.get_or_insert(tick);
                    emit(ActionCueKind::LeverDetent { from, to }, true);
                }
                LeverOutcome::Refused { current, attempted } => {
                    let dir = if attempted > current { -0.14 } else { 0.14 };
                    state.pump_lever_visual.kick(dir);
                    emit(ActionCueKind::LeverRefused { attempted }, false);
                }
                LeverOutcome::AtLimit { .. } => {}
            }
            state.locks.release(PART_PUMP_LEVER, op);
        }
        ControlPart::Toggle => {
            let op = u64::from(LOCAL);
            if matches!(state.locks.try_acquire(PART_TOGGLE, op), LockOutcome::Acquired | LockOutcome::AlreadyHeld) {
                let on = state.toggle.flip();
                emit(ActionCueKind::ToggleFlipped { on }, true);
                state.locks.release(PART_TOGGLE, op);
            }
        }
        ControlPart::Guard => {
            let op = u64::from(LOCAL);
            if matches!(state.locks.try_acquire(PART_GUARD, op), LockOutcome::Acquired | LockOutcome::AlreadyHeld) {
                let open = state.guarded.toggle_cover();
                emit(ActionCueKind::GuardMoved { open }, true);
                state.locks.release(PART_GUARD, op);
            }
        }
        ControlPart::GuardedButton => {
            let op = u64::from(LOCAL);
            if matches!(state.locks.try_acquire(PART_BUTTON, op), LockOutcome::Acquired | LockOutcome::AlreadyHeld) {
                match state.guarded.press() {
                    ButtonOutcome::Pressed => emit(ActionCueKind::ButtonPressed, true),
                    ButtonOutcome::BlockedByGuard => emit(ActionCueKind::ButtonBlockedByGuard, false),
                }
                state.locks.release(PART_BUTTON, op);
            }
        }
        ControlPart::KeyedSlot => {
            let op = u64::from(LOCAL);
            if matches!(state.locks.try_acquire(PART_SLOT, op), LockOutcome::Acquired | LockOutcome::AlreadyHeld) {
                if state.slot.is_empty() {
                    let id = state.next_key_id;
                    state.next_key_id = state.next_key_id.wrapping_add(1);
                    match state.slot.insert(SlotItem {
                        kind: SLOT_KEY_KIND.into(),
                        id,
                    }) {
                        SlotOutcome::Inserted => emit(ActionCueKind::SlotInserted, true),
                        SlotOutcome::RefusedOccupied(_) | SlotOutcome::RefusedWrongKind(_) => {
                            emit(ActionCueKind::SlotRefused, false);
                        }
                    }
                } else if state.slot.remove().is_some() {
                    emit(ActionCueKind::SlotRemoved, true);
                }
                state.locks.release(PART_SLOT, op);
            }
        }
    }
}

fn controls_post_interact(
    bindings: Res<Bindings>,
    sim: Res<ReactorSim>,
    state: Res<PhysicalControlsState>,
    mut inter: ResMut<Interaction>,
) {
    let Some(aimed) = &state.aimed else { return };
    // Never clobber higher-priority crates, items, displays, seats, or counters.
    if matches!(
        inter.target,
        Some(
            Target::Crate(..)
                | Target::Drop(_)
                | Target::Item(_)
                | Target::Panel(_)
                | Target::LeavePanel(_)
                | Target::Seat
                | Target::SeatLocked
                | Target::SeatTaken
                | Target::StandUp
                | Target::Counter(_)
                | Target::Accept(_)
        )
    ) {
        return;
    }

    let key = key_label(&bindings, Tap::Interact);
    let key_c = key_cap(&bindings, Tap::Interact);
    let mut view = PromptView::default();
    let kind;
    let prompt;

    match aimed.part {
        ControlPart::PumpLever => {
            let cur = state.pump_lever.detent();
            let next = (cur + 1) % state.pump_lever.count();
            let cur_lbl = mode_label(mode_of_detent(cur));
            let next_lbl = mode_label(mode_of_detent(next));
            if sim.room.powered() {
                kind = PromptKind::Use;
                prompt = format!("[{key}] Pump lever ({cur_lbl} -> {next_lbl})");
                view.verb = "Step".into();
                view.name = format!("Pump lever ({cur_lbl} -> {next_lbl})");
            } else {
                kind = PromptKind::Blocked;
                prompt = format!("Pump lever ({cur_lbl}, no power)");
                view.verb = "Blocked".into();
                view.name = "Pump lever".into();
                view.note = "▲ No power".into();
                view.note_tone = Tone::Warn;
            }
        }
        ControlPart::Toggle => {
            let label = if state.toggle.is_on() { "ON -> OFF" } else { "OFF -> ON" };
            kind = PromptKind::Use;
            prompt = format!("[{key}] Flip toggle ({label})");
            view.verb = "Flip".into();
            view.name = format!("Toggle ({label})");
        }
        ControlPart::Guard => {
            let open = state.guarded.cover_open();
            kind = PromptKind::Use;
            prompt = if open {
                format!("[{key}] Close safety guard")
            } else {
                format!("[{key}] Open safety guard")
            };
            view.verb = if open { "Close".into() } else { "Open".into() };
            view.name = "Safety guard".into();
        }
        ControlPart::GuardedButton => {
            if state.guarded.cover_open() {
                kind = PromptKind::Use;
                prompt = format!("[{key}] Press test button");
                view.verb = "Press".into();
                view.name = "Test button".into();
            } else {
                kind = PromptKind::Blocked;
                prompt = "Guarded button (open cover first)".into();
                view.verb = "Blocked".into();
                view.name = "Guarded button".into();
                view.note = format!("▲ Open cover first ({key_c})");
                view.note_tone = Tone::Warn;
            }
        }
        ControlPart::KeyedSlot => {
            kind = PromptKind::Use;
            if state.slot.is_empty() {
                prompt = format!("[{key}] Insert fixture key");
                view.verb = "Insert".into();
                view.name = "Fixture key".into();
            } else {
                prompt = format!("[{key}] Remove fixture key");
                view.verb = "Remove".into();
                view.name = "Fixture key".into();
            }
        }
    }

    inter.prompt = prompt;
    inter.kind = kind;
    inter.view = view;
    inter.at = Some(aimed.world_pos);
    inter.edge = None;
}

fn step_controls_and_sync(
    time: Res<Time>,
    area: Res<DevArea>,
    planet: Res<crate::env::PlanetRes>,
    sim: Res<ReactorSim>,
    mut state: ResMut<PhysicalControlsState>,
    mut pump_state: ResMut<PumpControlState>,
) {
    let dt = time.delta_secs_f64();
    let dt_f32 = if dt.is_finite() { dt.max(0.0) as f32 } else { 0.0 };

    // Reconcile pump lever with authoritative sim state, honoring brief pending ask window.
    let auth_mode = sim.room.pump().mode();
    if let Some((expected, ticks_left)) = state.pending_pump_mode {
        if auth_mode == expected {
            state.pending_pump_mode = None;
        } else if ticks_left <= 1 {
            state.pending_pump_mode = None;
            state.pump_lever.reconstruct(detent_of(auth_mode));
        } else {
            state.pending_pump_mode = Some((expected, ticks_left - 1));
        }
    } else if state.pump_lever.detent() != detent_of(auth_mode) {
        state.pump_lever.reconstruct(detent_of(auth_mode));
    }

    let lever_target = lever_angle_for(state.pump_lever.detent());
    let lever_angle = state.pump_lever_visual.step(dt, lever_target);
    let needle_val = state.pump_needle.step(dt, sim.room.flow());

    // Smooth non-pump kit visual transitions.
    let toggle_target = if state.toggle.is_on() {
        TOGGLE_ANGLE_ON_RAD
    } else {
        TOGGLE_ANGLE_OFF_RAD
    };
    let toggle_alpha = (1.0 - (-16.0 * dt_f32).exp()).clamp(0.0, 1.0);
    state.toggle_angle_rad += (toggle_target - state.toggle_angle_rad) * toggle_alpha;
    if !state.toggle_angle_rad.is_finite() {
        state.toggle_angle_rad = toggle_target;
    }

    let guard_target = if state.guarded.cover_open() {
        GUARD_ANGLE_OPEN_RAD
    } else {
        GUARD_ANGLE_CLOSED_RAD
    };
    let guard_alpha = (1.0 - (-12.0 * dt_f32).exp()).clamp(0.0, 1.0);
    state.guard_angle_rad += (guard_target - state.guard_angle_rad) * guard_alpha;
    if !state.guard_angle_rad.is_finite() {
        state.guard_angle_rad = guard_target;
    }

    state.guarded.step(dt);

    // Publish physical pump state to shared contract.
    pump_state.lever_angle_rad = if lever_angle.is_finite() {
        lever_angle as f32
    } else {
        0.0
    };
    pump_state.needle_flow = if needle_val.is_finite() {
        needle_val.clamp(0.0, 1.0) as f32
    } else {
        0.0
    };
    pump_state.operator = state.locks.holder(PART_PUMP_LEVER).map(|h| h as item_core::PlayerId);
    if let Some(frame) = area.frame {
        let (pump_pos, pump_rot) = assembly_pose(
            &frame,
            &planet,
            PUMP_CONTROLS_AT,
            PUMP_CONTROLS_LIFT,
            PUMP_PANEL_TURN_DEG,
        );
        let pivot_local = DVec3::new(-0.22, 0.32, 0.21);
        let arm_local = DQuat::from_rotation_z(lever_angle) * DVec3::new(0.0, 0.355, 0.02);
        let handle = pump_pos + pump_rot * (pivot_local + arm_local);
        pump_state.handle_world_pos = handle.is_finite().then_some(handle);
    }
}

fn spawn_control_models(
    mut commands: Commands,
    planet: Res<crate::env::PlanetRes>,
    area: Res<DevArea>,
    assets: Res<AssetServer>,
    mut handles: ResMut<ControlVisualHandles>,
) {
    if handles.for_planet == Some(planet.id) && handles.pump_root.is_some() {
        return;
    }
    let Some(frame) = area.frame else { return };

    for old in [handles.pump_root.take(), handles.preview_root.take()]
        .into_iter()
        .flatten()
    {
        commands.entity(old).despawn();
    }
    *handles = ControlVisualHandles {
        for_planet: Some(planet.id),
        ..Default::default()
    };

    let (pump_pos, pump_rot) = assembly_pose(
        &frame,
        &planet,
        PUMP_CONTROLS_AT,
        PUMP_CONTROLS_LIFT,
        PUMP_PANEL_TURN_DEG,
    );
    let pump_root = commands
        .spawn((
            WorldAssetRoot(assets.load(GltfAssetLabel::Scene(0).from_asset(PUMP_PANEL_GLB))),
            Transform::from_rotation(pump_rot.as_quat()),
            WorldPos(pump_pos),
            PumpPanelRoot,
        ))
        .id();

    let (stand_pos, stand_rot) = assembly_pose(
        &frame,
        &planet,
        PREVIEW_STAND_AT,
        0.0,
        PREVIEW_STAND_TURN_DEG,
    );
    let preview_root = commands
        .spawn((
            WorldAssetRoot(assets.load(GltfAssetLabel::Scene(0).from_asset(PREVIEW_KIT_GLB))),
            Transform::from_rotation(stand_rot.as_quat()),
            WorldPos(stand_pos),
            PreviewStandRoot,
        ))
        .id();

    handles.pump_root = Some(pump_root);
    handles.preview_root = Some(preview_root);
}

fn bind_control_nodes(
    mut commands: Commands,
    children: Query<&Children>,
    names: Query<&Name>,
    mesh_mats: Query<&MeshMaterial3d<StandardMaterial>>,
    mut mats: ResMut<Assets<StandardMaterial>>,
    mut handles: ResMut<ControlVisualHandles>,
) {
    if let Some(root) = handles.pump_root
        && (handles.lever_pivot.is_none()
            || handles.needle_pivot.is_none()
            || handles.status_lamp.is_none())
    {
        let mut stack = vec![root];
        while let Some(e) = stack.pop() {
            if let Ok(name) = names.get(e) {
                match name.as_str() {
                    "LeverPivot" => handles.lever_pivot = Some(e),
                    "FlowNeedlePivot" => handles.needle_pivot = Some(e),
                    "StatusLamp" => {
                        handles.status_lamp = Some(e);
                        if handles.lamp_material.is_none() {
                            // Bevy glTF places `MeshMaterial3d` on child primitive entities under the named node.
                            let mut sub = vec![e];
                            while let Some(cur) = sub.pop() {
                                if let Ok(mm) = mesh_mats.get(cur)
                                    && let Some(base) = mats.get(&mm.0).cloned()
                                {
                                    let h = mats.add(base);
                                    commands.entity(cur).insert(MeshMaterial3d(h.clone()));
                                    handles.lamp_material = Some(h);
                                    break;
                                }
                                if let Ok(kids) = children.get(cur) {
                                    sub.extend(kids.iter());
                                }
                            }
                        }
                    }
                    _ => {}
                }
            }
            if let Ok(kids) = children.get(e) {
                stack.extend(kids.iter());
            }
        }
    }

    if let Some(root) = handles.preview_root
        && (handles.toggle_pivot.is_none()
            || handles.guard_pivot.is_none()
            || handles.button_plunger.is_none()
            || handles.slot_item.is_none())
    {
        let mut stack = vec![root];
        while let Some(e) = stack.pop() {
            if let Ok(name) = names.get(e) {
                match name.as_str() {
                    "TogglePivot" => handles.toggle_pivot = Some(e),
                    "GuardHingePivot" => handles.guard_pivot = Some(e),
                    "PushButtonPlunger" => handles.button_plunger = Some(e),
                    "KeyedSlotItem" => handles.slot_item = Some(e),
                    _ => {}
                }
            }
            if let Ok(kids) = children.get(e) {
                stack.extend(kids.iter());
            }
        }
    }
}

fn lamp_colors(state: PumpLampState, t: f64) -> (Color, LinearRgba) {
    match state {
        PumpLampState::Off => (Color::srgb(0.14, 0.16, 0.18), LinearRgba::BLACK),
        PumpLampState::Unpowered => (Color::srgb(0.08, 0.08, 0.09), LinearRgba::BLACK),
        PumpLampState::RunningLow => (
            Color::srgb(0.20, 0.72, 0.34),
            LinearRgba::rgb(0.18, 0.70, 0.28),
        ),
        PumpLampState::RunningHigh => (
            Color::srgb(0.26, 0.90, 0.56),
            LinearRgba::rgb(0.24, 0.95, 0.52),
        ),
        PumpLampState::StalledFault => {
            let pulse = (0.5 + 0.5 * (std::f64::consts::TAU * 2.0 * t).sin()) as f32;
            let k = 0.25 + 1.15 * pulse;
            (
                Color::srgb(0.95, 0.28, 0.10),
                LinearRgba::rgb(1.0 * k, 0.22 * k, 0.05 * k),
            )
        }
    }
}

fn animate_control_models(
    time: Res<Time>,
    state: Res<PhysicalControlsState>,
    pump_state: Res<PumpControlState>,
    handles: Res<ControlVisualHandles>,
    mut transforms: Query<&mut Transform>,
    mut visibilities: Query<&mut Visibility>,
    mut mats: ResMut<Assets<StandardMaterial>>,
) {
    if let Some(e) = handles.lever_pivot
        && let Ok(mut tr) = transforms.get_mut(e)
    {
        let a = if pump_state.lever_angle_rad.is_finite() {
            pump_state.lever_angle_rad
        } else {
            0.0
        };
        tr.rotation = Quat::from_rotation_z(a);
    }

    if let Some(e) = handles.needle_pivot
        && let Ok(mut tr) = transforms.get_mut(e)
    {
        let f = if pump_state.needle_flow.is_finite() {
            pump_state.needle_flow.clamp(0.0, 1.0) as f64
        } else {
            0.0
        };
        let a = NEEDLE_ANGLE_ZERO_RAD + (NEEDLE_ANGLE_FULL_RAD - NEEDLE_ANGLE_ZERO_RAD) * f;
        tr.rotation = Quat::from_rotation_z(a as f32);
    }

    if let Some(mat_h) = &handles.lamp_material
        && let Some(mut mat) = mats.get_mut(mat_h)
    {
        let (base, emit) = lamp_colors(pump_state.lamp_state, time.elapsed_secs_f64());
        mat.base_color = base;
        mat.emissive = emit;
    }

    if let Some(e) = handles.toggle_pivot
        && let Ok(mut tr) = transforms.get_mut(e)
    {
        let a = if state.toggle_angle_rad.is_finite() {
            state.toggle_angle_rad
        } else {
            TOGGLE_ANGLE_OFF_RAD
        };
        tr.rotation = Quat::from_rotation_x(a);
    }

    if let Some(e) = handles.guard_pivot
        && let Ok(mut tr) = transforms.get_mut(e)
    {
        let a = if state.guard_angle_rad.is_finite() {
            state.guard_angle_rad
        } else {
            GUARD_ANGLE_CLOSED_RAD
        };
        tr.rotation = Quat::from_rotation_x(a);
    }

    if let Some(e) = handles.button_plunger
        && let Ok(mut tr) = transforms.get_mut(e)
    {
        let depth = state.guarded.press_depth().clamp(0.0, 1.0) as f32;
        tr.translation.z = BUTTON_REST_Z - depth * BUTTON_PRESS_TRAVEL;
    }

    if let Some(e) = handles.slot_item {
        let occupied = !state.slot.is_empty();
        if let Ok(mut vis) = visibilities.get_mut(e) {
            *vis = if occupied {
                Visibility::Inherited
            } else {
                Visibility::Hidden
            };
        }
        if let Ok(mut tr) = transforms.get_mut(e) {
            tr.translation.z = SLOT_ITEM_INSERTED_Z;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn target(part: ControlPart, center: DVec3) -> ControlTargetBox {
        ControlTargetBox {
            part,
            center,
            rot: DQuat::IDENTITY,
            half: DVec3::splat(0.15),
            ignore_box_id: "self_body",
        }
    }

    #[test]
    fn pick_control_hits_front_within_reach() {
        let targets = [target(ControlPart::PumpLever, DVec3::new(0.0, 1.5, 0.0))];
        let hit = pick_control(
            DVec3::new(0.0, 1.5, 1.8),
            DVec3::NEG_Z,
            REACH_M,
            CONE_HALF_RAD,
            &targets,
            &[],
        );
        assert_eq!(hit.map(|h| h.part), Some(ControlPart::PumpLever));
    }

    #[test]
    fn pick_control_rejects_out_of_reach_and_rear() {
        let targets = [target(ControlPart::Toggle, DVec3::new(0.0, 1.0, 0.0))];
        // Beyond reach
        assert!(pick_control(
            DVec3::new(0.0, 1.0, 3.2),
            DVec3::NEG_Z,
            REACH_M,
            CONE_HALF_RAD,
            &targets,
            &[],
        )
        .is_none());
        // Looking from behind the panel (-Z side)
        assert!(pick_control(
            DVec3::new(0.0, 1.0, -1.2),
            DVec3::Z,
            REACH_M,
            CONE_HALF_RAD,
            &targets,
            &[],
        )
        .is_none());
    }

    #[test]
    fn pick_control_respects_wall_occlusion_and_ignores_self() {
        let targets = [target(ControlPart::GuardedButton, DVec3::new(0.0, 1.0, 0.0))];
        let wall = OccluderBox {
            id: "engine_wall_east".into(),
            center: DVec3::new(0.0, 1.0, 0.9),
            rot: DQuat::IDENTITY,
            half: DVec3::new(1.0, 1.5, 0.15),
        };
        assert!(pick_control(
            DVec3::new(0.0, 1.0, 1.8),
            DVec3::NEG_Z,
            REACH_M,
            CONE_HALF_RAD,
            &targets,
            &[wall],
        )
        .is_none());

        // Self body right behind the panel does not block the front-facing control.
        let own_body = OccluderBox {
            id: "self_body".into(),
            center: DVec3::new(0.0, 1.0, 0.9),
            rot: DQuat::IDENTITY,
            half: DVec3::new(0.6, 0.7, 0.2),
        };
        assert!(pick_control(
            DVec3::new(0.0, 1.0, 1.8),
            DVec3::NEG_Z,
            REACH_M,
            CONE_HALF_RAD,
            &targets,
            &[own_body],
        )
        .is_some());
    }

    #[test]
    fn lever_and_needle_angles_are_finite_and_ordered() {
        assert!(lever_angle_for(0) > lever_angle_for(1));
        assert!(lever_angle_for(1) > lever_angle_for(2));
        for d in 0..=2 {
            assert!(lever_angle_for(d).is_finite());
        }
        let mut s = PhysicalControlsState::default();
        s.reset_from_pump(PumpMode::High, 0.75);
        assert_eq!(s.pump_lever.detent(), 2);
        assert!((s.pump_needle.value() - 0.75).abs() < 1e-9);
        assert!(s.toggle_angle_rad.is_finite());
        assert!(s.guard_angle_rad.is_finite());
    }
}
