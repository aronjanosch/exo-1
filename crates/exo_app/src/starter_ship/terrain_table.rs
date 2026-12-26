//! The landing picture at the helm (#399), drawn in light over a small projector, and the desk's moving
//! parts (`desk.rs`). In cruise only a little ship shows the attitude; near the ground the terrain unfolds
//! below it as lines, with the pad's ring, the drift and the plumb line down to the point under the ship.
//! `flight_core::terrain_table` has the maths and the scales.
//!
//! Everything comes from the ship's pose, velocity and thrust, which the host and a guest both
//! have, and from the planet's own height function: no landing mode and no network message. The
//! table wakes by itself near the ground.
//!
//! The lines show terrain and the pad, no buildings and no other ships.
use super::landing_aid::{nearest_pad, under_feet, RAY_M};
use super::desk;
use super::hands::{Hands, Switch};
use super::helm_power::HelmPower;
use super::machines::{Mains, ShipMachines, TableThump};
use super::StarterShip;
use crate::cargo_motion::ShipTouchdown;
use crate::controls::{Actions, Tap};
use crate::env::PlanetRes;
use crate::interact::Usable;
use crate::precision::Wide;
use crate::ship::{RemoteShip, Ship};
use crate::tuning::Tuning;
use crate::walker::Player;
use avian3d::prelude::*;
use bevy::asset::RenderAssetUsages;
use bevy::light::NotShadowCaster;
use bevy::math::{DQuat, DVec2, DVec3};
use bevy::mesh::{Indices, PrimitiveTopology};
use bevy::prelude::*;
use bevy::world_serialization::WorldAssetRoot;
use flight_core::landing_aid::{self, Readout};
use flight_core::terrain_table::{self as table, PINS, PITCH, SCALE};

pub const MODEL: &str = "ship/starter_trial/cockpit_ui.glb";

/// Seconds the terrain takes to unfold or to fold away.
const WAKE_SECS: f32 = 1.2;
/// Terrain heights read per tick: the whole field about ten times a second.
const PINS_PER_TICK: usize = 105;
/// Seconds between two uploads of the pin mesh.
const MESH_SECS: f32 = 1.0 / 30.0;

/// Seat space: x starboard, y up from the deck, z aft, origin at the seat anchor.
const TABLE_AT: Vec3 = Vec3::new(0.0, 0.56, -1.21);
/// The light picture against the lengths of `flight_core::terrain_table`: it stays under the horizon.
const HOLO: f32 = 0.6;
/// The plate leans towards the pilot, so the ship hides neither the ring nor the drift.
const TABLE_TILT_DEG: f32 = 24.0;
/// Where a flame leaves its engine (model frame: x starboard, y up, z aft).
const FLAME_ROOT: Vec3 = Vec3::new(0.093, 0.063, 0.113);

/// Centre of the dent per corner on the model (`DENTS` in `cockpit_ui.py`; model frame as above).
const DENTS: [Vec3; 4] = [Vec3::new(-0.050, 0.0746, -0.036), Vec3::new(0.050, 0.0746, -0.036), Vec3::new(-0.1076, 0.0776, 0.080), Vec3::new(0.1076, 0.0776, 0.080)];

/// F12: today's seat overlay and landing scope instead of the instruments here.
#[derive(Resource, Default)]
pub struct OldLook(pub bool);

/// What the projector shows of the trial ship, refreshed each tick while the player is aboard.
#[derive(Component, Clone, Debug)]
pub struct TerrainTable {
    /// None while nobody is aboard to see it.
    pub readout: Option<Readout>,
    /// Lowest foot over the ground (m), from the rays under the feet or else the terrain function.
    pub height: f64,
    pub awake: bool,
    /// m/s over the ground, and where full stick would take it now (mode, limiter, landing mode, boost);
    /// None aboard somebody else's ship, whose settings do not travel.
    pub speed: f64,
    pub cap: Option<f64>,
    attitude: DQuat,
    pub(super) thrust: DVec3,
    /// Ground height over the planet's radius (m): per pin, and under the ship's lowest foot.
    ground: Vec<f64>,
    base: f64,
    next: usize,
}

impl Default for TerrainTable {
    fn default() -> Self {
        TerrainTable { readout: None, height: f64::INFINITY, awake: false, speed: 0.0, cap: None, attitude: DQuat::IDENTITY, thrust: DVec3::ZERO, ground: Vec::new(), base: 0.0, next: 0 }
    }
}

