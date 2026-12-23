//! #362 Crew Character & Animation lane for EXO-1 Living Ship (#358).
//!
//! Architecture:
//! - Pure kinematics, 2-bone analytical IK, actor-relative velocity and deterministic
//!   local playback timeline live in Bevy-ECS-free functions (unit-tested directly).
//! - `plugin(app)` updates `ObservedActors`, `PresentationCues::crew_render_meshes`,
//!   and the non-physics local playback actor state every fixed tick.
//! - `window_plugin(app)` loads the shared `content/walker/crew_member.glb` once,
//!   applies per-slot `FIGURE_COLOURS` overrides via `GltfMaterialName`, drives
//!   articulated bone/node transforms, hides `ExtinguisherProp` whenever held-item
//!   info is unknown (`has_extinguisher == None`), guards against first-person camera
//!   clipping, and renders the `"Crew Playback [LOCAL]"` name tag.
//!
//! Coordinate conventions:
//! - Blender source (`art/walker/living_crew.py`) stands at z=0, faces Blender -Y.
//! - glTF export (`export_yup=True`) maps Blender -Y to glTF +Z and Blender -X
//!   (character right) to glTF -X.
//! - In Bevy we mount the glTF scene under a `CrewGlbMount` rotated by `PI` around
//!   `+Y` so the figure faces Bevy `-Z` (matching `RemoteWalker` / `look_rot` /
//!   `FIGURE_PARTS`), and conjugate every joint rotation via `to_gltf_node_rot`.

use crate::precision::Wide;
use super::contract::{
    CrewPoseKind, LivingShipMode, LivingShipReset, LivingShipTrial, ObservedActorState,
    ObservedActors, PresentationCues, DEFAULT_FIRE_SOURCE, PLAYBACK_ACTOR_START,
};
use crate::dev_area::layout::ignition_at;
use crate::dev_area::DevArea;
use crate::env::PlanetRes;
use crate::net_live::RemoteWalker;
use crate::origin::{RenderOrigin, WorldPose};
use crate::ship::{RemoteShip, Ship};
use crate::view::{MainCamera, FIGURE_COLOURS};
use avian3d::prelude::{Position, Rotation};
use bevy::gltf::{GltfAssetLabel, GltfMaterialName};
use bevy::math::{DQuat, DVec3};
use bevy::prelude::*;
use bevy::world_serialization::{WorldAssetRoot, WorldInstanceReady};
use std::collections::HashMap;
use std::f32::consts::{PI, TAU};

/// Asset path of the Blender-exported articulated crew member.
pub const CREW_GLB_PATH: &str = "walker/crew_member.glb";
/// Reserved actor id for the non-physics local playback actor (outside player slots 1..=8).
pub const PLAYBACK_ACTOR_ID: u32 = 9001;
/// Clear UI label distinguishing the deterministic local playback actor from live crew.
pub const PLAYBACK_ACTOR_LABEL: &str = "Crew Playback [LOCAL]";
/// Triangle count of the legacy 12-cuboid placeholder (12 boxes * 12 tris).
pub const LEGACY_CUBOID_TRIS: u32 = 144;
/// Triangle count exported by `art/walker/living_crew.py` (`content/walker/crew_member.glb`).
pub const CREW_GLB_BODY_TRIS: u32 = 2172;
pub const CREW_GLB_EXTINGUISHER_TRIS: u32 = 312;
pub const CREW_GLB_TOTAL_TRIS: u32 = CREW_GLB_BODY_TRIS + CREW_GLB_EXTINGUISHER_TRIS;
pub const CREW_GLB_MESH_COUNT_WITH_EXT: u32 = 14;
pub const CREW_GLB_MESH_COUNT_NO_EXT: u32 = 13;

// Rig proportions in Bevy Y-up space (-Z forward, +X right).
// Must stay synchronized with `art/walker/living_crew.py`.
pub const PELVIS_Y: f32 = 0.82;
pub const TORSO_FROM_PELVIS: Vec3 = Vec3::new(0.0, 0.10, 0.0);
pub const HEAD_FROM_TORSO: Vec3 = Vec3::new(0.0, 0.44, 0.0);
pub const ARM_UPPER_R_FROM_TORSO: Vec3 = Vec3::new(0.26, 0.36, 0.0);
pub const ARM_UPPER_L_FROM_TORSO: Vec3 = Vec3::new(-0.26, 0.36, 0.0);
pub const UPPER_ARM_LEN: f32 = 0.25;
pub const LOWER_ARM_LEN: f32 = 0.24;
pub const LEG_UPPER_R_FROM_PELVIS: Vec3 = Vec3::new(0.125, -0.04, 0.0);
pub const LEG_UPPER_L_FROM_PELVIS: Vec3 = Vec3::new(-0.125, -0.04, 0.0);
pub const UPPER_LEG_LEN: f32 = 0.34;
pub const LOWER_LEG_LEN: f32 = 0.44;
pub const EXT_FROM_HAND_R: Vec3 = Vec3::new(0.0, -0.06, -0.06);
pub const NOZZLE_FROM_EXT: Vec3 = Vec3::new(0.0, 0.04, -0.44);
/// Point along the extinguisher hose/barrel where the supporting left hand grips during aim/spray.
pub const FRONT_GRIP_FROM_EXT: Vec3 = Vec3::new(0.0, 0.03, -0.16);

/// Clear engine-room standing spot for local playback (unobstructed from doorway, clear of reactor).
pub const PLAYBACK_STAND_AT: [f64; 2] = [-15.4, -15.4];
/// Height above the floor at which the playback actor aims its extinguisher flame jet (m).
pub const PLAYBACK_AIM_HEIGHT_M: f64 = 0.50;
/// Duration of one deterministic local playback loop (s).
pub const PLAYBACK_LOOP_SECS: f64 = 11.5;

/// Instantaneous jumps above this speed (m/s) are treated as missing samples / teleports.
const MAX_PLAUSIBLE_SPEED_MPS: f64 = 15.0;
/// Minimum camera distance before hiding a crew mesh to avoid first-person near-plane clipping (m).
const CAMERA_CLIP_HIDE_M: f32 = 0.55;
/// Stride length per full left-right-left cycle (m).
const STRIDE_CYCLE_M: f32 = 1.45;
/// Ship-local cabin bounds used to associate a `RemoteWalker` with a moving carrier ship.
const SHIP_BOUNDS_HALF_X: f64 = 3.5;
const SHIP_BOUNDS_MIN_Y: f64 = -1.0;
const SHIP_BOUNDS_MAX_Y: f64 = 4.5;
const SHIP_BOUNDS_HALF_Z: f64 = 5.5;

// ---------------------------------------------------------------- pure solver

/// Previous and current pose of a moving carrier (ship) for actor-relative velocity.
#[derive(Clone, Copy, Debug)]
pub struct CarrierFrameSnapshot {
    pub prev_pos: DVec3,
    pub prev_rot: DQuat,
    pub curr_pos: DVec3,
    pub curr_rot: DQuat,
}

/// Computes horizontal/local velocity expressed in the actor's own frame (`-Z` forward,
/// `+X` right, `+Y` up). When `carrier` is `Some`, ship translation and rotation cancel
/// out cleanly so a crew member standing on a moving/turning ship measures zero velocity.
pub fn actor_relative_velocity(
    prev_world_pos: DVec3,
    curr_world_pos: DVec3,
    dt: f64,
    actor_world_rot: DQuat,
    carrier: Option<CarrierFrameSnapshot>,
) -> DVec3 {
    if !dt.is_finite()
        || dt <= 1e-6
        || !prev_world_pos.is_finite()
        || !curr_world_pos.is_finite()
        || !actor_world_rot.is_finite()
    {
        return DVec3::ZERO;
    }

    let vel_actor = match carrier {
        Some(c)
            if c.prev_pos.is_finite()
                && c.curr_pos.is_finite()
                && c.prev_rot.is_finite()
                && c.curr_rot.is_finite() =>
        {
            let prev_in_carrier = c.prev_rot.normalize().inverse() * (prev_world_pos - c.prev_pos);
            let curr_in_carrier = c.curr_rot.normalize().inverse() * (curr_world_pos - c.curr_pos);
            let vel_in_carrier = (curr_in_carrier - prev_in_carrier) / dt;
            let actor_in_carrier = c.curr_rot.normalize().inverse() * actor_world_rot.normalize();
            actor_in_carrier.inverse() * vel_in_carrier
        }
        _ => {
            let vel_world = (curr_world_pos - prev_world_pos) / dt;
            actor_world_rot.normalize().inverse() * vel_world
        }
    };

    if !vel_actor.is_finite() || vel_actor.length() > MAX_PLAUSIBLE_SPEED_MPS {
        DVec3::ZERO
    } else {
        vel_actor
    }
}

