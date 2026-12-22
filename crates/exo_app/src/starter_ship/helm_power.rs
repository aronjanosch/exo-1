//! The cockpit on batteries (#399, window runs): what the pilot sees at the helm when the reactor stops, in
//! daylight too. Light alone does not show in the sun, so shape, movement and dark paint carry it: the table's
//! pins drop and climb back on battery power, and the ship model's engines go out. The cabin's own lamps are
//! `machines_view.rs`.
use super::machines::{Mains, ShipMachines};
use super::model_smoke::BoxSeen;
use super::terrain_table::{PartsRoot, PinField};
use super::StarterShip;
use bevy::prelude::*;

/// Seconds the pins lie dead after a STOP, and then take to climb back.
const DEAD_S: f32 = 1.0;
const CLIMB_S: f32 = 1.4;
const HOP_S: f32 = 0.18;
/// The model's engines with the engine group switched off at the junction box: weak but steady.
const WEAK: f32 = 0.35;
/// The cabin's share of light on batteries, as in `machines_view.rs`.
const CABIN_ON_BATTERIES: f32 = 0.10;

/// The four lamps by the toggles on the port console (seat space, over the unlit ones of
/// `art/starter_ship/helm.py`).
const LAMPS: [Vec3; 4] = [Vec3::new(-0.54, 0.781, -1.79), Vec3::new(-0.66, 0.781, -1.79), Vec3::new(-0.78, 0.781, -1.79), Vec3::new(-0.90, 0.781, -1.79)];
const LAMP_R: f32 = 0.021;

#[derive(Resource)]
pub struct HelmPower {
    /// 0 on batteries .. 1 on mains, stuttering in between: lamps, dial light, windows.
    pub mains: f32,
    /// 0 out .. 1 running: the model's engines.
    pub engines: f32,
    /// How far the pins have dropped, 0..1.
    pub drop: f32,
    /// The jammed corner of the table, 0 for none (`flight_core::terrain_table::hit_corner`).
    pub jam: u8,
    /// The hop of all pins under a thump, 1 at the blow and gone soon after.
    pub hop: f32,
    /// STOPs seen so far; None before the first look, so a cold start is not taken for one.
    stops: Option<u32>,
    since_stop: f32,
}

