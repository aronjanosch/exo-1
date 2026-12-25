//! What the fire in the hold looks like (#395, window runs): tongues of flame on every burning
//! square, puffs that rise from them, and smoke that takes the sight of whoever stands in the hold.
//! All of it hangs on the ship, so it flies along.
use super::hold_fire::HoldBlaze;
use super::StarterShip;
use crate::phases::Frame;
use crate::view::MainCamera;
use bevy::pbr::{DistanceFog, FogFalloff};
use bevy::prelude::*;

/// Tongues per burning square.
const TONGUES: usize = 4;
/// Height of a full flame (m).
const FLAME_H: f32 = 1.7;
const PUFFS: usize = 36;
/// A puff rises this far (m) in this time (s).
const PUFF_RISE: f32 = 4.2;
const PUFF_S: f32 = 4.5;
const LIGHT: f32 = 60_000.0;
const SMOKE: Vec3 = Vec3::new(0.10, 0.09, 0.085);
/// The extinguisher's lamp: over its anchor (m), clear of the bottle.
const LAMP_UP: f32 = 1.95;
/// Puffs nearer to the eye than this (m) are gone, and whole from the second on: close up a solid
/// lump looks like a rock.
const PUFF_NEAR: (f32, f32) = (1.2, 4.0);
/// Over this distance (m) the sight clears at the hold's edge.
const EDGE_M: f32 = 0.6;

#[derive(Resource)]
struct Look {
    cone: Handle<Mesh>,
    ball: Handle<Mesh>,
    outer: Handle<StandardMaterial>,
    inner: Handle<StandardMaterial>,
}

/// Square `cell` of the list, tongue `n`; the inner one is brighter and smaller.
#[derive(Component)]
struct Tongue {
    cell: usize,
    n: usize,
    inner: bool,
}

#[derive(Component)]
struct Puff(usize);

#[derive(Component)]
struct FireLight;

pub fn window_plugin(app: &mut App) {
    app.add_systems(PostStartup, (setup, extinguisher_lamp));
    app.add_systems(Update, (flames, puffs, sight).run_if(resource_exists::<HoldBlaze>).in_set(Frame::World));
}

fn setup(mut commands: Commands, trial: Res<StarterShip>, mut meshes: ResMut<Assets<Mesh>>, mut materials: ResMut<Assets<StandardMaterial>>) {
    let Some(ship) = trial.ship else { return };
    // Brighter than white paper, and no smoke dims them: they are what one steers by.
    let mut flame = |c: LinearRgba| materials.add(StandardMaterial { base_color: c.into(), alpha_mode: AlphaMode::Blend, unlit: true, fog_enabled: false, ..default() });
    let look = Look {
        cone: meshes.add(Cone::new(0.5, 1.0)),
        ball: meshes.add(puff_mesh()),
        outer: flame(LinearRgba::new(2.2, 0.36, 0.03, 0.72)),
        inner: flame(LinearRgba::new(3.2, 1.7, 0.25, 0.95)),
    };
    commands.entity(ship).with_children(|c| {
        c.spawn((FireLight, PointLight { color: Color::srgb(1.0, 0.62, 0.28), intensity: 0.0, range: 9.0, shadow_maps_enabled: false, ..default() }, Transform::default()));
        let mat = materials.add(puff_material());
        for i in 0..PUFFS {
            c.spawn((Puff(i), Mesh3d(look.ball.clone()), MeshMaterial3d(mat.clone()), Transform::default(), Visibility::Hidden));
        }
    });
    commands.insert_resource(look);
}

/// A green sign over the extinguisher that points down at it. Its battery is its own: it burns
/// with the mains off, and the smoke does not dim it, so the crew can go for the light.
fn extinguisher_lamp(mut commands: Commands, trial: Res<StarterShip>, mut meshes: ResMut<Assets<Mesh>>, mut materials: ResMut<Assets<StandardMaterial>>) {
    let Some(ship) = trial.ship else { return };
    let a = trial.geo.anchor("extinguisher");
    let out = a.forward.as_vec3();
    let glow = materials.add(StandardMaterial { base_color: LinearRgba::rgb(0.10, 3.2, 0.55).into(), unlit: true, fog_enabled: false, ..default() });
    let case = materials.add(StandardMaterial { base_color: Color::srgb(0.13, 0.14, 0.15), perceptual_roughness: 0.8, ..default() });
    let at = Transform::from_translation(a.at.as_vec3() + Vec3::Y * LAMP_UP).with_rotation(Quat::from_rotation_y(out.x.atan2(out.z)));
    commands.entity(ship).with_children(|c| {
        c.spawn((at, Visibility::default(), Name::new("extinguisher_lamp"))).with_children(|c| {
            c.spawn((Mesh3d(meshes.add(Cuboid::new(0.34, 0.16, 0.06))), MeshMaterial3d(case), Transform::from_xyz(0.0, 0.0, 0.03)));
            c.spawn((Mesh3d(meshes.add(Cuboid::new(0.28, 0.10, 0.05))), MeshMaterial3d(glow.clone()), Transform::from_xyz(0.0, 0.0, 0.055)));
            let arrow = Transform::from_xyz(0.0, -0.17, 0.05).with_rotation(Quat::from_rotation_x(std::f32::consts::PI));
            c.spawn((Mesh3d(meshes.add(Cone::new(0.09, 0.14))), MeshMaterial3d(glow), arrow));
            c.spawn((PointLight { color: Color::srgb(0.35, 1.0, 0.55), intensity: 9_000.0, range: 3.5, shadow_maps_enabled: false, ..default() }, Transform::from_xyz(0.0, -0.25, 0.45)));
        });
    });
}

