//! The ship model over the terrain table (#399): the maths of the landing picture on the helm, without
//! render. A small model of the ship hangs over a field of pins that copies the ground below; the
//! model sinks as the ship sinks, and its feet meet the pins when the ship's feet meet the ground.
//!
//! Table frame (m): x starboard, y up (the planet's up), z aft; the origin lies under the centre of
//! the ship's feet. The picture is level and turns with the ship's heading, nose away from the pilot.
//!
//! Lengths along the table are true to `SCALE`. Heights are not: the last metres before the ground
//! matter most, so `rise` squeezes them logarithmically. Pins and model go through the same function,
//! so the order of heights always holds, and zero stays zero.
use crate::landing_aid::Readout;
use glam::{DQuat, DVec2, DVec3};
use serde::Deserialize;

/// One world metre on the table (m). 1:87, the scale at which the model's feet stand as far from the
/// pad's edge as the ship's own (the model is shorter and wider than the ship).
pub const SCALE: f64 = 1.0 / 87.0;
/// Pins per side and the field's width (m).
pub const PINS: usize = 25;
pub const FIELD: f64 = 0.651;
pub const PITCH: f64 = FIELD / PINS as f64;
/// Heights beyond this (m) look the same: the model hangs at the top of its travel.
pub const TOP_M: f64 = 120.0;

/// What is judged in play (`content/tuning/terrain_table.json`, hot-reloaded).
#[derive(Deserialize, Clone, Copy, Debug, PartialEq)]
#[serde(deny_unknown_fields)]
pub struct TableTuning {
    /// m: the table wakes below the first height over the ground and sleeps above the second.
    pub wake_m: f64,
    pub sleep_m: f64,
    /// s: how far ahead the white cross and the dial's orange hand show the ship.
    pub lead_s: f64,
    /// `rise(h) = rise_m ln(1 + h / squeeze_m)`: how high the model hangs, and how much of its
    /// travel the last metres get.
    pub rise_m: f64,
    pub squeeze_m: f64,
    /// m/s: a landing that sinks faster jams a corner of the table.
    pub jam_sink: f64,
}

impl TableTuning {
    pub fn from_json(s: &str) -> Result<TableTuning, String> {
        let t: TableTuning = content_core::parse_strict("terrain_table.json", s)?;
        let ok = t.wake_m > 0.0 && t.sleep_m > t.wake_m && t.sleep_m <= 2000.0 && (0.0..=30.0).contains(&t.lead_s) && t.rise_m > 0.0 && t.rise_m <= 0.2 && t.squeeze_m >= 0.1 && t.squeeze_m <= 1000.0 && t.jam_sink > 0.0 && t.jam_sink <= 100.0;
        if !ok {
            return Err(format!("terrain_table.json: out of range (sleep_m above wake_m, rise_m up to 0.2, squeeze_m from 0.1): {t:?}"));
        }
        Ok(t)
    }

    /// World height (m, signed) to height on the table (m).
    pub fn rise(&self, h: f64) -> f64 {
        if h.is_nan() {
            return self.rise(TOP_M);
        }
        h.signum() * self.rise_m * (1.0 + h.abs().min(TOP_M) / self.squeeze_m).ln()
    }

    /// How much steeper than the table's own scale heights are drawn at `h`; at least true to scale.
    fn steeper(&self, h: f64) -> f64 {
        (self.rise_m / (self.squeeze_m + h.max(0.0)) / SCALE).max(1.0)
    }
}

/// The model's feet on the table (m; x starboard, y nose), from `art/starter_ship/cockpit_ui.py`.
pub const MODEL_FEET: [DVec2; 4] = [DVec2::new(-0.085, 0.075), DVec2::new(0.085, 0.075), DVec2::new(-0.085, -0.090), DVec2::new(0.085, -0.090)];

/// Middle of pin `i` (row by row, port to starboard, nose row first) on the table: x starboard, y nose.
pub fn pin_at(i: usize) -> DVec2 {
    let c = (PINS as f64 - 1.0) * 0.5;
    DVec2::new((i % PINS) as f64 - c, c - (i / PINS) as f64) * PITCH
}

/// The model's attitude on the table. Near the ground its lean grows by the same factor as the
/// ground's slope does there, so a ship standing on a slope stands on the pins with all feet.
pub fn attitude(t: &TableTuning, rot: DQuat, up: DVec3, height: f64) -> DQuat {
    let (right, nose) = crate::landing_aid::horizon_basis(rot, up);
    let level = DQuat::from_mat3(&glam::DMat3::from_cols(right, up, -nose));
    let q = level.inverse() * rot;
    let lean = q * DVec3::Y;
    let Some(axis) = DVec3::Y.cross(lean).try_normalize() else { return q };
    let (sin, cos) = (DVec3::Y.cross(lean).length(), lean.y);
    let (from, to) = (sin.atan2(cos), (sin * t.steeper(height)).atan2(cos));
    (DQuat::from_axis_angle(axis, to - from) * q).normalize()
}