impl Default for HelmPower {
    fn default() -> Self {
        HelmPower { mains: 1.0, engines: 1.0, drop: 0.0, jam: 0, hop: 0.0, stops: None, since_stop: f32::INFINITY }
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
enum Lit {
    Engine,
    Window,
    Face,
    Pins,
    Lamp,
}

struct Paint {
    material: Handle<StandardMaterial>,
    base: LinearRgba,
    glow: LinearRgba,
    lit: Lit,
}

/// Every material that follows the power, each a copy of its own.
#[derive(Resource, Default)]
pub struct Paints {
    paints: Vec<Paint>,
    bound: bool,
    shown: Option<(f32, f32)>,
}

pub fn window_plugin(app: &mut App) {
    app.init_resource::<HelmPower>().init_resource::<Paints>();
    app.add_systems(PostStartup, spawn_lamps);
    app.add_systems(Update, (follow, bind, paint).chain().in_set(crate::phases::Frame::World).before(super::terrain_table::draw_pins));
}

fn spawn_lamps(mut commands: Commands, trial: Res<StarterShip>, mut meshes: ResMut<Assets<Mesh>>, mut mats: ResMut<Assets<StandardMaterial>>, mut paints: ResMut<Paints>) {
    let Some(ship) = trial.ship else { return };
    let seat = trial.geo.anchor("seat").at.as_vec3();
    let mesh = meshes.add(Sphere::new(LAMP_R).mesh().ico(2).expect("two subdivisions fit"));
    let base = LinearRgba::rgb(0.02, 0.09, 0.03);
    let glow = LinearRgba::rgb(0.10, 1.0, 0.22) * 2.5;
    let material = mats.add(StandardMaterial { base_color: base.into(), emissive: glow, perceptual_roughness: 0.35, ..default() });
    commands.entity(ship).with_children(|c| {
        for at in LAMPS {
            c.spawn((Mesh3d(mesh.clone()), MeshMaterial3d(material.clone()), Transform::from_translation(seat + at), Name::new("helm lamp")));
        }
    });
    paints.paints.push(Paint { material, base, glow, lit: Lit::Lamp });
}

pub(super) fn follow(time: Res<Time>, machines: Option<Res<ShipMachines>>, seen: Res<BoxSeen>, mut power: ResMut<HelmPower>, mut interior: ResMut<crate::interior::Interior>) {
    let Some(machines) = machines else { return };
    let (dt, now, r) = (time.delta_secs(), time.elapsed_secs(), &machines.reactor);
    let first = power.stops.is_none();
    if power.stops.replace(r.stops).is_some_and(|was| r.stops > was) {
        power.since_stop = 0.0;
    } else {
        power.since_stop += dt;
    }
    power.hop = if power.jam != 0 && machines.table_jam == 0 { 1.0 } else { (power.hop - dt / HOP_S).max(0.0) };
    power.jam = machines.table_jam;
    let mains = match machines.mains {
        Mains::On => 1.0,
        Mains::Off => 0.0,
        // As the cabin's lamps: they catch in stutters, longer the fuller the charge.
        Mains::Starting => if (now * 23.0).sin() + (now * 7.3).sin() > 0.9 { r.trap.max(r.glow) as f32 } else { 0.0 },
    };
    let k = if first { 1.0 } else { 1.0 - (-dt / 0.04).exp() };
    power.mains += (mains - power.mains) * k;
    // A damaged box lets the engines stutter: the less gets through, the longer they are out.
    let wave = ((now * 11.0).sin() + (now * 4.7).sin() + (now * 2.3).sin()) / 3.0;
    let gets = if !seen.engines_on {
        WEAK
    } else if seen.passes >= 0.99 || wave < 1.2 * seen.passes - 0.4 {
        1.0
    } else {
        0.0
    };
    let engines = r.glow as f32 * gets;
    power.engines += (engines - power.engines) * k;
    power.drop = 1.0 - ((power.since_stop - DEAD_S) / CLIMB_S).clamp(0.0, 1.0);
    interior.lamps = CABIN_ON_BATTERIES + (1.0 - CABIN_ON_BATTERIES) * power.mains;
}

/// Gives the model's engines, its windows and the dial's face materials of their own once the scene is in.
#[allow(clippy::type_complexity)]
fn bind(
    mut commands: Commands,
    mut paints: ResMut<Paints>,
    roots: Query<(Entity, &PartsRoot)>,
    pins: Query<&MeshMaterial3d<StandardMaterial>, With<PinField>>,
    children: Query<&Children>,
    names: Query<&Name>,
    meshes: Query<(&MeshMaterial3d<StandardMaterial>, Option<&bevy::gltf::GltfMaterialName>)>,
    mut mats: ResMut<Assets<StandardMaterial>>,
) {
    let (Ok((root, parts)), Ok(pins)) = (roots.single(), pins.single()) else { return };
    if paints.bound || parts.unbound {
        return;
    }
    paints.bound = true;
    paints.paints.push(Paint { material: pins.0.clone(), base: LinearRgba::WHITE, glow: LinearRgba::WHITE, lit: Lit::Pins });
    for node in children.iter_descendants(root) {
        let lit = match names.get(node).map(|n| n.as_str()) {
            Ok("ship_model_engine_p" | "ship_model_engine_s") => Lit::Engine,
            Ok("ship_model_windows") => Lit::Window,
            Ok("dial_body") => Lit::Face,
            _ => continue,
        };
        for e in std::iter::once(node).chain(children.iter_descendants(node)) {
            let Ok((m, name)) = meshes.get(e) else { continue };
            if lit == Lit::Face && name.is_none_or(|n| n.0 != "cui_cream") {
                continue;
            }
            let Some(own) = mats.get(&m.0).cloned() else { continue };
            let base = LinearRgba::from(own.base_color);
            let glow = if lit == Lit::Face { base * 0.10 } else { own.emissive };
            let material = mats.add(own);
            commands.entity(e).insert(MeshMaterial3d(material.clone()));
            paints.paints.push(Paint { material, base, glow, lit });
        }
    }
    paints.shown = None;
}

fn paint(power: Res<HelmPower>, mut paints: ResMut<Paints>, mut mats: ResMut<Assets<StandardMaterial>>) {
    let now = (power.mains, power.engines);
    if paints.shown.is_some_and(|s| (s.0 - now.0).abs() < 2e-3 && (s.1 - now.1).abs() < 2e-3) {
        return;
    }
    paints.shown = Some(now);
    for p in &paints.paints {
        let Some(mut m) = mats.get_mut(&p.material) else { continue };
        // How much of the paint and of the glow is left without power.
        let (level, paint, glow) = match p.lit {
            Lit::Engine => (power.engines, 0.03, 0.0),
            Lit::Window => (power.mains, 0.10, 0.0),
            Lit::Face => (power.mains, 0.32, 0.0),
            // The marks must stay readable: the landing goes on.
            Lit::Pins => (power.mains, 1.0, 0.4),
            Lit::Lamp => (power.mains, 1.0, 0.0),
        };
        let share = |left: f32| left + (1.0 - left) * level;
        m.base_color = (p.base * share(paint)).with_alpha(p.base.alpha).into();
        m.emissive = p.glow * share(glow);
    }
}
