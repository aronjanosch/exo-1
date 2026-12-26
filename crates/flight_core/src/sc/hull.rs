//! The air on a hull of a few flat plates: each plate meets its own airflow (the ship's motion, its turn and the
//! wind), so drag, lift, the nose turning into the wind and the damping of a turn follow from where the plates sit.
//! Deliberately simple: no wings, no Mach number, no wake. The numbers are tuned for play.
use super::StepState;
use crate::limits::{Dirs, Rot, G0};
use crate::{lerp, smoothstep};
use glam::DVec3;
use serde::Deserialize;

/// kg/m³: air at full density.
const RHO: f64 = 1.225;
/// deg: the lift fades to `post_stall` over this much past the stall angle, so the force has no step.
const STALL_FADE_DEG: f64 = 12.0;

#[derive(Deserialize, Clone, Debug, PartialEq)]
#[serde(deny_unknown_fields)]
pub struct Plate {
    pub name: String,
    /// m, ship space: its middle.
    pub at: [f64; 3],
    /// Ship space, either side; made a unit vector on use.
    pub normal: [f64; 3],
    /// m².
    pub area: f64,
}

/// `hull` in `sc_air.json`.
#[derive(Deserialize, Clone, Debug, PartialEq)]
#[serde(deny_unknown_fields)]
pub struct HullAir {
    /// m, ship space: the centre of mass the plates turn the ship about.
    pub centre_of_mass: [f64; 3],
    /// Lift per radian of a plate's angle to the air (small angles).
    pub lift: f64,
    /// Drag of a plate square to the air.
    pub face_drag: f64,
    /// m²: drag area that does not depend on the attitude (nose, skin, struts).
    pub base_drag_area: f64,
    /// deg: beyond this angle a plate loses its lift.
    pub stall_deg: f64,
    /// Share of the lift left past the stall.
    pub post_stall: f64,
    /// 0..1: how much of the air's torque turns the ship while decoupled; the flight computer holds the rest.
    pub felt_turn: f64,
    /// g: the lift levels off towards this at high speed, for the crew's sake.
    pub max_lift_g: f64,
    /// 0..1: how hard the ship shakes in a full stall.
    pub buffet: f64,
    pub plates: Vec<Plate>,
}

impl HullAir {
    pub fn validate(&self) -> Result<(), String> {
        for (n, v, hi) in [
            ("lift", self.lift, f64::MAX),
            ("face_drag", self.face_drag, f64::MAX),
            ("base_drag_area", self.base_drag_area, f64::MAX),
            ("post_stall", self.post_stall, 1.0),
            ("felt_turn", self.felt_turn, 1.0),
            ("buffet", self.buffet, 1.0),
        ] {
            if !(v >= 0.0 && v <= hi) {
                return Err(format!("hull.{n} {v} out of range"));
            }
        }
        if !(self.max_lift_g > 0.0 && self.max_lift_g.is_finite()) {
            return Err(format!("hull.max_lift_g {} out of range", self.max_lift_g));
        }
        if !(self.stall_deg > 0.0 && self.stall_deg + STALL_FADE_DEG < 90.0) {
            return Err(format!("hull.stall_deg {} out of range", self.stall_deg));
        }
        if !self.centre_of_mass.iter().all(|v| v.is_finite()) {
            return Err("hull.centre_of_mass not finite".into());
        }
        for p in &self.plates {
            let n = DVec3::from(p.normal).length();
            if !(p.at.iter().all(|v| v.is_finite()) && n.is_finite() && n > 1e-6 && p.area >= 0.0 && p.area.is_finite()) {
                return Err(format!("hull plate {}: position, normal or area out of range", p.name));
            }
        }
        Ok(())
    }

    /// Share of the lift kept at this angle (rad).
    fn attached(&self, angle: f64) -> f64 {
        lerp(1.0, self.post_stall, smoothstep(self.stall_deg, self.stall_deg + STALL_FADE_DEG, angle.abs().to_degrees()))
    }

