//! The starter ship's moving parts (#368): the stern loading ramp and the service door. Each has
//! one authoritative `device_core::leaf::Leaf`; its position drives the leaf's Transform (and so
//! its collider, a child of the ship), the controls' prompt and the lamps.
//!
//! Layers: a leaf is `Layer::Ship` (the walker and the crate sweeps see it, crate bodies rest on
//! it) but collides with crates only, never with `Layer::World`: a lowered ramp whose foot touches
//! the terrain cannot lift or tip the landed ship.
//!
//! Interlock (#376): lowering waits for `support::ShipSupport::landed()` (the feet carry the ship),
//! one answer for the toggle, the leaf's step, the prompt and the support lamp. Lift-off waits for a
//! closed ramp (`LaunchHold`).
//!
//! Controls: one panel inside at the ramp head, one outside on the stern hull beside the opening
//! (#376: mounted on the hull, clear of the leaf's sweep, no pedestal). Each shows the leaf state on
//! its lamp and lever and the support decision on a second lamp.
//!
//! Co-op (#391, `shared`): the host owns both leaves; a guest's is a copy that predicts its own
//! F and follows the host's news.
//!
//! Obstruction: the walker is no Avian body, so the look-ahead tests the leaf's next pose against
//! spheres along the walker's capsule and points on every crate box, in ship space. Only a pose
//! that closes in on a body counts, so a leaf moving away from someone standing on it is free.
use super::geometry::{Anchor, Geometry};
use super::shared::{self, is_guest, SharedMechs};
use super::support::ShipSupport;
use super::StarterShip;
use crate::cargo::{crate_world, Crate};
use crate::env::PlanetRes;
use crate::interact::{Usable, UseRequest};
use crate::net_live::Net;
use crate::ship::{LaunchHold, RemoteShip, Ship, ShipPart};
use crate::walker::{cabin_frame, CabinFloor, Player};
use crate::Layer;
use avian3d::prelude::*;
use bevy::math::{DQuat, DVec3};
use bevy::prelude::*;
use device_core::leaf::{Event, Lamp, Leaf, Refusal};
use gameplay_core::notice::NoticeKind;

/// Ramp travel, closed to lowered (s). TODO(initiator): feel.
pub const RAMP_TRAVEL_S: f64 = 3.5;
/// Service door travel (s). TODO(initiator): feel.
pub const DOOR_TRAVEL_S: f64 = 1.2;
/// Below this clearance an unsecured ramp holds the ship on the ground (m).
pub const HOLD_CLEARANCE: f64 = 2.0;
/// Steepest lowered ramp (deg), when the ship rests high above the ground. TODO(initiator).
pub const RAMP_MAX_DEG: f64 = 32.0;
/// Look-ahead of the obstruction test (s of travel) and the skin a body keeps from the leaf (m).
const LOOK_AHEAD_S: f64 = 0.06;
const SKIN: f64 = 0.04;
/// Reach of the controls from the eye (m).
const CONTROL_REACH: f64 = 2.2;
/// Time constant of a guest's correction towards the host's leaf (s).
const EASE_S: f64 = 0.1;
/// A peer's walker is also tested this far ahead of its last pose at most (s): it walks on while
/// the snapshot travels.
const PEER_AHEAD_S: f64 = 0.25;
/// The outside panel's face stands this far off the hull (m): the anchor is the face, the box sits
/// behind it on the plating.
const OUTSIDE_DEPTH: f64 = 0.12;
/// The pilot's "close the ramp" notice repeats at most this often (s).
const HOLD_NOTICE_EVERY: f64 = 4.0;
pub const HOLD_NOTICE_KEY: &str = "starter_ship.launch_hold";
pub const INTERLOCK_TEXT: &str = "ship must stand on its feet";

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum LeafKind {
    /// Turns about the hinge line: angle below horizontal (rad) at closed and at open.
    Hinge { closed: f64, open: f64 },
    /// Slides sideways (towards port of its forward) by this distance (m) when open.
    Slide { dist: f64 },
}

/// Where a leaf sits in ship space for a position 0..1.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct LeafGeom {
    /// Hinge line centre (ramp) or doorway bottom centre (door), ship space.
    pub pivot: DVec3,
    /// Turns the leaf's local +z onto the anchor's forward (about ship +y).
    pub yaw: DQuat,
    /// Full extents in leaf space (x across, y thickness or height, z length or thickness).
    pub size: DVec3,
    pub kind: LeafKind,
    /// The manifest's lowered angle (ramp), the start of the terrain fit.
    pub nominal_open: Option<f64>,
}

impl LeafGeom {
    pub fn ramp(hinge: &Anchor, lowered_deg: f64) -> Self {
        LeafGeom {
            pivot: hinge.at,
            yaw: yaw_of(hinge.forward),
            size: DVec3::new(hinge.size.x, hinge.size.z, hinge.size.y),
            kind: LeafKind::Hinge { closed: -90f64.to_radians(), open: lowered_deg.to_radians() },
            nominal_open: Some(lowered_deg.to_radians()),
        }
    }

