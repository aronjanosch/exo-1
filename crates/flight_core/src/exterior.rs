//! Exterior view of the own ship (#378): a third-person camera that orbits the hull while the pilot
//! sits at the helm. An extra option beside the first-person cockpit, never needed to fly.
//!
//! The camera looks at a pivot on the hull from a distance that grows with the hull's size. Its
//! yaw follows the ship's heading (behind the stern by default), its pitch is held against the
//! planet's horizon, so the horizon stays level while the ship rolls. Free-look adds a yaw and
//! pitch offset; it never feeds the flight controls (the glue routes the mouse either to the
//! stick or to this view, not both).
use glam::{DQuat, DVec2, DVec3};

/// Default look-down onto the hull (rad above the horizon, camera above the ship).
pub const DEFAULT_PITCH: f64 = 0.30;
/// Free-look pitch range (rad): from a little below the horizon to nearly overhead. Never
/// straight up or down, so the view's up stays defined.
pub const PITCH_MIN: f64 = -0.15;
pub const PITCH_MAX: f64 = 1.40;
/// Camera distance per metre of hull radius. TODO(initiator): by feel.
pub const DISTANCE_PER_RADIUS: f64 = 2.2;
/// Clearance the camera keeps above the ground (m).
pub const GROUND_CLEAR: f64 = 1.5;
/// Free-look turn per mouse count (rad). TODO(initiator): by feel.
pub const LOOK_PER_COUNT: f64 = 0.004;

/// Which view the seated pilot has.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct ExteriorView {
    pub on: bool,
    /// Free-look offset: yaw around the planet's up (rad, + turns the camera to port of the
    /// stern), pitch above the horizon (rad).
    pub yaw: f64,
    pub pitch: f64,
}

impl ExteriorView {
    /// The view key: only a seated pilot switches; standing up or leaving the seat returns to
    /// first person (`update`). Switching in resets the free-look to behind the stern.
    pub fn toggle(&mut self, seated: bool) {
        if !seated {
            self.on = false;
            return;
        }
        if self.on {
            self.on = false;
        } else {
            *self = ExteriorView { on: true, yaw: 0.0, pitch: DEFAULT_PITCH };
        }
    }

    /// Called every tick: the exterior view lasts only while the pilot sits.
    pub fn update(&mut self, seated: bool) {
        if !seated {
            self.on = false;
        }
    }

    /// Free-look: mouse counts (x right, y down) turn the camera around the hull.
    pub fn look(&mut self, counts: DVec2) {
        if !self.on || !counts.is_finite() {
            return;
        }
        self.yaw = (self.yaw - counts.x * LOOK_PER_COUNT).rem_euclid(std::f64::consts::TAU);
        self.pitch = (self.pitch + counts.y * LOOK_PER_COUNT).clamp(PITCH_MIN, PITCH_MAX);
    }
}

/// Distance from the pivot for a hull of bounding radius `radius` (m).
pub fn distance(radius: f64) -> f64 {
    radius.max(2.0) * DISTANCE_PER_RADIUS
}

/// Camera pose: `pivot` (world), the ship's rotation, the planet's up there, the view's offsets
/// and the wanted distance. `clear(p)` says whether a camera at world point `p` is free (above the
/// ground, outside the terrain); the camera moves in along its line to the pivot until it is.
/// Returns the position and a rotation looking at the pivot with the planet's up as up.
pub fn pose(pivot: DVec3, ship_rot: DQuat, up: DVec3, v: &ExteriorView, dist: f64, clear: impl Fn(DVec3) -> bool) -> (DVec3, DQuat) {
    let up = up.normalize_or(DVec3::Y);
    // The stern direction, flattened onto the horizon (a ship pointing straight up or down falls
    // back to its belly direction, so the camera still has a heading).
    let flat = |d: DVec3| {
        let f = d - up * d.dot(up);
        (f.length_squared() > 1e-6).then(|| f.normalize())
    };
    let back = flat(ship_rot * DVec3::Z).or_else(|| flat(ship_rot * DVec3::NEG_Y)).unwrap_or_else(|| up.any_orthonormal_vector());
    let dist = if dist.is_finite() { dist.max(0.5) } else { 0.5 };
    let along = |pitch: f64| (DQuat::from_axis_angle(up, v.yaw) * back * pitch.cos() + up * pitch.sin()).normalize();
    // From the wanted distance in towards the pivot, the first free point: under a low orbit the
    // ground pulls the camera in instead of the camera going into it. If the whole line is blocked
    // (the pivot itself near the ground), the camera rises in pitch until a line is free.
    let steps = (dist / 0.5).ceil().max(1.0) as usize;
    let mut pitch = v.pitch.clamp(PITCH_MIN, PITCH_MAX);
    loop {
        let out = along(pitch);
        if let Some(d) = (0..steps).map(|i| dist * (steps - i) as f64 / steps as f64).find(|&d| clear(pivot + out * d)) {
            return (pivot + out * d, look_at(-out, up));
        }
        if pitch >= PITCH_MAX {
            return (pivot + out * dist, look_at(-out, up));
        }
        pitch = (pitch + 0.1).min(PITCH_MAX);
    }
}