pub fn plugin(app: &mut App) {
    app.init_resource::<OldLook>();
    app.add_systems(Startup, add_table.after(super::spawn));
    app.add_systems(Startup, add_thumps.after(super::spawn));
    // The jam reads the feet before `measure` moves on to the ship at rest.
    app.add_systems(FixedUpdate, (switch_look, jam_corner, measure, offer_thump).chain().in_set(crate::phases::Fx::Effects));
}

pub fn window_plugin(app: &mut App) {
    app.init_resource::<crate::hud::SeatOverlayOff>().init_resource::<ModelPose>();
    app.add_systems(PostStartup, spawn_parts);
    app.add_systems(Update, (bind_parts, paint_holo, draw_field, draw_parts, hide_overlay).chain().in_set(crate::phases::Frame::World));
}

fn add_table(mut commands: Commands, trial: Res<StarterShip>) {
    if let Some(ship) = trial.ship {
        commands.entity(ship).insert(TerrainTable::default());
    }
}

/// Where a hand reaches the projector from beside the chair (seat space), and from how far (m).
const THUMPS: [DVec3; 2] = [DVec3::new(-0.36, 0.62, -0.84), DVec3::new(0.36, 0.62, -0.84)];
const THUMP_REACH: f64 = 1.7;

fn add_thumps(mut commands: Commands, trial: Res<StarterShip>) {
    let Some(ship) = trial.ship else { return };
    let seat = trial.geo.anchor("seat").at;
    commands.entity(ship).with_children(|c| {
        for at in THUMPS {
            let at = seat + at;
            let usable = Usable { verb: "Thump".into(), name: "Projector".into(), at, ship: Some(ship), reach: 0.0, blocked: None };
            c.spawn((Transform::from_translation(at.as_vec3()), Visibility::default(), usable, TableThump, Name::new("table thump")));
        }
    });
}

/// A hard landing jams the corner that hit; on a guest's side the host's word counts.
fn jam_corner(mut landings: MessageReader<ShipTouchdown>, trial: Res<StarterShip>, tuning: Res<Tuning>, tables: Query<&TerrainTable>, mut machines: ResMut<ShipMachines>) {
    for l in landings.read() {
        if trial.ship != Some(l.ship) || l.sink < tuning.terrain_table.jam_sink {
            continue;
        }
        if let Some(r) = tables.get(l.ship).ok().and_then(|t| t.readout.as_ref()) {
            machines.jam(table::hit_corner(r));
        }
    }
}

/// The frame asks for a thump only while a corner is jammed.
fn offer_thump(machines: Res<ShipMachines>, mut thumps: Query<&mut Usable, With<TableThump>>) {
    let reach = if machines.table_jam == 0 { 0.0 } else { THUMP_REACH };
    for mut u in &mut thumps {
        if u.reach != reach {
            u.reach = reach;
        }
    }
}

fn switch_look(mut actions: ResMut<Actions>, mut old: ResMut<OldLook>) {
    if actions.take_tap(Tap::OldLandingLook) {
        old.0 = !old.0;
        println!("landing look: {}", if old.0 { "old overlay and scope" } else { "terrain table" });
    }
}