    pub fn door(d: &Anchor) -> Self {
        LeafGeom { pivot: d.at, yaw: yaw_of(d.forward), size: DVec3::new(d.size.x, d.size.y, d.size.z), kind: LeafKind::Slide { dist: d.size.x }, nominal_open: None }
    }

    /// Box centre and rotation (ship space) at position `pos`.
    pub fn pose(&self, pos: f64) -> (DVec3, DQuat) {
        match self.kind {
            LeafKind::Hinge { closed, open } => {
                let a = closed + (open - closed) * pos;
                let rot = self.yaw * DQuat::from_rotation_x(a);
                // The top face passes through the hinge line: flush with the deck when lowered.
                (self.pivot + rot * DVec3::new(0.0, -self.size.y * 0.5, self.size.z * 0.5), rot)
            }
            LeafKind::Slide { dist } => (self.pivot + self.yaw * DVec3::new(-dist * pos, self.size.y * 0.5, 0.0), self.yaw),
        }
    }

    /// Opening angle (rad below horizontal) that puts the foot's top on the ground, from
    /// `agl(ship point)` = height above the terrain; between the manifest angle's 40 % and
    /// `RAMP_MAX_DEG`. A slab, so a few cm into the ground is harmless (no World contact).
    pub fn ground_angle(&self, agl: impl Fn(DVec3) -> f64) -> f64 {
        let LeafKind::Hinge { open, .. } = self.kind else { return 0.0 };
        let len = self.size.z;
        let out = self.yaw * DVec3::Z;
        let mut a = self.nominal_open.unwrap_or(open);
        for _ in 0..4 {
            let foot = self.pivot + out * (len * a.cos()) - DVec3::Y * (len * a.sin());
            // Hinge height above the terrain under the foot, minus a 2 cm bite into the ground.
            let drop = len * a.sin() + agl(foot) + 0.02;
            a = (drop / len).clamp(-1.0, 1.0).asin();
        }
        let lo = self.nominal_open.unwrap_or(open) * 0.4;
        a.clamp(lo, RAMP_MAX_DEG.to_radians())
    }

    /// Signed distance from `p` (ship space) to the leaf box at `pos` (negative inside).
    pub fn distance(&self, pos: f64, p: DVec3) -> f64 {
        let (c, r) = self.pose(pos);
        box_sdf(r.inverse() * (p - c), self.size * 0.5)
    }

    /// The leaf moving from `from` to `to` closes in on a sphere of the bodies.
    pub fn closes_in(&self, from: f64, to: f64, bodies: &[(DVec3, f64)]) -> bool {
        bodies.iter().any(|&(p, r)| {
            let ahead = self.distance(to, p);
            ahead < r + SKIN && ahead < self.distance(from, p) - 1e-5
        })
    }
}

fn yaw_of(forward: DVec3) -> DQuat {
    let f = DVec3::new(forward.x, 0.0, forward.z).normalize_or(DVec3::Z);
    DQuat::from_rotation_y(f.x.atan2(f.z))
}

fn box_sdf(p: DVec3, half: DVec3) -> f64 {
    let q = p.abs() - half;
    q.max(DVec3::ZERO).length() + q.max_element().min(0.0)
}

/// Spheres of the walker's capsule, ship space.
pub fn walker_spheres(feet: DVec3, up: DVec3, radius: f64, height: f64) -> Vec<(DVec3, f64)> {
    let n = ((height - 2.0 * radius) / 0.2).ceil().max(1.0) as usize;
    (0..=n).map(|i| (feet + up * (radius + (height - 2.0 * radius) * i as f64 / n as f64), radius)).collect()
}

/// Points on a crate box (centre, rotation, half extents; ship space): 3 x 3 x 3, small spheres.
pub fn box_points(c: DVec3, rot: DQuat, half: DVec3) -> Vec<(DVec3, f64)> {
    let mut v = Vec::with_capacity(27);
    for x in [-1.0, 0.0, 1.0] {
        for y in [-1.0, 0.0, 1.0] {
            for z in [-1.0, 0.0, 1.0] {
                v.push((c + rot * (half * DVec3::new(x, y, z)), 0.02));
            }
        }
    }
    v
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Which {
    Ramp,
    Door,
}

/// A moving leaf: the state, its geometry, and whether opening waits for a landed ship.
#[derive(Component, Clone, Debug)]
pub struct Mechanism {
    pub which: Which,
    pub leaf: Leaf,
    pub geom: LeafGeom,
    pub interlocked: bool,
    /// Without power the panels are dead; only a manual release moves the leaf (by hand).
    pub powered: bool,
    /// What the last step reported (for scenarios and the log).
    pub last: Option<Event>,
    /// Guest: what is left of a correction, shown on top of the leaf's position and fading.
    pub ease: f64,
}

impl Mechanism {
    /// The position the leaf and the lever are drawn at.
    pub fn shown_pos(&self) -> f64 {
        (self.leaf.pos() + self.ease).clamp(0.0, 1.0)
    }
    pub(super) fn name(&self) -> &'static str {
        match self.which {
            Which::Ramp => "Cargo ramp",
            Which::Door => "Service door",
        }
    }
    /// The F verb now: what a toggle would do.
    fn verb(&self) -> &'static str {
        match (self.which, self.leaf.toggle_opens()) {
            (Which::Ramp, true) => "Lower",
            (Which::Ramp, false) => "Raise",
            (Which::Door, true) => "Open",
            (Which::Door, false) => "Close",
        }
    }
}

