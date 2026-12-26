//! What the junction box in the hold looks like (#395, window runs): Art's model with its states
//! after `JunctionBox` (whole, dented with a hanging cover, hot, sooty), sparks and a first wisp of
//! smoke. The fire itself is `hold_fire_view`. Node names: `content/ship/starter_trial/README.md`.
use super::hold_fire::HoldBlaze;
use super::hold_fire_view::{puff_material, puff_mesh, puff_size};
use super::dressing::CabinLight;
use super::junction_box::{BoxChanged, BoxEventKind, JunctionBox};
use super::machines_view::{ease, MachineModel, Nodes};
use super::StarterShip;
use crate::named_material::{NamedMaterials, WantMaterials};
use crate::phases::Frame;
use bevy::prelude::*;
use bevy::world_serialization::WorldAssetRoot;

const BOX: &str = "junction_box_1";
const LAMPS: &[&str] = &["lamp_group_1", "lamp_group_2", "lamp_fault", "starter_jb_spark", "starter_jb_heat"];
/// Heat from which it counts as hot: the rule's `Smoking`.
const HOT: f32 = 0.5;
/// The damaged cover (degrees about y and z), Art's `controls.DAMAGED`.
const SAG: (f32, f32) = (-24.0, -13.0);
/// The switch from its rest pose, off, to on (degrees), as on the start stand.
const SWITCH_ON: f32 = -50.0;
const SPARKS: usize = 10;
const SPARK_S: f32 = 0.7;
/// Seconds between two bursts of a hot box. A cool one's come from the host (`Sparked`).
const HOT_BURST_S: f32 = 1.3;
/// The host's burst is two pops this far apart (s), and the light flickers this long with it.
const SECOND_POP_S: f32 = 0.28;
const FLICKER_S: f32 = 0.75;
const WISPS: usize = 6;
const WISP_S: f32 = 2.6;
const GREEN: Vec3 = Vec3::new(0.15, 1.0, 0.35);
const RED: Vec3 = Vec3::new(1.0, 0.08, 0.04);
const AMBER: Vec3 = Vec3::new(1.0, 0.45, 0.08);

#[derive(Component)]
struct JunctionModel;

#[derive(Component)]
struct SparkBit(usize);

#[derive(Component)]
struct Wisp(usize);

#[derive(Component)]
struct SparkLight;

struct Shown {
    sag: f32,
    off: f32,
    cabin_off: f32,
    burst: f32,
    bursts: usize,
    /// Seconds to the second pop.
    second: Option<f32>,
}

impl Default for Shown {
    fn default() -> Self {
        Shown { sag: 0.0, off: 0.0, cabin_off: 0.0, burst: f32::INFINITY, bursts: 0, second: None }
    }
}

pub fn window_plugin(app: &mut App) {
    app.add_systems(PostStartup, setup.after(super::dressing::add_visuals));
    app.add_systems(Update, (states, bits, flicker.after(super::machines_view::animate)).chain().in_set(Frame::World));
}

fn setup(mut commands: Commands, trial: Res<StarterShip>, assets: Res<AssetServer>, mut meshes: ResMut<Assets<Mesh>>, mut materials: ResMut<Assets<StandardMaterial>>) {
    let Some(ship) = trial.ship else { return };
    let a = trial.geo.anchor(BOX);
    let (ball, puff) = (meshes.add(Sphere::new(0.5)), meshes.add(puff_mesh()));
    let spark = materials.add(StandardMaterial { base_color: Color::srgb(1.0, 0.7, 0.3), emissive: LinearRgba::rgb(14.0, 7.0, 2.0), unlit: true, ..default() });
    commands.entity(ship).with_children(|c| {
        c.spawn((
            WorldAssetRoot(assets.load(GltfAssetLabel::Scene(0).from_asset("ship/starter_trial/junction_box_1.glb"))),
            Transform::from_translation(a.at.as_vec3()).with_rotation(Quat::from_rotation_y(a.forward.x.atan2(a.forward.z) as f32)),
            Visibility::default(),
            WantMaterials(LAMPS),
            MachineModel,
            JunctionModel,
        ));
        c.spawn((SparkLight, PointLight { color: Color::srgb(1.0, 0.75, 0.4), intensity: 0.0, range: 4.0, shadow_maps_enabled: false, ..default() }, Transform::default()));
        for i in 0..SPARKS {
            c.spawn((SparkBit(i), Mesh3d(ball.clone()), MeshMaterial3d(spark.clone()), Transform::default(), Visibility::Hidden));
        }
        let mat = materials.add(puff_material());
        for i in 0..WISPS {
            c.spawn((Wisp(i), Mesh3d(puff.clone()), MeshMaterial3d(mat.clone()), Transform::default(), Visibility::Hidden));
        }
    });
}

