//! F10 developer command (#396): shoves the nearest loose case in the hold along the deck, so its
//! sounds (knock, scrape, impact) can be tried on a parked ship. It only gives the case a speed;
//! the cargo step does the rest. The host's cases only: a guest's are pictures.
use super::StarterShip;
use crate::cargo::Crate;
use crate::dev::DevMenu;
use crate::items::{Items, Role};
use crate::restraint::Secured;
use crate::walker::{cabin_frame, CabinFloor, Player};
use avian3d::prelude::*;
use bevy::math::DVec3;
use bevy::prelude::*;

/// Speed the case is shoved off with (m/s). The deck takes about 10 m/s every second, so across the
/// whole hold it still arrives at 6 m/s: a slam every time. TODO(initiator): feel.
const SHOVE_MPS: f64 = 12.0;

pub fn plugin(app: &mut App) {
    app.add_systems(FixedUpdate, shove.after(crate::dev::update_dev).in_set(crate::phases::Fx::Effects));
}

#[allow(clippy::too_many_arguments, clippy::type_complexity)]
fn shove(
    mut menu: ResMut<DevMenu>,
    items: Res<Items>,
    grab: Res<crate::grab::Grab>,
    trial: Res<StarterShip>,
    players: Query<&Player>,
    ships: Query<(&Position, &Rotation)>,
    floors: Query<(&ChildOf, &Position, &Rotation, &ColliderTransform), With<CabinFloor>>,
    mut crates: Query<(Entity, &mut Crate), Without<Secured>>,
) {
    if !std::mem::take(&mut menu.shove) {
        return;
    }
    let Some((ship_e, pose)) = trial.ship.and_then(|e| ships.get(e).ok().map(|p| (e, p))) else { return };
    if items.role == Role::Client {
        menu.last = Some("shove: only the host can".into());
        return;
    }
    let Ok(pl) = players.single() else { return };
    let from = if pl.ship == Some(ship_e) { pl.w.pos } else { cabin_frame(ship_e, pose, &floors).to_local(pl.w.pos) };
    let nearest = crates
        .iter_mut()
        .filter(|(e, c)| c.ship == Some(ship_e) && !c.item && !c.locked && grab.held.is_none_or(|h| h.crate_e != *e))
        .min_by(|a, b| a.1.body.pos.distance_squared(from).total_cmp(&b.1.body.pos.distance_squared(from)));
    let Some((_, mut c)) = nearest else {
        menu.last = Some("shove: no loose case in the hold".into());
        return;
    };
    // Sideways into the farther wall, so it has the hold to get going; the other way if whoever
    // asked stands there.
    let p = c.body.pos;
    let mut side = if p.x > 0.0 { -1.0 } else { 1.0 };
    if (from.x - p.x) * side > 0.0 && (from.z - p.z).abs() < 1.2 {
        side = -side;
    }
    c.body.wake();
    c.body.vel = DVec3::X * side * SHOVE_MPS;
    menu.last = Some("case shoved".into());
}