/// Computes signed yaw rate (rad/s) around the actor's local `+Y` axis, rejecting jumps/NaNs.
pub fn actor_yaw_rate(prev_rot: DQuat, curr_rot: DQuat, dt: f64) -> f64 {
    if !dt.is_finite() || dt <= 1e-6 || !prev_rot.is_finite() || !curr_rot.is_finite() {
        return 0.0;
    }
    let delta = prev_rot.normalize().inverse() * curr_rot.normalize();
    let fwd = delta * DVec3::NEG_Z;
    let yaw = (-fwd.x).atan2(-fwd.z);
    let rate = yaw / dt;
    if rate.is_finite() && rate.abs() <= 12.0 {
        rate
    } else {
        0.0
    }
}

/// Classifies a live actor's observable pose strictly from velocity, yaw rate, and known
/// held-item state. Never invents an extinguisher pose when `has_extinguisher` is `None`.
pub fn classify_live_pose(
    velocity_local: DVec3,
    yaw_rate_rad_s: f64,
    has_extinguisher: Option<bool>,
) -> CrewPoseKind {
    let horiz_speed = (velocity_local.x * velocity_local.x + velocity_local.z * velocity_local.z).sqrt();
    if horiz_speed > 0.18 {
        CrewPoseKind::Walk
    } else if yaw_rate_rad_s.abs() > 0.25 {
        CrewPoseKind::Turn
    } else if has_extinguisher.is_none() {
        CrewPoseKind::NeutralUnknown
    } else {
        CrewPoseKind::Idle
    }
}

/// Converts a Bevy-space joint local rotation (`-Z` forward, `+X` right) into the local
/// rotation for the matching node inside the `Ry(PI)`-mounted `crew_member.glb` scene.
pub fn to_gltf_node_rot(bevy_local: Quat) -> Quat {
    let q = Quat::from_xyzw(-bevy_local.x, bevy_local.y, -bevy_local.z, bevy_local.w);
    if q.is_finite() && q.length_squared() > 1e-8 {
        q.normalize()
    } else {
        Quat::IDENTITY
    }
}

/// Inputs to the pure articulated crew pose solver.
#[derive(Clone, Debug)]
pub struct CrewAnimInput {
    pub pose: CrewPoseKind,
    /// Progress within the current pose or transition (0.0..=1.0).
    pub phase_01: f32,
    /// Continuous time (s) for idle breathing and spray recoil vibration.
    pub time_s: f32,
    /// Distance-driven walk cycle phase (radians).
    pub walk_phase_rad: f32,
    /// Horizontal speed in the actor's own/carrier frame (m/s).
    pub speed_mps: f32,
    /// Yaw angular velocity (rad/s) for `Turn` stepping.
    pub yaw_rate_rad_s: f32,
    /// Desired aim direction in actor-local Bevy space (`-Z` forward, `+Y` up, `+X` right).
    pub aim_dir_local: Vec3,
    /// `None` when held item is unobservable (live `RemoteWalker`).
    pub has_extinguisher: Option<bool>,
}

impl Default for CrewAnimInput {
    fn default() -> Self {
        Self {
            pose: CrewPoseKind::Idle,
            phase_01: 0.0,
            time_s: 0.0,
            walk_phase_rad: 0.0,
            speed_mps: 0.0,
            yaw_rate_rad_s: 0.0,
            aim_dir_local: Vec3::NEG_Z,
            has_extinguisher: None,
        }
    }
}

/// Solved joint transforms in Bevy actor-local space (`-Z` forward, `+Y` up, `+X` right).
#[derive(Clone, Debug)]
pub struct CrewJointPose {
    pub pelvis_offset: Vec3,
    pub pelvis_rot: Quat,
    pub torso_rot: Quat,
    pub head_rot: Quat,
    pub arm_upper_r: Quat,
    pub arm_lower_r: Quat,
    pub hand_r: Quat,
    pub arm_upper_l: Quat,
    pub arm_lower_l: Quat,
    pub hand_l: Quat,
    pub leg_upper_r: Quat,
    pub leg_lower_r: Quat,
    pub leg_upper_l: Quat,
    pub leg_lower_l: Quat,
    pub extinguisher_visible: bool,
    pub extinguisher_rot: Quat,
}

impl Default for CrewJointPose {
    fn default() -> Self {
        Self {
            pelvis_offset: Vec3::ZERO,
            pelvis_rot: Quat::IDENTITY,
            torso_rot: Quat::IDENTITY,
            head_rot: Quat::IDENTITY,
            arm_upper_r: Quat::IDENTITY,
            arm_lower_r: Quat::IDENTITY,
            hand_r: Quat::IDENTITY,
            arm_upper_l: Quat::IDENTITY,
            arm_lower_l: Quat::IDENTITY,
            hand_l: Quat::IDENTITY,
            leg_upper_r: Quat::IDENTITY,
            leg_lower_r: Quat::IDENTITY,
            leg_upper_l: Quat::IDENTITY,
            leg_lower_l: Quat::IDENTITY,
            extinguisher_visible: false,
            extinguisher_rot: Quat::IDENTITY,
        }
    }
}

fn sanitize_quat(q: Quat) -> Quat {
    if q.is_finite() && q.length_squared() > 1e-8 {
        q.normalize()
    } else {
        Quat::IDENTITY
    }
}

fn sanitize_vec3(v: Vec3) -> Vec3 {
    if v.is_finite() { v } else { Vec3::ZERO }
}

impl CrewJointPose {
    /// Enforces finite, unit-length rotations and finite offsets on every joint.
    pub fn sanitize(mut self) -> Self {
        self.pelvis_offset = sanitize_vec3(self.pelvis_offset);
        self.pelvis_rot = sanitize_quat(self.pelvis_rot);
        self.torso_rot = sanitize_quat(self.torso_rot);
        self.head_rot = sanitize_quat(self.head_rot);
        self.arm_upper_r = sanitize_quat(self.arm_upper_r);
        self.arm_lower_r = sanitize_quat(self.arm_lower_r);
        self.hand_r = sanitize_quat(self.hand_r);
        self.arm_upper_l = sanitize_quat(self.arm_upper_l);
        self.arm_lower_l = sanitize_quat(self.arm_lower_l);
        self.hand_l = sanitize_quat(self.hand_l);
        self.leg_upper_r = sanitize_quat(self.leg_upper_r);
        self.leg_lower_r = sanitize_quat(self.leg_lower_r);
        self.leg_upper_l = sanitize_quat(self.leg_upper_l);
        self.leg_lower_l = sanitize_quat(self.leg_lower_l);
        self.extinguisher_rot = sanitize_quat(self.extinguisher_rot);
        self
    }

    pub fn is_all_finite(&self) -> bool {
        self.pelvis_offset.is_finite()
            && self.pelvis_rot.is_finite()
            && self.torso_rot.is_finite()
            && self.head_rot.is_finite()
            && self.arm_upper_r.is_finite()
            && self.arm_lower_r.is_finite()
            && self.hand_r.is_finite()
            && self.arm_upper_l.is_finite()
            && self.arm_lower_l.is_finite()
            && self.hand_l.is_finite()
            && self.leg_upper_r.is_finite()
            && self.leg_lower_r.is_finite()
            && self.leg_upper_l.is_finite()
            && self.leg_lower_l.is_finite()
            && self.extinguisher_rot.is_finite()
    }

    fn pelvis_transform(&self) -> (Vec3, Quat) {
        (Vec3::new(0.0, PELVIS_Y, 0.0) + self.pelvis_offset, self.pelvis_rot)
    }

    fn torso_transform(&self) -> (Vec3, Quat) {
        let (pp, pr) = self.pelvis_transform();
        (pp + pr * TORSO_FROM_PELVIS, pr * self.torso_rot)
    }

    /// Forward kinematics of the right hand wrist in actor-local Bevy space.
    pub fn hand_r_in_actor_space(&self) -> (Vec3, Quat) {
        let (tp, tr) = self.torso_transform();
        let sh = tp + tr * ARM_UPPER_R_FROM_TORSO;
        let ur = tr * self.arm_upper_r;
        let el = sh + ur * Vec3::new(0.0, -UPPER_ARM_LEN, 0.0);
        let lr = ur * self.arm_lower_r;
        let wr = el + lr * Vec3::new(0.0, -LOWER_ARM_LEN, 0.0);
        (wr, lr * self.hand_r)
    }

    /// Forward kinematics of the left hand wrist in actor-local Bevy space.
    pub fn hand_l_in_actor_space(&self) -> (Vec3, Quat) {
        let (tp, tr) = self.torso_transform();
        let sh = tp + tr * ARM_UPPER_L_FROM_TORSO;
        let ur = tr * self.arm_upper_l;
        let el = sh + ur * Vec3::new(0.0, -UPPER_ARM_LEN, 0.0);
        let lr = ur * self.arm_lower_l;
        let wr = el + lr * Vec3::new(0.0, -LOWER_ARM_LEN, 0.0);
        (wr, lr * self.hand_l)
    }

    /// Forward kinematics of the extinguisher front barrel grip point in actor-local space.
    pub fn front_grip_in_actor_space(&self) -> Vec3 {
        let (hp, hr) = self.hand_r_in_actor_space();
        let ep = hp + hr * EXT_FROM_HAND_R;
        let er = hr * self.extinguisher_rot;
        ep + er * FRONT_GRIP_FROM_EXT
    }

