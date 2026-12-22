//! The mess's coffee machine (#396): F at its red button brews. Sound only, and only for whoever
//! pressed: nothing goes over the network.
use crate::interact::Usable;
use crate::starter_ship::StarterShip;
use bevy::math::DVec3;
use bevy::prelude::*;

/// The red button and the spout, ship space (`coffee_machine()` in
/// `art/starter_ship/interior_layout.py`).
const BUTTON: DVec3 = DVec3::new(-5.29, 5.30, -3.25);
pub const SPOUT: DVec3 = DVec3::new(-5.2, 5.15, -3.0);
/// From the eye (m), as the ramp panels.
const REACH: f64 = 2.2;

#[derive(Component)]
pub struct CoffeeButton;

/// One button on the player's ship.
pub fn place(mut commands: Commands, trial: Res<StarterShip>, mut buttons: Query<&mut Usable, With<CoffeeButton>>) {
    let Some(ship) = trial.ship else { return };
    match buttons.single_mut() {
        Ok(mut b) => {
            if b.ship != Some(ship) {
                b.ship = Some(ship);
            }
        }
        Err(_) => {
            let usable = Usable { verb: "Brew".into(), name: "coffee".into(), at: BUTTON, ship: Some(ship), reach: REACH, blocked: None };
            commands.spawn((CoffeeButton, usable, Name::new("coffee button")));
        }
    }
}