#[allow(clippy::type_complexity)]
fn measure(
    time: Res<Time>,
    planet: Res<PlanetRes>,
    trial: Res<StarterShip>,
    (spatial, tuning): (SpatialQuery, Res<Tuning>),
    players: Query<&Player>,
    mut ships: Query<(Entity, &Ship, Option<&RemoteShip>, &Position, &Rotation, &LinearVelocity, &mut TerrainTable)>,
    mut pads: Local<(f64, Option<(DVec3, f64)>)>,
) {
    let Some((e, ship, remote, pos, rot, v, mut t)) = trial.ship.and_then(|e| ships.get_mut(e).ok()) else { return };
    if !players.iter().any(|p| p.ship == Some(e)) {
        if t.readout.is_some() {
            *t = TerrainTable::default();
        }
        return;
    }
    let t = &mut *t;
    let rot = rot.0.wide();
    let up = planet.up(pos.0);
    let feet = trial.geo.footprint();
    let mut ground: Vec<Option<f64>> = feet.iter().map(|&f| Some(planet.above_ground(pos.0 + rot * f))).collect();
    if ground.iter().flatten().any(|h| *h < RAY_M) {
        for (g, ray) in ground.iter_mut().zip(under_feet(&spatial, pos.0, rot, up, &feet)) {
            *g = ray.or(*g);
        }
    }
    pads.0 -= time.delta_secs_f64();
    if pads.0 <= 0.0 {
        *pads = (1.0, nearest_pad(&planet, pos.0));
    }
    let r = landing_aid::readout(&landing_aid::Input { pos: pos.0, rot: rot, vel: v.0.wide(), up, north: None, feet: &feet, ground: &ground, pad: pads.1 });
    t.height = r.height.unwrap_or(f64::INFINITY);
    t.attitude = table::attitude(&tuning.terrain_table, rot, up, t.height);
    t.speed = v.0.wide().length();
    t.cap = remote.is_none().then_some(ship.sc.status.cap);
    t.thrust = remote.map_or_else(|| ship.thrust_signal(), |r| r.bits.thrust);
    let near = t.height < if t.awake { tuning.terrain_table.sleep_m } else { tuning.terrain_table.wake_m };
    if near {
        let centre = pos.0 + rot * (feet.iter().copied().sum::<DVec3>() / feet.len().max(1) as f64);
        let (right, nose) = landing_aid::horizon_basis(rot, up);
        // An island's top where the ship is over one.
        let at = |p: DVec2| planet.pgen.ground_under(crate::env::to_v3(centre + (right * p.x + nose * p.y) - planet.centre));
        let lowest = r.feet.iter().filter(|f| f.clearance.is_some()).min_by(|a, b| a.clearance.partial_cmp(&b.clearance).unwrap_or(std::cmp::Ordering::Equal));
        t.base = at(lowest.map_or(DVec2::ZERO, |f| f.at));
        if !t.awake {
            t.ground = vec![t.base; PINS * PINS];
        }
        for _ in 0..PINS_PER_TICK {
            t.ground[t.next] = at(table::pin_at(t.next) / SCALE);
            t.next = (t.next + 1) % (PINS * PINS);
        }
    }
    t.awake = near;
    t.readout = Some(r);
}

/// The parts of the model that the game moves, by node name.
#[derive(Component, Clone, Copy, Debug, PartialEq)]
pub(super) enum Part {
    /// The little ship: its lines, its faint faces, its engines.
    Ship(Ink),
    /// Its legs, folding with the gear.
    Legs,
    /// Port (-1) or starboard (1).
    Flame(f32),
    Projector,
    /// The desk's fixed parts.
    Desk,
    StartCap,
    /// Round START: steady with the drive released, blinking when it only waits for START.
    StartRing,
    Rocker(u8),
    RockerLamp(u8),
    /// What a hard landing left at a corner (1..4, as `hit_corner`).
    Dent(u8),
}

/// The paints of the light picture; the game makes them, the model only has the shapes.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) enum Ink {
    Line,
    Fill,
    Engine,
}

const NODES: [(&str, Part); 21] = [
    ("holo_hull", Part::Ship(Ink::Line)),
    ("holo_fill", Part::Ship(Ink::Fill)),
    ("holo_engine_p", Part::Ship(Ink::Engine)),
    ("holo_engine_s", Part::Ship(Ink::Engine)),
    ("holo_legs", Part::Legs),
    ("ship_model_flame_p", Part::Flame(-1.0)),
    ("ship_model_flame_s", Part::Flame(1.0)),
    ("projector", Part::Projector),
    ("desk", Part::Desk),
    ("start_cap", Part::StartCap),
    ("start_ring", Part::StartRing),
    ("rocker_1", Part::Rocker(1)),
    ("rocker_2", Part::Rocker(2)),
    ("rocker_3", Part::Rocker(3)),
    ("rocker_lamp_1", Part::RockerLamp(1)),
    ("rocker_lamp_2", Part::RockerLamp(2)),
    ("rocker_lamp_3", Part::RockerLamp(3)),
    ("ship_model_dent_1", Part::Dent(1)),
    ("ship_model_dent_2", Part::Dent(2)),
    ("ship_model_dent_3", Part::Dent(3)),
    ("ship_model_dent_4", Part::Dent(4)),
];

/// The model's root under the ship; `unbound` until its scene has spawned.
#[derive(Component)]
pub(super) struct PartsRoot {
    pub(super) unbound: bool,
}

/// Root of everything here, in seat space.
#[derive(Component)]
pub(super) struct Instruments;

