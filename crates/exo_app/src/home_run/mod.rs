//! The home-run trial (#349): a port, a relay and the run between them. `--trial=home_run`
//! starts on `drip_rock` and registers this plugin; a normal start never touches it.
pub mod anchors;
pub mod cases;
pub mod flow;
pub mod look;
pub mod port;
pub mod relay;

use crate::displays::DisplayPanel;
use crate::env::PlanetRes;
use crate::origin::WorldPos;
use crate::terrain::PlanetScene;
use crate::Layer;
use anchors::{BoxCollider, Layout, PlaceFrame, Piece, ScreenMount, SitePose, WorldSpot};
use avian3d::prelude::*;
use bevy::math::{DVec2, DVec3};
use bevy::prelude::*;
use display_core::PanelId;

pub const TRIAL: &str = "home_run";
/// The place the port stands on.
pub const PORT_PLACE: &str = "drip_rock";
/// The place the relay stands on.
pub const RELAY_PLACE: &str = "ridge_relay";

/// The port layout, loaded once per run.
#[derive(Resource)]
pub struct Port(pub Layout<anchors::PortAnchors>);

/// The relay layout, loaded once per run.
#[derive(Resource)]
pub struct Relay(pub Layout<anchors::RelayAnchors>);

/// Warm work light (`#ffb35c`, the shared visual key).
pub const WORK_LIGHT: Color = Color::srgb(1.0, 0.70, 0.36);

/// Marks a trial collider.
#[derive(Component)]
pub struct HomeRunCollider;

pub struct HomeRunPlugin;

impl Plugin for HomeRunPlugin {
    fn build(&self, app: &mut App) {
        let port = Port(anchors::load_port());
        // Old city placements inside the yard would stand in the new port; the layout says where the yard is.
        let (east, north) = port.0.anchors.town_exclude;
        app.insert_resource(crate::town::TownExclude(vec![crate::town::ExcludeRect { place: PORT_PLACE.into(), east, north }]));
        app.insert_resource(port);
        app.insert_resource(Relay(anchors::load_relay()));
        app.add_systems(Startup, (port::build, relay::build, report_port));
        app.add_plugins(flow::plugin);
        app.add_systems(Update, port::park_ship_and_player.in_set(crate::phases::Frame::Sync));
    }
}

/// Window runs: models, lights.
pub fn window_plugin(app: &mut App) {
    app.add_systems(Startup, (port::build_window, relay::build_window));
    cases::window_plugin(app);
}

/// Logs where the port's anchors land on this planet, so a bad place or layout shows at once.
fn report_port(port: Res<Port>, planet: Res<PlanetRes>) {
    match PlaceFrame::of(&planet, PORT_PLACE) {
        Some(f) => {
            let a = &port.0.anchors;
            println!("home_run: ship_park {:?}, player_start {:?}", f.world_pos(&planet, a.ship_park), f.world_pos(&planet, a.player_start));
        }
        None => warn!("home_run: place '{PORT_PLACE}' is not on this planet"),
    }
}

/// Box colliders from a layout, on the place frame's ground (like the town's: static, world layer).
/// Layout boxes are half extents in the place frame (x east, y north, z up) turned about up.
pub(crate) fn spawn_colliders(commands: &mut Commands, planet: &PlanetRes, frame: &PlaceFrame, colliders: &[BoxCollider]) {
    for c in colliders {
        let at = DVec3::from_array(c.centre);
        let rot = frame.world_rot(planet, SitePose { at, heading_deg: c.turn_deg });
        // The rotation's axes are glTF's: x east, y up, z south, so the box swaps y and z.
        commands.spawn((
            RigidBody::Static,
            Collider::cuboid((c.half[0] * 2.0) as f32, (c.half[2] * 2.0) as f32, (c.half[1] * 2.0) as f32),
            Position(frame.world_point(planet, at)),
            Rotation(rot.as_quat()),
            CollisionLayers::new(Layer::World, LayerMask::ALL),
            HomeRunCollider,
        ));
    }
}

/// Window runs: the layout's models as glTF scenes in floating-origin entities.
pub(crate) fn spawn_pieces(commands: &mut Commands, planet: &PlanetRes, assets: &AssetServer, frame: &PlaceFrame, folder: &str, pieces: &[Piece]) {
    for p in pieces {
        let at = DVec3::from_array(p.at);
        let spot = frame.spot(planet, SitePose { at, heading_deg: p.turn_deg });
        commands.spawn((
            WorldAssetRoot(assets.load(GltfAssetLabel::Scene(0).from_asset(format!("{folder}/{}.glb", p.model)))),
            Transform::from_rotation(spot.rot.as_quat()),
            WorldPos(spot.pos),
            PlanetScene(planet.id),
        ));
    }
}

/// A warm point light (window runs), at a place-frame point.
pub(crate) fn spawn_light(commands: &mut Commands, planet: &PlanetRes, frame: &PlaceFrame, at: DVec3, intensity: f32, range: f32, shadows: bool) {
    commands.spawn((
        PointLight { color: WORK_LIGHT, intensity, range, shadow_maps_enabled: shadows, ..default() },
        Transform::default(),
        WorldPos(frame.world_point(planet, at)),
        PlanetScene(planet.id),
    ));
}

/// A tiny emissive lamp (window runs): a glowing bead that needs no light to be seen from far.
pub(crate) fn spawn_bead(commands: &mut Commands, planet: &PlanetRes, frame: &PlaceFrame, at: DVec3, size: f32, colour: LinearRgba, meshes: &mut Assets<Mesh>, mats: &mut Assets<StandardMaterial>) {
    commands.spawn((
        Mesh3d(meshes.add(Sphere::new(size))),
        MeshMaterial3d(mats.add(StandardMaterial { base_color: Color::BLACK, emissive: colour, unlit: true, ..default() })),
        Transform::default(),
        WorldPos(frame.world_point(planet, at)),
        PlanetScene(planet.id),
    ));
}

/// Lift of a quad off its anchor, along its front (m): clear of the wall's own glass so the two do not share a plane.
pub(crate) const PORT_SCREEN_LIFT: f64 = 0.12;
/// The relay's glass front lies 4.5 cm in front of its anchor (the anchor sits on the glass back).
pub(crate) const RELAY_SCREEN_LIFT: f64 = 0.12;

/// A display quad on a wall: the quad's front (+z) looks along the mount's heading.
pub(crate) fn display_at(planet: &PlanetRes, frame: &PlaceFrame, mount: ScreenMount, lift: f64, id: PanelId, name: &str) -> (DisplayPanel, WorldSpot) {
    let spot = frame.spot(planet, mount.at);
    (DisplayPanel { id, name: name.into(), size_m: DVec2::from(mount.size_m), centre: spot.pos + spot.rot * DVec3::Z * lift, rot: spot.rot }, spot)
}
