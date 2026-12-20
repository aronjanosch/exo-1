//! The starter ship's hull from the manifest: compound box colliders, cabin volumes, the helm,
//! and in proxy mode the boxes drawn as ship parts. Mass and inertia stay the ship type's
//! (explicit, `ship::spawn_ship_body`): nothing here adds any.
use super::geometry::{Geometry, Kind};
use crate::ship::{Helm, ShipPart};
use crate::Layer;
use avian3d::prelude::*;
use bevy::math::DVec3;
use bevy::prelude::*;
use bevy::world_serialization::WorldAssetRoot;

/// Marks the hull's GLB root (window runs), a child of the ship.
#[derive(Component)]
pub struct HullModel;

pub fn colour(name: &str) -> Color {
    match name {
        "hull" => Color::srgb(0.95, 0.5, 0.15),
        "inner" => Color::srgb(0.55, 0.55, 0.6),
        "floor" => Color::srgb(0.22, 0.23, 0.25),
        "glass" => Color::srgba(0.3, 0.8, 0.9, 0.12),
        "accent" => Color::srgb(0.95, 0.85, 0.2),
        "dark" => Color::srgb(0.12, 0.12, 0.13),
        _ => Color::srgb(0.8, 0.2, 0.8),
    }
}

/// Colliders, volumes and helm on the ship entity. Proxy boxes are drawn when the manifest has no model.
pub fn add_hull(commands: &mut Commands, ship: Entity, geo: &Geometry) {
    let draw = geo.model.is_none();
    let floor_box = geo.boxes.iter().position(|b| b.kind == Kind::Floor).expect("a floor box");
    commands.entity(ship).with_children(|c| {
        for (i, b) in geo.boxes.iter().enumerate() {
            let t = Transform::from_translation(b.centre.as_vec3()).with_rotation(b.rot.as_quat());
            let mut e = c.spawn((
                t,
                Visibility::default(),
                Name::new(format!("hull:{}", b.name)),
                Collider::cuboid(b.size.x, b.size.y, b.size.z),
                // Crate bodies hit the hull too; only the ramp's walker wedge is out of their contact.
                CollisionLayers::new(Layer::Ship, [Layer::World, Layer::Ship, Layer::Crate]),
            ));
            if draw && b.draw {
                e.insert(ShipPart { size: b.size.as_vec3(), color: colour(&b.colour) });
            }
            // The walker reads the cabin's frame from one child collider (`walker::cabin_frame`).
            if i == floor_box {
                e.insert(crate::walker::CabinFloor);
            }
        }
    });
    let seat = geo.anchor("seat");
    let stand = geo.anchor("seat_stand");
    // Feet 2 cm above the floor top: the walker's skin, so the first step does not depenetrate.
    commands.entity(ship).insert((geo.cabin(), Helm { seat: seat.at + DVec3::Y * 0.02, stand: stand.at + DVec3::Y * 0.02, forward: seat.forward }));
}

/// Window runs: the hull's GLB under the ship, placed once by the manifest's model transform.
pub fn add_model(commands: &mut Commands, ship: Entity, geo: &Geometry, assets: &AssetServer) {
    let Some(m) = &geo.model else { return };
    let path = m.path.clone();
    commands.entity(ship).with_children(|c| {
        c.spawn((
            WorldAssetRoot(assets.load(GltfAssetLabel::Scene(0).from_asset(path))),
            Transform::from_translation(m.offset.as_vec3()).with_rotation(Quat::from_rotation_y((m.turn_y_deg as f32).to_radians())),
            Visibility::default(),
            HullModel,
        ));
    });
}