/// Where the little ship hangs now, in seat space.
#[derive(Resource, Default)]
pub(super) struct ModelPose(pub Transform);

/// The terrain in light: heights per point of `table::pin_at`, drawn as every second line of the grid.
#[derive(Component)]
pub(super) struct Relief {
    mesh: Handle<Mesh>,
    shown: Vec<f32>,
    /// 0 folded away .. 1 open.
    wake: f32,
    since: f32,
    /// The ship's sole plane over the plate (m), for the plumb line.
    ship_y: f32,
}

#[derive(Resource)]
pub(super) struct HoloPaint {
    line: Handle<StandardMaterial>,
    fill: Handle<StandardMaterial>,
    engine: Handle<StandardMaterial>,
    mark: Handle<StandardMaterial>,
    shown: (f32, f32),
}

const TEAL: Vec3 = Vec3::new(0.30, 0.86, 0.80);
const ICE: Vec3 = Vec3::new(0.86, 1.0, 0.96);
const AMBER: Vec3 = Vec3::new(1.0, 0.62, 0.20);

/// How solid the little ship looks.
const FILL: f32 = 0.16;

/// Light: no shading, no fog, both sides.
fn light(c: Vec3, a: f32) -> StandardMaterial {
    StandardMaterial { base_color: LinearRgba::new(c.x, c.y, c.z, a).into(), unlit: true, fog_enabled: false, alpha_mode: AlphaMode::Blend, cull_mode: None, double_sided: true, ..default() }
}

/// The plate's plane in seat space.
fn table_pose() -> Transform {
    Transform::from_translation(TABLE_AT).with_rotation(Quat::from_rotation_x(TABLE_TILT_DEG.to_radians()))
}

/// Height of the light terrain at the ship's own ground level (m): room below it for lower ground.
const PIN_LEVEL: f32 = 0.06;
const PIN_LOW: f32 = 0.012;
/// Where the little ship hangs while the terrain is folded away (m).
const CRUISE_Y: f32 = 0.13;
/// The field is round: everything fades out towards this radius (m).
const RADIUS: f32 = (table::FIELD * 0.5) as f32;
/// Half widths of the lines (m), before `HOLO`.
const THIN: f32 = 0.0016;
const BOLD: f32 = 0.0034;

/// Gathers flat ribbons with a colour per corner.
#[derive(Default)]
struct Ribbons {
    pos: Vec<[f32; 3]>,
    ink: Vec<[f32; 4]>,
    idx: Vec<u32>,
}

impl Ribbons {
    /// From `a` to `b`, `side` half its width, the alphas at both ends.
    fn line(&mut self, a: Vec3, b: Vec3, side: Vec3, c: Vec3, alpha: [f32; 2]) {
        if alpha[0].max(alpha[1]) < 0.004 {
            return;
        }
        let k = self.pos.len() as u32;
        for (p, al) in [(a - side, alpha[0]), (a + side, alpha[0]), (b + side, alpha[1]), (b - side, alpha[1])] {
            self.pos.push(p.to_array());
            self.ink.push([c.x, c.y, c.z, al]);
        }
        self.idx.extend([k, k + 1, k + 2, k, k + 2, k + 3]);
    }

    /// Flat on the terrain, `half` wide to both sides.
    fn flat(&mut self, a: Vec3, b: Vec3, half: f32, c: Vec3, alpha: [f32; 2]) {
        let d = b - a;
        self.line(a, b, Vec3::new(-d.z, 0.0, d.x).normalize_or_zero() * half, c, alpha);
    }

    fn into(self, mesh: &mut Mesh) {
        let n = self.pos.len();
        mesh.insert_attribute(Mesh::ATTRIBUTE_POSITION, self.pos);
        mesh.insert_attribute(Mesh::ATTRIBUTE_NORMAL, vec![[0.0, 1.0, 0.0]; n]);
        mesh.insert_attribute(Mesh::ATTRIBUTE_COLOR, self.ink);
        mesh.insert_indices(Indices::U32(self.idx));
    }
}

/// Height of the drawn terrain at a point of the plate, between its four neighbours.
fn relief_at(shown: &[f32], p: DVec2) -> f32 {
    let c = (PINS as f64 - 1.0) * 0.5;
    let (x, y) = ((p.x / PITCH + c).clamp(0.0, 2.0 * c - 1e-6), (c - p.y / PITCH).clamp(0.0, 2.0 * c - 1e-6));
    let (i, j) = (x as usize, y as usize);
    let (u, v) = ((x - i as f64) as f32, (y - j as f64) as f32);
    let h = |a: usize, b: usize| shown[(j + b) * PINS + i + a];
    (h(0, 0) * (1.0 - u) + h(1, 0) * u) * (1.0 - v) + (h(0, 1) * (1.0 - u) + h(1, 1) * u) * v
}

