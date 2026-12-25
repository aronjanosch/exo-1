#![allow(dead_code)]
use flight_core::sc::{ModeCmds, ScShip, ScTuning};
use flight_core::{BodyState, Field, FlightInput, PlanetEnv};
use glam::DVec3;

pub const DT: f64 = 1.0 / 60.0;

pub fn tuning() -> ScTuning {
    flight_core::ship_type::ShipType::from_json(include_str!("../../../../content/ship/kackfass_1/type.json"), [
        include_str!("../../../../content/ship/kackfass_1/sc_ship.json"),
        include_str!("../../../../content/ship/kackfass_1/sc_modes.json"),
        include_str!("../../../../content/ship/kackfass_1/sc_linear.json"),
        include_str!("../../../../content/ship/kackfass_1/sc_angular.json"),
        include_str!("../../../../content/ship/kackfass_1/sc_drive.json"),
        include_str!("../../../../content/ship/kackfass_1/sc_air.json"),
    ])
    .unwrap().flight
}

/// The starter ship as `--handling=heavy` flies it.
pub fn heavy() -> ScTuning {
    ScTuning::from_json([
        include_str!("../../../../content/ship/starter_trial/handling/heavy/sc_ship.json"),
        include_str!("../../../../content/ship/kackfass_1/sc_modes.json"),
        include_str!("../../../../content/ship/starter_trial/handling/heavy/sc_linear.json"),
        include_str!("../../../../content/ship/starter_trial/handling/heavy/sc_angular.json"),
        include_str!("../../../../content/ship/starter_trial/handling/heavy/sc_drive.json"),
        include_str!("../../../../content/ship/starter_trial/handling/heavy/sc_air.json"),
    ])
    .unwrap()
}

pub fn instant() -> flight_core::sc::ScTuning {
    let mut t = tuning();
    let d = &mut t.drive;
    d.spool_delay = flight_core::sc::drive::Groups { main: 0.0, retro: 0.0, vertical: 0.0, lateral: 0.0 };
    d.jerk = flight_core::sc::drive::Groups { main: 1e9, retro: 1e9, vertical: 1e9, lateral: 1e9 };
    d.angular_jerk = flight_core::limits::Rot { pitch: 1e9, yaw: 1e9, roll: 1e9 };
    d.boost_pre_delay = 0.0;
    d.boost_ramp_up = 0.0;
    d.boost_ramp_down = 0.0;
    t
}

pub struct Space {
    pub field: Field,
}

impl Default for Space {
    fn default() -> Self {
        Space { field: Field::default() }
    }
}

impl PlanetEnv for Space {
    fn to_planet(&self, world: DVec3) -> DVec3 {
        world
    }
    fn radius(&self) -> f64 {
        5000.0
    }
    fn height_at(&self, _dir: DVec3) -> f64 {
        0.0
    }
    fn field(&self) -> &Field {
        &self.field
    }
    fn gravity_at(&self, _world: DVec3) -> DVec3 {
        DVec3::ZERO
    }
    fn density_at(&self, _world: DVec3) -> f64 {
        0.0
    }
}

/// A planet seen from close by: gravity `g` straight down (-Y), air of `density`, flat ground at
/// y = 0 (the ship flies at y = height). World = planet frame shifted by the radius.
pub struct Air {
    pub field: Field,
    pub g: f64,
    pub density: f64,
}

impl Default for Air {
    fn default() -> Self {
        Air { field: Field::default(), g: 9.81, density: 1.0 }
    }
}

pub const RADIUS: f64 = 1.0e7;

impl PlanetEnv for Air {
    fn to_planet(&self, world: DVec3) -> DVec3 {
        world + DVec3::Y * RADIUS
    }
    fn radius(&self) -> f64 {
        RADIUS
    }
    fn height_at(&self, _dir: DVec3) -> f64 {
        0.0
    }
    fn field(&self) -> &Field {
        &self.field
    }
    fn gravity_at(&self, _world: DVec3) -> DVec3 {
        DVec3::NEG_Y * self.g
    }
    fn density_at(&self, _world: DVec3) -> f64 {
        self.density
    }
}

pub fn body_at(pos: DVec3) -> BodyState {
    BodyState { pos, ..BodyState::default() }
}

/// A piloted input with this thrust (local, x right, y up, z back).
pub fn thrust(t: DVec3) -> FlightInput {
    FlightInput { thrust: t, piloted: true, ..FlightInput::default() }
}

/// Flies `secs` with the same input, integrating the body like the app does. The taps in `cmds`
/// apply on the first step only.
pub fn fly(ship: &mut ScShip, body: &mut BodyState, input: &FlightInput, cmds: &ModeCmds, env: &impl PlanetEnv, secs: f64) {
    let n = (secs / DT).round() as usize;
    for i in 0..n {
        let c = if i == 0 { *cmds } else { ModeCmds { limiter_steps: 0, ..ModeCmds::default() } };
        let out = ship.step(body, input, &c, env, DT);
        body.lin_vel = out.lin_vel;
        body.ang_vel = out.ang_vel;
        body.integrate(DT);
    }
}