/// Height of the model's sole plane origin over the table (m): the lowest foot hangs `rise(height)`
/// over the highest pin under a foot. `pin` gives the table height of the pins at a point.
pub fn lift(t: &TableTuning, attitude: DQuat, height: f64, pin: impl Fn(DVec2) -> f64) -> f64 {
    let under = MODEL_FEET
        .iter()
        .map(|f| {
            let p = attitude * DVec3::new(f.x, 0.0, -f.y);
            pin(DVec2::new(p.x, -p.z)) - p.y
        })
        .fold(f64::NEG_INFINITY, f64::max);
    under + t.rise(height.max(0.0))
}

/// Marks on a pin, each 0..1 (between them a mark is moving from pin to pin).
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Marks {
    /// Inside the pad.
    pub pad: f64,
    /// The pad's edge; or, for a pad off the table, the pins at the rim towards it.
    pub ring: f64,
    /// The cross over the point the ship drifts to within `lead_s`.
    pub cross: f64,
    /// Straight below the model, as if lit from above: the gap between the two is the height.
    pub shadow: bool,
}

/// The shadow's half width and its ends ahead and behind (m on the table).
const SHADOW: (f64, f64, f64) = (0.105, 0.095, -0.115);

/// The marks of the pin at `p` (table, m).
pub fn marks(t: &TableTuning, p: DVec2, r: &Readout) -> Marks {
    let near = |d: f64, half: f64| ((half - d.abs()) / PITCH + 0.5).clamp(0.0, 1.0);
    let rim = FIELD * 0.5 - PITCH * 0.5;
    let mut m = Marks { shadow: p.x.abs() < SHADOW.0 && p.y < SHADOW.1 && p.y > SHADOW.2, ..Default::default() };
    if let Some(pad) = r.pad {
        let (at, radius) = (pad.at * SCALE, pad.radius * SCALE);
        let d = p.distance(at);
        let beyond = at.abs().max_element() - rim;
        if beyond > radius * 0.5 {
            // Most of the ring is off the table: a bar of pins at the rim says where.
            let edge = at * (rim / at.abs().max_element());
            m.ring = near(p.distance(edge), PITCH * 1.6);
        } else {
            m.pad = near((d - radius).max(0.0), 0.0) * 2.0;
            m.pad = m.pad.min(1.0);
            m.ring = near(d - radius, PITCH * 0.5);
        }
    }
    let ahead = (r.drift * t.lead_s * SCALE).clamp(DVec2::splat(-rim), DVec2::splat(rim));
    let off = p - ahead;
    m.cross = near(off.x, PITCH * 0.5).max(near(off.y, PITCH * 0.5));
    m
}

/// The corner a hard landing jams: 1 bow port, 2 bow starboard, 3 stern port, 4 stern starboard. It is the
/// foot that hit first; a ship that came down flat jams the corner it drifted towards.
pub fn hit_corner(r: &Readout) -> u8 {
    let known = || r.feet.iter().filter_map(|f| f.clearance.map(|c| (c, f.at)));
    let low = known().fold(f64::INFINITY, |m, (c, _)| m.min(c));
    let high = known().fold(f64::NEG_INFINITY, |m, (c, _)| m.max(c));
    let first = known().min_by(|a, b| a.0.total_cmp(&b.0)).filter(|_| high - low > 0.05);
    let to = first.map_or(r.drift, |(_, at)| at);
    1 + (to.x > 0.0) as u8 + 2 * (to.y < 0.0) as u8
}

/// How far from its corner a jam reaches (m on the table): clear of the pad's ring and the model's feet when
/// the ship is over the pad, so it never decides a landing.
const JAM_REACH: f64 = 0.19;

/// Pin `i` in a jam at `corner` (0: none): how firmly it is stuck, 0..1, and how far off its rest (m).
pub fn jam(corner: u8, i: usize) -> (f64, f64) {
    if !(1..=4).contains(&corner) {
        return (0.0, 0.0);
    }
    let side = |plus: bool| if plus { FIELD * 0.5 } else { -FIELD * 0.5 };
    let at = DVec2::new(side((corner - 1) & 1 == 1), side(corner <= 2));
    let stuck = ((JAM_REACH - pin_at(i).distance(at)) / PITCH).clamp(0.0, 1.0);
    // Any fixed scatter will do: the same crooked pins on every screen.
    let scatter = ((i as u32).wrapping_mul(2_654_435_761) >> 16) as f64 / 65_535.0;
    (stuck, scatter * 0.095 - 0.045)
}

/// The height dial's hand (deg clockwise from 12 o'clock) at `h` metres: 0 at -130, 200 at +130.
pub fn dial_deg(h: f64) -> f64 {
    let h = if h.is_finite() { h.clamp(0.0, 200.0) } else { 200.0 };
    -130.0 + 260.0 * (1.0 + h / 2.0).ln() / 101f64.ln()
}

