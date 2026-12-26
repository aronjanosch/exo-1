//! The SC model's tuning: one file per stage in each `content/ship/<type>/` folder. All values TODO(initiator); none are taken from Star Citizen.
use super::{air::AirTuning, angular::AngularTuning, drive::DriveTuning, knock::KnockTuning, linear::LinearTuning, modes::ModeTuning};
use crate::limits::{Dirs, Rot};
use serde::Deserialize;

/// The ship's body (`sc_ship.json`): mass, inertia and what its thrusters give.
#[derive(Deserialize, Clone, Debug, PartialEq)]
#[serde(deny_unknown_fields)]
pub struct ShipBody {
    /// kg.
    pub mass: f64,
    /// kg m² about the ship's axes (pitch about x, yaw about y, roll about z).
    pub inertia: Rot,
    /// N per direction in vacuum, all thrusters that push that way together.
    pub thrust: Dirs,
    /// N m per rotation axis, both directions.
    pub torque: Rot,
    /// m, ship space: where cargo locked on the cabin floor weighs (its centre), for the inertia
    /// it adds.
    pub cargo_point: [f64; 3],
    /// With lift first (`ScShip::set_lift_first`): the lift gets this many times the supply's share. A
    /// heavy ship has less thrust to spare per weight and would drop like a stone on batteries.
    #[serde(default = "one")]
    pub weak_lift_gain: f64,
    /// What a crash does to the engines. Without it: nothing.
    #[serde(default)]
    pub knock: Option<KnockTuning>,
}

fn one() -> f64 {
    1.0
}

impl ShipBody {
    pub fn validate(&self) -> Result<(), String> {
        if !(self.mass > 0.0 && self.mass.is_finite()) {
            return Err(format!("mass {} out of range", self.mass));
        }
        if !(self.weak_lift_gain >= 1.0 && self.weak_lift_gain.is_finite()) {
            return Err(format!("weak_lift_gain {} out of range", self.weak_lift_gain));
        }
        if let Some(k) = &self.knock {
            k.validate()?;
        }
        self.inertia.validate("inertia")?;
        self.thrust.validate("thrust")?;
        self.torque.validate("torque")?;
        if !self.cargo_point.iter().all(|v| v.is_finite()) {
            return Err(format!("cargo_point {:?} out of range", self.cargo_point));
        }
        Ok(())
    }
}

impl Default for ShipBody {
    fn default() -> Self {
        let m = 2000.0;
        let (w, h, d): (f64, f64, f64) = (4.6, 3.2, 8.3);
        let inertia = Rot { pitch: m / 12.0 * (h * h + d * d), yaw: m / 12.0 * (w * w + d * d), roll: m / 12.0 * (w * w + h * h) };
        ShipBody {
            mass: m,
            inertia,
            thrust: Dirs { forward: 60.0 * m, backward: 40.0 * m, left: 24.0 * m, right: 24.0 * m, up: 50.0 * m, down: 30.0 * m },
            torque: Rot { pitch: 8.0 * inertia.pitch, yaw: 8.0 * inertia.yaw, roll: 14.0 * inertia.roll },
            cargo_point: [0.0, -1.2, 0.0],
            weak_lift_gain: 1.0,
            knock: None,
        }
    }
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct ScTuning {
    pub ship: ShipBody,
    pub modes: ModeTuning,
    pub linear: LinearTuning,
    pub angular: AngularTuning,
    pub drive: DriveTuning,
    pub air: AirTuning,
}

pub const FILES: [&str; 6] = ["sc_ship.json", "sc_modes.json", "sc_linear.json", "sc_angular.json", "sc_drive.json", "sc_air.json"];

impl ScTuning {
    pub fn from_json(texts: [&str; 6]) -> Result<ScTuning, String> {
        fn one<T: serde::de::DeserializeOwned>(name: &str, s: &str, check: impl Fn(&T) -> Result<(), String>) -> Result<T, String> {
            let t: T = content_core::parse_strict(name, s)?;
            check(&t).map_err(|e| format!("{name}: {e}"))?;
            Ok(t)
        }
        Ok(ScTuning {
            ship: one(FILES[0], texts[0], ShipBody::validate)?,
            modes: one(FILES[1], texts[1], ModeTuning::validate)?,
            linear: one(FILES[2], texts[2], LinearTuning::validate)?,
            angular: one(FILES[3], texts[3], AngularTuning::validate)?,
            drive: one(FILES[4], texts[4], DriveTuning::validate)?,
            air: one(FILES[5], texts[5], AirTuning::validate)?,
        })
    }
}