    /// Exact spray nozzle tip position and unit forward direction in actor-local Bevy space.
    pub fn nozzle_in_actor_space(&self) -> (Vec3, Vec3) {
        let (hp, hr) = self.hand_r_in_actor_space();
        let ep = hp + hr * EXT_FROM_HAND_R;
        let er = hr * self.extinguisher_rot;
        let pos = ep + er * NOZZLE_FROM_EXT;
        let dir = (er * Vec3::NEG_Z).normalize_or(Vec3::NEG_Z);
        (pos, dir)
    }
}

/// Analytical 2-bone law-of-cosines IK in torso-local space (`-Y` rest limb vector).
/// Returns `(arm_upper_local, arm_lower_local)` rotations.
pub fn solve_two_bone_ik(
    shoulder: Vec3,
    target: Vec3,
    len1: f32,
    len2: f32,
    pole_hint: Vec3,
) -> (Quat, Quat) {
    let delta = target - shoulder;
    let raw_dist = delta.length();
    if !raw_dist.is_finite() || raw_dist < 1e-5 {
        return (Quat::IDENTITY, Quat::IDENTITY);
    }
    let min_d = (len1 - len2).abs() + 0.006;
    let max_d = len1 + len2 - 0.004;
    let d = raw_dist.clamp(min_d, max_d);
    let dir = delta / raw_dist;
    let clamped_target = shoulder + dir * d;

    let cos_a = ((len1 * len1 + d * d - len2 * len2) / (2.0 * len1 * d)).clamp(-1.0, 1.0);
    let sin_a = (1.0 - cos_a * cos_a).max(0.0).sqrt();

    let mut bend = pole_hint - dir * pole_hint.dot(dir);
    if bend.length_squared() < 1e-6 {
        bend = dir.any_orthonormal_vector();
    } else {
        bend = bend.normalize();
    }

    let elbow = shoulder + (dir * cos_a + bend * sin_a) * len1;
    let upper_dir = (elbow - shoulder).normalize_or(Vec3::NEG_Y);
    let lower_dir = (clamped_target - elbow).normalize_or(Vec3::NEG_Y);

    let q_upper = sanitize_quat(Quat::from_rotation_arc(Vec3::NEG_Y, upper_dir));
    let lower_in_upper = (q_upper.inverse() * lower_dir).normalize_or(Vec3::NEG_Y);
    let q_lower = sanitize_quat(Quat::from_rotation_arc(Vec3::NEG_Y, lower_in_upper));
    (q_upper, q_lower)
}

fn smoothstep01(x: f32) -> f32 {
    let t = x.clamp(0.0, 1.0);
    t * t * (3.0 - 2.0 * t)
}

fn rot_looking_along(dir: Vec3) -> Quat {
    let f = dir.normalize_or(Vec3::NEG_Z);
    let mut u = Vec3::Y - f * Vec3::Y.dot(f);
    if u.length_squared() < 1e-5 {
        u = f.any_orthonormal_vector();
    } else {
        u = u.normalize();
    }
    let r = f.cross(u).normalize_or(Vec3::X);
    sanitize_quat(Quat::from_mat3(&Mat3::from_cols(r, u, -f)))
}

fn clamp_aim_dir(raw: Vec3) -> Vec3 {
    let d = raw.normalize_or(Vec3::NEG_Z);
    // Keep aim within a reachable forward cone relative to the character's chest.
    let fwd = Vec3::new(d.x.clamp(-0.65, 0.65), d.y.clamp(-0.72, 0.60), d.z.min(-0.25));
    fwd.normalize_or(Vec3::NEG_Z)
}