    /// Force (N) and torque (N m) in ship space for an airspeed `v` and turn rate `w` (ship space).
    pub fn forces(&self, v: DVec3, w: DVec3, density: f64) -> (DVec3, DVec3) {
        let half_rho = 0.5 * RHO * density;
        let mut force = -v * v.length() * half_rho * self.base_drag_area;
        let mut torque = DVec3::ZERO;
        let com = DVec3::from(self.centre_of_mass);
        for p in &self.plates {
            let r = DVec3::from(p.at) - com;
            let u = v + w.cross(r);
            let speed2 = u.length_squared();
            if speed2 < 1e-12 {
                continue;
            }
            let dir = u / speed2.sqrt();
            let n = DVec3::from(p.normal).normalize();
            let sin = dir.dot(n).clamp(-1.0, 1.0);
            // The lift is across the airflow, the drag along it.
            let lift = (n - dir * sin) * (self.lift * sin * self.attached(sin.asin()));
            let drag = dir * (self.face_drag * sin * sin);
            let f = -(lift + drag) * (half_rho * speed2 * p.area);
            force += f;
            torque += r.cross(f);
        }
        (force, torque)
    }

    /// 0..1: how far the ship is into a stall, from the angle of its belly to the air. Only a ship that
    /// flies on its air can stall: rising or sinking flat, the air just meets the plates.
    pub fn stall(&self, v: DVec3) -> f64 {
        let speed = v.length();
        if speed < 1.0 {
            return 0.0;
        }
        let angle = (v.y / speed).clamp(-1.0, 1.0).asin().abs().to_degrees();
        let flies = smoothstep(0.5, 0.8, -v.z / speed);
        smoothstep(0.8 * self.stall_deg, self.stall_deg + STALL_FADE_DEG, angle) * flies
    }

    /// m/s² for a force in the airflow `v`: the part across the flow levels off at `max_lift_g`, the drag
    /// along it stays whole, so the limit never turns lift into a push.
    pub fn accel(&self, force: DVec3, v: DVec3, mass: f64) -> DVec3 {
        let (a, max) = (force / mass, self.max_lift_g * G0);
        let along = a.project_onto_normalized(v.normalize_or(DVec3::NEG_Z));
        let across = a - along;
        let g = across.length();
        if g < 1e-9 { along } else { along + across * (max * (g / max).tanh() / g) }
    }

    /// m/s² per direction: the most lift across the nose at this airspeed.
    pub fn best_lift(&self, v: DVec3, density: f64, mass: f64) -> Dirs {
        let (s, c) = self.stall_deg.to_radians().sin_cos();
        let q = 0.5 * RHO * density * v.length_squared();
        let area = |axis: usize| self.plates.iter().map(|p| p.area * DVec3::from(p.normal).normalize()[axis].abs()).sum::<f64>();
        let DVec3 { x: side, y: belly, .. } = self.accel(DVec3::new(area(0), area(1), 0.0) * (q * self.lift * s * c), DVec3::NEG_Z, mass);
        Dirs { forward: 0.0, backward: 0.0, left: side, right: side, up: belly, down: belly }
    }
}

/// The hull's air as accelerations, ship space.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct HullOut {
    /// m/s² the flight computer knows about and flies with.
    pub known: DVec3,
    /// m/s²: the wind's part with wind compensation off.
    pub push: DVec3,
    /// rad/s² the flight computer holds.
    pub turn_hold: DVec3,
    /// rad/s² the pilot feels.
    pub turn_felt: DVec3,
    /// 0..1.
    pub buffet: f64,
}

pub fn step(t: &HullAir, f: &StepState, wind: DVec3, wind_comp: bool, mass: f64, inertia: &Rot) -> HullOut {
    if f.density <= 0.0 {
        return HullOut::default();
    }
    let air = f.inv * (f.v - wind);
    let (force, torque) = t.forces(air, f.w_local, f.density);
    let own = if wind_comp { force } else { t.forces(f.lv, f.w_local, f.density).0 };
    let turn = torque / DVec3::new(inertia.pitch, inertia.yaw, inertia.roll);
    // The air shakes as hard as it could carry: `carries` is the lift it has to give against the ship's
    // weight, so a heavy ship rides thin air calmly at any speed.
    let q = 0.5 * RHO * f.density * air.length_squared();
    let belly: f64 = t.plates.iter().map(|p| p.area * DVec3::from(p.normal).normalize().y.abs()).sum();
    let carries = q * t.lift * t.stall_deg.to_radians().sin() * belly / (mass * G0);
    let pressure = smoothstep(0.3, 2.0, carries);
    let known = t.accel(own, if wind_comp { air } else { f.lv }, mass);
    HullOut { known, push: t.accel(force, air, mass) - known, turn_hold: turn * (1.0 - t.felt_turn), turn_felt: turn * t.felt_turn, buffet: t.stall(air) * pressure * t.buffet }
}