/// A small cloud of solid balls with flat faces, as everything aboard: see-through balls look like
/// soap bubbles, and one ball alone like a rock.
pub(super) fn puff_mesh() -> Mesh {
    let ball = |size: f32, x: f32, y: f32, z: f32| {
        let m = Sphere::new(0.5 * size).mesh().ico(1).expect("20 faces, once divided");
        m.with_duplicated_vertices().with_computed_flat_normals().translated_by(Vec3::new(x, y, z))
    };
    let mut cloud = ball(0.75, 0.0, 0.08, 0.0);
    for (size, x, y, z) in [(0.55, 0.34, -0.04, 0.08), (0.50, -0.33, -0.06, 0.12), (0.46, 0.04, -0.02, -0.33), (0.42, -0.12, 0.32, -0.08)] {
        cloud.merge(&ball(size, x, y, z)).expect("the same kind of mesh");
    }
    cloud
}

/// Light grey with a glow of its own, so that the unlit side is no black stone.
pub(super) fn puff_material() -> StandardMaterial {
    StandardMaterial { base_color: Color::srgb(0.46, 0.44, 0.42), emissive: LinearRgba::rgb(0.075, 0.068, 0.062), perceptual_roughness: 1.0, reflectance: 0.0, ..default() }
}

/// Share of its size a puff this far (m) from the eye is drawn at.
fn near(d: f32) -> f32 {
    ((d - PUFF_NEAR.0) / (PUFF_NEAR.1 - PUFF_NEAR.0)).clamp(0.0, 1.0)
}

/// Grows out of the flame and shrinks away, 0..1 over its life `f`.
pub(super) fn puff_size(f: f32) -> f32 {
    (f * 5.0).min(1.0) * ((1.0 - f) * 1.8).min(1.0)
}

/// 0..1, always the same for `i`.
fn spot(i: usize) -> f32 {
    crate::effects::noise(i as u64 * 7919 + 13) as f32
}

fn flames(
    mut commands: Commands,
    time: Res<Time>,
    trial: Res<StarterShip>,
    look: Option<Res<Look>>,
    fire: Res<HoldBlaze>,
    mut tongues: Query<(&Tongue, &mut Transform, &mut Visibility), Without<FireLight>>,
    mut light: Query<(&mut PointLight, &mut Transform), With<FireLight>>,
    mut made: Local<usize>,
) {
    let (Some(look), Some(ship)) = (look, trial.ship) else { return };
    while *made < fire.flames.len() {
        let cell = *made;
        commands.entity(ship).with_children(|c| {
            for n in 0..TONGUES {
                for inner in [false, true] {
                    let mat = if inner { &look.inner } else { &look.outer };
                    c.spawn((Tongue { cell, n, inner }, Mesh3d(look.cone.clone()), MeshMaterial3d(mat.clone()), Transform::default(), Visibility::Hidden));
                }
            }
        });
        *made += 1;
    }
    let t = time.elapsed_secs();
    for (g, mut tr, mut vis) in &mut tongues {
        let Some(&(at, h)) = fire.flames.get(g.cell) else {
            vis.set_if_neq(Visibility::Hidden);
            continue;
        };
        vis.set_if_neq(Visibility::Inherited);
        // By place, not by number in the list: a square that goes out must not move its neighbours.
        let id = (at.x * 31.0 + at.z * 17.0).abs() as usize * TONGUES + g.n;
        let (a, b) = (spot(id), spot(id + 500));
        let lick = 0.8 + 0.2 * (t * (7.0 + 4.0 * a) + 6.0 * b).sin();
        let sway = Vec2::new((t * 2.3 + 6.0 * a).sin(), (t * 1.9 + 6.0 * b).cos()) * 0.10;
        let k = if g.inner { 0.55 } else { 1.0 };
        let tall = FLAME_H * (0.3 + 0.7 * h) * (0.55 + 0.45 * a) * lick * k;
        let wide = (0.35 + 0.35 * h) * (0.8 + 0.4 * b) * k;
        let foot = at.as_vec3() + Vec3::new((a - 0.5) * 0.8, 0.0, (b - 0.5) * 0.8);
        let rot = Quat::from_rotation_z(sway.x) * Quat::from_rotation_x(sway.y);
        *tr = Transform { translation: foot + rot * Vec3::Y * tall * 0.5, rotation: rot, scale: Vec3::new(wide, tall, wide) };
    }
    let Ok((mut l, mut tr)) = light.single_mut() else { return };
    let total = fire.total();
    l.intensity = LIGHT * total.min(4.0) * crate::effects::flame_flicker((t * 12.0) as u64);
    if total > 0.0 {
        tr.translation = fire.flames.iter().map(|(p, h)| p.as_vec3() * *h).sum::<Vec3>() / total + Vec3::Y * 0.9;
    }
}