/// Pure articulated crew animation solver covering all 8 `CrewPoseKind` states.
pub fn solve_crew_pose(input: &CrewAnimInput) -> CrewJointPose {
    let t = if input.time_s.is_finite() { input.time_s } else { 0.0 };
    let p01 = if input.phase_01.is_finite() { input.phase_01.clamp(0.0, 1.0) } else { 0.0 };
    let speed = if input.speed_mps.is_finite() { input.speed_mps.max(0.0) } else { 0.0 };
    let yaw_rate = if input.yaw_rate_rad_s.is_finite() { input.yaw_rate_rad_s } else { 0.0 };
    let ext_known_present = input.has_extinguisher == Some(true);

    // Subtle idle breathing present in calm states.
    let breath = (t * 2.1).sin();
    let mut pose = CrewJointPose {
        extinguisher_visible: ext_known_present,
        ..Default::default()
    };

    // Baseline relaxed standing pose.
    pose.pelvis_offset = Vec3::new(0.0, breath * 0.008, 0.0);
    pose.torso_rot = Quat::from_rotation_x(breath * 0.025);
    pose.head_rot = Quat::from_rotation_x(-breath * 0.02);
    pose.arm_upper_r = Quat::from_rotation_z(0.07) * Quat::from_rotation_x(-0.04);
    pose.arm_lower_r = Quat::from_rotation_x(-0.14);
    pose.arm_upper_l = Quat::from_rotation_z(-0.07) * Quat::from_rotation_x(-0.04);
    pose.arm_lower_l = Quat::from_rotation_x(-0.14);

    let effective_pose = if input.has_extinguisher.is_none()
        && matches!(
            input.pose,
            CrewPoseKind::LiftExtinguisher
                | CrewPoseKind::AimExtinguisher
                | CrewPoseKind::BraceSpray
                | CrewPoseKind::ReleaseReturn
        )
    {
        CrewPoseKind::NeutralUnknown
    } else {
        input.pose
    };

    match effective_pose {
        CrewPoseKind::Idle => {
            if ext_known_present {
                // Rest carry: right hand hangs calmly holding extinguisher beside hip.
                pose.arm_upper_r = Quat::from_rotation_z(0.11) * Quat::from_rotation_x(-0.08);
                pose.arm_lower_r = Quat::from_rotation_x(-0.18);
                pose.extinguisher_rot = Quat::from_rotation_x(-0.08);
            }
        }
        CrewPoseKind::NeutralUnknown => {
            pose.extinguisher_visible = false;
            // Neutral attentive arms slightly clear of hips, never pretending to hold an item.
            pose.arm_upper_r = Quat::from_rotation_z(0.10);
            pose.arm_lower_r = Quat::from_rotation_x(-0.10);
            pose.arm_upper_l = Quat::from_rotation_z(-0.10);
            pose.arm_lower_l = Quat::from_rotation_x(-0.10);
            pose.head_rot = Quat::from_rotation_y((t * 0.5).sin() * 0.06);
        }
        CrewPoseKind::Walk => {
            let amp = (speed / 1.8).clamp(0.25, 1.0);
            let ph = if input.walk_phase_rad.is_finite() { input.walk_phase_rad } else { 0.0 };
            let s = ph.sin();
            let c = ph.cos();

            // Pelvis bounce at 2x stride frequency + gentle side sway.
            pose.pelvis_offset = Vec3::new(s * 0.022 * amp, (ph * 2.0).sin().abs() * 0.038 * amp - 0.015 * amp, 0.0);
            pose.pelvis_rot = Quat::from_rotation_y(s * 0.07 * amp) * Quat::from_rotation_z(-s * 0.03 * amp);
            pose.torso_rot = Quat::from_rotation_x(-0.07 * amp) * Quat::from_rotation_y(-s * 0.09 * amp);
            pose.head_rot = Quat::from_rotation_x(0.05 * amp) * Quat::from_rotation_y(s * 0.04 * amp);

            // Legs swing opposite each other; knee flexes during forward swing lift.
            let swing_r = s * 0.52 * amp;
            let swing_l = -s * 0.52 * amp;
            let knee_r = (c * 0.5 + 0.5) * 0.55 * amp + 0.06;
            let knee_l = (-c * 0.5 + 0.5) * 0.55 * amp + 0.06;
            pose.leg_upper_r = Quat::from_rotation_x(-swing_r);
            pose.leg_lower_r = Quat::from_rotation_x(knee_r);
            pose.leg_upper_l = Quat::from_rotation_x(-swing_l);
            pose.leg_lower_l = Quat::from_rotation_x(knee_l);

            // Arms counter-swing opposite the legs; keep right arm steadier if carrying extinguisher.
            if ext_known_present {
                pose.arm_upper_r = Quat::from_rotation_z(0.12) * Quat::from_rotation_x(swing_r * 0.25 - 0.12);
                pose.arm_lower_r = Quat::from_rotation_x(-0.22);
            } else {
                pose.arm_upper_r = Quat::from_rotation_z(0.08) * Quat::from_rotation_x(swing_r * 0.75);
                pose.arm_lower_r = Quat::from_rotation_x(-0.18 - (-swing_r).max(0.0) * 0.4);
            }
            pose.arm_upper_l = Quat::from_rotation_z(-0.08) * Quat::from_rotation_x(swing_l * 0.75);
            pose.arm_lower_l = Quat::from_rotation_x(-0.18 - (-swing_l).max(0.0) * 0.4);
        }
        CrewPoseKind::Turn => {
            let dir_sign = if yaw_rate >= 0.0 { 1.0 } else { -1.0 };
            let mag = (yaw_rate.abs() / 1.8).clamp(0.25, 1.0);
            let step = (t * 7.5).sin() * mag;
            pose.pelvis_offset = Vec3::new(0.0, step.abs() * 0.024 - 0.012, 0.0);
            pose.torso_rot = Quat::from_rotation_y(dir_sign * 0.14 * mag) * Quat::from_rotation_x(-0.04 * mag);
            pose.head_rot = Quat::from_rotation_y(dir_sign * 0.20 * mag);
            pose.leg_upper_r = Quat::from_rotation_x(-step * 0.24);
            pose.leg_lower_r = Quat::from_rotation_x(step.max(0.0) * 0.40 + 0.08);
            pose.leg_upper_l = Quat::from_rotation_x(step * 0.24);
            pose.leg_lower_l = Quat::from_rotation_x((-step).max(0.0) * 0.40 + 0.08);
            if ext_known_present {
                pose.arm_upper_r = Quat::from_rotation_z(0.12) * Quat::from_rotation_x(-0.16);
                pose.arm_lower_r = Quat::from_rotation_x(-0.28);
            }
        }
        CrewPoseKind::LiftExtinguisher
        | CrewPoseKind::AimExtinguisher
        | CrewPoseKind::BraceSpray
        | CrewPoseKind::ReleaseReturn => {
            let aim_weight = match effective_pose {
                CrewPoseKind::LiftExtinguisher => smoothstep01(p01),
                CrewPoseKind::AimExtinguisher => 1.0,
                CrewPoseKind::BraceSpray => 1.0,
                CrewPoseKind::ReleaseReturn => 1.0 - smoothstep01(p01),
                _ => 0.0,
            };
            let brace = match effective_pose {
                CrewPoseKind::BraceSpray => 1.0,
                CrewPoseKind::AimExtinguisher => smoothstep01(p01) * 0.45,
                CrewPoseKind::ReleaseReturn => (1.0 - smoothstep01(p01)) * 0.65,
                _ => 0.0,
            };
            let spray_vib = if effective_pose == CrewPoseKind::BraceSpray {
                (t * 42.0).sin() * 0.012
            } else {
                0.0
            };

            // Grounded brace stance: wider knees bent, pelvis lowered slightly, torso leans forward.
            pose.pelvis_offset = Vec3::new(0.0, -0.055 * brace + breath * 0.005, 0.025 * brace);
            let aim_actor = clamp_aim_dir(input.aim_dir_local);
            // Turn the shoulders smoothly toward the aim target (natural two-handed brace).
            let aim_yaw = (-aim_actor.x).atan2(-aim_actor.z);
            let torso_pitch = -0.14 * brace - 0.06 * aim_weight + spray_vib;
            let torso_yaw = aim_yaw * 0.72 * aim_weight;
            pose.torso_rot = Quat::from_rotation_y(torso_yaw) * Quat::from_rotation_x(torso_pitch);

            pose.leg_upper_r = Quat::from_rotation_x(-0.26 * brace) * Quat::from_rotation_z(0.06 * brace);
            pose.leg_lower_r = Quat::from_rotation_x(0.42 * brace);
            pose.leg_upper_l = Quat::from_rotation_x(-0.34 * brace) * Quat::from_rotation_z(-0.06 * brace);
            pose.leg_lower_l = Quat::from_rotation_x(0.48 * brace);

            let aim_in_torso = (pose.torso_rot.inverse() * aim_actor).normalize_or(Vec3::NEG_Z);
            pose.head_rot = Quat::from_rotation_y((-aim_in_torso.x * 0.45).clamp(-0.5, 0.5))
                * Quat::from_rotation_x((aim_in_torso.y * 0.35).clamp(-0.35, 0.35));

            // Right hand lifts from hip carry up to chest-front firing pocket so both gloved
            // hands comfortably meet the extinguisher grip and hose without over-extending.
            let carry_hand_r = Vec3::new(0.24, -0.08, -0.10);
            let aim_hand_r = Vec3::new(0.02, 0.18, -0.10 + spray_vib * 0.6);
            let target_hand_r = carry_hand_r.lerp(aim_hand_r, aim_weight);
            let (ur, lr) = solve_two_bone_ik(
                ARM_UPPER_R_FROM_TORSO,
                target_hand_r,
                UPPER_ARM_LEN,
                LOWER_ARM_LEN,
                Vec3::new(0.85, -0.35, 0.45),
            );
            pose.arm_upper_r = ur;
            pose.arm_lower_r = lr;

            // Orient right hand & extinguisher barrel directly along the aim direction.
            let carry_ext_rot = Quat::from_rotation_x(-0.10);
            let target_ext_rot = rot_looking_along(aim_in_torso)
                * Quat::from_rotation_x(spray_vib * 0.8);
            let ext_in_torso = carry_ext_rot.slerp(target_ext_rot, aim_weight);
            pose.hand_r = sanitize_quat((ur * lr).inverse() * ext_in_torso);
            pose.extinguisher_rot = Quat::IDENTITY;

            // Compute exact barrel front grip point in torso space so HandL meets the nozzle/barrel!
            let el_r = ARM_UPPER_R_FROM_TORSO + ur * Vec3::new(0.0, -UPPER_ARM_LEN, 0.0);
            let actual_hand_r = el_r + (ur * lr) * Vec3::new(0.0, -LOWER_ARM_LEN, 0.0);
            let front_grip_torso = actual_hand_r + ext_in_torso * (EXT_FROM_HAND_R + FRONT_GRIP_FROM_EXT);

            let rest_hand_l = Vec3::new(-0.24, -0.10, -0.06);
            let target_hand_l = rest_hand_l.lerp(front_grip_torso, aim_weight);
            let (ul, ll) = solve_two_bone_ik(
                ARM_UPPER_L_FROM_TORSO,
                target_hand_l,
                UPPER_ARM_LEN,
                LOWER_ARM_LEN,
                Vec3::new(-0.85, -0.35, 0.45),
            );
            pose.arm_upper_l = ul;
            pose.arm_lower_l = ll;
        }
    }

    pose.sanitize()
}

// ---------------------------------------------------------------- deterministic local playback

/// Snapshot of the deterministic local playback actor in area coordinates.
#[derive(Clone, Debug)]
pub struct PlaybackSample {
    pub area_xy: [f64; 2],
    pub forward_xy: [f64; 2],
    pub velocity_local: DVec3,
    pub yaw_rate_rad_s: f64,
    pub pose: CrewPoseKind,
    pub phase_01: f32,
    pub walk_phase_rad: f32,
    pub spraying: bool,
    pub aim_target_xy: [f64; 2],
    pub aim_target_height_m: f64,
}

fn lerp2(a: [f64; 2], b: [f64; 2], t: f64) -> [f64; 2] {
    [a[0] + (b[0] - a[0]) * t, a[1] + (b[1] - a[1]) * t]
}

fn normalize2(v: [f64; 2], fallback: [f64; 2]) -> [f64; 2] {
    let len = (v[0] * v[0] + v[1] * v[1]).sqrt();
    if len > 1e-6 && len.is_finite() {
        [v[0] / len, v[1] / len]
    } else {
        fallback
    }
}

fn angle_of(dir: [f64; 2]) -> f64 {
    dir[1].atan2(dir[0])
}

fn wrap_angle(mut a: f64) -> f64 {
    while a > std::f64::consts::PI {
        a -= std::f64::consts::TAU;
    }
    while a < -std::f64::consts::PI {
        a += std::f64::consts::TAU;
    }
    a
}

