//! Floating islands (terrain piece `islands`): a static collider from the island's collision
//! mesh, in every build like the ground ring, and the model to look at where there is a view.
//! Both are there at any distance, so that nothing pops in.
use crate::Layer;
use crate::env::{PlanetRes, from_v3};
use crate::origin::WorldPos;
use crate::terrain::PlanetScene;
use avian3d::prelude::*;
use bevy::math::{DMat3, DQuat, DVec3};
use bevy::prelude::*;

#[derive(Component)]
pub struct IslandBody(warp_core::PlanetId);

fn pose(planet: &PlanetRes, island: &planet_core::islands::Island) -> (DVec3, DQuat) {
    let [x, y, z] = island.axes.map(from_v3);
    (planet.centre + from_v3(island.origin), DQuat::from_mat3(&DMat3::from_cols(x, y, z)))
}

fn spawn_bodies(mut commands: Commands, planet: Res<PlanetRes>, standing: Query<(Entity, &IslandBody)>) {
    if standing.iter().any(|(_, b)| b.0 == planet.id) {
        return;
    }
    for (e, _) in &standing {
        commands.entity(e).despawn();
    }
    for island in &planet.pgen.islands {
        let (at, rot) = pose(&planet, island);
        let verts: Vec<DVec3> = island.mesh.verts.iter().map(|&v| DVec3::from_array(v)).collect();
        commands.spawn((
            IslandBody(planet.id),
            RigidBody::Static,
            Collider::trimesh(verts, island.mesh.tris.clone()),
            Position(at),
            Rotation(rot.as_quat()),
            CollisionLayers::new(Layer::World, LayerMask::ALL),
        ));
    }
}

#[derive(Component)]
struct IslandModel;

fn spawn_models(mut commands: Commands, planet: Res<PlanetRes>, assets: Res<AssetServer>, standing: Query<&PlanetScene, With<IslandModel>>) {
    // The terrain despawns a planet's scene, these with it: spawn whenever this planet's are
    // not standing.
    if standing.iter().any(|s| s.0 == planet.id) {
        return;
    }
    for island in &planet.pgen.islands {
        let (at, rot) = pose(&planet, island);
        let scene = assets.load(GltfAssetLabel::Scene(0).from_asset(format!("islands/{}.glb", island.model)));
        commands.spawn((IslandModel, bevy::world_serialization::WorldAssetRoot(scene), Transform::from_rotation(rot.as_quat()), WorldPos(at), PlanetScene(planet.id)));
    }
}

/// The colliders: every build.
pub fn plugin(app: &mut App) {
    app.add_systems(Update, spawn_bodies.in_set(crate::phases::Frame::Sync));
}

/// The models: where scenery is drawn.
pub fn view_plugin(app: &mut App) {
    app.add_systems(Update, spawn_models.after(crate::terrain::update_terrain).in_set(crate::phases::Frame::World));
}