/// The whole picture under the ship. `power` 0..1 is how bright it is.
fn draw_relief(shown: &[f32], wake: f32, power: f32, ship_y: f32, lead_s: f64, r: Option<&Readout>) -> Ribbons {
    let mut out = Ribbons::default();
    // It opens from the middle outwards.
    let edge = RADIUS * (0.15 + 0.85 * wake);
    let fade = |p: Vec3| ((edge - Vec2::new(p.x, p.z).length()) / (0.28 * RADIUS)).clamp(0.0, 1.0) * wake.min(1.0) * power;
    let at = |i: usize| {
        let p = table::pin_at(i).as_vec2();
        Vec3::new(p.x, shown[i], -p.y)
    };
    let tone = |y: f32| {
        let k = ((y - PIN_LEVEL) / 0.05).clamp(-1.0, 1.0);
        // Ground that stands higher than the ship's feet is in the way.
        if y > ship_y + 0.004 { (AMBER, 0.95) } else { (TEAL.lerp(ICE, 0.5 * k.max(0.0)), 0.66 + 0.28 * k) }
    };
    for a in (0..PINS).step_by(2) {
        for b in 0..PINS - 1 {
            for (i, j) in [(a * PINS + b, a * PINS + b + 1), (b * PINS + a, (b + 1) * PINS + a)] {
                let (p, q) = (at(i), at(j));
                let (c, al) = tone(p.y.max(q.y));
                out.flat(p, q, THIN, c, [al * fade(p), al * fade(q)]);
            }
        }
    }
    let on = |p: DVec2| Vec3::new(p.x as f32, relief_at(shown, p) + 0.004, -p.y as f32);
    let shine = wake * power;
    let Some(r) = r.filter(|_| wake > 0.02) else { return out };
    let rim = table::FIELD * 0.5 * 0.86;
    if let Some(pad) = r.pad {
        let (mid, radius) = (pad.at * SCALE, pad.radius * SCALE);
        if mid.length() > rim + radius * 0.5 {
            // Off the plate: an arrow at the rim says where.
            let to = mid.normalize_or_zero();
            let side = DVec2::new(-to.y, to.x);
            let tip = on(to * rim);
            for s in [-1.0, 1.0] {
                out.flat(tip, on(to * (rim - 0.035) + side * (0.030 * s)), BOLD, AMBER, [shine, shine]);
            }
        } else {
            const N: usize = 48;
            let p = |i: usize| mid + DVec2::from_angle(i as f64 / N as f64 * std::f64::consts::TAU) * radius;
            for i in 0..N {
                if p(i).length().max(p(i + 1).length()) < rim {
                    out.flat(on(p(i)), on(p(i + 1)), BOLD, AMBER, [shine, shine]);
                }
            }
        }
    }
    // Where the drift takes the ship: a line from under it to a small diamond.
    let ahead = (r.drift * lead_s * SCALE).clamp_length_max(rim);
    let under = on(DVec2::ZERO);
    if ahead.length() > 0.012 {
        out.flat(under, on(ahead), THIN * 1.4, ICE, [0.3 * shine, shine]);
    }
    let d = |x: f64, y: f64| on(ahead + DVec2::new(x, y) * 0.017);
    for (a, b) in [(d(1.0, 0.0), d(0.0, 1.0)), (d(0.0, 1.0), d(-1.0, 0.0)), (d(-1.0, 0.0), d(0.0, -1.0)), (d(0.0, -1.0), d(1.0, 0.0))] {
        out.flat(a, b, BOLD, ICE, [shine, shine]);
    }
    // The plumb line.
    if ship_y > under.y {
        let top = Vec3::new(0.0, ship_y, 0.0);
        for side in [Vec3::X, Vec3::Z] {
            out.line(under, top, side * THIN, ICE, [0.9 * shine, 0.25 * shine]);
        }
    }
    out
}