/// A control: F on it toggles `mech`.
#[derive(Component, Clone, Copy, Debug)]
pub struct MechControl {
    pub mech: Entity,
    /// The outside panel on the stern hull.
    pub outside: bool,
    /// A manual release: works without power.
    pub manual: bool,
}

/// A lamp of a control (window runs colour it).
#[derive(Component, Clone, Copy, Debug)]
pub struct ControlLamp {
    pub mech: Entity,
}

/// The support lamp of a ramp control: lit while the feet carry the ship (lowering allowed).
#[derive(Component, Clone, Copy, Debug)]
pub struct SupportLamp;

/// A control's lever: its tilt follows the leaf (up closed, down open), so the shape shows the state.
#[derive(Component, Clone, Copy, Debug)]
pub struct ControlLever {
    pub mech: Entity,
}

/// Lever tilt (rad about the panel's x) at closed and at open.
const LEVER_CLOSED: f32 = -0.6;
const LEVER_OPEN: f32 = 0.6;

/// The trial's mechanisms, for scenarios.
#[derive(Resource, Clone, Copy, Debug, Default)]
pub struct Mechanisms {
    pub ramp: Option<Entity>,
    pub door: Option<Entity>,
    pub ramp_outside: Option<Entity>,
    pub ramp_inside: Option<Entity>,
    pub door_aft: Option<Entity>,
    pub door_fwd: Option<Entity>,
    pub door_release: Option<Entity>,
}

pub fn plugin(app: &mut App) {
    app.init_resource::<Mechanisms>();
    app.init_resource::<SharedMechs>();
    app.add_systems(PostStartup, (spawn, add_support_lamps).chain());
    app.add_systems(
        FixedUpdate,
        // The host's own F is decided before the asks: two "lower" at once lower, not reverse.
        (super::support::update, shared::guest_news, use_controls, shared::host_asks, step_leaves, sync_controls, shared::host_news)
            .chain()
            .after(crate::interact::interaction)
            .before(crate::walker::walker_step)
            .in_set(crate::phases::Fx::Walker),
    );
}

/// Window runs: the leaf and panel models (boxes when a file is missing), lamp colours, levers.
pub fn window_plugin(app: &mut App) {
    app.add_systems(PostStartup, add_models.after(spawn));
    app.add_systems(Update, (colour_lamps, colour_support_lamps, tilt_levers));
}

/// The box panel of a control (the outside panel's model replaces it).
#[derive(Component)]
pub struct PanelBox;

fn model_exists(file: &str) -> bool {
    std::path::Path::new(&crate::content_dir()).join("ship/starter_trial").join(file).exists()
}

/// The models' glTF frame (Blender bow +X, up +Z) to leaf space: RotY(+90 deg), as the hull.
fn add_models(
    mut commands: Commands,
    assets: Res<AssetServer>,
    mechs: Query<(Entity, &Mechanism)>,
    controls: Query<(Entity, &MechControl)>,
    boxes: Query<(Entity, &ChildOf), With<PanelBox>>,
) {
    use bevy::world_serialization::WorldAssetRoot;
    let turn = Quat::from_rotation_y(std::f32::consts::FRAC_PI_2);
    for (e, m) in &mechs {
        let (file, offset) = match (m.which, m.geom.kind) {
            // Origin on the hinge line: the box top's near edge.
            (Which::Ramp, _) => ("ramp.glb", Vec3::new(0.0, m.geom.size.y as f32 * 0.5, -m.geom.size.z as f32 * 0.5)),
            // Origin at the doorway's bottom centre.
            (Which::Door, _) => ("door.glb", Vec3::new(0.0, -m.geom.size.y as f32 * 0.5, 0.0)),
        };
        if !model_exists(file) {
            continue;
        }
        commands.entity(e).remove::<(ShipPart, Mesh3d)>().with_children(|c| {
            c.spawn((WorldAssetRoot(assets.load(GltfAssetLabel::Scene(0).from_asset(format!("ship/starter_trial/{file}")))), Transform::from_translation(offset).with_rotation(turn), Visibility::default()));
        });
    }
    if model_exists("ramp_control.glb") {
        for (ctl, _) in controls.iter().filter(|(_, c)| c.outside) {
            // The panel box goes; the model's origin is the panel face centre (the control's spot),
            // its back plate on the hull plating. The lamps and the lever stay the code's.
            for (b, _) in boxes.iter().filter(|(_, p)| p.parent() == ctl) {
                commands.entity(b).remove::<(ShipPart, Mesh3d)>();
            }
            commands.entity(ctl).with_children(|c| {
                c.spawn((WorldAssetRoot(assets.load(GltfAssetLabel::Scene(0).from_asset("ship/starter_trial/ramp_control.glb"))), Transform::default().with_rotation(turn), Visibility::default()));
            });
        }
    }
}

