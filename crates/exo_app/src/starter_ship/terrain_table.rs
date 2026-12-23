//! The ship model over the terrain table and the desk's moving parts (#399, `desk.rs`): the landing picture as
//! things in the cockpit. `flight_core::terrain_table` has the maths and the scales.
//!
//! Everything comes from the ship's pose, velocity and thrust, which the host and a guest both
//! have, and from the planet's own height function: no landing mode and no network message. The
//! table wakes by itself near the ground.
//!
//! The pins show terrain and the pad, no buildings and no other ships.
use super::landing_aid::{nearest_pad, under_feet, RAY_M};
use super::desk;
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
use bevy::mesh::{Indices, PrimitiveTopology, VertexAttributeValues};
use bevy::prelude::*;
use bevy::render::render_resource::{Extent3d, TextureDimension, TextureFormat};
use bevy::world_serialization::WorldAssetRoot;
use flight_core::landing_aid::{self, Readout};
use flight_core::terrain_table::{self as table, PINS, PITCH, SCALE};

pub const MODEL: &str = "ship/starter_trial/cockpit_ui.glb";

/// Seconds the pins take to rise or to lie down.
const WAKE_SECS: f32 = 1.2;
/// Terrain heights read per tick: the whole field about ten times a second.
const PINS_PER_TICK: usize = 105;
/// Seconds between two uploads of the pin mesh.
const MESH_SECS: f32 = 1.0 / 30.0;

/// Seat space: x starboard, y up from the deck, z aft, origin at the seat anchor.
const TABLE_AT: Vec3 = Vec3::new(0.0, 0.53, -1.13);
/// The table leans towards the pilot, so the model hides neither the ring nor the cross.
const TABLE_TILT_DEG: f32 = 24.0;
/// Where a flame leaves its engine (model frame: x starboard, y up, z aft).
const FLAME_ROOT: Vec3 = Vec3::new(0.093, 0.063, 0.113);

/// Centre of the dent per corner on the model (`DENTS` in `cockpit_ui.py`; model frame as above).
const DENTS: [Vec3; 4] = [Vec3::new(-0.050, 0.0746, -0.036), Vec3::new(0.050, 0.0746, -0.036), Vec3::new(-0.1076, 0.0776, 0.080), Vec3::new(0.1076, 0.0776, 0.080)];

/// F12: today's seat overlay and landing scope instead of the instruments here.
#[derive(Resource, Default)]
pub struct OldLook(pub bool);

/// What the table shows of the trial ship, refreshed each tick while the player is aboard.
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
    app.add_systems(Update, (bind_parts, draw_pins, draw_parts, hide_overlay).chain().in_set(crate::phases::Frame::World));
}

fn add_table(mut commands: Commands, trial: Res<StarterShip>) {
    if let Some(ship) = trial.ship {
        commands.entity(ship).insert(TerrainTable::default());
    }
}

/// Where a hand reaches the table's frame from beside the chair (seat space), and from how far (m).
const THUMPS: [DVec3; 2] = [DVec3::new(-0.36, 0.62, -0.84), DVec3::new(0.36, 0.62, -0.84)];
const THUMP_REACH: f64 = 1.7;

