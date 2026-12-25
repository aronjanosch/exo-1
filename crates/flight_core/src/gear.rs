//! The landing gear's travel and the drive release at the helm: two small state machines without
//! engine types. Whoever flies the ship owns both; everybody else follows the asked-for state.

/// Full travel of the feet (s). TODO(initiator): feel.
pub const TRAVEL_S: f64 = 2.4;
/// How far a foot's sole rises when the gear is up (m): above the belly, below the wings.
pub const STROKE_M: f64 = 1.5;

/// The four feet move together.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Gear {
    /// Asked for: down (true) or up.
    pub down: bool,
    pos: f64,
}

impl Default for Gear {
    fn default() -> Self {
        Gear { down: true, pos: 1.0 }
    }
}

impl Gear {
    /// 0 stowed .. 1 down.
    pub fn pos(&self) -> f64 {
        self.pos
    }

    pub fn locked_down(&self) -> bool {
        self.pos >= 1.0
    }

    /// How far the soles stand above the support plane (m).
    pub fn raised_m(&self) -> f64 {
        (1.0 - self.pos) * STROKE_M
    }

    /// The other way round, unless the feet carry the ship.
    pub fn toggle(&mut self, landed: bool) -> Result<(), &'static str> {
        if self.down && landed {
            return Err("the ship stands on its gear");
        }
        self.down = !self.down;
        Ok(())
    }

    /// One tick. `clearance`: the support plane over the ground (m, negative with the belly on the
    /// ground). The feet stop at the ground instead of pushing the ship off it.
    pub fn step(&mut self, dt: f64, clearance: f64) {
        let by = (dt / TRAVEL_S).max(0.0);
        if self.down {
            let room = if clearance.is_nan() { 1.0 } else { (1.0 + clearance / STROKE_M).clamp(0.0, 1.0) };
            self.pos = (self.pos + by).min(room.max(self.pos)).min(1.0);
        } else {
            self.pos = (self.pos - by).max(0.0);
        }
    }
}

/// START at the helm. The crew brings the reactor up, then the pilot releases the drive.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct DriveRelease {
    pub on: bool,
}

impl DriveRelease {
    pub fn press(&mut self, mains: bool, landed: bool) -> Result<(), &'static str> {
        if self.on {
            if !landed {
                return Err("only on the ground");
            }
        } else if !mains {
            return Err("the reactor is not running");
        }
        self.on = !self.on;
        Ok(())
    }

    /// Losing the mains never drops a flying ship: the release falls out once it stands.
    pub fn step(&mut self, mains: bool, landed: bool) {
        if landed && !mains {
            self.on = false;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn run(g: &mut Gear, s: f64, clearance: f64) {
        for _ in 0..(s * 60.0) as usize {
            g.step(1.0 / 60.0, clearance);
        }
    }

    #[test]
    fn the_gear_stays_down_under_a_standing_ship() {
        let mut g = Gear::default();
        assert!(g.toggle(true).is_err() && g.down);
        assert!(g.toggle(false).is_ok());
        run(&mut g, TRAVEL_S + 0.1, 40.0);
        assert_eq!((g.pos(), g.raised_m()), (0.0, STROKE_M));
    }

    #[test]
    fn feet_never_reach_into_the_ground() {
        let mut g = Gear::default();
        g.toggle(false).unwrap();
        run(&mut g, TRAVEL_S + 0.1, 40.0);
        // On its belly: 0.55 m of the stroke are missing.
        g.toggle(true).unwrap();
        run(&mut g, 10.0, -0.55);
        assert!(!g.locked_down() && g.raised_m() >= 0.55 - 1e-9, "raised {}", g.raised_m());
        // Lifted off again they finish by themselves.
        run(&mut g, TRAVEL_S, 3.0);
        assert!(g.locked_down());
    }

    #[test]
    fn a_locked_gear_does_not_give_way_and_nan_is_harmless() {
        let mut g = Gear::default();
        run(&mut g, 1.0, -0.2);
        assert!(g.locked_down());
        run(&mut g, 1.0, f64::NAN);
        assert!(g.pos().is_finite());
    }

    #[test]
    fn the_drive_needs_the_reactor_and_never_drops_a_flying_ship() {
        let mut d = DriveRelease { on: false };
        assert!(d.press(false, true).is_err() && !d.on);
        assert!(d.press(true, true).is_ok() && d.on);
        d.step(false, false);
        assert!(d.on && d.press(true, false).is_err() && d.on);
        d.step(false, true);
        assert!(!d.on);
    }
}