pub(super) fn spawn_parts(mut commands: Commands, trial: Res<StarterShip>, assets: Res<AssetServer>, mut meshes: ResMut<Assets<Mesh>>, mut mats: ResMut<Assets<StandardMaterial>>) {
    let Some(ship) = trial.ship else { return };
    let seat = trial.geo.anchor("seat").at.as_vec3();
    let mut empty = Mesh::new(PrimitiveTopology::TriangleList, RenderAssetUsages::default());
    let mut first = Ribbons::default();
    first.flat(Vec3::ZERO, Vec3::X * 1e-4, 1e-4, TEAL, [0.01; 2]);
    first.into(&mut empty);
    let mesh = meshes.add(empty);
    let ink = mats.add(light(Vec3::ONE, 1.0));
    commands.insert_resource(HoloPaint { line: mats.add(light(TEAL.lerp(ICE, 0.45), 0.92)), fill: mats.add(light(TEAL, FILL)), engine: mats.add(light(AMBER, 0.95)), mark: mats.add(light(AMBER, 0.9)), shown: (1.0, 1.0) });
    commands.entity(ship).with_children(|c| {
        c.spawn((Instruments, Transform::from_translation(seat), Visibility::default(), Name::new("cockpit instruments"))).with_children(|c| {
            c.spawn((
                Relief { mesh: mesh.clone(), shown: vec![PIN_LEVEL; PINS * PINS], wake: 0.0, since: 0.0, ship_y: CRUISE_Y },
                Mesh3d(mesh),
                MeshMaterial3d(ink),
                NotShadowCaster,
                // The mesh changes every few frames; its first bounds would hide it.
                bevy::camera::visibility::NoFrustumCulling,
                table_pose().with_scale(Vec3::splat(HOLO)),
                Visibility::Hidden,
                Name::new("light terrain"),
            ));
            c.spawn((
                PartsRoot { unbound: true },
                WorldAssetRoot(assets.load(GltfAssetLabel::Scene(0).from_asset(MODEL))),
                // Built bow +X (Blender), turned onto -z.
                Transform::from_rotation(MODEL_TURN),
                Visibility::default(),
                Name::new("cockpit parts"),
            ));
        });
    });
}

/// Model axes (glTF: bow +x, y up, starboard +z) to seat space.
const MODEL_TURN: Quat = Quat::from_xyzw(0.0, std::f32::consts::FRAC_1_SQRT_2, 0.0, std::f32::consts::FRAC_1_SQRT_2);

fn bind_parts(mut commands: Commands, paint: Option<Res<HoloPaint>>, mut models: Query<(Entity, &mut PartsRoot)>, children: Query<&Children>, names: Query<&Name>, drawn: Query<(), With<Mesh3d>>) {
    let Some(paint) = paint else { return };
    for (root, mut m) in &mut models {
        if !m.unbound {
            continue;
        }
        for e in children.iter_descendants(root) {
            let Some((_, part)) = names.get(e).ok().and_then(|n| NODES.iter().find(|(name, _)| *name == n.as_str())) else { continue };
            m.unbound = false;
            commands.entity(e).insert(*part);
            let ink = match part {
                Part::Ship(Ink::Line) | Part::Legs => &paint.line,
                Part::Ship(Ink::Fill) => &paint.fill,
                Part::Ship(Ink::Engine) | Part::Flame(_) => &paint.engine,
                Part::Dent(_) => &paint.mark,
                _ => continue,
            };
            for k in std::iter::once(e).chain(children.iter_descendants(e)).filter(|k| drawn.contains(*k)) {
                commands.entity(k).insert((MeshMaterial3d(ink.clone()), NotShadowCaster));
            }
        }
    }
}

/// The light follows the power: weaker on batteries, the engines with the drive.
fn paint_holo(power: Res<HelmPower>, paint: Option<ResMut<HoloPaint>>, mut mats: ResMut<Assets<StandardMaterial>>) {
    let Some(mut paint) = paint else { return };
    let now = (power.mains, power.engines);
    if (paint.shown.0 - now.0).abs() < 2e-3 && (paint.shown.1 - now.1).abs() < 2e-3 {
        return;
    }
    paint.shown = now;
    let glow = brightness(&power);
    for (h, a) in [(&paint.line, 0.92 * glow), (&paint.fill, FILL * glow), (&paint.engine, 0.95 * (0.16 + 0.84 * now.1))] {
        if let Some(mut m) = mats.get_mut(h) {
            m.base_color.set_alpha(a);
        }
    }
}

