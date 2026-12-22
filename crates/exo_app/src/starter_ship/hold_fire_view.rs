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
const PUFFS: usize = 28;
/// A puff rises this far (m) in this time (s).
const PUFF_RISE: f32 = 4.2;
const PUFF_S: f32 = 4.5;
const LIGHT: f32 = 60_000.0;
const SMOKE: Vec3 = Vec3::new(0.10, 0.09, 0.085);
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
    app.add_systems(PostStartup, setup);
    app.add_systems(Update, (flames, puffs, sight).run_if(resource_exists::<HoldBlaze>).in_set(Frame::World));
}

fn setup(mut commands: Commands, trial: Res<StarterShip>, mut meshes: ResMut<Assets<Mesh>>, mut materials: ResMut<Assets<StandardMaterial>>) {
    let Some(ship) = trial.ship else { return };
    let mut flame = |c: Color, glow: LinearRgba| materials.add(StandardMaterial { base_color: c, emissive: glow, alpha_mode: AlphaMode::Blend, unlit: true, ..default() });
    let look = Look {
        cone: meshes.add(Cone::new(0.5, 1.0)),
        ball: meshes.add(Sphere::new(0.5)),
        outer: flame(Color::srgba(1.0, 0.36, 0.06, 0.65), LinearRgba::rgb(3.0, 0.8, 0.12)),
        inner: flame(Color::srgba(1.0, 0.82, 0.30, 0.9), LinearRgba::rgb(5.0, 3.0, 0.7)),
    };
    commands.entity(ship).with_children(|c| {
        c.spawn((FireLight, PointLight { color: Color::srgb(1.0, 0.62, 0.28), intensity: 0.0, range: 9.0, shadow_maps_enabled: false, ..default() }, Transform::default()));
        for i in 0..PUFFS {
            let mat = materials.add(StandardMaterial { base_color: Color::srgba(0.16, 0.15, 0.145, 0.0), alpha_mode: AlphaMode::Blend, perceptual_roughness: 1.0, ..default() });
            c.spawn((Puff(i), Mesh3d(look.ball.clone()), MeshMaterial3d(mat), Transform::default(), Visibility::Hidden));
        }
    });
    commands.insert_resource(look);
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

fn puffs(time: Res<Time>, fire: Res<HoldBlaze>, mut materials: ResMut<Assets<StandardMaterial>>, mut puffs: Query<(&Puff, &MeshMaterial3d<StandardMaterial>, &mut Transform, &mut Visibility)>) {
    let n = fire.flames.len();
    // A small flame smokes a little, not at once with all puffs.
    let shown = ((fire.total() * 7.0).ceil() as usize).min(PUFFS);
    for (p, mat, mut tr, mut vis) in &mut puffs {
        if n == 0 || p.0 >= shown {
            vis.set_if_neq(Visibility::Hidden);
            continue;
        }
        vis.set_if_neq(Visibility::Inherited);
        let f = (time.elapsed_secs() / PUFF_S + p.0 as f32 * 0.618).fract();
        let (a, b) = (spot(p.0 + 900) - 0.5, spot(p.0 + 1300) - 0.5);
        let foot = fire.flames[p.0 % n].0.as_vec3();
        tr.translation = foot + Vec3::new(a * (0.5 + 1.2 * f), 0.8 + PUFF_RISE * f, b * (0.5 + 1.2 * f));
        tr.scale = Vec3::splat(0.35 + 1.1 * f);
        if let Some(mut m) = materials.get_mut(&mat.0) {
            m.base_color.set_alpha(0.5 * (f * 6.0).min(1.0) * (1.0 - f));
        }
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