fn puffs(time: Res<Time>, trial: Res<StarterShip>, fire: Res<HoldBlaze>, places: Query<&GlobalTransform>, cam: Query<&GlobalTransform, With<MainCamera>>, mut puffs: Query<(&Puff, &mut Transform, &mut Visibility)>) {
    // Both of the last frame, as in `sight`.
    let eye = trial.ship.and_then(|e| places.get(e).ok()).zip(cam.single().ok()).map(|(s, c)| s.affine().inverse().transform_point3(c.translation()));
    let n = fire.flames.len();
    // A small flame smokes a little, not at once with all puffs; in thick smoke the haze is enough.
    let clear = 1.0 - 0.75 * fire.smoke;
    let shown = ((fire.total() * 7.0).min(PUFFS as f32) * clear).ceil() as usize;
    for (p, mut tr, mut vis) in &mut puffs {
        if n == 0 || p.0 >= shown {
            vis.set_if_neq(Visibility::Hidden);
            continue;
        }
        vis.set_if_neq(Visibility::Inherited);
        let f = (time.elapsed_secs() / PUFF_S + p.0 as f32 * 0.618).fract();
        let (a, b) = (spot(p.0 + 900) - 0.5, spot(p.0 + 1300) - 0.5);
        let foot = fire.flames[p.0 % n].0.as_vec3();
        tr.translation = foot + Vec3::new(a * (0.5 + 1.2 * f), 0.8 + PUFF_RISE * f, b * (0.5 + 1.2 * f));
        tr.rotation = Quat::from_rotation_y(6.0 * a + f);
        tr.scale = Vec3::splat((0.22 + 0.20 * spot(p.0 + 1700) + 0.45 * f) * puff_size(f) * eye.map_or(1.0, |e| near(e.distance(tr.translation)))) * Vec3::new(1.0, 0.8, 1.0);
    }
}

/// The hold's smoke before the eye, on top of the weather's haze that `view::update_camera` sets
/// each frame. The poses are both of the last frame.
fn sight(time: Res<Time>, trial: Res<StarterShip>, tuning: Res<crate::tuning::Tuning>, fire: Res<HoldBlaze>, ships: Query<&GlobalTransform>, mut cam: Query<(&GlobalTransform, &mut DistanceFog), With<MainCamera>>, mut smoke: Local<f32>) {
    *smoke += (fire.smoke - *smoke) * (1.0 - (-time.delta_secs() / 0.4).exp());
    let (Some(ship), Ok((eye, mut fog))) = (trial.ship.and_then(|e| ships.get(e).ok()), cam.single_mut()) else { return };
    let Some(hold) = trial.geo.volumes.iter().find(|v| v.name == "cargo_bay") else { return };
    let p = ship.affine().inverse().transform_point3(eye.translation());
    let inside = (p - hold.min.as_vec3()).min(hold.max.as_vec3() - p).min_element();
    let share = *smoke * (inside / EDGE_M).clamp(0.0, 1.0);
    if share < 0.004 {
        return;
    }
    let was = if let FogFalloff::Exponential { density } = fog.falloff { density } else { 0.0 };
    fog.falloff = FogFalloff::Exponential { density: was + tuning.hold_fire.smoke_density as f32 * share };
    let from = fog.color.to_linear().to_vec3();
    let c = from.lerp(SMOKE, (share * 8.0).min(1.0));
    fog.color = Color::linear_rgb(c.x, c.y, c.z);
}
