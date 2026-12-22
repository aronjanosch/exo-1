//! When a loose case slides on a ship's deck. Told from its motion against the ship only, so a
//! host (simulated cases) and a guest (posed cases) use the same rule.
use glam::DVec3;

/// Speed along the deck (m/s) from which a case slides. A case held by friction has exactly 0 on
/// the host and a resting stream sends 0 to a guest; this is above what a settling contact and
/// the interpolation between two streamed poses leave over.
pub const START_MPS: f64 = 0.05;
/// A slide goes on down to this speed (m/s), so one that crawls does not start over and over.
pub const STOP_MPS: f64 = 0.03;
/// A case that stood this long (s) has stopped: a bounce off a wall stands for a tick or two.
pub const STILL_S: f64 = 0.1;
/// Faster than this up or down (m/s) a case is off the deck. A sliding case that falls through
/// the sweep's skin reaches 0.16; the stern ramp at 20 degrees stays below up to 1.3 m/s.
pub const AIR_MPS: f64 = 0.5;
/// After being off the deck a case counts as on it again after this long (s). At the top of a
/// hop it is slower than `AIR_MPS` for 0.1 s, which must not count.
pub const LAND_S: f64 = 0.15;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SlidePhase {
    Start,
    End,
}

/// State of one case.
#[derive(Clone, Copy, Debug)]
pub struct Slide {
    sliding: bool,
    still_s: f64,
    landing_s: f64,
}

impl Default for Slide {
    /// Not known to be on the deck yet: a case just let go in the air does not start.
    fn default() -> Self {
        Slide { sliding: false, still_s: 0.0, landing_s: LAND_S }
    }
}

impl Slide {
    pub fn sliding(&self) -> bool {
        self.sliding
    }

    /// One tick. `vel` is the case's velocity against the ship (ship frame, +y up); None when it
    /// is not a loose case aboard (held, secured, gone, outside). `moved`: its place along the
    /// deck changed since the last tick, so a velocity left over on a case that stands does not
    /// count.
    pub fn step(&mut self, vel: Option<DVec3>, moved: bool, dt: f64) -> Option<SlidePhase> {
        let Some(vel) = vel.filter(|v| v.is_finite()) else {
            let was = self.sliding;
            *self = Slide::default();
            return was.then_some(SlidePhase::End);
        };
        self.landing_s = if vel.y.abs() > AIR_MPS { LAND_S } else { (self.landing_s - dt).max(0.0) };
        let limit = if self.sliding { STOP_MPS } else { START_MPS };
        let moving = moved && self.landing_s <= 1e-9 && vel.x.hypot(vel.z) > limit;
        if moving {
            self.still_s = 0.0;
            return (!std::mem::replace(&mut self.sliding, true)).then_some(SlidePhase::Start);
        }
        if !self.sliding {
            return None;
        }
        self.still_s += dt;
        if self.still_s < STILL_S - 1e-9 {
            return None;
        }
        self.sliding = false;
        self.still_s = 0.0;
        Some(SlidePhase::End)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const DT: f64 = 1.0 / 60.0;

    /// Settles the state on the deck.
    fn resting() -> Slide {
        let mut s = Slide::default();
        for _ in 0..60 {
            assert_eq!(s.step(Some(DVec3::ZERO), false, DT), None);
        }
        s
    }

    fn run(s: &mut Slide, vel: Option<DVec3>, moved: bool, ticks: usize) -> Vec<SlidePhase> {
        (0..ticks).filter_map(|_| s.step(vel, moved, DT)).collect()
    }

    #[test]
    fn one_start_and_one_end_per_slide() {
        let mut s = resting();
        let v = Some(DVec3::new(1.0, 0.0, 0.5));
        assert_eq!(s.step(v, true, DT), Some(SlidePhase::Start), "on the first tick");
        assert_eq!(run(&mut s, v, true, 60), []);
        // A bounce: standing for a few ticks, then back.
        assert_eq!(run(&mut s, Some(DVec3::ZERO), false, 4), []);
        assert_eq!(run(&mut s, v.map(|v| -v), true, 30), []);
        // Falling through the sweep's skin is still sliding.
        assert_eq!(run(&mut s, Some(DVec3::new(1.0, -0.17, 0.0)), true, 10), []);
        assert_eq!(run(&mut s, Some(DVec3::ZERO), false, 60), [SlidePhase::End]);
        assert!(!s.sliding());
    }

    #[test]
    fn noise_and_a_leftover_velocity_never_start() {
        let mut s = resting();
        for i in 0..600 {
            let sign = if i % 2 == 0 { 1.0 } else { -1.0 };
            assert_eq!(s.step(Some(DVec3::new(0.03 * sign, -0.16, 0.03)), true, DT), None);
        }
        assert_eq!(run(&mut s, Some(DVec3::new(2.0, 0.0, 0.0)), false, 60), []);
        assert_eq!(run(&mut s, Some(DVec3::new(f64::NAN, 0.0, 0.0)), true, 60), []);
    }

    #[test]
    fn a_hop_is_no_slide() {
        let mut s = resting();
        // Thrown up at 3 m/s with sideways speed: up, over the top and down again.
        let (mut up, mut events) = (3.0, Vec::new());
        while up > -3.0 {
            events.extend(s.step(Some(DVec3::new(1.0, up, 0.0)), true, DT));
            up -= 9.81 * DT;
        }
        assert_eq!(events, []);
        // It slides on after landing.
        assert_eq!(run(&mut s, Some(DVec3::new(1.0, 0.0, 0.0)), true, 30), [SlidePhase::Start]);
        // And a long hop ends a slide.
        assert_eq!(run(&mut s, Some(DVec3::new(1.0, 2.0, 0.0)), true, 30), [SlidePhase::End]);
    }

    #[test]
    fn taken_or_secured_mid_slide_ends_it_at_once() {
        let mut s = resting();
        let v = Some(DVec3::new(0.0, 0.0, 1.0));
        assert_eq!(run(&mut s, v, true, 5), [SlidePhase::Start]);
        assert_eq!(s.step(None, false, DT), Some(SlidePhase::End));
        assert_eq!(run(&mut s, None, false, 30), [], "once");
    }
}