fn states(
    time: Res<Time>,
    state: Res<JunctionBox>,
    mut shown: Local<Shown>,
    models: Query<(&Nodes, &NamedMaterials), With<JunctionModel>>,
    mut parts: Query<(&mut Transform, &mut Visibility)>,
    mut materials: ResMut<Assets<StandardMaterial>>,
) {
    let Ok((nodes, lamps)) = models.single() else { return };
    let (dt, now) = (time.delta_secs(), time.elapsed_secs());
    let damaged = state.condition < 1.0;
    let hot = state.heat as f32 >= HOT;
    ease(&mut shown.sag, damaged as u8 as f32, dt, 0.08);
    ease(&mut shown.off, !state.engines_on as u8 as f32, dt, 0.06);
    ease(&mut shown.cabin_off, !state.cabin_on as u8 as f32, dt, 0.06);
    // The hanging cover rattles while the box is hot.
    let rattle = if hot { (now * 31.0).sin() * 1.2 } else { 0.0 };
    for (name, (e, rest)) in &nodes.0 {
        let Ok((mut t, mut vis)) = parts.get_mut(*e) else { continue };
        let show = match name.as_str() {
            "dent" | "damage_glow" => damaged,
            "heat_glow" => hot,
            n if n.starts_with("scorch_") => state.burnt,
            _ => true,
        };
        vis.set_if_neq(if show { Visibility::Inherited } else { Visibility::Hidden });
        let turn = match name.as_str() {
            "door" => Quat::from_rotation_y((SAG.0 * shown.sag + rattle).to_radians()) * Quat::from_rotation_z((SAG.1 * shown.sag).to_radians()),
            "toggle_1" => Quat::from_rotation_x((SWITCH_ON * (1.0 - shown.off)).to_radians()),
            "toggle_2" => Quat::from_rotation_x((SWITCH_ON * (1.0 - shown.cabin_off)).to_radians()),
            _ => continue,
        };
        t.set_if_neq(rest.with_rotation(rest.rotation * turn));
    }
    let flicker = 0.7 + 0.3 * (now * 19.0).sin() * (now * 7.0).sin();
    let glow = [
        ("lamp_group_1", GREEN, if state.engines_on && !damaged { 3.0 } else { 0.0 }),
        ("lamp_group_2", GREEN, if state.cabin_on { 3.0 } else { 0.0 }),
        ("lamp_fault", RED, if damaged && (!hot || now.fract() < 0.5) { 5.0 } else { 0.0 }),
        ("starter_jb_spark", if hot { RED } else { AMBER }, 3.0 * flicker),
        ("starter_jb_heat", RED.lerp(AMBER, 0.4), 5.0 * state.heat as f32 * flicker),
    ];
    for (name, c, strength) in glow {
        let want = LinearRgba::rgb(c.x * strength, c.y * strength, c.z * strength);
        if let Some(h) = lamps.0.get(name)
            && materials.get(h).is_some_and(|m| m.emissive != want)
            && let Some(mut m) = materials.get_mut(h)
        {
            m.emissive = want;
        }
    }
}