/// Evaluates the deterministic local playback actor timeline at time `elapsed_s` (s).
/// Timeline:
/// - 0.0..1.0 s: `Idle` at `PLAYBACK_ACTOR_START`
/// - 1.0..3.4 s: `Walk` into engine room (`PLAYBACK_STAND_AT`)
/// - 3.4..4.3 s: `Turn` toward `DEFAULT_FIRE_SOURCE`
/// - 4.3..5.2 s: `LiftExtinguisher`
/// - 5.2..6.0 s: `AimExtinguisher`
/// - 6.0..8.5 s: `BraceSpray` (`spraying = true`)
/// - 8.5..9.6 s: `ReleaseReturn`
/// - 9.6..11.5 s: `Idle` settle before looping cleanly
pub fn sample_playback_timeline(elapsed_s: f64) -> PlaybackSample {
    let t_raw = if elapsed_s.is_finite() && elapsed_s >= 0.0 { elapsed_s } else { 0.0 };
    let t = t_raw % PLAYBACK_LOOP_SECS;

    let start = PLAYBACK_ACTOR_START;
    let stand = PLAYBACK_STAND_AT;
    let fire_xy = ignition_at(DEFAULT_FIRE_SOURCE);
    let walk_dir = normalize2([stand[0] - start[0], stand[1] - start[1]], [0.0, -1.0]);
    let walk_dist = ((stand[0] - start[0]).powi(2) + (stand[1] - start[1]).powi(2)).sqrt();
    let fire_dir = normalize2([fire_xy[0] - stand[0], fire_xy[1] - stand[1]], [0.0, -1.0]);

    let (area_xy, forward_xy, velocity_local, yaw_rate_rad_s, pose, phase_01, walk_phase_rad, spraying) =
        if t < 1.0 {
            (start, walk_dir, DVec3::ZERO, 0.0, CrewPoseKind::Idle, (t / 1.0) as f32, 0.0, false)
        } else if t < 3.4 {
            let u = ((t - 1.0) / 2.4).clamp(0.0, 1.0);
            let pos = lerp2(start, stand, u);
            let dist = u * walk_dist;
            let speed = walk_dist / 2.4;
            let phase = (dist as f32 / STRIDE_CYCLE_M) * TAU;
            // In actor-local Bevy frame, forward is -Z.
            (pos, walk_dir, DVec3::new(0.0, 0.0, -speed), 0.0, CrewPoseKind::Walk, u as f32, phase, false)
        } else if t < 4.3 {
            let u = ((t - 3.4) / 0.9).clamp(0.0, 1.0);
            let s = (u * u * (3.0 - 2.0 * u)).clamp(0.0, 1.0);
            let a0 = angle_of(walk_dir);
            let da = wrap_angle(angle_of(fire_dir) - a0);
            let a = a0 + da * s;
            let yaw_rate = da / 0.9;
            (stand, [a.cos(), a.sin()], DVec3::ZERO, yaw_rate, CrewPoseKind::Turn, u as f32, 0.0, false)
        } else if t < 5.2 {
            let u = ((t - 4.3) / 0.9).clamp(0.0, 1.0);
            (stand, fire_dir, DVec3::ZERO, 0.0, CrewPoseKind::LiftExtinguisher, u as f32, 0.0, false)
        } else if t < 6.0 {
            let u = ((t - 5.2) / 0.8).clamp(0.0, 1.0);
            (stand, fire_dir, DVec3::ZERO, 0.0, CrewPoseKind::AimExtinguisher, u as f32, 0.0, false)
        } else if t < 8.5 {
            let u = ((t - 6.0) / 2.5).clamp(0.0, 1.0);
            (stand, fire_dir, DVec3::ZERO, 0.0, CrewPoseKind::BraceSpray, u as f32, 0.0, true)
        } else if t < 9.6 {
            let u = ((t - 8.5) / 1.1).clamp(0.0, 1.0);
            (stand, fire_dir, DVec3::ZERO, 0.0, CrewPoseKind::ReleaseReturn, u as f32, 0.0, false)
        } else {
            let u = ((t - 9.6) / 1.9).clamp(0.0, 1.0);
            (stand, fire_dir, DVec3::ZERO, 0.0, CrewPoseKind::Idle, u as f32, 0.0, false)
        };

    PlaybackSample {
        area_xy,
        forward_xy,
        velocity_local,
        yaw_rate_rad_s,
        pose,
        phase_01,
        walk_phase_rad,
        spraying,
        aim_target_xy: fire_xy,
        aim_target_height_m: PLAYBACK_AIM_HEIGHT_M,
    }
}

/// Concise state-by-state Live vs Local Playback support table for reports and #364 integration.
pub fn live_vs_playback_support_table() -> Vec<(&'static str, &'static str, &'static str)> {
    vec![
        ("Idle", "Live (only when held item known; else NeutralUnknown)", "Playback (carry stance w/ extinguisher)"),
        ("Walk", "Live (actor-relative velocity cancels ship motion)", "Playback (stride locked to ground distance)"),
        ("Turn", "Live (yaw rate from replicated rotation)", "Playback (smooth turn toward Junction fire)"),
        ("LiftExtinguisher", "Not observable (no held-item replication on wire)", "Playback (2-bone IK raises tank to ready)"),
        ("AimExtinguisher", "Not observable (no aim/item replication on wire)", "Playback (barrel + HandL grip follow target)"),
        ("BraceSpray", "Not observable (no spray replication on wire)", "Playback (~2.5 s spray, publishes nozzle pose)"),
        ("ReleaseReturn", "Not observable (no item/spray replication on wire)", "Playback (smooth return to rest carry)"),
        ("NeutralUnknown", "Live default when stationary & held item None (extinguisher hidden)", "Not used (playback holds explicit extinguisher)"),
    ]
}

// ---------------------------------------------------------------- ECS state & plugins

#[derive(Component)]
pub struct UpgradeRemoteCrewVisual {
    pub owner: u32,
}

#[derive(Component)]
pub struct LocalPlaybackActor;

#[derive(Component)]
struct PlaybackNameTag(Entity);

#[derive(Component)]
struct CrewGlbMount;

#[derive(Component)]
struct CrewSlotApplied;

#[derive(Component)]
struct CrewRigHandles {
    is_local_playback: bool,
    owner: u32,
    pelvis: Option<Entity>,
    torso: Option<Entity>,
    head: Option<Entity>,
    arm_upper_r: Option<Entity>,
    arm_lower_r: Option<Entity>,
    hand_r: Option<Entity>,
    arm_upper_l: Option<Entity>,
    arm_lower_l: Option<Entity>,
    hand_l: Option<Entity>,
    leg_upper_r: Option<Entity>,
    leg_lower_r: Option<Entity>,
    leg_upper_l: Option<Entity>,
    leg_lower_l: Option<Entity>,
    ext_prop: Option<Entity>,
    #[allow(dead_code)]
    ext_nozzle: Option<Entity>,
}

impl CrewRigHandles {
    fn from_named<'a>(
        is_local_playback: bool,
        owner: u32,
        mut find: impl FnMut(&str) -> Option<Entity>,
    ) -> Self {
        Self {
            is_local_playback,
            owner,
            pelvis: find("Pelvis"),
            torso: find("Torso"),
            head: find("Head"),
            arm_upper_r: find("ArmUpperR"),
            arm_lower_r: find("ArmLowerR"),
            hand_r: find("HandR"),
            arm_upper_l: find("ArmUpperL"),
            arm_lower_l: find("ArmLowerL"),
            hand_l: find("HandL"),
            leg_upper_r: find("LegUpperR"),
            leg_lower_r: find("LegLowerR"),
            leg_upper_l: find("LegUpperL"),
            leg_lower_l: find("LegLowerL"),
            ext_prop: find("ExtinguisherProp"),
            ext_nozzle: find("ExtinguisherNozzle"),
        }
    }
}

#[derive(Clone, Debug)]
struct TrackedRemote {
    prev_pos: DVec3,
    prev_rot: DQuat,
    walk_phase_rad: f32,
    last_seen_s: f64,
}

#[derive(Resource, Default)]
struct CrewSimState {
    playback_entity: Option<Entity>,
    playback_pose: CrewJointPose,
    playback_time_s: f64,
    playback_input: CrewAnimInput,
    remotes: HashMap<u32, TrackedRemote>,
    remote_poses: HashMap<u32, CrewJointPose>,
    prev_carriers: HashMap<Entity, (DVec3, DQuat)>,
}

#[derive(Resource, Default)]
struct CrewAssets {
    scene: Option<Handle<WorldAsset>>,
    suit_mats: [Option<Handle<StandardMaterial>>; 8],
    dark_mats: [Option<Handle<StandardMaterial>>; 8],
}

impl CrewAssets {
    fn ensure_scene(&mut self, assets: &AssetServer) -> Handle<WorldAsset> {
        if let Some(h) = &self.scene {
            return h.clone();
        }
        let h = assets.load(GltfAssetLabel::Scene(0).from_asset(CREW_GLB_PATH));
        self.scene = Some(h.clone());
        h
    }

    fn slot_materials(
        &mut self,
        owner: u32,
        materials: &mut Assets<StandardMaterial>,
    ) -> (Handle<StandardMaterial>, Handle<StandardMaterial>) {
        let idx = (owner.max(1) as usize - 1) % FIGURE_COLOURS.len();
        let (r, g, b) = FIGURE_COLOURS[idx];
        let suit = self.suit_mats[idx].get_or_insert_with(|| {
            materials.add(StandardMaterial {
                base_color: Color::srgb(r, g, b),
                perceptual_roughness: 0.68,
                ..default()
            })
        });
        let dark = self.dark_mats[idx].get_or_insert_with(|| {
            materials.add(StandardMaterial {
                base_color: Color::srgb(r * 0.36, g * 0.36, b * 0.36),
                perceptual_roughness: 0.74,
                ..default()
            })
        });
        (suit.clone(), dark.clone())
    }
}

pub fn plugin(app: &mut App) {
    app.init_resource::<CrewSimState>().add_systems(
        FixedUpdate,
        (handle_crew_reset, update_crew_simulation)
            .chain()
            .in_set(crate::phases::Fx::Cargo),
    );
}

pub fn window_plugin(app: &mut App) {
    use crate::phases::Frame;
    app.init_resource::<CrewAssets>()
        .add_observer(on_crew_glb_ready)
        .add_systems(
            Update,
            (
                attach_remote_crew_glb,
                sync_playback_crew_visual,
                apply_crew_joint_poses,
                update_crew_camera_clipping,
            )
                .chain()
                .in_set(Frame::Sync),
        )
        .add_systems(Update, update_playback_name_tag.in_set(Frame::Hud));
}

