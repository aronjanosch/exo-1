//! The pilot's stopping estimate for the straight approach (#344). Pure, no Bevy.
//!
//! Only an estimate: v²/(2a) from the closing speed along the approach axis and the braking
//! acceleration the ship can use right now (rated directional braking at the available power
//! fraction, not the commanded deceleration while coasting). Anything that makes it wrong
//! (sideways flight, no braking, moving away, a non-finite input) gives a word instead of a number.

/// Below this speed (m/s) the ship counts as at rest.
pub const REST_SPEED: f64 = 0.05;
/// Share of the speed that must point along the approach axis for the estimate to hold.
/// TODO(initiator): starting value.
pub const MIN_ALIGNMENT: f64 = 0.8;
/// Below this braking acceleration (m/s²) the ship cannot stop in any useful distance.
pub const MIN_BRAKING: f64 = 0.01;
/// Upper bound that keeps every output finite and printable.
pub const MAX_DISTANCE: f64 = 1.0e9;

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Why {
    /// Non-finite input or no snapshot value.
    Unknown,
    /// The supply (and so the braking authority) is not known.
    NoSupply,
    /// Braking acceleration is zero (cut, or the power fraction is 0).
    NoBraking,
    /// Most of the speed is across the approach axis.
    Sideways,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Stopping {
    /// Estimate: `distance` (m) needed to stop, `margin` (m) = signed range - distance. Negative
    /// margin = the ship will go past the marker.
    Estimate { distance: f64, margin: f64 },
    /// Moving away from the marker (closing speed below zero): no stopping distance to give.
    Receding,
    Unavailable(Why),
}

/// `signed_range` m along the approach axis (positive before the marker), `closing_speed` m/s
/// along it (positive closing), `speed` m/s the actual 3D speed, `braking_accel` m/s² usable
/// against the motion (`None` = unknown).
pub fn stopping_estimate(signed_range: f64, closing_speed: f64, speed: f64, braking_accel: Option<f64>) -> Stopping {
    if !signed_range.is_finite() || !closing_speed.is_finite() || !speed.is_finite() {
        return Stopping::Unavailable(Why::Unknown);
    }
    let speed = speed.abs();
    if closing_speed < -REST_SPEED {
        return Stopping::Receding;
    }
    if speed < REST_SPEED && closing_speed.abs() < REST_SPEED {
        return Stopping::Estimate { distance: 0.0, margin: signed_range };
    }
    if closing_speed < REST_SPEED || closing_speed < MIN_ALIGNMENT * speed {
        return Stopping::Unavailable(Why::Sideways);
    }
    let a = match braking_accel {
        None => return Stopping::Unavailable(Why::NoSupply),
        Some(a) if !a.is_finite() => return Stopping::Unavailable(Why::Unknown),
        Some(a) if a < MIN_BRAKING => return Stopping::Unavailable(Why::NoBraking),
        Some(a) => a,
    };
    let distance = (closing_speed * closing_speed / (2.0 * a)).min(MAX_DISTANCE);
    Stopping::Estimate { distance, margin: (signed_range - distance).clamp(-MAX_DISTANCE, MAX_DISTANCE) }
}
