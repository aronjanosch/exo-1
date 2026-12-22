//! Ship support on landing feet (#376): one decision "the ship stands on its feet", read by the
//! cargo ramp's interlock, its prompt and its lamp, and by anything that asks "landed?" (landing
//! aid, integration checks).
//!
//! Why not clearance and speed alone: the first playtest flipped the old test (support plane
//! below 0.6 m, slow) while hovering low, so the ramp could be lowered in the air. Here release
//! needs load-bearing contact of the feet, held still for `SETTLE_S`; the lock comes on the first
//! sample of a real departure (feet off the ground by a measured gap, lifting, sliding, turning).
//! A contact that drops out for a tick while the feet still sit on the ground is no departure: the
//! hold side reads the measured gap under each foot, not the contact flag alone (Avian contacts on a
//! resting, held ship flicker; see `ground.rs`, resting hold).
//!
//! The thresholds are behaviour limits, not feel: they say what counts as "still" and "off the
//! ground".

use glam::DVec3;

/// One landing foot this sample.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Foot {
    /// A touching contact of the foot's collider with something that carries it (terrain or a
    /// structure, not a loose crate), its normal within `CARRY_NORMAL` of the local up.
    pub contact: bool,
    /// Height of the foot's bottom above the terrain under it (m, signed: negative = in the ground).
    /// Unknown (no terrain sample) = `f64::INFINITY`.
    pub gap: f64,
}

/// One sample of the ship, in the planet's up at the ship.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Sample {
    /// Signed speed along up (m/s), from the body's real motion (position change), up positive.
    pub v_up: f64,
    /// Speed across up (m/s).
    pub v_lat: f64,
    /// Turn rate (rad/s).
    pub w: f64,
    /// Parked: a static body placed on the ground (no contacts exist with static terrain).
    pub parked: bool,
    pub dt: f64,
}

/// Why the decision is what it is (the trace and the log print it).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Reason {
    /// Parked (static on the ground).
    Parked,
    /// Enough feet carry the ship and it has been still for `SETTLE_S`.
    Feet,
    /// Not landed: too few feet in load-bearing contact.
    FewFeet,
    /// Not landed: feet in contact, still settling (moving or not yet `SETTLE_S`).
    Settling,
    /// Lock: feet left the ground (fewer than `MIN_FEET` within `HOLD_GAP` or in contact).
    FeetOff,
    /// Lock: rising faster than `LIFT_SPEED`.
    Lifting,
    /// Lock: sliding faster than `SLIDE_SPEED`.
    Sliding,
    /// Lock: turning faster than `TURN_RATE`.
    Turning,
    /// Lock: falling faster than `DROP_SPEED` (a dropped or toppling ship).
    Dropping,
    /// Lock: the sample is not finite (NaN speed): never a release on broken input.
    Invalid,
}

/// A change of the decision.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Change {
    pub landed: bool,
    pub reason: Reason,
}

/// Feet that must carry the ship (of four): three is a stable stance on uneven ground.
pub const MIN_FEET: usize = 3;
/// Contact normal within this cosine of up counts as carrying (about 45 deg).
pub const CARRY_NORMAL: f64 = 0.7;
/// Release: still this long with the feet in contact (s). Delays the unlock only, never the lock.
pub const SETTLE_S: f64 = 0.3;
/// Release limits ("still").
pub const STILL_UP: f64 = 0.1;
pub const STILL_LAT: f64 = 0.3;
pub const STILL_TURN: f64 = 0.05;
/// Lock limits (a departure). Wider than the release limits so contact noise on a resting ship
/// does not flip it, narrow enough that a real lift, slide or turn locks on its first sample.
pub const LIFT_SPEED: f64 = 0.25;
pub const DROP_SPEED: f64 = 1.0;
pub const SLIDE_SPEED: f64 = 0.6;
pub const TURN_RATE: f64 = 0.15;
/// A foot carries for this long after its last contact while it stays within `HOLD_GAP` (s):
/// Avian drops the contact of a resting, held body for a few ticks in a row (measured 0.05 s in
/// the trial). Release only; the lock reads the gap at once.
pub const CONTACT_HOLD_S: f64 = 0.25;
/// A foot whose bottom is this close to the terrain (m) still stands, also without a contact this
/// tick. Above it the foot is off the ground. Terrain under a foot is the analytic height; the
/// collider's triangles differ from it by a few cm on the plot.
pub const HOLD_GAP: f64 = 0.10;

/// The decision and its state.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Support {
    landed: bool,
    reason: Reason,
    /// Seconds the release conditions have held without a break.
    still_s: f64,
    /// Seconds since each foot's last contact (up to 8 feet).
    since_contact: [f64; 8],
}

impl Default for Support {
    fn default() -> Self {
        Support { landed: false, reason: Reason::FewFeet, still_s: 0.0, since_contact: [f64::INFINITY; 8] }
    }
}

