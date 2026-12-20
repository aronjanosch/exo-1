//! The home-run trial (#349): a port, a relay and the run between them. `--trial=home_run`
//! starts on `drip_rock` and registers this plugin; a normal start never touches it.
pub mod anchors;
pub mod cases;
pub mod look;

use crate::env::PlanetRes;
use bevy::prelude::*;

pub const TRIAL: &str = "home_run";
/// The place the port stands on.
pub const PORT_PLACE: &str = "drip_rock";

/// The port layout, loaded once per run.
#[derive(Resource)]
pub struct Port(pub anchors::Layout<anchors::PortAnchors>);

pub struct HomeRunPlugin;

impl Plugin for HomeRunPlugin {
    fn build(&self, app: &mut App) {
        app.insert_resource(Port(anchors::load_port()));
        app.add_systems(Startup, report_port);
    }
}

/// Logs where the port's anchors land on this planet, so a bad place or layout shows at once.
fn report_port(port: Res<Port>, planet: Res<PlanetRes>) {
    match anchors::PlaceFrame::of(&planet, PORT_PLACE) {
        Some(f) => {
            let a = &port.0.anchors;
            println!("home_run: ship_park {:?}, player_start {:?}", f.world_pos(&planet, a.ship_park), f.world_pos(&planet, a.player_start));
        }
        None => warn!("home_run: place '{PORT_PLACE}' is not on this planet"),
    }
}