/// The marks must stay readable on batteries: the landing goes on.
fn brightness(power: &HelmPower) -> f32 {
    0.55 + 0.45 * power.mains
}

pub(super) fn draw_field(time: Res<Time>, trial: Res<StarterShip>, (tuning, power): (Res<Tuning>, Res<HelmPower>), tables: Query<&TerrainTable>, mut fields: Query<(&mut Relief, &mut Visibility)>, mut meshes: ResMut<Assets<Mesh>>) {
    let (Some(t), Ok((mut f, mut vis))) = (trial.ship.and_then(|e| tables.get(e).ok()), fields.single_mut()) else { return };
    f.since += time.delta_secs();
    let to = if t.awake { 1.0 } else { 0.0 };
    vis.set_if_neq(if f.wake > 0.0 || to > 0.0 { Visibility::Inherited } else { Visibility::Hidden });
    if f.wake == 0.0 && to == 0.0 || f.since < MESH_SECS {
        return;
    }
    let step = f.since;
    f.since = 0.0;
    f.wake = (f.wake + (to - f.wake).clamp(-step / WAKE_SECS, step / WAKE_SECS)).clamp(0.0, 1.0);
    let ease = 1.0 - (-step / 0.08).exp();
    for i in 0..PINS * PINS {
        let h = (PIN_LEVEL + t.ground.get(i).map_or(0.0, |g| tuning.terrain_table.rise(g - t.base)) as f32).max(PIN_LOW);
        let (stuck, off) = table::jam(power.jam, i);
        let h = h + (PIN_LEVEL + off as f32 - h) * stuck as f32;
        // The thump that frees the corner makes the whole picture hop once.
        let h = h + 0.02 * power.hop;
        // A STOP drops it flat; the ship hangs over the terrain, so its gap to it stays true.
        let h = h + (PIN_LOW - h) * power.drop;
        f.shown[i] += (h - f.shown[i]) * ease;
    }
    let bright = brightness(&power) * (1.0 - 0.8 * power.drop);
    let picture = draw_relief(&f.shown, f.wake, bright, f.ship_y, tuning.terrain_table.lead_s, t.readout.as_ref());
    if let Some(mut mesh) = meshes.get_mut(&f.mesh)
        && !picture.idx.is_empty()
    {
        picture.into(&mut mesh);
    }
}

/// Drawn height of the highest terrain a model foot at `p` stands on.
fn pin_top(shown: &[f32], p: DVec2) -> f64 {
    const FOOT_R: f64 = 0.010;
    [(-1.0, -1.0), (1.0, -1.0), (-1.0, 1.0), (1.0, 1.0)].into_iter().map(|(x, y)| relief_at(shown, p + DVec2::new(x, y) * FOOT_R) as f64).fold(f64::NEG_INFINITY, f64::max)
}

/// What is left of the model's legs with the gear up.
const LEGS_UP: f32 = 0.2;
/// A switch in hand stands out by this much.
const HOVER_SIZE: f32 = 1.14;

