//! The Ridge Relay: receiver bay, twin masts, a broad pad and a clearing pad on one levelled
//! plateau, from `content/home_run/relay/layout.json`. Colliders exist in every run; models,
//! lights and beacons are window-only.
use super::anchors::{PlaceFrame, RelayAnchors, WorldSpot};
use super::{display_at, spawn_bead, spawn_colliders, spawn_light, spawn_pieces, Relay, RELAY_PLACE};
use crate::displays::Panels;
use crate::env::PlanetRes;
use bevy::math::DVec3;
use bevy::prelude::*;
use display_core::PanelId;

pub const RECEIVER_PANEL: PanelId = PanelId::new("home_run_receiver");

/// The relay's anchors resolved in world space.
#[derive(Resource, Clone, Debug)]
pub struct RelayWorld {
    /// The anchors as the layout gives them (place frame).
    pub anchors: RelayAnchors,
    /// The mouth box's centre; its turn is the box's heading.
    pub receiver: WorldSpot,
    pub receiver_use: WorldSpot,
    pub screen: WorldSpot,
    /// One per `anchors.landings`, the ship parked nose along the pose heading.
    pub landings: Vec<WorldSpot>,
}

/// Colliders, the receiver screen and the resolved anchors (all runs).
pub fn build(mut commands: Commands, planet: Res<PlanetRes>, relay: Res<Relay>, mut panels: ResMut<Panels>) {
    let Some(frame) = PlaceFrame::of(&planet, RELAY_PLACE) else {
        warn!("home_run: place '{RELAY_PLACE}' is not on this planet");
        return;
    };
    let a = &relay.0.anchors;
    spawn_colliders(&mut commands, &planet, &frame, &relay.0.colliders);
    let (panel, screen) = display_at(&planet, &frame, a.screen, super::RELAY_SCREEN_LIFT, RECEIVER_PANEL, "Receiver");
    commands.spawn(panel);
    panels.set(RECEIVER_PANEL, display_core::home_run::receiver_panel(&display_core::home_run::ReceiverView::Idle));
    let at = |p: DVec3| frame.spot(&planet, super::anchors::SitePose { at: p, heading_deg: a.receiver.heading_deg });
    commands.insert_resource(RelayWorld {
        anchors: a.clone(),
        receiver: at(a.receiver.centre),
        receiver_use: frame.spot(&planet, a.receiver_use),
        screen,
        landings: a.landings.iter().map(|l| frame.spot(&planet, l.pose)).collect(),
    });
}

/// Window runs: models, the warm intake light and the mast-top beacons.
pub fn build_window(mut commands: Commands, planet: Res<PlanetRes>, relay: Res<Relay>, assets: Res<AssetServer>, mut meshes: ResMut<Assets<Mesh>>, mut mats: ResMut<Assets<StandardMaterial>>) {
    let Some(frame) = PlaceFrame::of(&planet, RELAY_PLACE) else { return };
    spawn_pieces(&mut commands, &planet, &assets, &frame, "home_run/relay", &relay.0.pieces);
    let a = &relay.0.anchors;
    // In front of the mouth, over the lit mat.
    spawn_light(&mut commands, &planet, &frame, a.receiver.centre + DVec3::new(0.0, -2.2, 2.2), 450_000.0, 14.0, false);
    for top in a.mast_tops {
        spawn_bead(&mut commands, &planet, &frame, top + DVec3::Z * 0.4, 0.35, LinearRgba::rgb(12.0, 7.0, 2.5), &mut meshes, &mut mats);
    }
}
