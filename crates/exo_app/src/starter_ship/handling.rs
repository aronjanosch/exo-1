//! #381: the trial's handling profile, switchable per run for A/B (`--handling=stock|freighter`).
//!
//! `stock` flies the freighter with the Kackfass-1 type's values unchanged (the prototype's 2 t
//! body, its inertia, thrust, torque and control laws). `freighter` keeps all of that and swaps
//! only the rotation law for `content/ship/starter_trial/handling/sc_angular.json`: the pilot sits
//! about 10 m ahead of this hull's centre of mass (2.9 m in the prototype), so the prototype's
//! turn rates swing the cockpit 3.4 times as far per degree. Mass, thrust and the translation
//! law stay the type's; no other ship sees the profile.
use bevy::prelude::*;
use flight_core::sc::{angular::AngularTuning, ScTuning};

pub const FREIGHTER_ANGULAR: &str = include_str!("../../../../content/ship/starter_trial/handling/sc_angular.json");

#[derive(Resource, Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Handling {
    #[default]
    Stock,
    Freighter,
}

impl Handling {
    pub fn parse(s: &str) -> Option<Handling> {
        match s {
            "stock" => Some(Handling::Stock),
            "freighter" => Some(Handling::Freighter),
            _ => None,
        }
    }

    pub fn name(self) -> &'static str {
        match self {
            Handling::Stock => "stock",
            Handling::Freighter => "freighter",
        }
    }

    /// The type's flight values with this profile applied.
    pub fn apply(self, t: &mut ScTuning) -> Result<(), String> {
        if self == Handling::Freighter {
            let a: AngularTuning = content_core::parse_strict("starter_trial/handling/sc_angular.json", FREIGHTER_ANGULAR)?;
            a.validate().map_err(|e| format!("starter_trial/handling/sc_angular.json: {e}"))?;
            t.angular = a;
        }
        Ok(())
    }
}