/// Rotation whose -z looks along `fwd` with `up` as near up as possible.
fn look_at(fwd: DVec3, up: DVec3) -> DQuat {
    let f = fwd.normalize();
    let mut right = f.cross(up);
    if right.length_squared() < 1e-9 {
        right = f.any_orthonormal_vector();
    }
    let right = right.normalize();
    let u = right.cross(f);
    DQuat::from_mat3(&glam::DMat3::from_cols(right, u, -f)).normalize()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn seated_on() -> ExteriorView {
        let mut v = ExteriorView::default();
        v.toggle(true);
        v
    }

    #[test]
    fn only_a_seated_pilot_switches_and_standing_up_returns_to_first_person() {
        let mut v = ExteriorView::default();
        v.toggle(false);
        assert!(!v.on, "on foot the key does nothing");
        v.toggle(true);
        assert!(v.on);
        v.toggle(true);
        assert!(!v.on, "the key switches back");
        v.toggle(true);
        v.update(true);
        assert!(v.on);
        v.update(false);
        assert!(!v.on, "standing up ends the exterior view");
        v.toggle(true);
        v.toggle(false);
        assert!(!v.on, "the key while not seated never leaves it on");
    }

    #[test]
    fn switching_in_starts_behind_the_stern_and_free_look_moves_only_the_view() {
        let mut v = seated_on();
        assert_eq!((v.yaw, v.pitch), (0.0, DEFAULT_PITCH));
        v.look(DVec2::new(100.0, -50.0));
        assert!(v.yaw != 0.0 && v.pitch < DEFAULT_PITCH);
        // Back in, the offsets are reset.
        v.toggle(true);
        v.toggle(true);
        assert_eq!((v.yaw, v.pitch), (0.0, DEFAULT_PITCH));
        // Off, free-look is ignored.
        let mut off = ExteriorView::default();
        off.look(DVec2::new(100.0, 100.0));
        assert_eq!(off, ExteriorView::default());
    }

    #[test]
    fn default_pose_is_behind_and_above_the_stern_looking_at_the_pivot() {
        let v = seated_on();
        let (p, r) = pose(DVec3::ZERO, DQuat::IDENTITY, DVec3::Y, &v, 30.0, |_| true);
        assert!((p.length() - 30.0).abs() < 1e-9);
        assert!(p.z > 20.0 && p.y > 5.0, "behind (+z) and above: {p}");
        let look = r * DVec3::NEG_Z;
        assert!(look.dot(-p.normalize()) > 0.9999, "looks at the pivot");
        assert!((r * DVec3::X).dot(DVec3::Y).abs() < 1e-9, "horizon level");
    }

    #[test]
    fn the_horizon_stays_level_while_the_ship_rolls_and_the_view_follows_the_heading() {
        let v = seated_on();
        let rolled = DQuat::from_rotation_y(0.7) * DQuat::from_rotation_z(0.9);
        let (p, r) = pose(DVec3::ZERO, rolled, DVec3::Y, &v, 30.0, |_| true);
        assert!((r * DVec3::X).dot(DVec3::Y).abs() < 1e-9);
        let stern = DQuat::from_rotation_y(0.7) * DVec3::Z;
        let flat = DVec3::new(p.x, 0.0, p.z).normalize();
        assert!(flat.dot(stern) > 0.999, "still behind the stern after a yaw");
    }

    #[test]
    fn the_ground_pulls_the_camera_in_instead_of_clipping() {
        let mut v = seated_on();
        v.pitch = PITCH_MIN;
        // Pivot 3 m over the ground (y = -3): the camera must stay clear of it, closer in.
        let free = |p: DVec3| p.y > -3.0 + GROUND_CLEAR;
        let (p, _) = pose(DVec3::ZERO, DQuat::IDENTITY, DVec3::Y, &v, 40.0, free);
        assert!(free(p), "camera {p} below the clear height");
        assert!(p.length() < 40.0 && p.length() > 5.0, "{p}");
        // The pivot itself in the ground's clearance: the camera rises instead.
        let (q, _) = pose(DVec3::ZERO, DQuat::IDENTITY, DVec3::Y, &v, 40.0, |p| p.y > 2.0);
        assert!(q.y > 2.0, "{q}");
    }

    #[test]
    fn no_nan_at_extreme_look_or_odd_input() {
        let mut v = seated_on();
        for (dx, dy) in [(1e9, 1e9), (-1e9, -1e9), (0.0, 1e12), (f64::NAN, 1.0), (f64::INFINITY, 0.0)] {
            v.look(DVec2::new(dx, dy));
            assert!(v.yaw.is_finite() && v.pitch.is_finite(), "{v:?}");
            assert!((PITCH_MIN..=PITCH_MAX).contains(&v.pitch));
        }
        // Ship nose straight up, straight down; up not unit; zero and NaN distance.
        for rot in [DQuat::from_rotation_x(std::f64::consts::FRAC_PI_2), DQuat::from_rotation_x(-std::f64::consts::FRAC_PI_2), DQuat::from_rotation_z(3.0)] {
            for dist in [0.0, f64::NAN, 1e6] {
                v.pitch = PITCH_MAX;
                let (p, r) = pose(DVec3::new(1.0, 2.0, 3.0), rot, DVec3::Y * 7.0, &v, dist, |_| true);
                assert!(p.is_finite() && r.is_finite(), "{p} {r}");
                assert!((r.length() - 1.0).abs() < 1e-9);
            }
        }
        // Everything blocked: the camera stays at the pivot's edge, still finite.
        let (p, r) = pose(DVec3::ZERO, DQuat::IDENTITY, DVec3::Y, &v, 30.0, |_| false);
        assert!(p.is_finite() && r.is_finite());
    }

    #[test]
    fn distance_grows_with_the_hull() {
        assert!(distance(16.0) > distance(5.0));
        assert!(distance(0.0) > 0.0);
    }
}