fn spawn(mut commands: Commands, trial: Res<StarterShip>, mut mechs: ResMut<Mechanisms>) {
    let Some(ship) = trial.ship else { return };
    let geo = &trial.geo;
    let ramp_geom = LeafGeom::ramp(&geo.anchor("ramp_hinge"), geo.anchor("ramp_lowered_deg").at.x);
    let door_geom = LeafGeom::door(&geo.anchor("door_service"));
    let ramp = Mechanism { which: Which::Ramp, leaf: Leaf::new(false, RAMP_TRAVEL_S), geom: ramp_geom, interlocked: true, powered: true, last: None, ease: 0.0 };
    let door = Mechanism { which: Which::Door, leaf: Leaf::new(false, DOOR_TRAVEL_S), geom: door_geom, interlocked: false, powered: true, last: None, ease: 0.0 };
    let ramp_e = spawn_leaf(&mut commands, ship, ramp, super::hull::colour("hull"));
    let door_e = spawn_leaf(&mut commands, ship, door, super::hull::colour("inner"));
    mechs.ramp = Some(ramp_e);
    mechs.door = Some(door_e);

    // Ramp: a panel on the stern hull beside the opening (outside), one on the stern wall inside.
    let out = geo.anchor("ramp_control_outside");
    mechs.ramp_outside = Some(spawn_control(&mut commands, ship, ramp_e, out.at, out.forward, true, false));
    let inside = geo.anchor("ramp_control_inside");
    mechs.ramp_inside = Some(spawn_control(&mut commands, ship, ramp_e, inside.at, inside.forward, false, false));
    // Door: one panel on each face of the bulkhead, starboard of the doorway (the leaf slides to port).
    let d = geo.anchor("door_service");
    let f = DVec3::new(d.forward.x, 0.0, d.forward.z).normalize_or(DVec3::Z);
    let side = DVec3::Y.cross(f).normalize() * -1.0;
    let beside = d.at - side * (d.size.x * 0.5 + 0.2) + DVec3::Y * 1.25;
    let face = d.size.z * 0.5 + 0.05;
    mechs.door_aft = Some(spawn_control(&mut commands, ship, door_e, beside + f * face, f, false, false));
    mechs.door_fwd = Some(spawn_control(&mut commands, ship, door_e, beside - f * face, -f, false, false));
    // The manual release, on the aft face port of the doorway, low: for a ship without power.
    let release = d.at + side * (d.size.x * 0.5 + 0.35) + DVec3::Y * 0.95 + f * face;
    mechs.door_release = Some(spawn_control(&mut commands, ship, door_e, release, f, false, true));
    println!("starter_ship: ramp (closed, {RAMP_TRAVEL_S} s) and service door (closed, {DOOR_TRAVEL_S} s) with four controls");
}

fn spawn_leaf(commands: &mut Commands, ship: Entity, m: Mechanism, colour: Color) -> Entity {
    let (c, r) = m.geom.pose(m.leaf.pos());
    let size = m.geom.size;
    let name = match m.which {
        Which::Ramp => "mech:ramp",
        Which::Door => "mech:door",
    };
    let mut e = None;
    commands.entity(ship).with_children(|ch| {
        e = Some(
            ch.spawn((
                Transform::from_translation(c.as_vec3()).with_rotation(r.as_quat()),
                Visibility::default(),
                Collider::cuboid(size.x as f32, size.y as f32, size.z as f32),
                CollisionLayers::new(Layer::Ship, [Layer::Crate]),
                ShipPart { size: size.as_vec3(), color: colour },
                Name::new(name),
                m,
            ))
            .id(),
        );
    });
    e.unwrap()
}