#[allow(clippy::type_complexity)]
pub(super) fn draw_parts(
    time: Res<Time>,
    trial: Res<StarterShip>,
    (old, tuning, power, machines, hands): (Res<OldLook>, Res<Tuning>, Res<HelmPower>, Res<ShipMachines>, Res<Hands>),
    ships: Query<(&TerrainTable, &Ship)>,
    mut fields: Query<&mut Relief>,
    mut roots: Query<&mut Visibility, With<Instruments>>,
    mut parts: Query<(&Part, &mut Transform, &mut Visibility), (Without<Instruments>, Without<Relief>)>,
    mut hangs: ResMut<ModelPose>,
) {
    let Some((t, ship)) = trial.ship.and_then(|e| ships.get(e).ok()) else { return };
    let Ok(mut field) = fields.single_mut() else { return };
    for mut v in &mut roots {
        v.set_if_neq(if old.0 { Visibility::Hidden } else { Visibility::Inherited });
    }
    let (q, height) = if t.readout.is_some() { (t.attitude, t.height) } else { (DQuat::IDENTITY, 0.0) };
    let near = table::lift(&tuning.terrain_table, q, height, |p| pin_top(&field.shown, p)) as f32;
    let y = CRUISE_Y + (near - CRUISE_Y) * field.wake;
    field.ship_y = y;
    let hung = table_pose().with_scale(Vec3::splat(HOLO)) * Transform::from_xyz(0.0, y, 0.0);
    let model = hung * Transform::from_rotation(q.as_quat());
    hangs.0 = model;
    let thrust = t.thrust.as_vec3();
    let size = |s: Switch| Vec3::splat(if hands.over == Some(s) { HOVER_SIZE } else { 1.0 });
    for (part, mut tr, mut vis) in &mut parts {
        let mut show = true;
        let pose = match *part {
            Part::Ship(_) => model,
            Part::Projector => table_pose(),
            Part::Legs => model * Transform::from_xyz(0.0, 0.043 * (1.0 - LEGS_UP) * (1.0 - ship.gear.pos() as f32), 0.0).with_scale(Vec3::new(1.0, LEGS_UP + (1.0 - LEGS_UP) * ship.gear.pos() as f32, 1.0)),
            Part::Desk => Transform::IDENTITY,
            Part::Dent(k) => {
                let i = (k as usize - 1).min(3);
                show = power.dents[i] > 0;
                // A second hit on the same corner makes it bigger.
                let size = if power.dents[i] > 1 { 1.35 } else { 1.0 };
                model * Transform::from_translation(DENTS[i]).with_scale(Vec3::splat(size))
            }
            Part::StartCap => desk::start_cap(ship.drive.on).with_scale(size(Switch::Start)),
            Part::StartRing => {
                let blink = machines.mains == Mains::On && (time.elapsed_secs() * 3.0).sin() > 0.0;
                show = ship.drive.on || blink;
                desk::start_cap(false).with_scale(size(Switch::Start))
            }
            Part::Rocker(i) => desk::rocker(i, desk::rocker_on(ship, i)).with_scale(size(Switch::Rocker(i))),
            Part::RockerLamp(i) => {
                show = desk::rocker_on(ship, i);
                desk::rocker(i, show).with_scale(size(Switch::Rocker(i)))
            }
            Part::Flame(side) => {
                // The jet leaves opposite to the push; the model's flame points down.
                let push = thrust.length().min(1.0);
                show = push > 0.03 && power.engines > 0.1;
                let flicker = 1.0 + 0.12 * (time.elapsed_secs() * 41.0 + side).sin();
                model * Transform::from_translation(FLAME_ROOT * Vec3::new(side, 1.0, 1.0))
                    .with_rotation(Quat::from_rotation_arc(Vec3::Y, thrust.normalize_or(Vec3::Y)))
                    .with_scale(Vec3::new(1.0, (0.4 + 0.9 * push) * power.engines.sqrt() * flicker, 1.0))
            }
        };
        // From seat space into the model's root, mesh axes along.
        let turn = Transform::from_rotation(MODEL_TURN);
        let mesh = if matches!(part, Part::StartCap | Part::StartRing | Part::Rocker(_) | Part::RockerLamp(_) | Part::Flame(_)) { Transform::IDENTITY } else { turn };
        let want = Transform::from_rotation(MODEL_TURN.inverse()) * pose * mesh;
        tr.set_if_neq(want);
        vis.set_if_neq(if show { Visibility::Inherited } else { Visibility::Hidden });
    }
}

/// In the seat the instruments replace the overlay. It stays with the debug key, in the exterior view, in
/// the old look, and while the warp drive works, which has no instrument yet. An open inventory (Tab)
/// shows its slots. Horizon and flight path marker go only near the ground, where the projector shows them.
#[allow(clippy::too_many_arguments)]
fn hide_overlay(
    trial: Res<StarterShip>,
    old: Res<OldLook>,
    view: Res<crate::view::ViewState>,
    ui: Res<crate::items::InventoryUi>,
    wd: Res<crate::warp::WarpDrive>,
    players: Query<&Player>,
    tables: Query<&TerrainTable>,
    mut off: ResMut<crate::hud::SeatOverlayOff>,
    mut parts: Query<&mut Visibility, With<crate::hud::SeatOverlayPart>>,
) {
    let warping = wd.drive.phase != warp_core::Phase::Idle;
    let want = trial.ship.is_some() && !old.0 && !view.exterior.on && !view.debug_hud && !warping && players.iter().any(|p| p.seated);
    let near = trial.ship.and_then(|e| tables.get(e).ok()).is_some_and(|t| t.awake);
    off.set_if_neq(crate::hud::SeatOverlayOff { text: want, flight: want && near });
    for mut v in &mut parts {
        v.set_if_neq(if want && !ui.open { Visibility::Hidden } else { Visibility::Inherited });
    }
}
