//! The receiver stands on the starboard bridge deck, clear of the helm and the hatch.
use super::{StarterShip, discovery_bridge::SCOPE};
use crate::displays::{Aboard, Bare, DisplayPanel};
use crate::Layer;
use avian3d::prelude::{Collider, CollisionLayers};
use bevy::math::{DQuat, DVec2, DVec3};
use bevy::prelude::*;

const FOOT: DVec3 = DVec3::new(2.36, 4.10, -11.80);
const SCREEN: DVec3 = DVec3::new(0., 1.35, -0.14);
const TILT: f64 = -0.52;

pub fn plugin(app: &mut App) {
    app.add_systems(PostStartup, mount);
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