impl Support {
    /// The start state for a ship spawned parked (`true`) or in the air.
    pub fn new(parked: bool) -> Self {
        if parked { Support { landed: true, reason: Reason::Parked, still_s: SETTLE_S, ..Support::default() } } else { Support::default() }
    }

    /// The ramp may lower; the ship stands on its feet.
    pub fn landed(&self) -> bool {
        self.landed
    }

    pub fn reason(&self) -> Reason {
        self.reason
    }

    /// One sample. Returns the change when the decision flips.
    pub fn step(&mut self, feet: &[Foot], s: &Sample) -> Option<Change> {
        let before = self.landed;
        let (landed, reason) = self.decide(feet, s);
        self.landed = landed;
        self.reason = reason;
        (landed != before).then_some(Change { landed, reason })
    }

    fn decide(&mut self, feet: &[Foot], s: &Sample) -> (bool, Reason) {
        for (i, f) in feet.iter().take(8).enumerate() {
            self.since_contact[i] = if f.contact { 0.0 } else { self.since_contact[i] + s.dt };
        }
        if s.parked {
            self.still_s = SETTLE_S;
            return (true, Reason::Parked);
        }
        if !(s.v_up.is_finite() && s.v_lat.is_finite() && s.w.is_finite()) {
            self.still_s = 0.0;
            return (false, Reason::Invalid);
        }
        // Carrying: in contact now, or a moment ago with the foot still down.
        let carried = feet.iter().enumerate().filter(|(i, f)| f.contact || (f.gap < HOLD_GAP && self.since_contact.get(*i).is_some_and(|t| *t <= CONTACT_HOLD_S))).count();
        let standing = feet.iter().filter(|f| f.contact || f.gap < HOLD_GAP).count();
        let need = MIN_FEET.min(feet.len().max(1));
        // A departure locks at once, landed or not.
        let departure = if standing < need {
            Some(Reason::FeetOff)
        } else if s.v_up > LIFT_SPEED {
            Some(Reason::Lifting)
        } else if s.v_up < -DROP_SPEED {
            Some(Reason::Dropping)
        } else if s.v_lat > SLIDE_SPEED {
            Some(Reason::Sliding)
        } else if s.w > TURN_RATE {
            Some(Reason::Turning)
        } else {
            None
        };
        if let Some(r) = departure {
            self.still_s = 0.0;
            return (false, r);
        }
        if self.landed {
            // Standing and not departing: stays landed (contact may flicker, the feet are down).
            return (true, Reason::Feet);
        }
        let still = s.v_up.abs() < STILL_UP && s.v_lat < STILL_LAT && s.w < STILL_TURN;
        if carried < need {
            self.still_s = 0.0;
            return (false, Reason::FewFeet);
        }
        self.still_s = if still { self.still_s + s.dt } else { 0.0 };
        if self.still_s >= SETTLE_S { (true, Reason::Feet) } else { (false, Reason::Settling) }
    }
}

/// While a foot carries weight the pilot's sideways and forward thrust is held back (#397): the
/// feet hold the ship while the thruster spools up, and at full thrust it broke loose at up to
/// 15 m/s. Off the feet a held key starts as a fresh request, with its normal spool.
#[derive(Clone, Copy, Debug, Default)]
pub struct FeetHold {
    left_s: f64,
}

/// A foot that carried weight this recently (s) still does: contacts of a resting ship drop out
/// for a tick, and side thrust has no spool to hide that.
pub const FEET_HOLD_S: f64 = 0.25;

