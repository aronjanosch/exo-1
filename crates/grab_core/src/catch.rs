//! The catch of a sliding case (#398): what counts as one, and the jolt in the catcher's view.
use glam::DVec3;
use serde::Deserialize;

/// The host also accepts a slide that was fast enough this long ago (s): a guest sees the case
/// about 0.15 s in the past, and its ask needs time to arrive.
pub const HOST_WINDOW_S: f64 = 0.4;

/// Momentum (kg m/s) at which the jolt reaches half of `jolt_m`.
const HALF_MOMENTUM: f64 = 30.0;

/// `catch` in `content/tuning/grab.json`.
#[derive(Deserialize, Copy, Clone, Debug, PartialEq)]
#[serde(deny_unknown_fields)]
pub struct CatchConfig {
    /// A case sliding at least this fast (m/s) when taken is caught.
    pub min_speed_mps: f64,
    /// Most the catcher's view is pushed (m).
    pub jolt_m: f64,
    /// The view is back after this long (s).
    pub jolt_s: f64,
}

impl CatchConfig {
    pub fn validate(&self) -> Result<(), String> {
        if !(self.min_speed_mps.is_finite() && self.min_speed_mps > 0.0) {
            return Err("min_speed_mps must be positive".into());
        }
        if !(0.0..=0.5).contains(&self.jolt_m) {
            return Err("jolt_m must be 0 to 0.5".into());
        }
        if !(self.jolt_s > 0.0 && self.jolt_s <= 2.0) {
            return Err("jolt_s must be above 0, at most 2".into());
        }
        Ok(())
    }
}

/// A short push of the view and back. A function of the time since the catch only.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Jolt {
    peak: DVec3,
    age: f64,
    length: f64,
}

impl Jolt {
    /// The catch of a case of `mass` (kg) that slid with `vel` (m/s). The push goes its way.
    pub fn kick(cfg: &CatchConfig, vel: DVec3, mass: f64) -> Jolt {
        let momentum = vel.length() * mass;
        if !(momentum.is_finite() && momentum > 0.0) {
            return Jolt::default();
        }
        Jolt { peak: vel.normalize_or_zero() * cfg.jolt_m * (momentum / (momentum + HALF_MOMENTUM)), age: 0.0, length: cfg.jolt_s }
    }

    pub fn step(&mut self, dt: f64) {
        self.age = (self.age + dt.max(0.0)).min(self.length);
    }

    /// Displacement now (m), in the frame of `vel`: fastest at the start, its largest after a
    /// third of the time, exactly zero from the end on.
    pub fn offset(&self) -> DVec3 {
        if !(self.age < self.length - 1e-9) {
            return DVec3::ZERO;
        }
        let u = self.age / self.length;
        self.peak * (6.75 * u * (1.0 - u) * (1.0 - u))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const CFG: CatchConfig = CatchConfig { min_speed_mps: 1.0, jolt_m: 0.12, jolt_s: 0.3 };

    #[test]
    fn the_jolt_is_bounded_ends_at_zero_and_does_not_depend_on_the_frame_rate() {
        for (speed, mass) in [(1.0, 8.0), (6.0, 64.0), (1.0e12, 1.0e9), (0.0, 8.0), (f64::NAN, 8.0), (2.0, f64::INFINITY)] {
            let mut j = Jolt::kick(&CFG, DVec3::X * speed, mass);
            for _ in 0..60 {
                assert!(j.offset().is_finite() && j.offset().length() <= CFG.jolt_m + 1e-12, "{speed} {mass}: {:?}", j.offset());
                j.step(1.0 / 60.0);
            }
            assert_eq!(j.offset(), DVec3::ZERO);
        }
        let at = |dt: f64, n: usize| {
            let mut j = Jolt::kick(&CFG, DVec3::X * 3.0, 8.0);
            (0..n).for_each(|_| j.step(dt));
            j.offset()
        };
        assert!(at(0.1, 1).x > 0.0, "along the slide");
        assert!(at(0.1, 1).distance(at(0.001, 100)) < 1e-9);
        assert_eq!(at(0.3, 1), DVec3::ZERO);
        let peak = |speed: f64, mass: f64| {
            let mut j = Jolt::kick(&CFG, DVec3::X * speed, mass);
            j.step(0.1);
            j.offset().length()
        };
        assert!(peak(4.0, 8.0) > peak(1.0, 8.0) && peak(4.0, 30.0) > peak(4.0, 8.0));
    }
}