fn handle_crew_reset(
    mut commands: Commands,
    mut resets: MessageReader<LivingShipReset>,
    mut state: ResMut<CrewSimState>,
    mut actors: ResMut<ObservedActors>,
    mut pres: ResMut<PresentationCues>,
    playback_q: Query<Entity, With<LocalPlaybackActor>>,
    tag_q: Query<Entity, With<PlaybackNameTag>>,
) {
    let Some(_reset) = resets.read().last() else { return };
    for e in &playback_q {
        commands.entity(e).despawn();
    }
    for e in &tag_q {
        commands.entity(e).despawn();
    }
    state.playback_entity = None;
    state.playback_pose = CrewJointPose::default();
    state.playback_time_s = 0.0;
    state.playback_input = CrewAnimInput::default();
    state.remotes.clear();
    state.remote_poses.clear();
    state.prev_carriers.clear();
    actors.actors.clear();
    pres.crew_render_meshes = 0;
}

fn find_carrier_for_walker(
    walker_pos: DVec3,
    ships: &[(Entity, DVec3, DQuat)],
    prev_carriers: &HashMap<Entity, (DVec3, DQuat)>,
) -> Option<CarrierFrameSnapshot> {
    for &(e, sp, sr) in ships {
        let local = sr.normalize().inverse() * (walker_pos - sp);
        if local.x.abs() <= SHIP_BOUNDS_HALF_X
            && local.y >= SHIP_BOUNDS_MIN_Y
            && local.y <= SHIP_BOUNDS_MAX_Y
            && local.z.abs() <= SHIP_BOUNDS_HALF_Z
        {
            let (pp, pr) = prev_carriers.get(&e).copied().unwrap_or((sp, sr));
            return Some(CarrierFrameSnapshot {
                prev_pos: pp,
                prev_rot: pr,
                curr_pos: sp,
                curr_rot: sr,
            });
        }
    }
    None
}

#[allow(clippy::too_many_arguments)]
fn update_crew_simulation(
    mut commands: Commands,
    time: Res<Time<Fixed>>,
    trial: Res<LivingShipTrial>,
    planet: Res<PlanetRes>,
    area: Res<DevArea>,
    remotes_q: Query<(&RemoteWalker, &WorldPose)>,
    ships_q: Query<(Entity, &Position, &Rotation), Or<(With<Ship>, With<RemoteShip>)>>,
    mut state: ResMut<CrewSimState>,
    mut actors: ResMut<ObservedActors>,
    mut pres: ResMut<PresentationCues>,
) {
    let dt = time.delta_secs_f64();
    let now_s = trial.run.current_sim_s;
    let elapsed_s = trial.run.elapsed_sim_s();

    actors.actors.clear();
    let mut render_meshes: u32 = 0;

    // Collect ship frames for actor-relative velocity computation.
    let ships: Vec<(Entity, DVec3, DQuat)> = ships_q
        .iter()
        .map(|(e, p, r)| (e, p.0, r.0.wide()))
        .collect();

    // 1. Live RemoteWalkers (never invent held-item state: has_extinguisher = None).
    let mut seen_owners = Vec::new();
    for (rw, wp) in &remotes_q {
        seen_owners.push(rw.owner);
        let carrier = find_carrier_for_walker(wp.pos, &ships, &state.prev_carriers);
        let (vel_local, yaw_rate, walk_phase) = match state.remotes.get_mut(&rw.owner) {
            Some(prev) => {
                let seg_dt = (now_s - prev.last_seen_s).max(dt);
                let v = actor_relative_velocity(prev.prev_pos, wp.pos, seg_dt, wp.rot, carrier);
                let yr = actor_yaw_rate(prev.prev_rot, wp.rot, seg_dt);
                let horiz = (v.x * v.x + v.z * v.z).sqrt() as f32;
                let phase = prev.walk_phase_rad + (horiz * dt as f32 / STRIDE_CYCLE_M) * TAU;
                prev.prev_pos = wp.pos;
                prev.prev_rot = wp.rot;
                prev.walk_phase_rad = if phase.is_finite() { phase % TAU } else { 0.0 };
                prev.last_seen_s = now_s;
                (v, yr, prev.walk_phase_rad)
            }
            None => {
                state.remotes.insert(
                    rw.owner,
                    TrackedRemote {
                        prev_pos: wp.pos,
                        prev_rot: wp.rot,
                        walk_phase_rad: 0.0,
                        last_seen_s: now_s,
                    },
                );
                (DVec3::ZERO, 0.0, 0.0)
            }
        };

        let pose_kind = classify_live_pose(vel_local, yaw_rate, None);
        let horiz_speed = (vel_local.x * vel_local.x + vel_local.z * vel_local.z).sqrt() as f32;
        let solved = solve_crew_pose(&CrewAnimInput {
            pose: pose_kind,
            phase_01: 0.0,
            time_s: now_s as f32,
            walk_phase_rad: walk_phase,
            speed_mps: horiz_speed,
            yaw_rate_rad_s: yaw_rate as f32,
            aim_dir_local: Vec3::NEG_Z,
            has_extinguisher: None,
        });
        state.remote_poses.insert(rw.owner, solved);

        actors.actors.push(ObservedActorState {
            actor_id: rw.owner,
            is_local_playback: false,
            label: format!("Pilot {}", rw.owner),
            world_pos: wp.pos,
            forward: (wp.rot.normalize() * DVec3::NEG_Z).normalize_or_zero(),
            velocity_local: vel_local,
            pose: pose_kind,
            nozzle_world_pos: None,
            nozzle_world_dir: None,
            spraying: false,
            spray_dry: false,
            has_extinguisher: None,
        });
        render_meshes += CREW_GLB_MESH_COUNT_NO_EXT;
    }

    // Prune departed remotes cleanly.
    state.remotes.retain(|o, _| seen_owners.contains(o));
    state.remote_poses.retain(|o, _| seen_owners.contains(o));

    // Update carrier snapshots after processing all remotes.
    state.prev_carriers.clear();
    for (e, p, r) in ships {
        state.prev_carriers.insert(e, (p, r));
    }

    // 2. Deterministic local playback actor (strictly non-physics, no collider, Playback mode only).
    if trial.run.mode == LivingShipMode::Playback {
        let Some(frame) = area.frame else {
            pres.crew_render_meshes = render_meshes;
            return;
        };
        let sample = sample_playback_timeline(elapsed_s);
        let (pos, up) = frame.ground(&planet, sample.area_xy[0], sample.area_xy[1], 0.0);
        let (fwd_pt, _) = frame.ground(
            &planet,
            sample.area_xy[0] + sample.forward_xy[0],
            sample.area_xy[1] + sample.forward_xy[1],
            0.0,
        );
        let mut fwd = fwd_pt - pos;
        fwd -= up * fwd.dot(up);
        let fwd = fwd.normalize_or(DVec3::NEG_Z);
        let rot = walker_core::look_rot(fwd, up);

        // Compute desired aim direction in actor-local Bevy space toward DEFAULT_FIRE_SOURCE.
        let (fire_world, _) = frame.ground(
            &planet,
            sample.aim_target_xy[0],
            sample.aim_target_xy[1],
            sample.aim_target_height_m,
        );
        let chest_world = pos + up * 1.12;
        let aim_world = (fire_world - chest_world).normalize_or(fwd);
        let aim_local = (rot.inverse() * aim_world).as_vec3().normalize_or(Vec3::NEG_Z);

        let speed_mps = sample.velocity_local.length() as f32;
        let input = CrewAnimInput {
            pose: sample.pose,
            phase_01: sample.phase_01,
            time_s: elapsed_s as f32,
            walk_phase_rad: sample.walk_phase_rad,
            speed_mps,
            yaw_rate_rad_s: sample.yaw_rate_rad_s as f32,
            aim_dir_local: aim_local,
            has_extinguisher: Some(true),
        };
        let solved = solve_crew_pose(&input);
        let (nozzle_local_pos, nozzle_local_dir) = solved.nozzle_in_actor_space();
        let nozzle_world_pos = pos + rot * nozzle_local_pos.as_dvec3();
        let nozzle_world_dir = (rot * nozzle_local_dir.as_dvec3()).normalize_or(fwd);

        state.playback_time_s = elapsed_s;
        state.playback_input = input;
        state.playback_pose = solved;

        match state.playback_entity {
            Some(e) => {
                commands.entity(e).insert(WorldPose { pos, rot });
            }
            None => {
                // Strictly non-physics: NO RigidBody, NO Collider, NO Health entity!
                let e = commands
                    .spawn((
                        LocalPlaybackActor,
                        WorldPose { pos, rot },
                        Transform::default(),
                        Visibility::default(),
                    ))
                    .id();
                state.playback_entity = Some(e);
            }
        }

        actors.actors.push(ObservedActorState {
            actor_id: PLAYBACK_ACTOR_ID,
            is_local_playback: true,
            label: PLAYBACK_ACTOR_LABEL.to_string(),
            world_pos: pos,
            forward: fwd,
            velocity_local: sample.velocity_local,
            pose: sample.pose,
            nozzle_world_pos: Some(nozzle_world_pos),
            nozzle_world_dir: Some(nozzle_world_dir),
            spraying: sample.spraying,
            spray_dry: false,
            has_extinguisher: Some(true),
        });
        render_meshes += CREW_GLB_MESH_COUNT_WITH_EXT;
    } else if let Some(e) = state.playback_entity.take() {
        commands.entity(e).despawn();
    }

    pres.crew_render_meshes = render_meshes;
}

