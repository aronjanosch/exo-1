//! Impact meter for loose fragile cases. Input is the speed of the case against the surface it
//! touches, along the contact normal, so a frame change (cabin and planet, origin shift) or a
//! ship that moves under the case does not count as an impact.
use serde::Deserialize;

/// Trial values (`fragile` in `content/tuning/grab.json`), judged in play.
#[derive(Deserialize, Copy, Clone, Debug, PartialEq)]
#[serde(deny_unknown_fields)]
pub struct FragileProfile {
    /// Speed into a surface (m/s) up to which handling costs nothing.
    pub safe_mps: f64,
    /// Condition (1 to 0) lost per m/s above the safe speed.
    pub loss_per_mps: f64,
    /// One hit never costs more than this, however hard.
    pub max_loss_per_hit: f64,
}

impl FragileProfile {
    /// A standard case: no loss ever.
    pub const ROBUST: FragileProfile = FragileProfile { safe_mps: 0.0, loss_per_mps: 0.0, max_loss_per_hit: 0.0 };

    pub fn validate(&self) -> Result<(), String> {
        let ok = |v: f64| v.is_finite() && v >= 0.0;
        if ok(self.safe_mps) && ok(self.loss_per_mps) && ok(self.max_loss_per_hit) {
            Ok(())
        } else {
            Err("safe_mps, loss_per_mps and max_loss_per_hit must be finite and not negative".into())
        }
    }

    /// Loss of a hit whose peak speed was `speed`.
    pub fn loss(&self, speed: f64) -> f64 {
        if !speed.is_finite() {
            return 0.0;
        }
        ((speed - self.safe_mps).max(0.0) * self.loss_per_mps).min(self.max_loss_per_hit).max(0.0)
    }
}

/// Counts each impact once. A hit starts when the speed rises above the safe speed and ends when
/// it falls under half of it (hysteresis, so a case that chatters on a surface is one event).
/// Later, harder samples of the same event add the difference, up to the per-hit maximum.
#[derive(Clone, Debug, PartialEq)]
pub struct ImpactMeter {
    profile: FragileProfile,
    in_hit: bool,
    charged: f64,
    skip: bool,
}

impl ImpactMeter {
    pub fn new(profile: FragileProfile) -> ImpactMeter {
        ImpactMeter { profile, in_hit: false, charged: 0.0, skip: false }
    }

    /// The case changed frame (handover, origin shift): the next sample is not trusted.
    pub fn note_frame_change(&mut self) {
        self.skip = true;
    }

    /// `rel_normal_speed`: m/s into the contact surface (negative or 0: away or none).
    /// Returns the condition to take off, if this step adds any. Never negative, never NaN.
    pub fn observe(&mut self, rel_normal_speed: f64, dt: f64) -> Option<f64> {
        if !(dt.is_finite() && dt > 0.0) || !rel_normal_speed.is_finite() {
            return None;
        }
        if std::mem::take(&mut self.skip) {
            return None;
        }
        let s = rel_normal_speed.max(0.0);
        if s <= self.profile.safe_mps * 0.5 {
            self.in_hit = false;
            self.charged = 0.0;
            return None;
        }
        if s <= self.profile.safe_mps && !self.in_hit {
            return None;
        }
        self.in_hit = true;
        let total = self.profile.loss(s);
        let extra = total - self.charged;
        if extra > 0.0 {
            self.charged = total;
            Some(extra)
        } else {
            None
        }
    }
}

/// Condition after a loss; stays in 0..=1.
pub fn apply_loss(condition: f64, loss: f64) -> f64 {
    let c = if condition.is_finite() { condition } else { 1.0 };
    let l = if loss.is_finite() { loss.max(0.0) } else { 0.0 };
    (c - l).clamp(0.0, 1.0)
}
