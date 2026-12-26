//! What the reactor aboard looks like (#394, window runs): the models at their anchors, their named
//! parts and lamps after `ShipMachines`, and the cabin's light. Node names and travel:
//! `content/ship/starter_trial/README.md`.
use super::dressing::{CabinLight, DressingModel};
use super::machines::{Mains, ShipMachines};
use super::StarterShip;
use crate::named_material::{NamedMaterials, WantMaterials};
use bevy::prelude::*;
use bevy::world_serialization::{WorldAssetRoot, WorldInstanceReady};
use reactor_core::StartStage;
use std::collections::HashMap;

/// (model file, anchor, its lamps and glows).
const MODELS: [(&str, &str, &[&str]); 1] = [(
    "reactor.glb",
    "reactor",
    &["core_glow", "ring_glow", "trim_glow", "mx03_ink", "mx03_amber", "canister_glow", "lamp_slot_1", "lamp_slot_2", "lamp_prime_1", "lamp_prime_2", "lamp_prime_3", "lamp_prime_4", "lamp_prime_5"],
)];
/// The cabin's lamps and the power bands of `interior.glb`.
const CABIN: &[&str] = &["starter_int_power", "starter_int_lamp_cool", "starter_int_lamp_warm"];

const BLUE: Vec3 = Vec3::new(0.11, 0.58, 1.0);
const DEEP_BLUE: Vec3 = Vec3::new(0.03, 0.10, 0.75);
const CYAN: Vec3 = Vec3::new(0.10, 0.90, 1.0);
const GREEN: Vec3 = Vec3::new(0.10, 0.92, 0.40);
const AMBER: Vec3 = Vec3::new(1.0, 0.42, 0.04);
const INK: Vec3 = Vec3::new(0.47, 0.94, 1.0);
/// The shells round the core: per half this many slide, each this much farther than the one outside
/// it (`mx03.py`, `shield_travel`). The rings come in from their park by RING_TRAVEL.
const SHELLS: usize = 5;
const SHELL_TRAVEL: f32 = 0.204;
const RING_TRAVEL: f32 = 0.38;
/// How far the shells open while the trap charges.
const PRIME_GAP: f32 = 0.35;
/// What the batteries leave of the cabin's light: enough to run by.
const BATTERY_LIGHT: f32 = 0.10;
/// The red pulse after a STOP (s).
const ALARM_S: f32 = 4.0;

#[derive(Component)]
pub(super) struct MachineModel;

/// The model's named nodes with their rest pose, once the scene is in.
#[derive(Component, Default)]
pub(super) struct Nodes(pub(super) HashMap<String, (Entity, Transform)>);

/// Eased copies of the state: parts move, they do not jump.
#[derive(Default)]
pub(super) struct Shown {
    switches: [f32; 3],
    lever: f32,
    cover: f32,
    pressed: f32,
    glow: f32,
    trap: f32,
    cabin: f32,
    spin: f32,
    open: f32,
    stops: Option<u32>,
    alarm: f32,
}

pub fn window_plugin(app: &mut App) {
    app.add_observer(find_nodes);
    app.add_systems(PostStartup, add_models.after(super::dressing::add_visuals));
    app.add_systems(Update, animate.in_set(crate::phases::Frame::World));
}

fn add_models(mut commands: Commands, trial: Res<StarterShip>, assets: Res<AssetServer>, dressing: Query<Entity, With<DressingModel>>) {
    let Some(ship) = trial.ship else { return };
    for e in &dressing {
        commands.entity(e).insert(WantMaterials(CABIN));
    }
    commands.entity(ship).with_children(|c| {
        for (file, anchor, lamps) in MODELS {
            let a = trial.geo.anchor(anchor);
            c.spawn((
                WorldAssetRoot(assets.load(GltfAssetLabel::Scene(0).from_asset(format!("ship/starter_trial/{file}")))),
                Transform::from_translation(a.at.as_vec3()).with_rotation(Quat::from_rotation_y(a.forward.x.atan2(a.forward.z) as f32)),
                Visibility::default(),
                WantMaterials(lamps),
                MachineModel,
            ));
        }
    });
}

