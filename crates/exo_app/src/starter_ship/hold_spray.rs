//! The extinguisher aboard (#395): who sprays where. What a spray does to a fire is the fire's.
use bevy::math::DVec3;
use bevy::prelude::*;
use item_core::PlayerId;

/// A player sprays, in the ship frame. On the host (or alone) each fixed tick while the spray is on;
/// item, hand and tank are already checked, range and cone are not.
#[derive(Message, Clone, Copy, Debug, PartialEq)]
pub struct HoldSpray {
    pub player: PlayerId,
    pub eye: DVec3,
    /// Not normalised.
    pub look: DVec3,
}

pub fn plugin(app: &mut App) {
    app.add_message::<HoldSpray>();
}
