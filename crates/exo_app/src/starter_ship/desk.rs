//! The Werft desk at the helm (#399): the DRIVE and LAND screens, the pointers in front of them,
//! START and the three rockers. It shows the ship's state and nothing else; the keys act on the ship
//! (`gear.rs`, `ship_control`) and the desk follows. The model is `cockpit_ui.glb`, its parts are
//! moved in `terrain_table::draw_parts`; every pose here has its twin in `cockpit_ui.py`.
use super::machines::{Mains, ShipMachines};
use super::support::ShipSupport;
use super::terrain_table::TerrainTable;
use super::StarterShip;
use crate::controls::{Bindings, Tap};
use crate::displays::{Aboard, Bare, DisplayPanel, Panels, ReadOnly};
use crate::interact::key_cap;
use crate::ship::Ship;
use bevy::math::{DQuat, DVec2, DVec3};
use bevy::prelude::*;
use display_core::helm::{self, DriveIn, LandIn};
use display_core::PanelId;
use flight_core::terrain_table as table;

pub const DRIVE: PanelId = PanelId::new("helm_drive");
pub const LAND: PanelId = PanelId::new("helm_land");
const SCREEN: DVec2 = DVec2::new(0.533, 0.3665);
/// The picture in front of the model's glass (m); the pointers begin 6 mm in front of the glass.
const LIFT: f64 = 0.003;
/// The numbers are drawn this often (s): a redraw builds the whole picture again. The pointers
/// move every frame.
const REDRAW_S: f64 = 0.2;

/// A plate facing the pilot in seat space (x starboard, y up, z aft): local x right, y up, z out.
/// `yaw` turns it to port, `lean` tips it back (deg).
fn plate(at: Vec3, yaw: f32, lean: f32) -> Transform {
    Transform::from_translation(at).with_rotation(Quat::from_rotation_y(yaw.to_radians()) * Quat::from_rotation_x(-lean.to_radians()))
}

/// The parts of the model lie with y out of their plate and -z up (Blender's z up, exported).
fn part(at: Vec3) -> Transform {
    Transform::from_translation(at).with_rotation(Quat::from_rotation_x(std::f32::consts::FRAC_PI_2))
}

fn screen(land: bool) -> Transform {
    let k = if land { 1.0 } else { -1.0 };
    plate(Vec3::new(k * 0.664, 0.965, -1.275), -28.0 * k, 19.0)
}

/// Centre of a screen's round scale, as the pointers lie.
pub(super) fn gauge(land: bool) -> Transform {
    let k = if land { 1.0 } else { -1.0 };
    screen(land) * part(Vec3::new(k * 0.0566, -0.0167, 0.0))
}

pub(super) fn start_cap(pressed: bool) -> Transform {
    plate(Vec3::new(-0.37, 0.971, -0.58), 36.0, 41.0) * part(Vec3::new(0.0, -0.008, if pressed { 0.008 } else { 0.013 }))
}

/// Rocker 1..3 (ASSIST, GEAR, HOVER), tipped by its state.
pub(super) fn rocker(i: u8, on: bool) -> Transform {
    let tip = if on { 9f32 } else { -9.0 };
    plate(Vec3::new(0.534, 0.994, -0.524), -38.0, 38.0) * Transform::from_xyz((f32::from(i) - 2.0) * 0.045, -0.006, 0.008).with_rotation(Quat::from_rotation_x(tip.to_radians())) * part(Vec3::ZERO)
}

/// Whether rocker `i` stands on: coupled flight, gear asked down, gravity compensation.
pub(super) fn rocker_on(ship: &Ship, i: u8) -> bool {
    match i {
        1 => ship.sc.modes.coupled,
        2 => ship.gear.down,
        _ => ship.sc.modes.grav_comp,
    }
}

pub fn plugin(app: &mut App) {
    app.add_systems(PostStartup, spawn);
    app.add_systems(FixedUpdate, write.in_set(crate::phases::Fx::Effects));
}

fn spawn(mut commands: Commands, trial: Res<StarterShip>) {
    let Some(ship) = trial.ship else { return };
    let seat = trial.geo.anchor("seat").at;
    for (land, id, name) in [(false, DRIVE, "Drive"), (true, LAND, "Landing")] {
        let s = screen(land);
        let rot = s.rotation.as_dquat().normalize();
        let at = seat + s.translation.as_dvec3() + rot * DVec3::Z * LIFT;
        let panel = DisplayPanel { id, name: name.into(), size_m: SCREEN, centre: at, rot: DQuat::IDENTITY };
        commands.spawn((panel, Aboard::new(ship, at, rot), Bare, ReadOnly, Visibility::default(), ChildOf(ship)));
    }
}

fn write(time: Res<Time>, trial: Res<StarterShip>, (support, machines, bindings): (Res<ShipSupport>, Res<ShipMachines>, Res<Bindings>), ships: Query<(&Ship, &TerrainTable)>, mut panels: ResMut<Panels>, mut next: Local<f64>) {
    let now = time.elapsed_secs_f64();
    let Some((ship, t)) = trial.ship.and_then(|e| ships.get(e).ok()) else { return };
    if now < *next {
        return;
    }
    *next = now + REDRAW_S;
    let gear = match (ship.gear.down, ship.gear.pos()) {
        (true, p) if p >= 1.0 => helm::Gear::Down,
        (false, p) if p <= 0.0 => helm::Gear::Up,
        _ => helm::Gear::Moving,
    };
    let drive = DriveIn {
        speed: t.speed,
        cap: t.cap,
        thrust: t.thrust.length(),
        boost: ship.boost_active(),
        mains: machines.mains == Mains::On,
        released: ship.drive.on,
        key: key_cap(&bindings, Tap::DriveStart),
    };
    let land = LandIn {
        height: t.height,
        descent: t.readout.as_ref().map_or(0.0, |r| r.descent),
        landed: support.landed(),
        gear,
        key: key_cap(&bindings, Tap::Gear),
    };
    panels.set(DRIVE, helm::drive_panel(&drive, table::speed_deg));
    panels.set(LAND, helm::land_panel(&land, table::dial_deg));
}
