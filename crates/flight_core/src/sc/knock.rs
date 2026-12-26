//! A crash knocks the flight computer and the engines out for a moment: the ship falls, tumbles and slides
//! by its own weight. Without it the computer took the spin out within half a second and hung the wreck in
//! the air at the angle it hit.
use serde::Deserialize;

/// `knock` in `sc_ship.json`.
#[derive(Deserialize, Clone, Copy, Debug, PartialEq)]
#[serde(deny_unknown_fields)]
pub struct KnockTuning {
    /// m/s: a blow that changes the ship's speed by less does nothing (a hard landing).
    pub from: f64,
    /// m/s: the blow that knocks it out for the whole `time`.
    pub full: f64,
    /// s without engines after the hardest blow.
    pub time: f64,
    /// s over which they come back.
    pub back: f64,
}

impl KnockTuning {
    pub fn validate(&self) -> Result<(), String> {
        let ok = self.from > 0.0 && self.full > self.from && self.full.is_finite() && self.time >= 0.0 && self.time.is_finite() && self.back > 0.0 && self.back.is_finite();
        if ok { Ok(()) } else { Err(format!("knock {self:?} out of range")) }
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Knock {
    /// s until the engines are whole again.
    left: f64,
}

impl Knock {
    /// A blow of `dv` m/s. Returns whether it was hard enough to count.
    pub fn hit(&mut self, dv: f64, t: &KnockTuning) -> bool {
        if !(dv.is_finite() && dv > t.from) {
            return false;
        }
        let share = ((dv - t.from) / (t.full - t.from)).min(1.0);
        self.left = self.left.max(share * t.time + t.back);
        true
    }

    pub fn step(&mut self, dt: f64) {
        self.left = (self.left - dt).max(0.0);
    }

    pub fn out(&self) -> bool {
        self.left > 0.0
    }

    /// 0..1: what the engines and the flight computer give now.
    pub fn authority(&self, t: &KnockTuning) -> f64 {
        1.0 - (self.left / t.back).min(1.0)
    }
}
