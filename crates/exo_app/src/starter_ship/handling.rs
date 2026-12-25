//! #381: the trial's handling profile, switchable per run for A/B (`--handling=stock|freighter|heavy`).
//!
//! `stock` flies the freighter with the Kackfass-1 type's values unchanged (the prototype's 2 t
//! body, its inertia, thrust, torque and control laws). `freighter` keeps all of that and swaps
//! only the rotation law for `content/ship/starter_trial/handling/sc_angular.json`: the pilot sits
//! about 10 m ahead of this hull's centre of mass (2.9 m in the prototype), so the prototype's
//! turn rates swing the cockpit 3.4 times as far per degree. Mass, thrust and the translation
//! law stay the type's; no other ship sees the profile.
//!
//! `heavy` is a 60 t ship with thrust, turning and air of its own (`handling/heavy/sc_*.json`; the
//! modes stay the type's). The comma key switches to it and back, also in flight.
use crate::controls::{Actions, Tap};
use crate::ship::{RemoteShip, Ship};
use crate::tuning::Tuning;
use bevy::prelude::*;
use flight_core::sc::{angular::AngularTuning, ScTuning};

pub const FREIGHTER_ANGULAR: &str = include_str!("../../../../content/ship/starter_trial/handling/sc_angular.json");

const HEAVY_FILES: [&str; 5] = ["sc_ship.json", "sc_linear.json", "sc_angular.json", "sc_drive.json", "sc_air.json"];
pub const HEAVY: [&str; 5] = [
    include_str!("../../../../content/ship/starter_trial/handling/heavy/sc_ship.json"),
    include_str!("../../../../content/ship/starter_trial/handling/heavy/sc_linear.json"),
    include_str!("../../../../content/ship/starter_trial/handling/heavy/sc_angular.json"),
    include_str!("../../../../content/ship/starter_trial/handling/heavy/sc_drive.json"),
    include_str!("../../../../content/ship/starter_trial/handling/heavy/sc_air.json"),
];

#[derive(Resource, Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Handling {
    #[default]
    Stock,
    Freighter,
    Heavy,
}

impl Handling {
    pub fn parse(s: &str) -> Option<Handling> {
        match s {
            "stock" => Some(Handling::Stock),
            "freighter" => Some(Handling::Freighter),
            "heavy" => Some(Handling::Heavy),
            _ => None,
        }
    }

    pub fn name(self) -> &'static str {
        match self {
            Handling::Stock => "stock",
            Handling::Freighter => "freighter",
            Handling::Heavy => "heavy",
        }
    }

    /// The type's flight values with this profile applied.
    pub fn apply(self, t: &mut ScTuning) -> Result<(), String> {
        self.apply_with(t, &HEAVY)
    }

    fn apply_with<S: AsRef<str>>(self, t: &mut ScTuning, heavy: &[S; 5]) -> Result<(), String> {
        if self == Handling::Freighter {
            let a: AngularTuning = content_core::parse_strict("starter_trial/handling/sc_angular.json", FREIGHTER_ANGULAR)?;
            a.validate().map_err(|e| format!("starter_trial/handling/sc_angular.json: {e}"))?;
            t.angular = a;
        }
        if self == Handling::Heavy {
            let [ship, linear, angular, drive, air] = heavy.each_ref().map(AsRef::as_ref);
            let modes = t.modes.clone();
            *t = ScTuning::from_json([ship, crate::tuning::SC[1], linear, angular, drive, air]).map_err(|e| format!("starter_trial/handling/heavy: {e}"))?;
            t.modes = modes;
        }
        Ok(())
    }
}

pub fn plugin(app: &mut App) {
    app.init_resource::<Handling>();
    app.add_systems(FixedUpdate, switch.in_set(crate::phases::Fx::Drive));
}

/// Keeps the ship on the chosen profile: after the key, after an edited profile file (debug builds) and
/// after a reload of the type's values, which writes them to every ship of the type.
fn switch(mut actions: ResMut<Actions>, mut handling: ResMut<Handling>, tuning: Res<Tuning>, hot: Option<Res<crate::hot_reload::HotReload>>, time: Res<Time>, mut files: Local<Option<[String; 5]>>, mut next: Local<f64>, trial: Res<super::StarterShip>, mut ships: Query<&mut Ship, Without<RemoteShip>>) {
    let first = files.is_none();
    let files = files.get_or_insert_with(|| HEAVY.map(String::from));
    let mut changed = !first && tuning.is_changed();
    if actions.take_tap(Tap::HeavyShip) {
        *handling = if *handling == Handling::Heavy { Handling::Stock } else { Handling::Heavy };
        println!("starter_ship: handling '{}'", handling.name());
        changed = true;
    }
    if let Some(hot) = hot
        && time.elapsed_secs_f64() >= *next
    {
        *next = time.elapsed_secs_f64() + 0.25;
        let dir = hot.dir.join("ship/starter_trial/handling/heavy");
        // A file missing for a moment (an editor saving) keeps the loaded text.
        let now: [String; 5] = std::array::from_fn(|i| std::fs::read_to_string(dir.join(HEAVY_FILES[i])).unwrap_or_else(|_| files[i].clone()));
        if now != *files {
            *files = now;
            changed |= *handling == Handling::Heavy;
        }
    }
    if !changed {
        return;
    }
    let Some(mut ship) = trial.ship.and_then(|e| ships.get_mut(e).ok()) else { return };
    let mut flight = tuning.ship_type.flight.clone();
    match handling.apply_with(&mut flight, files) {
        Ok(()) => ship.sc.tuning = flight,
        Err(e) => println!("tuning: reload refused, old values stay: {e}"),
    }
}
