//! The landing gear and the drive release aboard: the pilot's two keys, the feet's colliders, the
//! model's legs. The rules are `flight_core::gear`; both states sit on `Ship`, so they travel with
//! the owner's snapshots (`ShipBits`) and need no message of their own.
use super::hull::HullModel;
use super::machines::{Mains, ShipMachines};
use super::mechanisms::toast;
use super::support::{LandingFoot, ShipSupport};
use super::StarterShip;
use crate::controls::{Actions, Tap};
use crate::env::PlanetRes;
use crate::phases::Fx;
use crate::precision::Wide;
use crate::ship::{RemoteShip, Ship};
use avian3d::prelude::*;
use bevy::math::DVec3;
use bevy::prelude::*;
use flight_core::gear::STROKE_M;

/// A collider of the gear: it rises with the feet. The columns above the pads are too long for the
/// wings, so they count only while the gear is locked down.
#[derive(Component, Clone, Copy, Debug)]
pub struct GearCollider {
    pub at: Vec3,
    pub column: bool,
}

/// The gear's nodes in `hull.glb`: the pads rise, the struts shorten towards their top (m, ship frame).
#[derive(Component, Clone, Copy, Debug)]
enum GearNode {
    Pads,
    Strut { top: f32 },
}

/// Where the struts begin over the support plane (`hull_layout.py`, landing feet).
const STRUT_FOOT: f32 = 0.25;

pub fn plugin(app: &mut App, cold: bool) {
    if cold {
        app.add_systems(PostStartup, start_cold);
    }
    app.add_systems(FixedUpdate, (keys, step, move_colliders).chain().before(crate::ship::ship_control).in_set(Fx::Ship));
}

pub fn window_plugin(app: &mut App) {
    app.add_systems(Update, (bind_nodes, draw).chain().in_set(crate::phases::Frame::World));
}

/// `--cold-start`: with the reactor dark nobody has pressed START either.
fn start_cold(trial: Res<StarterShip>, mut ships: Query<&mut Ship>) {
    if let Some(mut s) = trial.ship.and_then(|e| ships.get_mut(e).ok()) {
        s.drive.on = false;
    }
}

fn keys(mut actions: ResMut<Actions>, trial: Res<StarterShip>, support: Res<ShipSupport>, machines: Res<ShipMachines>, mut ships: Query<&mut Ship, Without<RemoteShip>>, mut gp: ResMut<crate::gameplay::Gameplay>) {
    let (gear, start) = (actions.take_tap(Tap::Gear), actions.take_tap(Tap::DriveStart));
    let Some(mut ship) = trial.ship.and_then(|e| ships.get_mut(e).ok()).filter(|s| s.piloted) else { return };
    let landed = support.landed();
    if gear {
        match ship.gear.toggle(landed) {
            Ok(()) => println!("starter_ship: gear {}", if ship.gear.down { "down" } else { "up" }),
            Err(why) => toast(&mut gp, "starter_ship.gear", format!("Landing gear: {why}")),
        }
    }
    if start {
        match ship.drive.press(machines.mains == Mains::On, landed) {
            Ok(()) => println!("starter_ship: drive {}", if ship.drive.on { "released" } else { "off" }),
            Err(why) => toast(&mut gp, "starter_ship.drive", format!("Drive: {why}")),
        }
    }
}

#[allow(clippy::type_complexity)]
fn step(
    time: Res<Time>,
    planet: Res<PlanetRes>,
    trial: Res<StarterShip>,
    support: Res<ShipSupport>,
    machines: Res<ShipMachines>,
    feet: Query<&GearCollider, With<LandingFoot>>,
    mut ships: Query<(&mut Ship, &Position, &Rotation, Has<RemoteShip>)>,
) {
    let Some((mut ship, pos, rot, copy)) = trial.ship.and_then(|e| ships.get_mut(e).ok()) else { return };
    // Under every foot, not under the middle: on its belly the ship may lie nose down, and a foot
    // driven through the terrain holds it from below.
    let room = feet
        .iter()
        .map(|g| ship.ground.clearance_at(planet.as_ref(), pos.0 + rot.0.wide() * DVec3::new(g.at.x.into(), 0.0, g.at.z.into())))
        .fold(f64::INFINITY, f64::min);
    ship.gear.step(time.delta_secs_f64(), room);
    if !copy {
        ship.drive.step(machines.mains != Mains::Off, support.landed());
    }
}

#[allow(clippy::type_complexity)]
fn move_colliders(mut commands: Commands, trial: Res<StarterShip>, ships: Query<&Ship>, mut parts: Query<(Entity, &GearCollider, &mut Transform, Option<&mut LandingFoot>, Has<ColliderDisabled>)>) {
    let Some(ship) = trial.ship.and_then(|e| ships.get(e).ok()) else { return };
    let up = ship.gear.raised_m();
    let locked = ship.gear.locked_down();
    for (e, g, mut t, foot, off) in &mut parts {
        if g.column {
            if locked == off {
                if locked {
                    commands.entity(e).remove::<ColliderDisabled>();
                } else {
                    commands.entity(e).insert(ColliderDisabled);
                }
            }
            continue;
        }
        let at = g.at + Vec3::Y * up as f32;
        if t.translation != at {
            t.translation = at;
        }
        if let Some(mut f) = foot
            && f.bottom.y != up
        {
            f.bottom.y = up;
        }
    }
}

fn bind_nodes(mut commands: Commands, models: Query<Entity, With<HullModel>>, children: Query<&Children>, names: Query<&Name, Added<Name>>) {
    for e in models.iter().flat_map(|m| children.iter_descendants(m)) {
        let node = match names.get(e).map(|n| n.as_str()) {
            Ok("gear_pads") => GearNode::Pads,
            Ok("gear_strut_fwd") => GearNode::Strut { top: 3.5 },
            Ok("gear_strut_aft") => GearNode::Strut { top: 3.0 },
            _ => continue,
        };
        commands.entity(e).insert(node);
    }
}

/// The model's own frame has its up along y too, its origin on the main deck.
fn draw(trial: Res<StarterShip>, ships: Query<&Ship>, mut nodes: Query<(&GearNode, &mut Transform)>) {
    let Some(ship) = trial.ship.and_then(|e| ships.get(e).ok()) else { return };
    // A soft start and stop; the colliders keep the plain travel.
    let up = (flight_core::smoothstep(0.0, 1.0, 1.0 - ship.gear.pos()) * STROKE_M) as f32;
    let deck = trial.geo.main_deck as f32;
    for (n, mut t) in &mut nodes {
        let want = match *n {
            GearNode::Pads => Transform::from_xyz(0.0, up, 0.0),
            GearNode::Strut { top } => {
                let k = (top - STRUT_FOOT - up) / (top - STRUT_FOOT);
                Transform::from_xyz(0.0, (top - deck) * (1.0 - k), 0.0).with_scale(Vec3::new(1.0, k, 1.0))
            }
        };
        t.set_if_neq(want);
    }
}
