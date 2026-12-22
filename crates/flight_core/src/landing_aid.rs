//! Landing aid (#378): what the retractable cockpit instrument shows in landing mode, from local
//! data only (the ship's state, the ground under each foot by a ray down, the nearest pad). No
//! render: the glue draws it as a small physical scope.
//!
//! Everything is ship-relative and top-down: x to starboard, y towards the nose, both flattened
//! onto the local horizon (the planet's up at the ship), so the picture does not tilt when the
//! ship pitches or rolls.
use glam::{DQuat, DVec2, DVec3};

/// A foot this close to the ground (m, along up) counts as touching.
pub const CONTACT_M: f64 = 0.10;
/// Closer than this (m) a foot shows amber: about to touch.
pub const NEAR_M: f64 = 2.0;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FootState {
    Contact,
    Near,
    Clear,
    /// No ground found under the foot (ray missed: too high, or terrain not loaded).
    Unknown,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Foot {
    /// Top-down, ship-relative (m): x starboard, y nose.
    pub at: DVec2,
    /// Height of the foot over the ground along up (m), unknown when the ray missed.
    pub clearance: Option<f64>,
    pub state: FootState,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct PadMark {
    /// Pad centre, top-down ship-relative (m), from the footprint's centre.
    pub at: DVec2,
    pub radius: f64,
    /// Every foot inside the pad's circle.
    pub feet_on_pad: bool,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Readout {
    pub feet: Vec<Foot>,
    /// Lowest foot's height over the ground (m); unknown when no foot found ground.
    pub height: Option<f64>,
    /// Vertical speed along up (m/s, + is down).
    pub descent: f64,
    /// Horizontal velocity, ship-relative top-down (m/s, x starboard, y nose).
    pub drift: DVec2,
    /// Compass heading of the nose (deg, 0 north, 90 east); unknown at a pole or with no north.
    pub heading_deg: Option<f64>,
    /// Slope of the ground under the feet (deg); unknown with fewer than three known feet.
    pub slope_deg: Option<f64>,
    /// Downhill direction of that slope, top-down ship-relative (unit), when there is one.
    pub downhill: Option<DVec2>,
    pub pad: Option<PadMark>,
}

/// One tick's inputs. Feet are in the ship frame (x starboard, y up, z aft; their support points).
pub struct Input<'a> {
    pub pos: DVec3,
    pub rot: DQuat,
    pub vel: DVec3,
    pub up: DVec3,
    /// The planet's north at the ship (unit, any length; None: none, e.g. at a pole).
    pub north: Option<DVec3>,
    pub feet: &'a [DVec3],
    /// Ground clearance of each foot along -up (m), from a ray down; None when it missed.
    pub ground: &'a [Option<f64>],
    /// Nearest pad: centre (world) and radius (m).
    pub pad: Option<(DVec3, f64)>,
}

/// The horizon basis at the ship: (starboard, nose) flattened onto the plane normal to up.
pub fn horizon_basis(rot: DQuat, up: DVec3) -> (DVec3, DVec3) {
    let flat = |d: DVec3| {
        let f = d - up * d.dot(up);
        (f.length_squared() > 1e-9).then(|| f.normalize())
    };
    // Nose straight up or down: the belly or the back gives the heading instead.
    let nose = flat(rot * DVec3::NEG_Z).or_else(|| flat(rot * DVec3::NEG_Y)).or_else(|| flat(rot * DVec3::Y)).unwrap_or_else(|| up.any_orthonormal_vector());
    (nose.cross(up).normalize(), nose)
}

pub fn readout(i: &Input) -> Readout {
    let up = i.up.normalize_or(DVec3::Y);
    let (right, nose) = horizon_basis(i.rot, up);
    let top = |w: DVec3| DVec2::new(w.dot(right), w.dot(nose));
    let centre = if i.feet.is_empty() { DVec3::ZERO } else { i.feet.iter().copied().sum::<DVec3>() / i.feet.len() as f64 };
    let world = |p: DVec3| i.pos + i.rot * p;
    let feet: Vec<Foot> = i
        .feet
        .iter()
        .enumerate()
        .map(|(k, &p)| {
            let clearance = i.ground.get(k).copied().flatten().filter(|c| c.is_finite());
            let state = match clearance {
                None => FootState::Unknown,
                Some(c) if c <= CONTACT_M => FootState::Contact,
                Some(c) if c <= NEAR_M => FootState::Near,
                Some(_) => FootState::Clear,
            };
            Foot { at: top(i.rot * (p - centre)), clearance, state }
        })
        .collect();
    let height = feet.iter().filter_map(|f| f.clearance).reduce(f64::min);
    let vel = if i.vel.is_finite() { i.vel } else { DVec3::ZERO };
    let descent = -vel.dot(up);
    let drift = top(vel);
    let heading_deg = i.north.and_then(|n| {
        let n = n - up * n.dot(up);
        if n.length_squared() < 1e-9 {
            return None;
        }
        let n = n.normalize();
        let east = n.cross(up);
        Some(nose.dot(east).atan2(nose.dot(n)).to_degrees().rem_euclid(360.0))
    });
    // The ground points under the known feet (relative to the footprint centre, so planet-sized
    // coordinates do not eat the precision); a plane through them (Newell's normal over the feet
    // in order around the footprint) gives the slope.
    let mut ground: Vec<(f64, DVec3)> = i
        .feet
        .iter()
        .zip(&feet)
        .filter_map(|(&p, f)| f.clearance.map(|c| (f.at.y.atan2(f.at.x), i.rot * (p - centre) - up * c)))
        .collect();
    let (slope_deg, downhill) = if ground.len() >= 3 {
        ground.sort_by(|a, b| a.0.total_cmp(&b.0));
        let mut n = DVec3::ZERO;
        for k in 0..ground.len() {
            let (a, b) = (ground[k].1, ground[(k + 1) % ground.len()].1);
            n += (a - b).cross(a + b);
        }
        let n = if n.dot(up) < 0.0 { -n } else { n };
        match n.try_normalize() {
            Some(n) => {
                let slope = n.dot(up).clamp(-1.0, 1.0).acos().to_degrees();
                let d = top(n);
                (Some(slope), d.try_normalize())
            }
            None => (None, None),
        }
    } else {
        (None, None)
    };
    let pad = i.pad.filter(|(c, r)| c.is_finite() && r.is_finite()).map(|(c, radius)| {
        let at = top(c - world(centre));
        let feet_on_pad = !feet.is_empty() && feet.iter().all(|f| (f.at - at).length() <= radius);
        PadMark { at, radius, feet_on_pad }
    });
    Readout { feet, height, descent, drift, heading_deg, slope_deg, downhill, pad }
}

#[cfg(test)]
mod tests {
    use super::*;

    const FEET: [DVec3; 4] = [DVec3::new(-4.6, 0.0, -7.8), DVec3::new(4.6, 0.0, -7.8), DVec3::new(-4.6, 0.0, 10.6), DVec3::new(4.6, 0.0, 10.6)];

    fn input<'a>(pos: DVec3, rot: DQuat, ground: &'a [Option<f64>]) -> Input<'a> {
        Input { pos, rot, vel: DVec3::ZERO, up: DVec3::Y, north: Some(DVec3::NEG_Z), feet: &FEET, ground, pad: None }
    }

    #[test]
    fn feet_are_top_down_ship_relative_and_their_states_follow_the_clearance() {
        let g = [Some(0.05), Some(1.0), Some(5.0), None];
        let r = readout(&input(DVec3::new(0.0, 5.0, 0.0), DQuat::IDENTITY, &g));
        // Front feet (z -7.8) are towards the nose (+y); starboard (+x) stays +x.
        assert!(r.feet[0].at.y > 0.0 && r.feet[0].at.x < 0.0);
        assert!(r.feet[1].at.x > 0.0);
        let states: Vec<_> = r.feet.iter().map(|f| f.state).collect();
        assert_eq!(states, vec![FootState::Contact, FootState::Near, FootState::Clear, FootState::Unknown]);
        assert_eq!(r.height, Some(0.05));
    }

    #[test]
    fn unknown_ground_stays_unknown_never_zero() {
        let g = [None; 4];
        let r = readout(&input(DVec3::ZERO, DQuat::IDENTITY, &g));
        assert_eq!(r.height, None);
        assert_eq!(r.slope_deg, None);
        assert!(r.feet.iter().all(|f| f.state == FootState::Unknown));
    }

    #[test]
    fn descent_and_drift_are_ship_relative_on_the_horizon() {
        // Ship turned 90 deg to the left (nose to -x world), sinking 2 m/s and sliding to world -x.
        let rot = DQuat::from_rotation_y(std::f64::consts::FRAC_PI_2);
        let g = [Some(3.0); 4];
        let mut i = input(DVec3::ZERO, rot, &g);
        i.vel = DVec3::new(-1.5, -2.0, 0.0);
        let r = readout(&i);
        assert!((r.descent - 2.0).abs() < 1e-9);
        assert!((r.drift.y - 1.5).abs() < 1e-9 && r.drift.x.abs() < 1e-9, "drift {:?}: moving along the nose", r.drift);
        assert!((r.heading_deg.unwrap() - 270.0).abs() < 1e-6, "nose west: {:?}", r.heading_deg);
        // A pitched and rolled ship gives the same top-down picture.
        let tilted = rot * DQuat::from_rotation_x(0.3) * DQuat::from_rotation_z(0.2);
        let mut j = input(DVec3::ZERO, tilted, &g);
        j.vel = i.vel;
        let t = readout(&j);
        assert!((t.drift - r.drift).length() < 1e-9);
    }

    #[test]
    fn slope_from_the_feet_with_its_downhill_side() {
        // Ground drops 1 m over the 9.2 m between port and starboard feet: starboard is lower.
        let g = [Some(1.0), Some(2.0), Some(1.0), Some(2.0)];
        let r = readout(&input(DVec3::new(0.0, 5.0, 0.0), DQuat::IDENTITY, &g));
        let want = (1.0f64 / 9.2).atan().to_degrees();
        assert!((r.slope_deg.unwrap() - want).abs() < 1e-6, "{:?} vs {want}", r.slope_deg);
        assert!(r.downhill.unwrap().x > 0.99, "downhill to starboard: {:?}", r.downhill);
        let flat = readout(&input(DVec3::ZERO, DQuat::IDENTITY, &[Some(1.0); 4]));
        assert!(flat.slope_deg.unwrap() < 1e-9);
    }

    #[test]
    fn pad_relation_and_feet_on_pad() {
        let g = [Some(1.0); 4];
        let mut i = input(DVec3::ZERO, DQuat::IDENTITY, &g);
        // Footprint centre at ship z 1.4; pad 20 m ahead of it.
        i.pad = Some((DVec3::new(0.0, 0.0, 1.4 - 20.0), 15.0));
        let r = readout(&i);
        let p = r.pad.unwrap();
        assert!((p.at - DVec2::new(0.0, 20.0)).length() < 1e-9);
        assert!(!p.feet_on_pad);
        i.pad = Some((DVec3::new(0.0, 0.0, 1.4), 15.0));
        assert!(readout(&i).pad.unwrap().feet_on_pad);
    }

    #[test]
    fn no_nan_for_odd_poses() {
        let g = [Some(1.0), None, Some(f64::NAN), Some(2.0)];
        for rot in [DQuat::from_rotation_x(std::f64::consts::FRAC_PI_2), DQuat::from_rotation_x(-std::f64::consts::FRAC_PI_2), DQuat::from_rotation_z(std::f64::consts::PI)] {
            let mut i = input(DVec3::ZERO, rot, &g);
            i.vel = DVec3::new(f64::NAN, 0.0, 0.0);
            i.north = Some(DVec3::Y);
            let r = readout(&i);
            assert!(r.descent.is_finite() && r.drift.is_finite());
            assert!(r.feet.iter().all(|f| f.at.is_finite()));
            assert_eq!(r.heading_deg, None, "north along up: no heading");
            assert!(r.slope_deg.is_none_or(|s| s.is_finite()));
        }
    }
}
