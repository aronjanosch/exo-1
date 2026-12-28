//! Port command station, in the playable hull's body frame.
use super::StarterShip;
use crate::{Layer, discovery::Sensors};
use avian3d::prelude::{Collider, CollisionLayers};
use bevy::prelude::*;
use bevy::world_serialization::WorldAssetRoot;
use bevy::math::{DQuat, DVec2, DVec3};

pub const CHAIR: DVec3 = DVec3::new(-1.85, 4.1, -9.75);
pub const EYE: DVec3 = DVec3::new(-1.85, 5.88, -9.83);
pub const EXIT: DVec3 = DVec3::new(-0.8, 4.1, -9.63);

/// Face centre, outward frame and active area for chart, port, starboard and status.
pub fn mounts() -> [(DVec3, DQuat, DVec2); 4] {
    [
        (0., 1.34, -0.96, 0., -0.44, 0.88, 0.55),
        (-0.68, 1.4, -0.76, 0.64, -0.38, 0.46, 0.345),
        (0.68, 1.4, -0.76, -0.64, -0.38, 0.46, 0.345),
        (0., 1.69, -1.06, 0., -0.12, 0.79, 0.105),
    ]
    .map(|(x, y, z, yaw, pitch, w, h)| {
        (
            CHAIR + DVec3::new(x, y, z),
            DQuat::from_rotation_y(yaw) * DQuat::from_rotation_x(pitch),
            DVec2::new(w, h),
        )
    })
}

pub(super) fn plugin(app: &mut App) {
    app.add_systems(Startup, colliders.after(super::spawn).run_if(resource_exists::<Sensors>));
}

pub(super) fn window_plugin(app: &mut App) {
    app.add_systems(PostStartup, models.run_if(resource_exists::<Sensors>));
}

fn models(mut commands: Commands, trial: Res<StarterShip>, assets: Res<AssetServer>) {
    let Some(ship) = trial.ship else { return };
    commands.entity(ship).with_children(|c| {
        let mut part = |centre: DVec3, rot: DQuat, path: &str| {
            let scene = GltfAssetLabel::Scene(0).from_asset(format!("ship/starter_trial/{path}.glb"));
            let transform = Transform::from_translation(centre.as_vec3()).with_rotation(rot.as_quat());
            c.spawn((WorldAssetRoot(assets.load(scene)), transform, Visibility::default()));
        };
        part(CHAIR, DQuat::IDENTITY, "command");
        let shells = ["command_chart", "command_wing", "command_wing", "command_strip"];
        for ((centre, rot, _), shell) in mounts().into_iter().zip(shells) {
            part(centre, rot, shell);
        }
    });
}

fn colliders(mut commands: Commands, trial: Res<StarterShip>) {
    let Some(ship) = trial.ship else { return };
    commands.entity(ship).with_children(|c| {
        let mut body = |centre: DVec3, rot: DQuat, size: Vec3| {
            c.spawn((
                Transform::from_translation(centre.as_vec3()).with_rotation(rot.as_quat()),
                Collider::cuboid(size.x, size.y, size.z),
                CollisionLayers::new(Layer::Ship, [Layer::World, Layer::Ship, Layer::Crate]),
            ));
        };
        let mut fixed = |offset, size| body(CHAIR + offset, DQuat::IDENTITY, size);
        fixed(DVec3::new(0., 0.51, -0.05), Vec3::new(0.82, 1.02, 0.86));
        fixed(DVec3::new(0., 1.43, 0.31), Vec3::new(0.75, 0.88, 0.28));
        for x in [-0.43, 0.43] {
            fixed(DVec3::new(x, 1.08, -0.15), Vec3::new(0.22, 0.36, 0.91));
        }
        fixed(DVec3::new(0., 0.51, -1.21), Vec3::new(0.43, 1.02, 0.32));
        fixed(DVec3::new(0., 0.98, -1.04), Vec3::new(1.45, 0.19, 0.31));
        for (centre, rot, size) in mounts() {
            body(centre - rot * DVec3::Z * 0.07, rot, size.as_vec2().extend(0.14) + Vec3::new(0.04, 0.04, 0.));
        }
    });
}