/// A control at `at` (ship space) facing `facing`. `outside`: the stern hull panel, whose box sits
/// behind `at` on the plating (`at` is its face). Ramp controls get a support lamp.
fn spawn_control(commands: &mut Commands, ship: Entity, mech: Entity, at: DVec3, facing: DVec3, outside: bool, manual: bool) -> Entity {
    let f = DVec3::new(facing.x, 0.0, facing.z).normalize_or(DVec3::Z);
    let rot = yaw_of(f).as_quat();
    let usable = Usable { verb: "Lower".into(), name: "Cargo ramp".into(), at, ship: Some(ship), reach: CONTROL_REACH, blocked: None };
    // Panel box centre on the control's local z: behind the face for the hull-mounted panel.
    let back = if outside { -(OUTSIDE_DEPTH as f32) * 0.5 } else { 0.0 };
    let depth = if outside { OUTSIDE_DEPTH as f32 } else { 0.1 };
    let face = back + depth * 0.5;
    let mut e = None;
    commands.entity(ship).with_children(|ch| {
        let mut c = ch.spawn((
            Transform::from_translation(at.as_vec3()).with_rotation(rot),
            Visibility::default(),
            usable,
            MechControl { mech, outside, manual },
            Name::new(if outside { "mech:control_outside" } else { "mech:control" }),
        ));
        c.with_children(|p| {
            // Panel box, the state lamp on its face and a stubby lever whose tilt follows the leaf.
            p.spawn((Transform::from_xyz(0.0, 0.0, back), Visibility::default(), ShipPart { size: Vec3::new(0.34, 0.26, depth), color: super::hull::colour("accent") }, PanelBox));
            p.spawn((
                Transform::from_xyz(0.09, 0.06, face + 0.01),
                Visibility::default(),
                ShipPart { size: Vec3::splat(0.07), color: crate::ui_theme::GOOD },
                ControlLamp { mech },
            ));
            p.spawn((
                Transform::from_xyz(-0.07, 0.0, face + 0.04).with_rotation(Quat::from_rotation_x(LEVER_CLOSED)),
                Visibility::default(),
                ShipPart { size: Vec3::new(0.05, 0.05, 0.2), color: super::hull::colour("dark") },
                ControlLever { mech },
            ));
        });
        e = Some(c.id());
    });
    e.unwrap()
}

/// The support lamp (a flat bar under the state lamp) on every ramp control; spawned after the
/// controls so it knows which mechanism is the ramp.
fn add_support_lamps(mut commands: Commands, controls: Query<(Entity, &MechControl)>, mechs: Query<&Mechanism>) {
    for (e, ctl) in &controls {
        if mechs.get(ctl.mech).is_ok_and(|m| m.which == Which::Ramp) {
            let z = if ctl.outside { 0.0 } else { 0.05 };
            commands.entity(e).with_children(|p| {
                p.spawn((Transform::from_xyz(0.09, -0.05, z + 0.01), Visibility::default(), ShipPart { size: Vec3::new(0.12, 0.035, 0.03), color: crate::ui_theme::DIM }, SupportLamp));
            });
        }
    }
}

fn use_controls(
    time: Res<Time>,
    mut uses: MessageReader<UseRequest>,
    controls: Query<&MechControl>,
    mut mechs: Query<&mut Mechanism>,
    mut support: ResMut<ShipSupport>,
    mut gp: ResMut<crate::gameplay::Gameplay>,
    mut net: Option<ResMut<Net>>,
    mut shared: ResMut<SharedMechs>,
    handles: Res<Mechanisms>,
) {
    let guest = is_guest(net.as_deref());
    let now = time.elapsed_secs_f64();
    for UseRequest(e) in uses.read() {
        let Ok(ctl) = controls.get(*e) else { continue };
        let Ok(mut m) = mechs.get_mut(ctl.mech) else { continue };
        if !m.powered && !ctl.manual {
            continue;
        }
        if guest {
            if let Some(net) = net.as_deref_mut() {
                shared::predict(&mut shared, net, &handles, *e, &mut m, now);
            }
            continue;
        }
        let may_open = !m.interlocked || support.landed();
        let open = shared.intent(crate::items::LOCAL, m.which, &m.leaf, m.leaf.toggle_opens(), now);
        let before = (m.leaf.moving(), m.leaf.heading_open());
        let result = m.leaf.command(open, may_open);
        shared.note_start(crate::items::LOCAL, m.which, before, &m.leaf, now);
        let line = match result {
            Ok(motion) => format!("{} -> {motion:?} at {:.2}", m.name(), m.leaf.pos()),
            Err(Refusal::Interlock) => {
                toast(&mut gp, "starter_ship.interlock", format!("{}: {INTERLOCK_TEXT}", m.name()));
                format!("{} lowering refused: not on its feet ({:?})", m.name(), support.support.reason())
            }
        };
        println!("starter_ship: {line}");
        if m.which == Which::Ramp {
            support.note(time.elapsed_secs_f64(), line);
        }
    }
}

pub(crate) fn toast(gp: &mut crate::gameplay::Gameplay, key: &str, text: String) {
    println!("starter_ship: notice '{text}'");
    let at = gp.clock();
    gp.shown.push(crate::gameplay::ShownLine { kind: NoticeKind::Warning, key: key.into(), text, banner: false, seconds: 3.0, money: None, at });
}