fn find_nodes(ready: On<WorldInstanceReady>, mut commands: Commands, models: Query<(), With<MachineModel>>, children: Query<&Children>, named: Query<(&Name, &Transform)>) {
    let root = ready.entity;
    if !models.contains(root) {
        return;
    }
    let nodes = children.iter_descendants(root).filter_map(|e| named.get(e).ok().map(|(n, t)| (n.to_string(), (e, *t)))).collect();
    commands.entity(root).insert(Nodes(nodes));
}

pub(super) fn ease(v: &mut f32, to: f32, dt: f32, s: f32) {
    *v += (to - *v) * (1.0 - (-dt / s).exp());
}

#[allow(clippy::too_many_arguments)]
pub(super) fn animate(
    time: Res<Time>,
    machines: Res<ShipMachines>,
    junction: Option<Res<super::junction_box::JunctionBox>>,
    mut shown: Local<Shown>,
    nodes: Query<&Nodes>,
    lamps: Query<&NamedMaterials>,
    mut parts: Query<&mut Transform>,
    mut lights: Query<(&CabinLight, &mut PointLight)>,
    mut materials: ResMut<Assets<StandardMaterial>>,
) {
    let (dt, now) = (time.delta_secs(), time.elapsed_secs());
    let r = &machines.reactor;
    let first = shown.stops.is_none();
    if shown.stops.replace(r.stops).is_some_and(|was| was != r.stops) {
        shown.alarm = ALARM_S;
        shown.pressed = 1.0;
    }
    shown.alarm = (shown.alarm - dt).max(0.0);
    let quick = if first { 1e-6 } else { 0.06 };
    for i in 0..3 {
        ease(&mut shown.switches[i], r.switches[i] as u8 as f32, dt, quick);
    }
    ease(&mut shown.lever, r.lever as f32, dt, quick);
    ease(&mut shown.cover, r.cover as u8 as f32, dt, quick * 1.5);
    ease(&mut shown.pressed, 0.0, dt, 0.4);
    ease(&mut shown.glow, r.glow as f32, dt, if first { 1e-6 } else { 0.12 });
    ease(&mut shown.trap, if r.stage == StartStage::Prime { r.trap as f32 } else { 0.0 }, dt, quick);
    // The lamps fall at once and catch in stutters.
    let cabin = match machines.mains {
        _ if junction.is_some_and(|j| !j.cabin_on) => 0.0,
        Mains::On => 1.0,
        Mains::Off => BATTERY_LIGHT,
        Mains::Starting => BATTERY_LIGHT + if (now * 23.0).sin() + (now * 7.3).sin() > 0.9 { 0.35 } else { 0.0 } * shown.trap.max(shown.glow),
    };
    ease(&mut shown.cabin, cabin, dt, if first { 1e-6 } else { 0.04 });
    let power = shown.glow.max(0.45 * shown.trap);
    shown.spin += dt * 1.6 * power;
    // Slow to open, quick to shut: a STOP is seen from the corridor above.
    let open = shown.glow.max(PRIME_GAP * shown.trap);
    let pace = if first { 1e-6 } else if open < shown.open { 0.18 } else { 0.5 };
    ease(&mut shown.open, open, dt, pace);
    let alarm = if shown.alarm > 0.0 { 0.5 + 0.5 * (now * 9.0).cos() } else { 0.0 };

    let mut pose = |name: &str, f: &dyn Fn(Transform) -> Transform| {
        for (e, rest) in nodes.iter().filter_map(|n| n.0.get(name)) {
            if let Ok(mut t) = parts.get_mut(*e) {
                t.set_if_neq(f(*rest));
            }
        }
    };
    let turn_x = |deg: f32| move |t: Transform| t.with_rotation(t.rotation * Quat::from_rotation_x(deg.to_radians()));
    for (i, name) in ["toggle_boot_1", "toggle_boot_2", "toggle_boot_3"].into_iter().enumerate() {
        pose(name, &turn_x(-40.0 * shown.switches[i]));
    }
    pose("lever_start", &turn_x(35.0 * shown.lever));
    pose("cover_scram", &turn_x(-110.0 * shown.cover));
    // Into the desk, along the button's own axis.
    let press = 0.015 * shown.pressed;
    pose("button_scram", &|t| Transform { translation: t.translation - t.rotation * Vec3::Z * press, ..t });
    let girth = (0.35 + 0.65 * power) * (1.0 + 0.03 * (now * 5.0).sin() * shown.glow);
    pose("core_glow", &|t| Transform { scale: t.scale * Vec3::new(girth, 1.0, girth), ..t });
    let (spin, gap) = (shown.spin, shown.open);
    for j in 1..=SHELLS {
        let slide = SHELL_TRAVEL * j as f32 * gap;
        pose(&format!("shield_low_{j}"), &|t| Transform { translation: t.translation - Vec3::Y * slide, ..t });
        pose(&format!("shield_high_{j}"), &|t| Transform { translation: t.translation + Vec3::Y * slide, ..t });
    }
    for (name, way, turn) in [("ring_1", 1.0, -1.0), ("ring_2", -1.0, 0.8)] {
        pose(name, &|t| Transform { translation: t.translation + Vec3::Y * RING_TRAVEL * gap * way, rotation: t.rotation * Quat::from_rotation_y(spin * turn), ..t });
    }

    let mut lamp = |name: &str, colour: Vec3, strength: f32| {
        for h in lamps.iter().filter_map(|m| m.0.get(name)) {
            let want = LinearRgba::rgb(colour.x * strength, colour.y * strength, colour.z * strength);
            if materials.get(h).is_some_and(|m| m.emissive != want)
                && let Some(mut m) = materials.get_mut(h)
            {
                m.emissive = want;
            }
        }
    };
    let blue = DEEP_BLUE.lerp(BLUE, power);
    lamp("core_glow", blue, 1.7 * power);
    lamp("ring_glow", blue, 2.6 * power);
    lamp("trim_glow", BLUE, 1.6 * shown.cabin.max(power));
    // The lettering hangs on the batteries: the stand is found in the dark.
    let ink = shown.cabin.max(0.3);
    lamp("mx03_ink", INK, 1.9 * ink);
    lamp("mx03_amber", AMBER, 2.0 * ink);
    lamp("canister_glow", BLUE, 3.0 * shown.cabin);
    for (name, cell) in ["lamp_slot_1", "lamp_slot_2"].into_iter().zip(machines.readings.cells) {
        lamp(name, GREEN, if cell.is_some() { 2.2 * ink } else { 0.0 });
    }
    let level = if machines.mains == Mains::On || r.glow > 0.0 { 5.0 } else { shown.trap * 5.0 };
    for (i, name) in ["lamp_prime_1", "lamp_prime_2", "lamp_prime_3", "lamp_prime_4", "lamp_prime_5"].into_iter().enumerate() {
        lamp(name, CYAN, if level >= i as f32 + 0.98 { 4.0 } else { 0.0 });
    }
    lamp("starter_int_power", Vec3::new(0.50, 0.09, 1.0), shown.glow);
    lamp("starter_int_lamp_cool", Vec3::new(0.69, 0.83, 1.0), shown.cabin);
    lamp("starter_int_lamp_warm", Vec3::new(1.0, 0.45, 0.11), shown.cabin);
    for (base, mut l) in &mut lights {
        let red = alarm * 0.6;
        let lumens = base.lumens * shown.cabin.max(red * 0.5);
        let c = base.colour.to_linear();
        let colour = Color::linear_rgb(c.red.max(red), c.green * (1.0 - red), c.blue * (1.0 - red));
        if l.intensity != lumens || l.color != colour {
            l.intensity = lumens;
            l.color = colour;
        }
    }
}