/// The speed dial's hand at `v` m/s: 0 at -130, 800 (the travel mode's top) at +130, wide below 20.
pub fn speed_deg(v: f64) -> f64 {
    let v = if v.is_finite() { v.clamp(0.0, 800.0) } else { 800.0 };
    -130.0 + 260.0 * (1.0 + v / 5.0).ln() / 161f64.ln()
}

/// Height `lead_s` from now at the present sink rate (m): the dial's orange hand.
pub fn height_ahead(t: &TableTuning, height: f64, descent: f64) -> f64 {
    (height - descent * t.lead_s).max(0.0)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::f64::consts::PI;

    fn t() -> TableTuning {
        TableTuning::from_json(include_str!("../../../content/tuning/terrain_table.json")).unwrap()
    }

    #[test]
    fn the_models_feet_touch_the_pins_exactly_when_the_ship_touches() {
        let ground = |p: DVec2| 0.02 * (p.x * 40.0).sin() + 0.1 * p.y;
        for rot in [DQuat::IDENTITY, DQuat::from_rotation_x(0.12), DQuat::from_rotation_z(-0.2), DQuat::from_rotation_y(2.0) * DQuat::from_rotation_x(-0.1)] {
            let gap = |h: f64| {
                let q = attitude(&t(), rot, DVec3::Y, h);
                let y = lift(&t(), q, h, ground);
                MODEL_FEET
                    .iter()
                    .map(|f| {
                        let p = q * DVec3::new(f.x, 0.0, -f.y);
                        y + p.y - ground(DVec2::new(p.x, -p.z))
                    })
                    .fold(f64::INFINITY, f64::min)
            };
            assert!(gap(0.0).abs() < 1e-12);
            assert!(gap(0.3) > 0.005 && gap(3.0) > gap(0.3) && gap(40.0) > gap(3.0));
        }
    }

    #[test]
    fn a_ship_standing_on_a_slope_stands_on_the_pins() {
        // 6 deg nose up on ground that rises 6 deg ahead: the drawn slope and the drawn lean agree.
        let a = 6f64.to_radians();
        let q = attitude(&t(), DQuat::from_rotation_y(1.0) * DQuat::from_rotation_x(a), DVec3::Y, 0.0);
        let ahead = q * DVec3::NEG_Z;
        let lean = ahead.y / -ahead.z;
        let drawn = t().rise(0.5) / (0.5 / a.tan() * SCALE);
        assert!((lean / drawn - 1.0).abs() < 0.12, "lean {lean:.3}, ground {drawn:.3}");
        assert!(ahead.y > 0.0, "nose up stays nose up");
    }

    #[test]
    fn every_attitude_and_height_is_finite_and_upside_down_stays_so() {
        for k in 0..64 {
            let a = k as f64 * PI / 16.0;
            let rot = DQuat::from_rotation_y(a) * DQuat::from_rotation_x(a * 0.7) * DQuat::from_rotation_z(a * 1.3);
            for h in [0.0, 5.0, f64::INFINITY, f64::NAN] {
                let q = attitude(&t(), rot, DVec3::Y, h);
                assert!(q.is_finite() && lift(&t(), q, h, |_| 0.0).is_finite());
                assert_eq!((q * DVec3::Y).y > 1e-9, (rot * DVec3::Y).y > 1e-9);
            }
            assert!(t().rise(f64::NAN).is_finite() && dial_deg(f64::NAN).is_finite() && speed_deg(f64::NAN).is_finite());
        }
    }

    fn landing(clearances: [f64; 4], drift: DVec2) -> Readout {
        let at = [DVec2::new(-4.0, 6.0), DVec2::new(4.0, 6.0), DVec2::new(-4.0, -6.0), DVec2::new(4.0, -6.0)];
        let feet = at.into_iter().zip(clearances).map(|(at, c)| crate::landing_aid::Foot { at, clearance: Some(c), state: crate::landing_aid::FootState::Clear }).collect();
        Readout { feet, height: Some(0.0), descent: 4.0, drift, heading_deg: None, slope_deg: None, downhill: None, pad: None }
    }

    #[test]
    fn the_foot_that_hits_first_jams_its_corner_and_a_flat_landing_the_corner_ahead() {
        for hit in 0..4 {
            let mut c = [0.4; 4];
            c[hit] = 0.0;
            assert_eq!(hit_corner(&landing(c, DVec2::ZERO)), hit as u8 + 1);
        }
        assert_eq!(hit_corner(&landing([0.0; 4], DVec2::new(2.0, -1.0))), 4);
    }

    #[test]
    fn a_jam_leaves_the_middle_of_the_table_alone() {
        for corner in 1..=4 {
            let stuck: Vec<usize> = (0..PINS * PINS).filter(|&i| jam(corner, i).0 > 0.0).collect();
            assert!(stuck.len() > 20, "corner {corner}: {} pins", stuck.len());
            // The pad's ring for a centred ship: 10 m.
            assert!(stuck.iter().all(|&i| pin_at(i).length() > 10.0 * SCALE + PITCH), "corner {corner} reaches the pad");
        }
        assert!((0..PINS * PINS).all(|i| jam(0, i) == (0.0, 0.0)));
    }
}