// ---------------------------------------------------------------- windowed visuals

fn attach_remote_crew_glb(
    mut commands: Commands,
    assets: Res<AssetServer>,
    mut crew_assets: ResMut<CrewAssets>,
    q: Query<(Entity, &UpgradeRemoteCrewVisual), Added<UpgradeRemoteCrewVisual>>,
) {
    for (e, up) in &q {
        let scene = crew_assets.ensure_scene(&assets);
        // Rotate glTF Y-up (+Z front) by PI around +Y to match RemoteWalker (-Z front).
        commands.entity(e).with_children(|c| {
            c.spawn((
                CrewGlbMount,
                CrewRigHandles::from_named(false, up.owner, |_| None),
                WorldAssetRoot(scene),
                Transform::from_rotation(Quat::from_rotation_y(PI)),
                Visibility::default(),
            ));
        });
    }
}

fn sync_playback_crew_visual(
    mut commands: Commands,
    assets: Res<AssetServer>,
    mut crew_assets: ResMut<CrewAssets>,
    q: Query<Entity, Added<LocalPlaybackActor>>,
) {
    for e in &q {
        let scene = crew_assets.ensure_scene(&assets);
        commands.entity(e).with_children(|c| {
            c.spawn((
                CrewGlbMount,
                CrewRigHandles::from_named(true, 1, |_| None),
                WorldAssetRoot(scene),
                Transform::from_rotation(Quat::from_rotation_y(PI)),
                Visibility::default(),
            ));
        });
        commands.spawn((
            PlaybackNameTag(e),
            Text::new(PLAYBACK_ACTOR_LABEL),
            TextFont { font_size: FontSize::Px(15.0), ..default() },
            TextColor(Color::srgb(1.0, 0.85, 0.35)),
            Node { position_type: PositionType::Absolute, ..default() },
            Visibility::Hidden,
        ));
    }
}

fn collect_descendants(root: Entity, children_q: &Query<&Children>, out: &mut Vec<Entity>) {
    if let Ok(kids) = children_q.get(root) {
        for kid in kids.iter() {
            out.push(kid);
            collect_descendants(kid, children_q, out);
        }
    }
}

#[allow(clippy::too_many_arguments)]
fn on_crew_glb_ready(
    ready: On<WorldInstanceReady>,
    mut commands: Commands,
    mut crew_assets: ResMut<CrewAssets>,
    mut materials: ResMut<Assets<StandardMaterial>>,
    mut mounts: Query<&mut CrewRigHandles, With<CrewGlbMount>>,
    children_q: Query<&Children>,
    names_q: Query<&Name>,
    mat_names_q: Query<(&GltfMaterialName, &MeshMaterial3d<StandardMaterial>), Without<CrewSlotApplied>>,
) {
    let mount_entity = ready.entity;
    let Ok(mut rig) = mounts.get_mut(mount_entity) else { return };

    let mut desc = Vec::new();
    collect_descendants(mount_entity, &children_q, &mut desc);

    let mut by_name: HashMap<String, Entity> = HashMap::new();
    let (suit_mat, dark_mat) = crew_assets.slot_materials(rig.owner, &mut materials);

    for e in desc {
        if let Ok(name) = names_q.get(e) {
            by_name.insert(name.as_str().to_string(), e);
        }
        if let Ok((mat_name, _)) = mat_names_q.get(e) {
            match mat_name.0.as_str() {
                "SuitSlot" => {
                    commands.entity(e).insert((MeshMaterial3d(suit_mat.clone()), CrewSlotApplied));
                }
                "SuitDark" => {
                    commands.entity(e).insert((MeshMaterial3d(dark_mat.clone()), CrewSlotApplied));
                }
                _ => {}
            }
        }
    }

    *rig = CrewRigHandles::from_named(rig.is_local_playback, rig.owner, |n| by_name.get(n).copied());
    // Ensure unknown-held-item remotes start with extinguisher hidden on the very first frame.
    if !rig.is_local_playback {
        if let Some(ext) = rig.ext_prop {
            commands.entity(ext).insert(Visibility::Hidden);
        }
    }
}

fn apply_crew_joint_poses(
    state: Res<CrewSimState>,
    mounts: Query<&CrewRigHandles, With<CrewGlbMount>>,
    mut transforms: Query<&mut Transform>,
    mut visibilities: Query<&mut Visibility>,
) {
    for rig in &mounts {
        let pose = if rig.is_local_playback {
            &state.playback_pose
        } else {
            let Some(p) = state.remote_poses.get(&rig.owner) else { continue };
            p
        };

        if let Some(e) = rig.pelvis {
            if let Ok(mut tf) = transforms.get_mut(e) {
                let off = pose.pelvis_offset;
                tf.translation = Vec3::new(-off.x, PELVIS_Y + off.y, -off.z);
                tf.rotation = to_gltf_node_rot(pose.pelvis_rot);
            }
        }
        for (opt, rot) in [
            (rig.torso, pose.torso_rot),
            (rig.head, pose.head_rot),
            (rig.arm_upper_r, pose.arm_upper_r),
            (rig.arm_lower_r, pose.arm_lower_r),
            (rig.hand_r, pose.hand_r),
            (rig.arm_upper_l, pose.arm_upper_l),
            (rig.arm_lower_l, pose.arm_lower_l),
            (rig.hand_l, pose.hand_l),
            (rig.leg_upper_r, pose.leg_upper_r),
            (rig.leg_lower_r, pose.leg_lower_r),
            (rig.leg_upper_l, pose.leg_upper_l),
            (rig.leg_lower_l, pose.leg_lower_l),
            (rig.ext_prop, pose.extinguisher_rot),
        ] {
            if let Some(e) = opt {
                if let Ok(mut tf) = transforms.get_mut(e) {
                    tf.rotation = to_gltf_node_rot(rot);
                }
            }
        }
        if let Some(ext) = rig.ext_prop {
            if let Ok(mut vis) = visibilities.get_mut(ext) {
                let want = if pose.extinguisher_visible {
                    Visibility::Inherited
                } else {
                    Visibility::Hidden
                };
                vis.set_if_neq(want);
            }
        }
    }
}

/// Hides a remote or playback actor's visual root when the first-person camera steps inside it.
fn update_crew_camera_clipping(
    cam: Query<&GlobalTransform, With<MainCamera>>,
    mut actors: Query<(&GlobalTransform, &mut Visibility), Or<(With<RemoteWalker>, With<LocalPlaybackActor>)>>,
) {
    let Ok(cam_gt) = cam.single() else { return };
    let cam_pos = cam_gt.translation();
    for (gt, mut vis) in &mut actors {
        let head_center = gt.translation() + gt.up() * 1.15;
        let too_close = head_center.distance(cam_pos) < CAMERA_CLIP_HIDE_M;
        let want = if too_close { Visibility::Hidden } else { Visibility::Inherited };
        vis.set_if_neq(want);
    }
}

fn update_playback_name_tag(
    mut commands: Commands,
    cam: Query<(&Camera, &GlobalTransform), With<MainCamera>>,
    actors: Query<&GlobalTransform, With<LocalPlaybackActor>>,
    mut tags: Query<(Entity, &PlaybackNameTag, &mut Node, &mut Visibility, &ComputedNode)>,
) {
    let Ok((camera, cam_gt)) = cam.single() else { return };
    for (tag, PlaybackNameTag(of), mut node, mut vis, computed) in &mut tags {
        let Ok(gt) = actors.get(*of) else {
            commands.entity(tag).despawn();
            continue;
        };
        let head = gt.translation() + gt.up() * 2.15;
        let far = head.distance(cam_gt.translation()) > 150.0;
        match camera.world_to_viewport(cam_gt, head) {
            Ok(p) if !far => {
                let size = computed.size() * computed.inverse_scale_factor();
                node.left = px(p.x - size.x * 0.5);
                node.top = px(p.y - size.y);
                *vis = Visibility::Inherited;
            }
            _ => *vis = Visibility::Hidden,
        }
    }
}

/// Read-only helper returning camera/render position helper for diagnostics without duplicating origin logic.
#[allow(dead_code)]
fn _origin_sanity(origin: &RenderOrigin, p: DVec3) -> Vec3 {
    (p - origin.origin).as_vec3()
}

// ---------------------------------------------------------------- unit tests

#[cfg(test)]
mod tests {
    use super::*;