#[allow(clippy::too_many_arguments, clippy::type_complexity)]
fn step_leaves(
    time: Res<Time>,
    planet: Res<PlanetRes>,
    tuning: Res<crate::tuning::Tuning>,
    players: Query<&Player>,
    ships: Query<(Entity, &Position, &Rotation), With<Ship>>,
    floors: Query<(&ChildOf, &Position, &Rotation, &ColliderTransform), With<CabinFloor>>,
    crates: Query<&Crate>,
    mut support: ResMut<ShipSupport>,
    mut mechs: Query<(&mut Mechanism, &mut Transform)>,
    net: Option<Res<Net>>,
) {
    let dt = time.delta_secs_f64();
    let guest = is_guest(net.as_deref());
    let Some((ship_e, sp, sr)) = ships.iter().next() else { return };
    let frame = cabin_frame(ship_e, (sp, sr), &floors);
    let may_open_ship = support.landed();
    let mut bodies: Vec<(DVec3, f64)> = Vec::new();
    if let Ok(pl) = players.single()
        && !pl.seated
        && !pl.fly
        && !pl.noclip
    {
        let cfg = &tuning.walker;
        let (feet, up) = match pl.ship {
            Some(e) if e == ship_e => (pl.w.pos, pl.cabin_up),
            Some(_) => (DVec3::splat(1e9), DVec3::Y),
            None => (frame.to_local(pl.w.pos), frame.rot.inverse() * pl.up),
        };
        bodies.extend(walker_spheres(feet, up, cfg.radius, cfg.height));
    }
    // Host: the crew's walkers, aboard or outside (none on a guest).
    if let Some(net) = net.as_deref() {
        let cfg = &tuning.walker;
        for p in net.peer_slots().into_iter().filter_map(|s| net.walker_pose_of(s)) {
            let (feet, up, vel) = if p.aboard { (p.pos, p.up, p.vel) } else { (frame.to_local(p.pos), frame.rot.inverse() * p.up, frame.rot.inverse() * p.vel) };
            if !(feet.is_finite() && up.is_finite() && vel.is_finite()) {
                continue;
            }
            for at in [feet, feet + vel * p.age_s.min(PEER_AHEAD_S)] {
                bodies.extend(walker_spheres(at, up, cfg.radius, cfg.height));
            }
        }
    }
    for c in &crates {
        if c.ship.is_some_and(|s| s != ship_e) {
            continue;
        }
        let (p, r) = crate_world(c, &frame);
        bodies.extend(box_points(frame.to_local(p), frame.rot.inverse() * r, c.body.half));
    }
    for (mut m, mut t) in &mut mechs {
        // A guest decides neither interlock nor obstruction: the host's news do.
        let may_open = guest || !m.interlocked || may_open_ship;
        let from = m.leaf.pos();
        // The lowered ramp follows the terrain under its foot: a ship resting a few tenths up
        // (or on a slope) still gets a foot on the ground, not a lip.
        // A guest computes the same angle: same terrain, same resting pose of the ship.
        if let LeafKind::Hinge { closed, open } = m.geom.kind
            && !m.leaf.is_closed()
        {
            let a = m.geom.ground_angle(|p| planet.above_ground(frame.to_world(p)));
            if (a - open).abs() > 0.002 {
                m.geom.kind = LeafKind::Hinge { closed, open: a };
            }
        }
        let obstructed = m.leaf.moving() && {
            let to = m.leaf.pos_ahead(LOOK_AHEAD_S.max(dt * 2.0));
            m.geom.closes_in(from, to, &bodies)
        };
        // A guest's predicted leaf only waits where it would push the guest; it does not turn back.
        let ev = if guest && obstructed { None } else { m.leaf.step(dt, obstructed, may_open) };
        if let Some(ev) = ev {
            let line = format!("{} {ev:?} at {:.2}", m.name(), m.leaf.pos());
            println!("starter_ship: {line}");
            if m.which == Which::Ramp {
                support.note(time.elapsed_secs_f64(), line);
            }
            m.last = Some(ev);
        }
        if m.ease != 0.0 {
            m.ease *= (-dt / EASE_S).exp();
            if m.ease.abs() < 1e-3 {
                m.ease = 0.0;
            }
        }
        let (c, r) = m.geom.pose(m.shown_pos());
        let (c, r) = (c.as_vec3(), r.as_quat());
        if t.translation != c || t.rotation != r {
            t.translation = c;
            t.rotation = r;
        }
    }
}

