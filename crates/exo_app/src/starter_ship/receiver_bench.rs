//! The receiver stands on the starboard bridge deck, clear of the helm and the hatch.
use super::{StarterShip, discovery_bridge::SCOPE};
use crate::displays::{Aboard, Bare, DisplayPanel};
use crate::Layer;
use crate::discovery::Sensors;
use avian3d::prelude::{Collider, CollisionLayers};
use bevy::math::{DQuat, DVec2, DVec3};
use bevy::prelude::*;

const FOOT: DVec3 = DVec3::new(2.36, 4.10, -11.80);
const SCREEN: DVec3 = DVec3::new(0., 1.35, -0.14);
const TILT: f64 = -0.52;

pub fn plugin(app: &mut App) {
    app.add_systems(PostStartup, mount);
    app.add_systems(PostStartup, build.run_if(resource_exists::<Assets<StandardMaterial>>));
    app.add_systems(Update, readouts.run_if(resource_exists::<Assets<StandardMaterial>>));
}

fn mount(mut commands: Commands, trial: Res<StarterShip>) {
    let Some(ship) = trial.ship else { return };
    let centre = FOOT + SCREEN;
    let rot = DQuat::from_rotation_x(TILT);
    let panel = DisplayPanel {
        id: SCOPE,
        name: "Science / receiver".into(),
        size_m: DVec2::new(1., 0.625),
        centre,
        rot,
    };
    commands.spawn((panel, Bare, Aboard::new(ship, centre, rot), Visibility::default(), ChildOf(ship)));
    for (name, at, size, turn) in [
        ("receiver foot", DVec3::new(0., 0.48, 0.), Vec3::new(1.15, 0.96, 0.60), DQuat::IDENTITY),
        ("receiver desk", DVec3::new(0., 0.98, 0.), Vec3::new(1.84, 0.14, 0.86), DQuat::IDENTITY),
        ("receiver housing", SCREEN - rot * DVec3::Z * 0.075, Vec3::new(1.13, 0.70, 0.15), rot),
    ] {
        commands.spawn((
            Name::new(name),
            ChildOf(ship),
            Transform::from_translation((FOOT + at).as_vec3()).with_rotation(turn.as_quat()),
            Collider::cuboid(size.x, size.y, size.z),
            CollisionLayers::new(Layer::Ship, [Layer::World, Layer::Ship, Layer::Crate]),
        ));
    }
}

// The case, feet, drum graduations and fasteners never move relative to one
// another. Bake them into one vertex-coloured mesh at startup.
fn case_mesh() -> Mesh {
    let ink = [0.016, 0.028, 0.038, 1.];
    let steel = [0.115, 0.162, 0.195, 1.];
    let enamel = [0.82, 0.70, 0.51, 1.];
    let sea = [0.012, 0.265, 0.24, 1.];
    let brass = [0.88, 0.39, 0.045, 1.];
    let mut shell: Option<Mesh> = None;
    let mut add = |mut mesh: Mesh, pos: Vec3, rot: Quat, colour: [f32; 4]| {
        mesh.insert_attribute(Mesh::ATTRIBUTE_COLOR, vec![colour; mesh.count_vertices()]);
        let part = mesh.transformed_by(Transform::from_translation(pos).with_rotation(rot));
        if let Some(base) = &mut shell {
            base.merge(&part).expect("indexed triangles");
        } else {
            shell = Some(part);
        }
    };
    let block = |x, y, z| Mesh::from(Cuboid::new(x, y, z));
    let flat = Quat::IDENTITY;
    let tilt = Quat::from_rotation_x(TILT as f32);
    let face = SCREEN.as_vec3();
    add(block(1.12, 0.067, 0.60), Vec3::new(0., 0.034, 0.), flat, ink);
    add(block(0.98, 0.84, 0.49), Vec3::new(0., 0.48, -0.035), flat, steel);
    add(block(0.86, 0.63, 0.035), Vec3::new(0., 0.45, 0.22), flat, ink);
    add(block(0.82, 0.59, 0.028), Vec3::new(0., 0.45, 0.24), flat, sea);
    for i in 0..8 {
        add(block(0.31, 0.014, 0.022), Vec3::new(0.17, 0.27 + i as f32 * 0.037, 0.256), flat, ink);
    }
    // Layered work surface with a projecting ivory lip and inset continuous meter strip.
    add(block(1.72, 0.096, 0.76), Vec3::new(0., 0.91, 0.), flat, ink);
    add(block(1.84, 0.094, 0.86), Vec3::new(0., 0.977, 0.), flat, enamel);
    add(block(1.816, 0.026, 0.838), Vec3::new(0., 1.037, 0.), flat, enamel);
    add(block(1.05, 0.018, 0.29), Vec3::new(0., 1.056, 0.248), flat, ink);
    for i in 0..6 {
        let x = -0.41 + i as f32 * 0.164;
        add(block(0.145, 0.006, 0.25), Vec3::new(x, 1.067, 0.247), flat, steel);
        add(block(0.135, 0.006, 0.237), Vec3::new(x, 1.071, 0.247), flat, ink);
    }
    for (offset, w, h, depth, paint) in [
        (0.097, 1.10, 0.695, 0.121, sea),
        (0.041, 1.135, 0.714, 0.053, steel),
        (0.017, 1.093, 0.686, 0.028, ink),
    ] {
        add(block(w, h, depth), face - tilt * Vec3::Z * offset, tilt, paint);
    }
    for side in [-1., 1.] {
        let x = side * 0.717;
        let accent = if side < 0. { brass } else { sea };
        add(block(0.105, 0.13, 0.59), Vec3::new(x, 0.837, -0.033), flat, steel);
        add(block(0.088, 0.024, 0.53), Vec3::new(x, 0.762, -0.034), flat, accent);
        add(block(0.296, 0.038, 0.718), Vec3::new(x, 1.059, 0.), flat, ink);
        for i in 0..5 {
            add(block(0.18, 0.014, 0.015), Vec3::new(x, 1.08, -0.29 + i as f32 * 0.045), flat, steel);
        }
        // The two rotating index drums show receive quality and pulse charge.
        let axle = Vec3::new(x, 1.08, 0.144);
        for (radius, height, y, paint) in [(0.104, 0.024, 0.012, steel), (0.087, 0.067, 0.046, accent), (0.077, 0.009, 0.083, ink)] {
            add(Mesh::from(Cylinder::new(radius, height)), axle + Vec3::Y * y, flat, paint);
        }
        for i in -5..=5 {
            let turn = Quat::from_rotation_y(i as f32 * 0.39);
            add(block(0.006, 0.007, if i % 5 == 0 { 0.027 } else { 0.014 }), axle - turn * Vec3::Z * 0.124, turn, enamel);
        }
        for y in [-0.328, 0.328] {
            add(Mesh::from(Cylinder::new(0.009, 0.006)), face + tilt * Vec3::new(side * 0.53, y, -0.003),
                tilt * Quat::from_rotation_x(std::f32::consts::FRAC_PI_2), enamel);
        }
    }
    shell.unwrap()
}