    const ALL_POSES: [CrewPoseKind; 8] = [
        CrewPoseKind::Idle,
        CrewPoseKind::Walk,
        CrewPoseKind::Turn,
        CrewPoseKind::LiftExtinguisher,
        CrewPoseKind::AimExtinguisher,
        CrewPoseKind::BraceSpray,
        CrewPoseKind::ReleaseReturn,
        CrewPoseKind::NeutralUnknown,
    ];

    #[test]
    fn all_eight_pose_states_produce_finite_unit_transforms() {
        for pose in ALL_POSES {
            for phase in [0.0_f32, 0.5, 1.0] {
                let input = CrewAnimInput {
                    pose,
                    phase_01: phase,
                    time_s: 1.37,
                    walk_phase_rad: 1.1,
                    speed_mps: 1.5,
                    yaw_rate_rad_s: 1.2,
                    aim_dir_local: Vec3::new(0.2, -0.15, -0.95).normalize(),
                    has_extinguisher: if pose == CrewPoseKind::NeutralUnknown { None } else { Some(true) },
                };
                let solved = solve_crew_pose(&input);
                assert!(solved.is_all_finite(), "non-finite transform in {pose:?} phase={phase}");
                let (np, nd) = solved.nozzle_in_actor_space();
                assert!(np.is_finite() && nd.is_finite(), "non-finite nozzle in {pose:?}");
                assert!((nd.length() - 1.0).abs() < 1e-4, "nozzle dir not unit in {pose:?}");
            }
        }
    }

    #[test]
    fn unknown_held_item_hides_extinguisher_and_uses_neutral_pose() {
        for forced in [
            CrewPoseKind::LiftExtinguisher,
            CrewPoseKind::AimExtinguisher,
            CrewPoseKind::BraceSpray,
            CrewPoseKind::ReleaseReturn,
            CrewPoseKind::NeutralUnknown,
        ] {
            let solved = solve_crew_pose(&CrewAnimInput {
                pose: forced,
                has_extinguisher: None,
                ..Default::default()
            });
            assert!(!solved.extinguisher_visible, "extinguisher must stay hidden for {forced:?} when unknown");
        }
        assert_eq!(classify_live_pose(DVec3::ZERO, 0.0, None), CrewPoseKind::NeutralUnknown);
        assert_eq!(classify_live_pose(DVec3::new(0.0, 0.0, -1.2), 0.0, None), CrewPoseKind::Walk);
        assert_eq!(classify_live_pose(DVec3::ZERO, 0.8, None), CrewPoseKind::Turn);
    }

    #[test]
    fn actor_relative_velocity_cancels_moving_and_rotating_ship() {
        let prev_ship_pos = DVec3::new(100.0, 20.0, -300.0);
        let prev_ship_rot = DQuat::from_rotation_y(0.4);
        let curr_ship_pos = DVec3::new(112.5, 22.0, -308.0);
        let curr_ship_rot = DQuat::from_rotation_y(0.4 + 0.12);
        let local_spot = DVec3::new(1.1, 0.3, -2.2);

        let prev_walker = prev_ship_pos + prev_ship_rot * local_spot;
        let curr_walker = curr_ship_pos + curr_ship_rot * local_spot;
        let actor_rot = curr_ship_rot;

        let carrier = CarrierFrameSnapshot {
            prev_pos: prev_ship_pos,
            prev_rot: prev_ship_rot,
            curr_pos: curr_ship_pos,
            curr_rot: curr_ship_rot,
        };
        let vel = actor_relative_velocity(prev_walker, curr_walker, 1.0 / 60.0, actor_rot, Some(carrier));
        assert!(vel.length() < 1e-6, "standing still on moving rotating ship gave vel={vel:?}");

        // Now walk forward (-Z in ship space) by 0.05 m in 1/60 s (= 3.0 m/s forward).
        let moved_spot = local_spot + DVec3::new(0.0, 0.0, -0.05);
        let curr_walker_walk = curr_ship_pos + curr_ship_rot * moved_spot;
        let vel_walk = actor_relative_velocity(prev_walker, curr_walker_walk, 1.0 / 60.0, actor_rot, Some(carrier));
        assert!((vel_walk.z + 3.0).abs() < 1e-4, "expected ~-3.0 m/s forward, got {vel_walk:?}");
        assert!(vel_walk.x.abs() < 1e-4);
    }

    #[test]
    fn missing_samples_nan_and_teleport_jumps_stay_safe() {
        let zero_dt = actor_relative_velocity(DVec3::ZERO, DVec3::ONE, 0.0, DQuat::IDENTITY, None);
        assert_eq!(zero_dt, DVec3::ZERO);

        let nan_in = actor_relative_velocity(DVec3::NAN, DVec3::ONE, 1.0 / 60.0, DQuat::IDENTITY, None);
        assert_eq!(nan_in, DVec3::ZERO);

        let teleport = actor_relative_velocity(DVec3::ZERO, DVec3::new(40.0, 0.0, 0.0), 1.0 / 60.0, DQuat::IDENTITY, None);
        assert_eq!(teleport, DVec3::ZERO);

        let bad_pose = solve_crew_pose(&CrewAnimInput {
            pose: CrewPoseKind::BraceSpray,
            phase_01: f32::NAN,
            time_s: f32::INFINITY,
            walk_phase_rad: f32::NEG_INFINITY,
            speed_mps: f32::NAN,
            yaw_rate_rad_s: f32::NAN,
            aim_dir_local: Vec3::ZERO,
            has_extinguisher: Some(true),
        });
        assert!(bad_pose.is_all_finite());
    }

    #[test]
    fn left_hand_meets_extinguisher_front_grip_and_nozzle_tracks_aim() {
        for aim in [
            Vec3::NEG_Z,
            Vec3::new(0.35, -0.25, -0.9).normalize(),
            Vec3::new(-0.30, 0.15, -0.94).normalize(),
        ] {
            let solved = solve_crew_pose(&CrewAnimInput {
                pose: CrewPoseKind::BraceSpray,
                phase_01: 0.5,
                time_s: 0.25,
                aim_dir_local: aim,
                has_extinguisher: Some(true),
                ..Default::default()
            });
            let (hand_l, _) = solved.hand_l_in_actor_space();
            let front_grip = solved.front_grip_in_actor_space();
            let dist = hand_l.distance(front_grip);
            assert!(
                dist < 0.08,
                "HandL missed extinguisher front grip by {dist:.3} m for aim {aim:?}"
            );
            let (_, nozzle_dir) = solved.nozzle_in_actor_space();
            let align = nozzle_dir.dot(aim);
            assert!(
                align > 0.96,
                "nozzle dir {nozzle_dir:?} diverged from aim {aim:?} (dot={align:.3})"
            );
        }
    }

    #[test]
    fn gltf_rotation_conjugation_matches_ry_pi() {
        // Pitch forward around Bevy +X by -0.4 rad tilts +Y toward -Z.
        let bevy_q = Quat::from_rotation_x(-0.4);
        let gltf_q = to_gltf_node_rot(bevy_q);
        let ry_pi = Quat::from_rotation_y(PI);
        let mapped_up = ry_pi * (gltf_q * Vec3::Y);
        let expected_up = bevy_q * Vec3::Y;
        assert!(mapped_up.distance(expected_up) < 1e-5);
    }

    #[test]
    fn playback_timeline_visits_all_stages_and_resets_cleanly() {
        let mut saw_idle = false;
        let mut saw_walk = false;
        let mut saw_turn = false;
        let mut saw_lift = false;
        let mut saw_aim = false;
        let mut saw_spray = false;
        let mut saw_release = false;

        let mut i = 0;
        while (i as f64) * 0.1 < PLAYBACK_LOOP_SECS {
            let s = sample_playback_timeline((i as f64) * 0.1);
            match s.pose {
                CrewPoseKind::Idle => saw_idle = true,
                CrewPoseKind::Walk => saw_walk = true,
                CrewPoseKind::Turn => saw_turn = true,
                CrewPoseKind::LiftExtinguisher => saw_lift = true,
                CrewPoseKind::AimExtinguisher => saw_aim = true,
                CrewPoseKind::BraceSpray => {
                    saw_spray = true;
                    assert!(s.spraying);
                }
                CrewPoseKind::ReleaseReturn => {
                    saw_release = true;
                    assert!(!s.spraying);
                }
                CrewPoseKind::NeutralUnknown => {}
            }
            i += 1;
        }
        assert!(saw_idle && saw_walk && saw_turn && saw_lift && saw_aim && saw_spray && saw_release);

        // Clean loop reset back to start position.
        let s0 = sample_playback_timeline(0.0);
        let s_loop = sample_playback_timeline(PLAYBACK_LOOP_SECS);
        assert_eq!(s0.pose, CrewPoseKind::Idle);
        assert!((s0.area_xy[0] - s_loop.area_xy[0]).abs() < 1e-9);
        assert!((s0.area_xy[1] - s_loop.area_xy[1]).abs() < 1e-9);
        assert!(!s0.spraying);

        // Support table covers all 8 states.
        assert_eq!(live_vs_playback_support_table().len(), 8);
    }
}
