//! The port on Drip Rock: pad, ramp apron, shed, dispatch counter, hoist, workshops and the
//! approach beacon, from `content/home_run/port/layout.json` (art lane). Colliders exist in every
//! run; models and lights are window-only. The ship parks on the pad and the player starts at the counter.
use super::anchors::{PlaceFrame, PortAnchors, SitePose, WorldSpot};
use super::{display_at, spawn_colliders, spawn_light, spawn_pieces, Port, PORT_PLACE};
use crate::displays::Panels;
use crate::env::PlanetRes;
use crate::ship::Ship;
use crate::walker::Player;
use avian3d::prelude::*;
use bevy::math::DVec3;
use bevy::prelude::*;
use display_core::PanelId;

pub const DISPATCH_PANEL: PanelId = PanelId::new("home_run_dispatch");

/// The port's anchors resolved in world space, for the flow, screens and cargo lanes.
#[derive(Resource, Clone, Debug)]
pub struct PortWorld {
    /// The anchors as the layout gives them (place frame).
    pub anchors: PortAnchors,
    pub ship_park: WorldSpot,
    pub player_start: WorldSpot,
    pub desk_world: DVec3,
    pub desk_screen: WorldSpot,
    pub pickups_world: [DVec3; 2],
}

/// Colliders, the dispatch screen and the resolved anchors (all runs).
pub fn build(mut commands: Commands, planet: Res<PlanetRes>, port: Res<Port>, mut panels: ResMut<Panels>) {
    let Some(frame) = PlaceFrame::of(&planet, PORT_PLACE) else { return };
    let a = &port.0.anchors;
    spawn_colliders(&mut commands, &planet, &frame, &port.0.colliders);
    let (panel, screen) = display_at(&planet, &frame, a.desk_screen, super::PORT_SCREEN_LIFT, DISPATCH_PANEL, "Dispatch");
    commands.spawn(panel);
    panels.set(DISPATCH_PANEL, display_core::home_run::dispatch_panel(&display_core::home_run::DispatchView::Empty));
    commands.insert_resource(PortWorld {
        anchors: a.clone(),
        ship_park: frame.spot(&planet, a.ship_park),
        player_start: frame.spot(&planet, a.player_start),
        desk_world: frame.world_pos(&planet, a.desk),
        desk_screen: screen,
        pickups_world: [frame.world_pos(&planet, a.pickups[0]), frame.world_pos(&planet, a.pickups[1])],
    });
}

/// Window runs: models and the warm work lights.
pub fn build_window(mut commands: Commands, planet: Res<PlanetRes>, port: Res<Port>, assets: Res<AssetServer>) {
    let Some(frame) = PlaceFrame::of(&planet, PORT_PLACE) else { return };
    spawn_pieces(&mut commands, &planet, &assets, &frame, "home_run/port", &port.0.pieces);
    // Counter (the only one that casts shadows), shed, apron and the hoist cab.
    let lights = [(22.0, -10.0, 3.6, 600_000.0, 16.0, true), (22.0, 1.5, 4.6, 500_000.0, 16.0, false), (44.0, 24.0, 6.0, 700_000.0, 24.0, false), (40.0, 14.0, 9.5, 500_000.0, 20.0, false)];
    for (x, y, z, lm, range, shadows) in lights {
        spawn_light(&mut commands, &planet, &frame, DVec3::new(x, y, z), lm, range, shadows);
    }
}

/// Once, on the first frame: the ship sits on the pad with its nose along the anchor heading (the
/// ramp, ship +z, behind it) and the player stands at the start looking along the anchor heading.
/// A normal start puts both 15 m apart by the pole instead; the trial moves them.
pub fn park_ship_and_player(mut done: Local<bool>, planet: Res<PlanetRes>, port: Res<Port>, mut ships: Query<(&mut Position, &mut Rotation), With<Ship>>, mut players: Query<&mut Player>) {
    if *done {
        return;
    }
    let Some(frame) = PlaceFrame::of(&planet, PORT_PLACE) else { return };
    let Ok((mut pos, mut rot)) = ships.single_mut() else { return };
    *done = true;
    let a = &port.0.anchors;
    // The model's front (+z) is the ramp end; its nose (-z) looks along the heading.
    let hull = frame.world_rot(&planet, SitePose { at: a.ship_park.at, heading_deg: a.ship_park.heading_deg + 180.0 });
    let dir = (frame.world_pos(&planet, a.ship_park) - planet.centre).normalize();
    // Floor on the highest ground under the hull, as at a normal start.
    let ground = [DVec3::ZERO, DVec3::new(2., 0., 4.), DVec3::new(-2., 0., 4.), DVec3::new(2., 0., -4.), DVec3::new(-2., 0., -4.)]
        .into_iter()
        .map(|c| {
            let d = (dir * planet.radius + hull * c).normalize();
            planet.surface(d)
        })
        .fold(f64::MIN, f64::max);
    *pos = Position(planet.centre + dir * (ground + 0.05));
    *rot = Rotation(hull.as_quat());
    if let Ok(mut pl) = players.single_mut() {
        let at = DVec3::new(a.player_start.at.x, a.player_start.at.y, a.player_start.at.z + 0.3);
        let up = frame.up_at(&planet, at);
        pl.w.pos = frame.world_point(&planet, at);
        pl.w.vel = DVec3::ZERO;
        pl.w.forward = frame.world_rot(&planet, a.player_start) * DVec3::Z;
        pl.up = up;
        pl.view_up = up;
        pl.pitch = 0.0;
    }
}