#[allow(clippy::too_many_arguments, clippy::type_complexity)]
fn sync_controls(
    time: Res<Time>,
    planet: Res<PlanetRes>,
    actions: Res<crate::controls::Actions>,
    players: Query<&Player>,
    mut commands: Commands,
    mut ships: Query<(Entity, &Ship, &Position, Option<&mut LaunchHold>, Has<RemoteShip>)>,
    mechs: Query<&Mechanism>,
    mut controls: Query<(&MechControl, &mut Usable)>,
    support: Res<ShipSupport>,
    mut gp: ResMut<crate::gameplay::Gameplay>,
    mut last_notice: Local<Option<f64>>,
) {
    let Some((ship_e, ship, sp, hold, copy)) = ships.iter_mut().next() else { return };
    let clearance = ship.ground.clearance_at(planet.as_ref(), sp.0);
    let is_landed = support.landed();
    for (ctl, mut u) in &mut controls {
        let Ok(m) = mechs.get(ctl.mech) else { continue };
        let verb = m.verb();
        let blocked = if !m.powered && !ctl.manual {
            Some("no power: use the manual release".to_string())
        } else if m.interlocked && verb == "Lower" && !is_landed {
            Some(INTERLOCK_TEXT.to_string())
        } else {
            None
        };
        let name = if ctl.manual { "Service door by hand" } else { m.name() };
        if u.verb != verb || u.blocked != blocked || u.name != name {
            u.verb = verb.into();
            u.name = name.into();
            u.blocked = blocked;
        }
    }
    // Lift-off waits for a closed ramp.
    let ramp_open = mechs.iter().any(|m| m.which == Which::Ramp && !m.leaf.is_closed());
    // It also waits for START at the helm (`gear.rs`).
    let held = (ramp_open || !ship.drive.on) && clearance < HOLD_CLEARANCE;
    match hold {
        // A guest's copy flies nowhere by itself: the hold is the host's.
        _ if copy => {}
        Some(mut h) => {
            if h.0 != held {
                h.0 = held;
            }
        }
        None => {
            commands.entity(ship_e).insert(LaunchHold(held));
        }
    }
    let seated = players.single().is_ok_and(|p| p.seated);
    let now = time.elapsed_secs_f64();
    if held && seated && ship.piloted {
        let trying = actions.move_dir.length_squared() > 1e-6 || actions.boost;
        let due = last_notice.is_none_or(|t| now - t > HOLD_NOTICE_EVERY);
        // On sitting down, and again while the pilot keeps pushing.
        if due && (trying || last_notice.is_none()) {
            let why = if ramp_open { "Close the ramp to lift off (ramp panel at the stern)" } else { "Press START to release the drive" };
            toast(&mut gp, HOLD_NOTICE_KEY, why.into());
            *last_notice = Some(now);
        }
    } else if !seated {
        *last_notice = None;
    }
}

/// Support lamps: lit while the feet carry the ship, dark otherwise. TODO(initiator): colour.
fn colour_support_lamps(support: Res<ShipSupport>, lamps: Query<&MeshMaterial3d<StandardMaterial>, With<SupportLamp>>, mut materials: ResMut<Assets<StandardMaterial>>) {
    let c = if support.landed() { crate::ui_theme::INK } else { Color::srgb(0.12, 0.12, 0.13) };
    for mat in &lamps {
        if let Some(mut mat) = materials.get_mut(&mat.0)
            && mat.base_color != c
        {
            let lin = c.to_linear();
            let k = if support.landed() { 3.0 } else { 0.0 };
            mat.base_color = c;
            mat.emissive = LinearRgba::rgb(lin.red * k, lin.green * k, lin.blue * k);
        }
    }
}

/// Levers follow their leaf: up closed, down open.
fn tilt_levers(mechs: Query<&Mechanism>, mut levers: Query<(&ControlLever, &mut Transform)>) {
    for (l, mut t) in &mut levers {
        let Ok(m) = mechs.get(l.mech) else { continue };
        let r = Quat::from_rotation_x(LEVER_CLOSED + (LEVER_OPEN - LEVER_CLOSED) * m.shown_pos() as f32);
        if t.rotation != r {
            t.rotation = r;
        }
    }
}

fn colour_lamps(mechs: Query<&Mechanism>, lamps: Query<(&ControlLamp, &MeshMaterial3d<StandardMaterial>)>, mut materials: ResMut<Assets<StandardMaterial>>, time: Res<Time>) {
    for (l, mat) in &lamps {
        let Ok(m) = mechs.get(l.mech) else { continue };
        let blink = (time.elapsed_secs() * 4.0).sin() > 0.0;
        let c = match m.leaf.lamp() {
            Lamp::Closed => crate::ui_theme::GOOD,
            Lamp::Moving => if blink { crate::ui_theme::GOLD } else { crate::ui_theme::DIM },
            Lamp::Blocked => crate::ui_theme::BAD,
            Lamp::Open => crate::ui_theme::INFO,
        };
        if let Some(mut mat) = materials.get_mut(&mat.0) {
            let lin = c.to_linear();
            if mat.base_color != c {
                mat.base_color = c;
                mat.emissive = LinearRgba::rgb(lin.red * 4.0, lin.green * 4.0, lin.blue * 4.0);
            }
        }
    }
}

