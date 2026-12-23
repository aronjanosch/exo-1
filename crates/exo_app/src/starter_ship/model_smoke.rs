//! Smoke on the ship model over the terrain table (#399, #395; window runs): where the junction box sits in
//! the ship, there the model smokes. It shows that something is wrong and where, never why.
use super::hold_fire::HoldBlaze;
use super::junction_box::{BoxPass, JunctionBox};
use super::terrain_table::ModelPose;
use bevy::light::NotShadowCaster;
use bevy::prelude::*;

/// The junction box in the hold as the cockpit shows it, the same on host and guest.
#[derive(Resource, Clone, Copy, Debug, PartialEq)]
pub struct BoxSeen {
    /// The engine switch on the box. Off, a weak rest still reaches the engines, steadily.
    pub engines_on: bool,
    /// Share of the engines' power that gets through, 0..1.
    pub passes: f32,
    /// 0 cool .. 1 burning.
    pub heat: f32,
    /// Flames in the hold now.
    pub burning: bool,
    /// The hold's smoke, 0..1: it outlasts the flames.
    pub smoke: f32,
}

impl Default for BoxSeen {
    fn default() -> Self {
        BoxSeen { engines_on: true, passes: 1.0, heat: 0.0, burning: false, smoke: 0.0 }
    }
}

/// `junction_box_1` of `geometry.json` on the model, just under its roof (model frame: x starboard, y up,
/// z aft), from the hull's length and width against the model's.
const AT: Vec3 = Vec3::new(-0.043, 0.092, 0.029);
const PUFFS: usize = 7;
/// Seconds a puff lives and how high it gets (m).
const LIFE_S: f32 = 1.7;
const CLIMB: f32 = 0.115;
/// Smoke from this heat on, the box's own last warning.
const SMOKES_FROM: f32 = 0.5;

#[derive(Component)]
pub(super) struct Puff(usize);
#[derive(Component)]
pub(super) struct Ember;
#[derive(Resource)]
struct SmokePaint(Handle<StandardMaterial>);

pub fn window_plugin(app: &mut App) {
    app.init_resource::<BoxSeen>();
    app.add_systems(PostStartup, spawn.after(super::terrain_table::spawn_parts));
    app.add_systems(Update, look.in_set(crate::phases::Frame::World).before(super::helm_power::follow));
    app.add_systems(Update, rise.in_set(crate::phases::Frame::World).after(super::terrain_table::draw_parts));
}

/// Written only when the ship's own state moves, so a scenario can set a picture of its own.
fn look(junction: Option<Res<JunctionBox>>, pass: Option<Res<BoxPass>>, fire: Option<Res<HoldBlaze>>, mut seen: ResMut<BoxSeen>, mut last: Local<BoxSeen>) {
    let mut now = BoxSeen::default();
    if let (Some(j), Some(p)) = (junction, pass) {
        (now.engines_on, now.passes, now.heat) = (j.engines_on, p.0 as f32, j.heat as f32);
    }
    if let Some(f) = fire {
        (now.burning, now.smoke) = (f.burning(), f.smoke);
    }
    if *last != now {
        *last = now;
        *seen = now;
    }
}

fn spawn(mut commands: Commands, parents: Query<Entity, With<super::terrain_table::Instruments>>, mut meshes: ResMut<Assets<Mesh>>, mut mats: ResMut<Assets<StandardMaterial>>) {
    let Ok(parent) = parents.single() else { return };
    let ball = meshes.add(Sphere::new(1.0).mesh().ico(1).expect("one subdivision fits"));
    let smoke = mats.add(StandardMaterial { perceptual_roughness: 1.0, reflectance: 0.0, ..default() });
    let ember = mats.add(StandardMaterial { base_color: Color::srgb(1.0, 0.45, 0.05), emissive: LinearRgba::rgb(6.0, 1.6, 0.1), ..default() });
    commands.insert_resource(SmokePaint(smoke.clone()));
    commands.entity(parent).with_children(|c| {
        for i in 0..PUFFS {
            c.spawn((Puff(i), Mesh3d(ball.clone()), MeshMaterial3d(smoke.clone()), Transform::default(), Visibility::Hidden, NotShadowCaster, Name::new("model smoke")));
        }
        c.spawn((Ember, Mesh3d(ball), MeshMaterial3d(ember), Transform::default(), Visibility::Hidden, NotShadowCaster, Name::new("model ember")));
    });
}

/// How thick the smoke is, 0..1.
fn thickness(b: &BoxSeen) -> f32 {
    if b.burning {
        1.0
    } else {
        let hot = ((b.heat - SMOKES_FROM) / (1.0 - SMOKES_FROM)).clamp(0.0, 1.0) * 0.45 + if b.heat >= SMOKES_FROM { 0.2 } else { 0.0 };
        hot.max(0.7 * b.smoke)
    }
}

#[allow(clippy::type_complexity)]
fn rise(
    time: Res<Time>,
    seen: Res<BoxSeen>,
    pose: Res<ModelPose>,
    paint: Option<Res<SmokePaint>>,
    mut puffs: Query<(&Puff, &mut Transform, &mut Visibility), Without<Ember>>,
    mut embers: Query<(&mut Transform, &mut Visibility), With<Ember>>,
    mut mats: ResMut<Assets<StandardMaterial>>,
    mut shown: Local<f32>,
) {
    let (now, dt) = (time.elapsed_secs(), time.delta_secs());
    let want = thickness(&seen);
    let was = *shown;
    *shown += (want - *shown) * (1.0 - (-dt / 0.5).exp());
    if want == 0.0 && *shown < 0.02 {
        *shown = 0.0;
    }
    let thick = *shown;
    if let Some(p) = paint.filter(|_| (thick - was).abs() > 1e-4)
        && let Some(mut m) = mats.get_mut(&p.0)
    {
        // Thin smoke is pale, a fire's is nearly black.
        let g = 0.62 - 0.52 * thick;
        m.base_color = Color::srgb(g, g, g * 1.02);
    }
    let from = pose.0.transform_point(AT);
    for (Puff(i), mut t, mut v) in &mut puffs {
        v.set_if_neq(if thick > 0.0 { Visibility::Inherited } else { Visibility::Hidden });
        if thick <= 0.0 {
            continue;
        }
        let n = *i as f32;
        let age = (now / LIFE_S + n / PUFFS as f32).fract();
        let sway = Vec3::new((now * 1.3 + n * 2.1).sin(), 0.0, (now * 1.1 + n * 1.7).cos()) * 0.010 * age;
        *t = Transform::from_translation(from + (Vec3::Y * CLIMB * age + sway) * pose.0.scale)
            .with_scale(pose.0.scale * Vec3::splat((0.014 + 0.013 * thick) * age.sqrt() * (1.0 - age.powi(4)) + 1e-4))
            .with_rotation(Quat::from_rotation_y(n * 1.9 + age));
    }
    for (mut t, mut v) in &mut embers {
        v.set_if_neq(if seen.burning { Visibility::Inherited } else { Visibility::Hidden });
        let flicker = 0.019 + 0.006 * (now * 17.0).sin() * (now * 7.7).cos();
        *t = Transform::from_translation(from).with_scale(pose.0.scale * flicker);
    }
}
