//! The desk at the helm (#399): two light panes, speed and height, low beside the landing picture, START
//! and the three rockers. It shows the ship's state and nothing else; keys and clicks (`hands.rs`) act on
//! the ship (`gear.rs`, `ship_control`) and the desk follows. The model is `cockpit_ui.glb`, its parts are
//! moved in `terrain_table::draw_parts`; every pose here has its twin in `cockpit_ui.py`.
use super::machines::{Mains, ShipMachines};
use super::support::ShipSupport;
use super::terrain_table::TerrainTable;
use super::StarterShip;
use crate::controls::{Bindings, Tap};
use crate::displays::{Aboard, Bare, DisplayPanel, Panels, ReadOnly};
use crate::interact::key_cap;
use crate::ship::Ship;
use bevy::math::{DQuat, DVec2};
use bevy::prelude::*;
use display_core::helm::{self, DriveIn, LandIn};
use display_core::PanelId;

pub const DRIVE: PanelId = PanelId::new("helm_drive");
pub const LAND: PanelId = PanelId::new("helm_land");
pub(super) const PANE: DVec2 = DVec2::new(0.56, 0.308);
/// The numbers are drawn this often (s): a redraw builds the whole picture again.
const REDRAW_S: f64 = 0.1;

/// A plate facing the pilot in seat space (x starboard, y up, z aft): local x right, y up, z out.
/// `yaw` turns it to port, `lean` tips it back (deg).
fn plate(at: Vec3, yaw: f32, lean: f32) -> Transform {
    Transform::from_translation(at).with_rotation(Quat::from_rotation_y(yaw.to_radians()) * Quat::from_rotation_x(-lean.to_radians()))
}

/// The parts of the model lie with y out of their plate and -z up (Blender's z up, exported).
fn part(at: Vec3) -> Transform {
    Transform::from_translation(at).with_rotation(Quat::from_rotation_x(std::f32::consts::FRAC_PI_2))
}

pub(super) fn pane(land: bool) -> Transform {
    let k = if land { 1.0 } else { -1.0 };
    plate(Vec3::new(k * 0.575, 0.925, -1.12), -20.0 * k, 20.0)
}

pub(super) fn start_cap(pressed: bool) -> Transform {
    plate(Vec3::new(-0.43, 0.950, -0.56), 38.0, 41.0) * part(Vec3::new(0.0, -0.008, if pressed { 0.008 } else { 0.013 }))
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
        let s = pane(land);
        let rot = s.rotation.as_dquat().normalize();
        let at = seat + s.translation.as_dvec3() ;
        let panel = DisplayPanel { id, name: name.into(), size_m: PANE, centre: at, rot: DQuat::IDENTITY };
        commands.spawn((panel, Aboard::new(ship, at, rot), Bare, ReadOnly, Visibility::default(), ChildOf(ship)));
    }
}

fn write(hands: Res<super::hands::Hands>, time: Res<Time>, trial: Res<StarterShip>, (support, machines, bindings): (Res<ShipSupport>, Res<ShipMachines>, Res<Bindings>), ships: Query<(&Ship, &TerrainTable)>, mut panels: ResMut<Panels>, mut next: Local<f64>) {
    let now = time.elapsed_secs_f64();
    let Some((ship, t)) = trial.ship.and_then(|e| ships.get(e).ok()) else { return };
    if now < *next {
        return;
    }
    *next = now + REDRAW_S;
    let gear = match (ship.gear.down, ship.gear.pos()) {
        (true, p) if p < 1.0 && ship.grounded => helm::Gear::Waiting,
        (true, p) if p >= 1.0 => helm::Gear::Down,
        (false, p) if p <= 0.0 => helm::Gear::Up,
        _ => helm::Gear::Moving,
    };
    let drive = DriveIn {
        speed: t.speed,
        // The table publishes a cap only for a locally simulated ship.
        modes: t.cap.map(|_| helm::FlightModes {
            nav: ship.sc.modes.master == flight_core::sc::Master::Nav,
            coupled: ship.sc.modes.coupled,
            limiter: ship.sc.modes.limiter,
        }),
        cap: t.cap,
        boost: ship.boost_active(),
        mains: machines.mains == Mains::On,
        released: ship.drive.on,
        key: key_cap(&bindings, Tap::DriveStart),
    };
    let land = LandIn {
        height: t.height,
        landing_selected: t.cap.is_some() && ship.sc.modes.landing,
        descent: t.readout.as_ref().map_or(0.0, |r| r.descent),
        landed: support.landed(),
        gear,
        key: key_cap(&bindings, Tap::Gear),
    };
    let modes = &ship.sc.modes;
    let computer = t.cap.map(|_| helm::Computer {
        gravity: modes.grav_comp,
        g_safe: modes.g_safe,
        comstab: modes.comstab,
        proximity: modes.proximity,
        wind: modes.wind_comp,
        landing: modes.landing,
        charge: (ship.sc.tuning.drive.boost_capacitor.drain_time > 0.0).then_some(ship.sc.drive.boost.charge),
        boosting: ship.boost_active(),
        braking: ship.sc.status.braking,
    });
    panels.set(DRIVE, helm::drive_panel(&drive, hands.pages[0], computer));
    panels.set(LAND, helm::land_panel(&land, hands.pages[1], computer));
}