/// Sparks in bursts, at once with the blow, with the host's reminder and often while hot, and a wisp of smoke before the flames.
#[allow(clippy::too_many_arguments, clippy::type_complexity)]
fn bits(
    time: Res<Time>,
    trial: Res<StarterShip>,
    state: Res<JunctionBox>,
    fire: Option<Res<HoldBlaze>>,
    mut events: MessageReader<BoxChanged>,
    mut shown: Local<Shown>,
    models: Query<(&Nodes, &Transform), With<JunctionModel>>,
    mut sparks: Query<(&SparkBit, &mut Transform, &mut Visibility), (Without<Wisp>, Without<JunctionModel>, Without<SparkLight>)>,
    mut wisps: Query<(&Wisp, &mut Transform, &mut Visibility), (Without<SparkBit>, Without<JunctionModel>, Without<SparkLight>)>,
    mut light: Query<(&mut PointLight, &mut Transform), (With<SparkLight>, Without<JunctionModel>)>,
) {
    let (mut struck, mut reminder) = (false, false);
    for e in events.read() {
        struck |= e.event == BoxEventKind::Damaged;
        reminder |= e.event == BoxEventKind::Sparked;
    }
    let Ok((nodes, model)) = models.single() else { return };
    let Some((_, point)) = nodes.0.get("spark_point") else { return };
    let from = *model * point.translation;
    let out = trial.geo.anchor(BOX).forward.as_vec3();
    let side = Vec3::Y.cross(out);
    let (heat, t) = (state.heat as f32, time.elapsed_secs());

    shown.burst += time.delta_secs();
    if reminder {
        shown.second = Some(SECOND_POP_S);
    }
    let second = shown.second.is_some_and(|s| s <= 0.0);
    shown.second = shown.second.filter(|_| !second).map(|s| s - time.delta_secs());
    if struck || reminder || second || (state.condition < 1.0 && heat >= HOT && shown.burst >= HOT_BURST_S) {
        shown.burst = 0.0;
        shown.bursts += 1;
    }
    let age = shown.burst;
    let roll = |i: usize, k: u64| crate::effects::noise((shown.bursts * SPARKS + i) as u64 * 31 + k) as f32;
    for (s, mut tr, mut vis) in &mut sparks {
        let life = SPARK_S * (0.5 + 0.5 * roll(s.0, 1));
        if age >= life {
            vis.set_if_neq(Visibility::Hidden);
            continue;
        }
        vis.set_if_neq(Visibility::Inherited);
        let v = out * (0.8 + 1.6 * roll(s.0, 2)) + side * (2.4 * roll(s.0, 3) - 1.2) + Vec3::Y * (0.6 + 1.8 * roll(s.0, 4));
        tr.translation = from + v * age - Vec3::Y * 4.9 * age * age;
        tr.scale = Vec3::splat(crate::effects::SPARK_SIZE * (1.0 - age / life));
    }
    if let Ok((mut l, mut tr)) = light.single_mut() {
        l.intensity = if age < 0.25 { 20_000.0 * (1.0 - age / 0.25) } else { 0.0 };
        tr.translation = from + out * 0.3;
    }

    // Once it burns the fire's own puffs take over.
    let smoking = heat >= HOT && !fire.is_some_and(|f| f.burning());
    for (w, mut tr, mut vis) in &mut wisps {
        if !smoking {
            vis.set_if_neq(Visibility::Hidden);
            continue;
        }
        vis.set_if_neq(Visibility::Inherited);
        let f = (t / WISP_S + w.0 as f32 / WISPS as f32).fract();
        tr.translation = from + Vec3::Y * 1.5 * f + out * 0.25 * f + side * 0.10 * (t * 1.3 + w.0 as f32).sin() * f;
        tr.scale = Vec3::splat((0.05 + 0.13 * f + 0.06 * heat) * puff_size(f));
    }
}

/// The hold light nearest to the box stutters with the reminder. After the mains have set it.
fn flicker(time: Res<Time>, trial: Res<StarterShip>, mut events: MessageReader<BoxChanged>, mut left: Local<f32>, mut lights: Query<(&Transform, &mut PointLight), With<CabinLight>>) {
    if events.read().any(|e| e.event == BoxEventKind::Sparked) {
        *left = FLICKER_S;
    }
    if *left <= 0.0 {
        return;
    }
    *left -= time.delta_secs();
    let a = trial.geo.anchor(BOX);
    let (at, out) = (a.at.as_vec3(), a.forward.as_vec3());
    // On the box's side of the bulkhead: the service room's light is as near, but behind the wall.
    let near = lights.iter_mut().filter(|(t, _)| (t.translation - at).dot(out) > 0.0).min_by(|a, b| a.0.translation.distance(at).total_cmp(&b.0.translation.distance(at)));
    let Some((_, mut light)) = near else { return };
    // Out with the first pop, then stuttering back.
    let age = FLICKER_S - *left;
    if age < 0.18 || crate::effects::noise((age / 0.06) as u64 * 7 + 3) < 0.5 {
        light.intensity *= 0.12;
    }
}