/// Geometry helpers for tests and scenarios: the trial's ramp and door geometry.
pub fn geoms(geo: &Geometry) -> (LeafGeom, LeafGeom) {
    (LeafGeom::ramp(&geo.anchor("ramp_hinge"), geo.anchor("ramp_lowered_deg").at.x), LeafGeom::door(&geo.anchor("door_service")))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ramp() -> LeafGeom {
        let a = Anchor { at: DVec3::new(0.0, 1.2, 14.25), forward: DVec3::Z, size: DVec3::new(2.9, 3.45, 0.12) };
        LeafGeom::ramp(&a, 20.354)
    }

    #[test]
    fn ramp_poses_seal_the_stern_and_reach_the_ground() {
        let g = ramp();
        // Closed: upright, outward of the hinge, top above the opening.
        let (c, r) = g.pose(0.0);
        let along = r * DVec3::Z;
        assert!(along.y > 0.999, "closed leaf points up: {along:?}");
        assert!(c.z > 14.25 && c.z < 14.4 && (c.y - (1.2 + 3.45 / 2.0)).abs() < 1e-9);
        // Lowered: the top face's far edge on the support plane, top face flush at the hinge.
        let (c, r) = g.pose(1.0);
        let top_far = c + r * DVec3::new(0.0, 0.06, 3.45 / 2.0);
        assert!(top_far.y.abs() < 0.01, "foot top at {top_far:?}");
        assert!(top_far.z > 17.4);
        let top_near = c + r * DVec3::new(0.0, 0.06, -3.45 / 2.0);
        assert!(top_near.distance(DVec3::new(0.0, 1.2, 14.25)) < 1e-9);
    }

    #[test]
    fn closing_into_a_walker_on_the_ramp_is_seen_moving_away_is_not() {
        let g = ramp();
        // Feet on the lowered leaf's top, 1.5 m out from the hinge.
        let (c, r) = g.pose(1.0);
        let feet = c + r * DVec3::new(0.0, 0.06 + 0.01, -3.45 / 2.0 + 1.5);
        let w = walker_spheres(feet, DVec3::Y, 0.35, 1.8);
        assert!(g.closes_in(1.0, 0.98, &w), "raising into the walker");
        assert!(!g.closes_in(0.98, 1.0, &w), "lowering away from the walker");
        // Someone standing well clear behind the foot does not block either way.
        let far = walker_spheres(DVec3::new(0.0, 0.0, 19.5), DVec3::Y, 0.35, 1.8);
        assert!(!g.closes_in(1.0, 0.98, &far) && !g.closes_in(0.5, 0.52, &far));
        // Someone under the half-open leaf blocks lowering.
        let under = walker_spheres(DVec3::new(0.0, 0.0, 16.5), DVec3::Y, 0.35, 1.8);
        let mut blocked = false;
        let mut p = 0.0;
        while p < 1.0 && !blocked {
            blocked = g.closes_in(p, p + 0.02, &under);
            p += 0.01;
        }
        assert!(blocked && p < 0.95, "lowering onto a walker under the ramp is seen at {p:.2}");
    }

    #[test]
    fn the_lowered_ramp_reaches_the_ground_under_a_high_ship() {
        let g = ramp();
        // Flat ground at the support plane: the manifest angle (foot 2 cm into the ground).
        let flat = g.ground_angle(|p| p.y);
        assert!((flat.to_degrees() - 20.354).abs() < 0.5, "{}", flat.to_degrees());
        // Resting 0.45 m up: steeper, the foot top on the ground.
        let high = g.ground_angle(|p| p.y + 0.45);
        let foot_top = 1.2 - 3.45 * high.sin();
        assert!((foot_top + 0.45 + 0.02).abs() < 0.01, "foot top {foot_top} for ground at -0.45");
        // Far too high: clamped.
        assert!((g.ground_angle(|p| p.y + 5.0).to_degrees() - RAMP_MAX_DEG).abs() < 1e-9);
    }

    #[test]
    fn a_crate_on_the_ramp_blocks_closing() {
        let g = ramp();
        let (c, r) = g.pose(1.0);
        let half = DVec3::splat(0.4);
        let centre = c + r * DVec3::new(0.3, 0.06 + 0.4 + 0.005, 0.0);
        assert!(g.closes_in(1.0, 0.985, &box_points(centre, r, half)));
    }

    #[test]
    fn door_slides_to_port_and_sees_a_walker_in_the_doorway() {
        let a = Anchor { at: DVec3::new(0.0, 1.2, 4.0), forward: DVec3::Z, size: DVec3::new(1.6, 2.2, 0.12) };
        let g = LeafGeom::door(&a);
        let (c0, _) = g.pose(0.0);
        let (c1, _) = g.pose(1.0);
        assert!((c0 - DVec3::new(0.0, 2.3, 4.0)).length() < 1e-9);
        assert!((c1 - DVec3::new(-1.6, 2.3, 4.0)).length() < 1e-9, "open: in the port wall, {c1:?}");
        let w = walker_spheres(DVec3::new(0.2, 1.21, 4.0), DVec3::Y, 0.35, 1.8);
        assert!(g.closes_in(0.6, 0.55, &w), "closing into the walker in the doorway");
        assert!(!g.closes_in(0.55, 0.6, &w), "opening away from the walker");
        let clear = walker_spheres(DVec3::new(0.0, 1.21, 5.5), DVec3::Y, 0.35, 1.8);
        assert!(!g.closes_in(0.1, 0.05, &clear));
    }
}
