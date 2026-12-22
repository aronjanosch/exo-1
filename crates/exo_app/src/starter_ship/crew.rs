//! Co-op on the one starter ship (#390). The host flies it. A guest owns no ship: its trial ship
//! becomes the picture of the host's (`Net::adopt`), so walker, camera, rails and ramp work on
//! "the ship" as they do alone.
use super::{geometry::Geometry, on_ground, StarterShip};
use crate::env::PlanetRes;
use crate::net_live::{Net, SessionHull};
use crate::ship::{RemoteShip, Ship};
use crate::walker::Player;
use avian3d::prelude::*;
use bevy::math::DVec3;
use bevy::prelude::*;
use net_core::snapshot::ShipBits;
use net_core::wire::{fingerprint, HullId};
use walker_core::Walker;

/// The guest stands this far beside the manifest's `player_start`, where the host stands (m).
const GUEST_BESIDE: f64 = 1.5;
/// A ship on the ground this close to where it was parked has not left: the guest stays on the
/// apron (m).
const STILL_PARKED: f64 = 3.0;

/// On the adopted ship until the host's first pose has decided where the guest stands.
#[derive(Component)]
struct AwaitingHost;

pub(super) fn plugin(app: &mut App, geometry: &str, delivery: bool) {
    let kind = if delivery { HullId::STARTER_DELIVERY_KIND } else { HullId::STARTER_KIND };
    app.insert_resource(SessionHull(HullId { kind, geometry: fingerprint(geometry) }));
    app.add_systems(FixedUpdate, adopt.run_if(resource_exists::<Net>).before(crate::net_live::net_pre).in_set(crate::phases::Fx::Input));
    app.add_systems(FixedUpdate, board.run_if(resource_exists::<Net>).after(crate::net_live::net_pre).in_set(crate::phases::Fx::Input));
}

/// Guest, as soon as there is a session: the trial ship stands for the host's, at the parking
/// spot, and the player stands on the apron (also after `--airborne` or a solo flight before
/// joining from the menu).
fn adopt(
    mut commands: Commands,
    mut net: ResMut<Net>,
    planet: Res<PlanetRes>,
    trial: Res<StarterShip>,
    mut ships: Query<(&mut Ship, &mut Position, &mut Rotation, &mut LinearVelocity, &mut AngularVelocity), Without<RemoteShip>>,
    mut players: Query<&mut Player>,
) {
    if net.cfg.host {
        return;
    }
    let (Some(e), Some((park, rot))) = (trial.ship, trial.park) else { return };
    let Ok((mut ship, mut pos, mut r, mut v, mut w)) = ships.get_mut(e) else { return };
    let Ok(mut pl) = players.single_mut() else { return };
    ship.piloted = false;
    ship.parked = true;
    pos.0 = park;
    r.0 = rot;
    v.0 = DVec3::ZERO;
    w.0 = DVec3::ZERO;
    net.adopt(1, e);
    commands
        .entity(e)
        .insert((RemoteShip { owner: 1, lag: ship.lag.level, bits: ShipBits { parked: true, ..Default::default() } }, RigidBody::Kinematic, AwaitingHost))
        // A posed body: its jumps must not be swept for contacts.
        .remove::<SweptCcd>();
    stand_on_apron(&mut pl, &planet, &trial.geo, park, rot);
}

fn stand_on_apron(pl: &mut Player, planet: &PlanetRes, geo: &Geometry, park: DVec3, rot: bevy::math::DQuat) {
    let start = geo.anchor("player_start");
    let feet = on_ground(planet, park, rot, start.at + DVec3::X * GUEST_BESIDE, 0.05);
    let up = (feet - planet.centre).normalize();
    let fwd = rot * start.forward;
    let mut w = Walker::new(feet, (fwd - up * fwd.dot(up)).normalize());
    w.cfg = pl.w.cfg;
    *pl = Player { w, ship: None, seated: false, pitch: -0.08, fly: false, noclip: false, body: None, cabin_up: DVec3::Y, up, view_up: up };
}

/// The host's first pose: a ship still parked leaves the guest on the apron; one that has left or
/// flies takes the guest aboard, on the deck in the mess. Ship-local, so its speed does not matter.
fn board(
    mut commands: Commands,
    net: Res<Net>,
    trial: Res<StarterShip>,
    ships: Query<(Entity, &Position, &Rotation, &RemoteShip), With<AwaitingHost>>,
    mut players: Query<&mut Player>,
) {
    let (Ok((e, pos, rot, remote)), Some((park, _))) = (ships.single(), trial.park) else { return };
    if !net.posed(1) {
        return;
    }
    let Ok(mut pl) = players.single_mut() else { return };
    commands.entity(e).remove::<AwaitingHost>();
    let on_ground = remote.bits.parked || remote.bits.grounded;
    if on_ground && pos.0.distance(park) < STILL_PARKED {
        return;
    }
    let spot = trial.geo.anchors.get("mess").copied().unwrap_or_else(|| trial.geo.anchor("seat_stand"));
    let mut w = Walker::new(spot.at + DVec3::Y * 0.02, DVec3::NEG_Z);
    w.cfg = pl.w.cfg;
    *pl = Player { w, ship: Some(e), seated: false, pitch: 0.0, fly: false, noclip: false, body: None, cabin_up: DVec3::Y, up: pl.up, view_up: rot.0 * DVec3::Y };
}