impl FeetHold {
    /// One tick: whether a foot is in carrying contact, and the pilot's thrust (ship axes, +y up).
    /// Returns the thrust that passes. Upward thrust lets go with the last contact, at once.
    pub fn step(&mut self, contact: bool, thrust: DVec3, dt: f64) -> DVec3 {
        self.left_s = if contact {
            FEET_HOLD_S
        } else if thrust.y > 0.0 {
            0.0
        } else {
            (self.left_s - dt).max(0.0)
        };
        if self.left_s > 0.0 {
            DVec3::new(0.0, thrust.y, 0.0)
        } else {
            thrust
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const DT: f64 = 1.0 / 60.0;

    fn feet(contact: [bool; 4], gap: [f64; 4]) -> [Foot; 4] {
        std::array::from_fn(|i| Foot { contact: contact[i], gap: gap[i] })
    }
    fn on_ground() -> [Foot; 4] {
        feet([true; 4], [0.0; 4])
    }
    fn still() -> Sample {
        Sample { v_up: 0.0, v_lat: 0.0, w: 0.0, parked: false, dt: DT }
    }
    /// Run `n` samples, return the number of flips.
    fn run(s: &mut Support, n: usize, mut f: impl FnMut(usize) -> ([Foot; 4], Sample)) -> usize {
        (0..n).filter(|&i| {
            let (ft, sm) = f(i);
            s.step(&ft, &sm).is_some()
        }).count()
    }

    #[test]
    fn hovering_low_and_still_is_never_landed() {
        // The playtest flip: support plane 0.3..0.5 m up, still, no contact. The old rule said landed.
        let mut s = Support::new(false);
        let flips = run(&mut s, 600, |i| (feet([false; 4], [0.3 + 0.2 * (i as f64 * 0.05).sin().abs(); 4]), still()));
        assert_eq!(flips, 0);
        assert!(!s.landed());
    }

    #[test]
    fn descending_through_the_old_threshold_releases_only_after_settling_on_the_feet() {
        let mut s = Support::new(false);
        let mut gap = 2.0;
        let mut released_at = None;
        let mut flips = 0;
        for i in 0..400 {
            // Sinking at 0.5 m/s (the settle push) until the feet touch, then resting.
            let v_up = if gap > 0.0 { -0.5 } else { 0.0 };
            gap = (gap + v_up * DT).max(0.0);
            let touching = gap <= 0.0;
            let c = s.step(&feet([touching; 4], [gap; 4]), &Sample { v_up, ..still() });
            if let Some(c) = c {
                flips += 1;
                assert!(c.landed && c.reason == Reason::Feet);
                released_at = Some(i);
            }
            if s.landed() {
                assert!(touching, "landed while {gap:.2} m up");
            }
        }
        assert_eq!(flips, 1, "one release, no flicker");
        // 2 m at 0.5 m/s = 240 samples, then 0.3 s of rest.
        let at = released_at.unwrap();
        assert!((240..=262).contains(&at), "released at sample {at}");
    }

    #[test]
    fn a_real_departure_locks_on_the_first_sample() {
        let mut s = Support::new(true);
        assert!(s.landed());
        // Unparked, resting: stays landed.
        assert_eq!(run(&mut s, 60, |_| (on_ground(), still())), 0);
        // Lift: rising at 1 m/s, the feet still touch this first sample.
        let c = s.step(&on_ground(), &Sample { v_up: 1.0, ..still() });
        assert_eq!(c, Some(Change { landed: false, reason: Reason::Lifting }));
        // Feet off without speed (lifted by something else): locks too.
        let mut s = Support::new(true);
        let c = s.step(&feet([false; 4], [0.2; 4]), &still());
        assert_eq!(c, Some(Change { landed: false, reason: Reason::FeetOff }));
        // Sliding and turning.
        let mut s = Support::new(true);
        assert_eq!(s.step(&on_ground(), &Sample { v_lat: 1.0, ..still() }).map(|c| c.reason), Some(Reason::Sliding));
        let mut s = Support::new(true);
        assert_eq!(s.step(&on_ground(), &Sample { w: 0.3, ..still() }).map(|c| c.reason), Some(Reason::Turning));
    }

    #[test]
    fn contact_flicker_on_a_resting_ship_does_not_flip() {
        let mut s = Support::new(true);
        // Unparked on the feet: contacts drop out every other tick, gaps a few cm, velocity noise.
        let flips = run(&mut s, 1200, |i| {
            let c = i % 2 == 0;
            let noise = ((i * 7919) % 13) as f64 / 13.0 - 0.5;
            (feet([c, !c, c, true], [0.02 + 0.03 * noise.abs(); 4]), Sample { v_up: 0.08 * noise, v_lat: 0.1 * noise.abs(), w: 0.01, ..still() })
        });
        assert_eq!(flips, 0);
        assert!(s.landed());
    }

    #[test]
    fn a_flickering_contact_on_touchdown_still_releases() {
        // Measured in the trial: resting, the four contacts cycle 1111, 1010, 0010 every few ticks.
        let mut s = Support::new(false);
        let pattern = [[true; 4], [true, false, true, false], [false, false, true, false], [true; 4]];
        run(&mut s, 30, |i| (feet(pattern[i % 4], [0.001; 4]), still()));
        assert!(s.landed(), "{:?}", s.reason());
        // Without any contact for longer than CONTACT_HOLD_S the feet no longer carry for a release.
        let mut s = Support::new(false);
        run(&mut s, 2, |_| (on_ground(), still()));
        run(&mut s, 40, |_| (feet([false; 4], [0.02; 4]), still()));
        assert!(!s.landed() && s.reason() == Reason::FewFeet);
    }

    #[test]
    fn parked_bounce_stays_landed() {
        // Spawned parked 2 cm up, unparked: the body drops onto the feet and rebounds a little.
        let mut s = Support::new(true);
        let mut flips = 0;
        for i in 0..120 {
            let (gap, v_up, contact) = match i {
                0..=3 => (0.02 - 0.005 * i as f64, -0.3, false),
                4..=6 => (0.0, 0.15, true),
                7..=9 => (0.01, -0.1, false),
                _ => (0.0, 0.0, true),
            };
            flips += s.step(&feet([contact; 4], [gap; 4]), &Sample { v_up, ..still() }).is_some() as usize;
        }
        assert_eq!(flips, 0);
        assert!(s.landed());
    }

    #[test]
    fn on_a_slope_three_feet_carry_two_do_not() {
        // Tipped on a slope: three feet down, the uphill-front one 4 cm short (still standing, no contact).
        let mut s = Support::new(false);
        run(&mut s, 30, |_| (feet([true, true, true, false], [0.0, 0.0, 0.0, 0.04]), still()));
        assert!(s.landed() && s.reason() == Reason::Feet);
        // A ridge under the middle: only two feet touch, the others hang 0.4 m. Not a stance.
        let mut s = Support::new(false);
        run(&mut s, 120, |_| (feet([true, true, false, false], [0.0, 0.0, 0.4, 0.4]), still()));
        assert!(!s.landed());
        assert_eq!(s.reason(), Reason::FeetOff);
    }

    #[test]
    fn hull_on_an_obstruction_is_not_support_feet_on_a_structure_are() {
        // The hull rests on a rock (contact on a hull collider, not a foot): feet hang 0.5 m above the
        // terrain without contact, the ship is still. Not landed.
        let mut s = Support::new(false);
        run(&mut s, 120, |_| (feet([false; 4], [0.5; 4]), still()));
        assert!(!s.landed());
        // All four feet on a platform 1.2 m above the terrain: carried by contact, landed; the gap to
        // the terrain under them does not count while the contact holds.
        let mut s = Support::new(false);
        run(&mut s, 30, |_| (feet([true; 4], [1.2; 4]), still()));
        assert!(s.landed());
        // Its contact flickers for a tick on one foot: three still carry, stays landed.
        assert!(s.step(&feet([true, true, true, false], [1.2; 4]), &still()).is_none());
        // Pushed off the platform edge: two feet lose contact, far above the terrain: lock.
        assert_eq!(s.step(&feet([true, true, false, false], [1.2; 4]), &still()).map(|c| c.reason), Some(Reason::FeetOff));
    }

    #[test]
    fn release_waits_for_still_and_a_bump_restarts_it() {
        let mut s = Support::new(false);
        // Feet down but sliding slowly (0.4 m/s, under the lock limit, over the release limit).
        assert_eq!(run(&mut s, 60, |_| (on_ground(), Sample { v_lat: 0.4, ..still() })), 0);
        assert!(!s.landed() && s.reason() == Reason::Settling);
        // Still for less than SETTLE_S, a bump, then still again.
        run(&mut s, 10, |_| (on_ground(), still()));
        run(&mut s, 1, |_| (on_ground(), Sample { v_up: 0.2, ..still() }));
        run(&mut s, 15, |_| (on_ground(), still()));
        assert!(!s.landed(), "the bump restarted the settle time");
        run(&mut s, 5, |_| (on_ground(), still()));
        assert!(s.landed());
    }

    #[test]
    fn nan_input_never_releases() {
        let mut s = Support::new(false);
        run(&mut s, 60, |_| (feet([true; 4], [f64::NAN; 4]), Sample { v_up: f64::NAN, v_lat: f64::NAN, w: f64::NAN, ..still() }));
        assert!(!s.landed());
        let mut s = Support::new(true);
        let c = s.step(&on_ground(), &Sample { v_up: f64::NAN, ..still() });
        assert_eq!(c, Some(Change { landed: false, reason: Reason::Invalid }));
    }

    #[test]
    fn feet_on_the_ground_hold_back_side_and_forward_thrust() {
        let dt = 1.0 / 60.0;
        let (w, up) = (DVec3::new(0.3, 0.0, -1.0), DVec3::new(0.3, 1.0, -1.0));
        let mut h = FeetHold::default();
        assert_eq!(h.step(false, w, dt), w, "in the air");
        assert_eq!(h.step(true, w, dt), DVec3::ZERO);
        for i in 0..600 {
            assert_eq!(h.step(i % 10 == 0, w, dt), DVec3::ZERO, "a contact that drops out for ticks");
        }
        assert_eq!(h.step(true, up, dt), DVec3::Y, "still on the feet");
        assert_eq!(h.step(false, up, dt), up, "free with the last contact");
        assert_eq!(h.step(false, w, dt), w);
        h.step(true, -DVec3::Y, dt);
        let held = (0..60).take_while(|_| h.step(false, w, dt) == DVec3::ZERO).count() as f64 * dt;
        assert!((held - FEET_HOLD_S).abs() < 2.0 * dt, "{held}");
    }
}