#[derive(Component)]
enum Instrument {
    Quality,
    Charge,
    Trace(u32),
}

fn build(mut commands: Commands, trial: Res<StarterShip>, mut meshes: ResMut<Assets<Mesh>>, mut materials: ResMut<Assets<StandardMaterial>>) {
    let Some(ship) = trial.ship else { return };
    let frame = meshes.add(case_mesh());
    let finish = materials.add(StandardMaterial { perceptual_roughness: 0.48, metallic: 0.16, ..default() });
    let mut lamp = |colour| materials.add(StandardMaterial { base_color: colour, emissive: LinearRgba::from(colour) * 2., ..default() });
    let amber = lamp(Color::srgb(1., 0.58, 0.06));
    let mint = lamp(Color::srgb(0.13, 1., 0.79));
    let bar = meshes.add(Cuboid::new(0.018, 0.008, 0.215));
    let pointer = meshes.add(Cuboid::new(0.012, 0.007, 0.069));
    commands.spawn((Name::new("Science receiver"), Mesh3d(frame), MeshMaterial3d(finish), ChildOf(ship),
        Transform::from_translation(FOOT.as_vec3()))).with_children(|bench| {
        for (side, gauge, colour) in [(-1., Instrument::Quality, &amber), (1., Instrument::Charge, &mint)] {
            bench.spawn((gauge, Mesh3d(pointer.clone()), MeshMaterial3d(colour.clone()), Transform::from_xyz(side * 0.717, 1.171, 0.144)));
        }
        for i in 0..6 {
            let x = -0.41 + i as f32 * 0.164;
            for j in -2..=2 {
                let colour = if i < 3 { &amber } else { &mint };
                let at = Transform::from_xyz(x + j as f32 * 0.025, 1.08, 0.247);
                bench.spawn((Instrument::Trace(i + 1), Mesh3d(bar.clone()), MeshMaterial3d(colour.clone()), at));
            }
        }
    });
}

fn readouts(sensors: Res<Sensors>, mut instruments: Query<(&Instrument, &mut Transform)>) {
    let quality = |id| sensors.returns.get(&id).filter(|c| !c.stale && sensors.blank_s <= 0.)
        .map_or(0., |c| (1. / (1. + c.uncertainty_m / 350.)) as f32);
    let best = (1..=6).map(quality).fold(0., f32::max);
    for (instrument, mut pose) in &mut instruments {
        let fraction = match *instrument {
            Instrument::Quality => best,
            Instrument::Charge => 1. - (sensors.cooldown_s as f32 / 10.).clamp(0., 1.),
            Instrument::Trace(id) => {
                let centre = -0.41 + (id - 1) as f32 * 0.164;
                let distance = (pose.translation.x - centre).abs();
                let height = 0.04 + quality(id) * (0.94 - distance * 14.);
                if pose.scale.z != height { pose.scale.z = height; }
                continue;
            }
        };
        let turn = Quat::from_rotation_y((0.5 - fraction) * 3.9);
        if pose.rotation != turn {
            let x = if matches!(instrument, Instrument::Quality) { -0.717 } else { 0.717 };
            pose.rotation = turn;
            pose.translation = Vec3::new(x, 1.171, 0.144) - turn * Vec3::Z * 0.036;
        }
    }
}
