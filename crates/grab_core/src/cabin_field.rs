//! The cabin field (#392): loose cargo in a ship's cabin feels only what the field lets through,
//! so normal flight leaves it alone and hard manoeuvres do not. Everything is in the ship frame.
use glam::DVec3;
use serde::Deserialize;

/// Ticks of sink speed kept for a touchdown: the contact flag comes a tick or two after the hit
/// has already slowed the ship.
const SINK_TICKS: usize = 8;

/// What a loose case at `arm` (from the ship's centre of mass) feels from the ship's motion:
/// -(a + alpha x r + omega x (omega x r)), m/s². `accel` is that of the centre of mass.
pub fn felt(accel: DVec3, omega: DVec3, alpha: DVec3, arm: DVec3) -> DVec3 {
    let f = -(accel + alpha.cross(arm) + omega.cross(omega.cross(arm)));
    if f.is_finite() {
        f
    } else {
        DVec3::ZERO
    }
}

/// Nothing up to `threshold`, then `slope` of the excess, never more than `cap` (m/s²).
#[derive(Deserialize, Copy, Clone, Debug, PartialEq)]
#[serde(deny_unknown_fields)]
pub struct Curve {
    pub threshold: f64,
    pub slope: f64,
    pub cap: f64,
}

impl Curve {
    pub fn through(&self, felt: f64) -> f64 {
        if !felt.is_finite() {
            return 0.0;
        }
        (self.slope * (felt.abs() - self.threshold).max(0.0)).min(self.cap)
    }
}

#[derive(Deserialize, Copy, Clone, Debug, PartialEq)]
#[serde(deny_unknown_fields)]
pub struct Jolt {
    /// Sink speed (m/s) up to which a touchdown leaves cargo alone.
    pub free_sink: f64,
    /// Upward speed per m/s of sink above it.
    pub gain: f64,
    pub max_speed: f64,
    /// The ship must be clear of the ground this long (s) before a touchdown counts again.
    pub rearm_s: f64,
}

/// `content/tuning/cabin_field.json`.
#[derive(Deserialize, Copy, Clone, Debug, PartialEq)]
#[serde(deny_unknown_fields)]
pub struct CabinField {
    /// In the deck plane, by the length of the vector.
    pub sideways: Curve,
    /// Along the ship's up, same curve both ways.
    pub vertical: Curve,
    pub jolt: Jolt,
}

impl CabinField {
    pub fn from_json(s: &str) -> Result<CabinField, String> {
        let c: CabinField = content_core::parse_strict("cabin_field.json", s)?;
        let ok = |v: f64| v.is_finite() && v >= 0.0;
        let curve = |k: &Curve| ok(k.threshold) && ok(k.slope) && ok(k.cap);
        let j = c.jolt;
        if !(curve(&c.sideways) && curve(&c.vertical) && ok(j.free_sink) && ok(j.gain) && ok(j.max_speed) && ok(j.rearm_s)) {
            return Err("cabin_field.json: every value must be finite and not negative".into());
        }
        Ok(c)
    }

    /// The part of `felt` that reaches loose cargo, ship frame (+y is the ship's up).
    pub fn through(&self, felt: DVec3) -> DVec3 {
        if !felt.is_finite() {
            return DVec3::ZERO;
        }
        let side = DVec3::new(felt.x, 0.0, felt.z);
        let side = side.normalize_or_zero() * self.sideways.through(side.length());
        side + DVec3::Y * self.vertical.through(felt.y) * felt.y.signum()
    }

    /// How much of the field's cap the manoeuvre `felt` uses: 0 the field swallows it, 1 the cap
    /// is reached. The larger of the sideways and the vertical share.
    pub fn stress(&self, felt: DVec3) -> f64 {
        if !felt.is_finite() {
            return 0.0;
        }
        let share = |c: &Curve, v: f64| if c.cap > 0.0 { c.through(v) / c.cap } else { 0.0 };
        share(&self.sideways, felt.x.hypot(felt.z)).max(share(&self.vertical, felt.y))
    }

    /// Upward speed (m/s) a touchdown at `sink` (m/s) gives loose cargo.
    pub fn jolt_speed(&self, sink: f64) -> f64 {
        if !sink.is_finite() {
            return 0.0;
        }
        (self.jolt.gain * (sink - self.jolt.free_sink).max(0.0)).min(self.jolt.max_speed)
    }
}

/// One jolt per touchdown. Starts unarmed: a ship that begins on the ground has not landed.
#[derive(Clone, Debug, Default)]
pub struct Touchdown {
    armed: bool,
    clear_s: f64,
    sinks: [f64; SINK_TICKS],
    next: usize,
}

impl Touchdown {
    /// One tick: ground contact and sink speed (m/s, downward positive). On the tick of a
    /// touchdown returns the sink speed before the contact, else None.
    pub fn step(&mut self, cfg: &CabinField, grounded: bool, sink: f64, dt: f64) -> Option<f64> {
        self.sinks[self.next] = if sink.is_finite() { sink.max(0.0) } else { 0.0 };
        self.next = (self.next + 1) % SINK_TICKS;
        if !grounded {
            self.clear_s += dt;
            self.armed |= self.clear_s >= cfg.jolt.rearm_s;
            return None;
        }
        self.clear_s = 0.0;
        if !std::mem::take(&mut self.armed) {
            return None;
        }
        Some(self.sinks.into_iter().fold(0.0, f64::max))
    }
}