fn add_thumps(mut commands: Commands, trial: Res<StarterShip>) {
    let Some(ship) = trial.ship else { return };
    let seat = trial.geo.anchor("seat").at;
    commands.entity(ship).with_children(|c| {
        for at in THUMPS {
            let at = seat + at;
            let usable = Usable { verb: "Thump".into(), name: "Terrain table".into(), at, ship: Some(ship), reach: 0.0, blocked: None };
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
        let at = |p: DVec2| planet.surface(centre + (right * p.x + nose * p.y) - planet.centre) - planet.radius;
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
    /// The model's solid parts, in one pose.
    ShipModel,
    /// The model's legs, folding with the gear.
    Legs,
    Arm,
    /// Port (-1) or starboard (1).
    Flame(f32),
    Alarm,
    Table,
    /// The desk's fixed parts.
    Desk,
    HandHeight,
    HandSink,
    HandSpeed,
    HandCap,
    StartCap,
    /// Round START: steady with the drive released, blinking when it only waits for START.
    StartRing,
    Rocker(u8),
    RockerLamp(u8),
    /// What a hard landing left at a corner (1..4, as `hit_corner`).
    Dent(u8),
}

const NODES: [(&str, Part); 28] = [
    ("ship_model_body", Part::ShipModel),
    ("ship_model_legs", Part::Legs),
    ("ship_model_engine_p", Part::ShipModel),
    ("ship_model_engine_s", Part::ShipModel),
    ("ship_model_windows", Part::ShipModel),
    ("ship_model_alarm", Part::Alarm),
    ("ship_model_arm", Part::Arm),
    ("ship_model_flame_p", Part::Flame(-1.0)),
    ("ship_model_flame_s", Part::Flame(1.0)),
    ("table_frame", Part::Table),
    ("table_brackets", Part::Table),
    ("desk", Part::Desk),
    ("hand_height", Part::HandHeight),
    ("hand_sink", Part::HandSink),
    ("hand_speed", Part::HandSpeed),
    ("hand_cap", Part::HandCap),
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

/// Where the ship model hangs now, in seat space.
#[derive(Resource, Default)]
pub(super) struct ModelPose(pub Transform);

#[derive(Component)]
pub(super) struct PinField {
    mesh: Handle<Mesh>,
    /// Drawn table heights and palette places.
    shown: Vec<f32>,
    uv: Vec<[f32; 2]>,
    /// 0 asleep (all pins down, no marks) .. 1 awake.
    wake: f32,
    since: f32,
    /// Something still moved at the last upload.
    restless: bool,
    jam: u8,
}

/// The table's plane in seat space.
fn table_pose() -> Transform {
    Transform::from_translation(TABLE_AT).with_rotation(Quat::from_rotation_x(TABLE_TILT_DEG.to_radians()))
}

const SHADES: usize = 32;
const ROWS: usize = 8;

/// The pins' colours: per row a base (ground, pad) blending to a mark (ring, cross) from left to
/// right, then the same four rows in the model's shadow, which darkens the
/// ground and not the marks; and the same picture as light, so the marks show at night.
fn palette() -> [Image; 2] {
    let c = |r: f32, g: f32, b: f32| Vec3::new(r, g, b);
    let (ground, pad, ring, cross) = (c(0.36, 0.42, 0.41), c(0.15, 0.18, 0.20), c(0.98, 0.76, 0.08), c(1.0, 1.0, 0.97));
    let mut colour = Vec::with_capacity(SHADES * 16);
    let mut light = Vec::with_capacity(SHADES * 16);
    let rows = [(ground, ring, 0.55), (pad, ring, 0.55), (ground, cross, 0.75), (pad, cross, 0.75)];
    for (dim, (base, mark, glow)) in [1.0, 0.3].into_iter().flat_map(|d| rows.map(|r| (d, r))) {
        for k in 0..SHADES {
            let w = k as f32 / (SHADES - 1) as f32;
            let put = |to: &mut Vec<u8>, v: Vec3| to.extend([v.x, v.y, v.z, 1.0].map(|x| (x * 255.0).round() as u8));
            put(&mut colour, (base * dim).lerp(mark, w));
            put(&mut light, (base * dim).lerp(mark, w) * (0.12 + (glow - 0.12) * w));
        }
    }
    [colour, light].map(|data| {
        let size = Extent3d { width: SHADES as u32, height: ROWS as u32, depth_or_array_layers: 1 };
        let mut img = Image::new(size, TextureDimension::D2, data, TextureFormat::Rgba8UnormSrgb, RenderAssetUsages::RENDER_WORLD);
        img.sampler = bevy::image::ImageSampler::nearest();
        img
    })
}

/// Vertices of one pin: the top and four sides, each its own quad.
const PIN_VERTS: usize = 20;

/// All pins as one mesh in the table's plane. Only the tops' heights and the palette places change.
fn pin_mesh() -> Mesh {
    let half = (PITCH * 0.45) as f32;
    let mut pos = Vec::with_capacity(PINS * PINS * PIN_VERTS);
    let mut nor = Vec::with_capacity(pos.capacity());
    let mut idx: Vec<u32> = Vec::with_capacity(PINS * PINS * 30);
    for i in 0..PINS * PINS {
        let p = table::pin_at(i).as_vec2();
        let c = Vec3::new(p.x, 0.0, -p.y);
        for (n, u) in [(Vec3::Y, Vec3::X), (Vec3::X, Vec3::NEG_Z), (Vec3::NEG_X, Vec3::Z), (Vec3::Z, Vec3::X), (Vec3::NEG_Z, Vec3::NEG_X)] {
            let k = pos.len() as u32;
            let v = n.cross(u);
            for (a, b) in [(-1.0, -1.0), (1.0, -1.0), (1.0, 1.0), (-1.0, 1.0)] {
                let q = n + u * a + v * b;
                pos.push([c.x + q.x * half, if q.y > 0.0 { PIN_LEVEL } else { 0.0 }, c.z + q.z * half]);
                nor.push(n.to_array());
            }
            idx.extend([k, k + 1, k + 2, k, k + 2, k + 3]);
        }
    }
    let uv = vec![[0.5 / SHADES as f32, 0.5 / ROWS as f32]; pos.len()];
    Mesh::new(PrimitiveTopology::TriangleList, RenderAssetUsages::default())
        .with_inserted_attribute(Mesh::ATTRIBUTE_POSITION, pos)
        .with_inserted_attribute(Mesh::ATTRIBUTE_NORMAL, nor)
        .with_inserted_attribute(Mesh::ATTRIBUTE_UV_0, uv)
        .with_inserted_indices(Indices::U32(idx))
}

/// Table height of a pin at the ship's own ground level (m): room below it for lower ground. A pin
/// on ground some 3 m lower or more stands at `PIN_LOW`, just over the tray.
const PIN_LEVEL: f32 = 0.06;
const PIN_LOW: f32 = 0.008;

pub(super) fn spawn_parts(mut commands: Commands, trial: Res<StarterShip>, assets: Res<AssetServer>, mut meshes: ResMut<Assets<Mesh>>, mut mats: ResMut<Assets<StandardMaterial>>, mut images: ResMut<Assets<Image>>) {
    let Some(ship) = trial.ship else { return };
    let seat = trial.geo.anchor("seat").at.as_vec3();
    let [colour, light] = palette().map(|i| images.add(i));
    let mesh = meshes.add(pin_mesh());
    let pins = mats.add(StandardMaterial { base_color_texture: Some(colour), emissive: LinearRgba::WHITE, emissive_texture: Some(light), perceptual_roughness: 0.75, ..default() });
    let n = PINS * PINS;
    commands.entity(ship).with_children(|c| {
        c.spawn((Instruments, Transform::from_translation(seat), Visibility::default(), Name::new("cockpit instruments"))).with_children(|c| {
            c.spawn((
                PinField { mesh: mesh.clone(), shown: vec![PIN_LEVEL; n], uv: vec![[0.5 / SHADES as f32, 0.5 / ROWS as f32]; n], wake: 0.0, since: 0.0, restless: false, jam: 0 },
                Mesh3d(mesh),
                MeshMaterial3d(pins),
                NotShadowCaster,
                table_pose(),
                Name::new("pins"),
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

fn bind_parts(mut commands: Commands, mut models: Query<(Entity, &mut PartsRoot)>, children: Query<&Children>, names: Query<&Name>) {
    for (root, mut m) in &mut models {
        if !m.unbound {
            continue;
        }
        for e in children.iter_descendants(root) {
            let Ok(n) = names.get(e) else { continue };
            if let Some((_, p)) = NODES.iter().find(|(name, _)| *name == n.as_str()) {
                m.unbound = false;
                commands.entity(e).insert(*p);
            }
        }
    }
}

pub(super) fn draw_pins(time: Res<Time>, trial: Res<StarterShip>, (tuning, power): (Res<Tuning>, Res<HelmPower>), tables: Query<&TerrainTable>, mut fields: Query<&mut PinField>, mut meshes: ResMut<Assets<Mesh>>) {
    let (Some(t), Ok(mut f)) = (trial.ship.and_then(|e| tables.get(e).ok()), fields.single_mut()) else { return };
    let dt = time.delta_secs();
    f.since += dt;
    let to = if t.awake { 1.0 } else { 0.0 };
    if f.wake == 0.0 && to == 0.0 && power.drop == 0.0 && power.hop == 0.0 && power.jam == f.jam && !f.restless || f.since < MESH_SECS {
        return;
    }
    let step = f.since;
    f.since = 0.0;
    f.wake = (f.wake + (to - f.wake).clamp(-step / WAKE_SECS, step / WAKE_SECS)).clamp(0.0, 1.0);
    let ease = 1.0 - (-step / 0.08).exp();
    let mut moved = false;
    let f = &mut *f;
    f.jam = power.jam;
    for i in 0..PINS * PINS {
        let h = (PIN_LEVEL + t.ground.get(i).map_or(0.0, |g| tuning.terrain_table.rise(g - t.base)) as f32 * f.wake).max(PIN_LOW);
        let (stuck, off) = table::jam(power.jam, i);
        let h = h + (PIN_LEVEL + off as f32 - h) * stuck as f32;
        // The thump that frees them makes the whole field hop once.
        let h = h + 0.02 * power.hop;
        // A STOP drops them all; the model hangs over the pins, so its gap to them stays true.
        let h = h + (PIN_LOW - h) * power.drop;
        // The last hair is taken at once: a table at rest uploads nothing.
        let next = if (h - f.shown[i]).abs() < 2e-4 { h } else { f.shown[i] + (h - f.shown[i]) * ease };
        let m = t.readout.as_ref().map_or_else(Default::default, |r| table::marks(&tuning.terrain_table, table::pin_at(i), r));
        let (row, w) = if m.cross > m.ring { (2.0, m.cross) } else { (0.0, m.ring) };
        let row = row + if m.pad > 0.5 { 1.0 } else { 0.0 } + if m.shadow && t.awake { 4.0 } else { 0.0 };
        let shade = (w as f32 * f.wake * (1.0 - power.drop) * (SHADES - 1) as f32).round();
        let uv = [(shade + 0.5) / SHADES as f32, (row + 0.5) / ROWS as f32];
        if (next - f.shown[i]).abs() > 1e-5 || uv != f.uv[i] {
            moved = true;
        }
        f.shown[i] = next;
        f.uv[i] = uv;
    }
    f.restless = moved;
    if !moved {
        return;
    }
    let Some(mut mesh) = meshes.get_mut(&f.mesh) else { return };
    if let Some(VertexAttributeValues::Float32x3(pos)) = mesh.attribute_mut(Mesh::ATTRIBUTE_POSITION) {
        for (k, p) in pos.iter_mut().enumerate() {
            if p[1] > 0.0 {
                p[1] = f.shown[k / PIN_VERTS];
            }
        }
    }
    if let Some(VertexAttributeValues::Float32x2(uv)) = mesh.attribute_mut(Mesh::ATTRIBUTE_UV_0) {
        for (k, p) in uv.iter_mut().enumerate() {
            *p = f.uv[k / PIN_VERTS];
        }
    }
}

/// Drawn height of the pins a model foot at `p` stands on.
fn pin_top(shown: &[f32], p: DVec2) -> f64 {
    const FOOT_R: f64 = 0.010;
    let mut top = f64::NEG_INFINITY;
    for (dx, dy) in [(-1.0, -1.0), (1.0, -1.0), (-1.0, 1.0), (1.0, 1.0)] {
        let c = (PINS as f64 - 1.0) * 0.5;
        let q = (p + DVec2::new(dx, dy) * FOOT_R) / PITCH;
        let (i, j) = ((q.x + c).round().clamp(0.0, 2.0 * c) as usize, (c - q.y).round().clamp(0.0, 2.0 * c) as usize);
        top = top.max(shown[j * PINS + i] as f64);
    }
    top
}

/// What is left of the model's legs with the gear up.
const LEGS_UP: f32 = 0.2;

/// The dials' hands follow with a little weight; the model hangs exactly where the maths puts it.
#[derive(Default)]
pub(super) struct Hands {
    height: f32,
    sink: f32,
    speed: f32,
    cap: f32,
}

#[allow(clippy::type_complexity)]
pub(super) fn draw_parts(
    time: Res<Time>,
    trial: Res<StarterShip>,
    (old, tuning, power, machines): (Res<OldLook>, Res<Tuning>, Res<HelmPower>, Res<ShipMachines>),
    ships: Query<(&TerrainTable, &Ship)>,
    fields: Query<&PinField>,
    mut roots: Query<&mut Visibility, With<Instruments>>,
    mut parts: Query<(&Part, &mut Transform, &mut Visibility), Without<Instruments>>,
    mut hands: Local<Hands>,
    mut hangs: ResMut<ModelPose>,
) {
    let Some((t, ship)) = trial.ship.and_then(|e| ships.get(e).ok()) else { return };
    let Ok(field) = fields.single() else { return };
    for mut v in &mut roots {
        v.set_if_neq(if old.0 { Visibility::Hidden } else { Visibility::Inherited });
    }
    let (q, height) = if t.readout.is_some() { (t.attitude, t.height) } else { (DQuat::IDENTITY, 0.0) };
    let y = table::lift(&tuning.terrain_table, q, height, |p| pin_top(&field.shown, p)) as f32;
    let tab = table_pose();
    let hung = tab * Transform::from_xyz(0.0, y, 0.0);
    let model = hung * Transform::from_rotation(q.as_quat());
    hangs.0 = model;
    let dial = desk::gauge(true);
    let descent = t.readout.as_ref().map_or(0.0, |r| r.descent);
    let dt = time.delta_secs();
    let speed_dial = desk::gauge(false);
    let follow = |shown: &mut f32, deg: f64, tau: f32, dial: Transform| {
        *shown += (deg as f32 - *shown) * (1.0 - (-dt / tau).exp());
        dial * Transform::from_rotation(Quat::from_rotation_y(-shown.to_radians()))
    };
    let hand_height = follow(&mut hands.height, table::dial_deg(height), 0.06, dial);
    let hand_sink = follow(&mut hands.sink, table::dial_deg(table::height_ahead(&tuning.terrain_table, height, descent)), 0.15, dial);
    let hand_speed = follow(&mut hands.speed, table::speed_deg(t.speed), 0.06, speed_dial);
    let hand_cap = follow(&mut hands.cap, table::speed_deg(t.cap.unwrap_or(0.0)), 0.15, speed_dial);
    let thrust = t.thrust.as_vec3();
    for (part, mut tr, mut vis) in &mut parts {
        let mut show = true;
        let pose = match *part {
            Part::ShipModel => model,
            Part::Alarm => model,
            Part::Arm => hung,
            Part::Table => tab,
            Part::Legs => model * Transform::from_xyz(0.0, 0.043 * (1.0 - LEGS_UP) * (1.0 - ship.gear.pos() as f32), 0.0).with_scale(Vec3::new(1.0, LEGS_UP + (1.0 - LEGS_UP) * ship.gear.pos() as f32, 1.0)),
            Part::Desk => Transform::IDENTITY,
            Part::HandHeight => hand_height,
            Part::HandSink => hand_sink,
            Part::Dent(k) => {
                let i = (k as usize - 1).min(3);
                show = power.dents[i] > 0;
                // A second hit on the same corner makes it bigger.
                let size = if power.dents[i] > 1 { 1.35 } else { 1.0 };
                model * Transform::from_translation(DENTS[i]).with_scale(Vec3::splat(size))
            }
            Part::HandSpeed => hand_speed,
            Part::HandCap => {
                show = t.cap.is_some();
                hand_cap
            }
            Part::StartCap => desk::start_cap(ship.drive.on),
            Part::StartRing => {
                let blink = machines.mains == Mains::On && (time.elapsed_secs() * 3.0).sin() > 0.0;
                show = ship.drive.on || blink;
                desk::start_cap(false)
            }
            Part::Rocker(i) => desk::rocker(i, desk::rocker_on(ship, i)),
            Part::RockerLamp(i) => {
                show = desk::rocker_on(ship, i);
                desk::rocker(i, show)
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
        let mesh = if matches!(part, Part::HandHeight | Part::HandSink | Part::HandSpeed | Part::HandCap | Part::StartCap | Part::StartRing | Part::Rocker(_) | Part::RockerLamp(_) | Part::Flame(_)) { Transform::IDENTITY } else { turn };
        let want = Transform::from_rotation(MODEL_TURN.inverse()) * pose * mesh;
        tr.set_if_neq(want);
        vis.set_if_neq(if show { Visibility::Inherited } else { Visibility::Hidden });
    }
}

/// In the seat the instruments replace the overlay. It stays with the debug key, in the exterior view, in
/// the old look, and while the warp drive works, which has no instrument yet. An open inventory (Tab)
/// shows its slots. Horizon and flight path marker go only near the ground, where the table shows them.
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
