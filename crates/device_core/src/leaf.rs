//! A powered moving leaf (loading ramp, sliding door): one authoritative state that the hinge
//! pose, the collider and the control lamps all read. Position 0 is closed, 1 is open.
//!
//! Safety rules, in this order: an obstruction ahead reverses the motion towards the end it came
//! from (never crush); obstructed again on the way back, the leaf stops where it is. An interlock
//! (`may_open` false, e.g. a ship that is not landed and still) refuses opening and turns an
//! opening leaf back; closing is always allowed.

/// What the leaf is doing.
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub enum Motion {
    Closed,
    Opening,
    Open,
    Closing,
    /// Obstructed in both directions: holds its position until the next command.
    Stopped,
}

/// Why a command did not start a motion.
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub enum Refusal {
    /// Opening is not allowed now (`may_open` false).
    Interlock,
}

/// What a step did, for sounds and notices.
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub enum Event {
    /// Reached the closed end.
    Closed,
    /// Reached the open end.
    Opened,
    /// Something was in the way: the leaf turned back.
    Reversed,
    /// In the way both ways: the leaf stopped.
    Stopped,
    /// The interlock went off while opening: the leaf turned back to closed.
    InterlockReturn,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Leaf {
    /// 0 closed .. 1 open.
    pos: f64,
    motion: Motion,
    /// Seconds for a full travel.
    travel_s: f64,
    /// The current motion is the return from an obstruction (a second one stops the leaf).
    returning: bool,
    /// Seconds the "blocked" indication stays on after an obstruction.
    blocked_left: f64,
    /// Direction of the last motion (+1 opening, -1 closing), for a command while stopped.
    last_dir: f64,
}

/// How long the lamps show "blocked" after an obstruction (s). TODO(initiator): feel.
pub const BLOCKED_SHOW_S: f64 = 2.5;

impl Leaf {
    pub fn new(open: bool, travel_s: f64) -> Self {
        assert!(travel_s > 0.0, "leaf travel time must be positive");
        Leaf {
            pos: if open { 1.0 } else { 0.0 },
            motion: if open { Motion::Open } else { Motion::Closed },
            travel_s,
            returning: false,
            blocked_left: 0.0,
            last_dir: if open { 1.0 } else { -1.0 },
        }
    }

    pub fn pos(&self) -> f64 {
        self.pos
    }
    pub fn motion(&self) -> Motion {
        self.motion
    }
    pub fn is_closed(&self) -> bool {
        self.motion == Motion::Closed
    }
    pub fn is_open(&self) -> bool {
        self.motion == Motion::Open
    }
    pub fn moving(&self) -> bool {
        matches!(self.motion, Motion::Opening | Motion::Closing)
    }
    /// An obstruction was seen within the last `BLOCKED_SHOW_S`, or the leaf is stopped.
    pub fn blocked(&self) -> bool {
        self.blocked_left > 0.0 || self.motion == Motion::Stopped
    }
    /// +1 opening, -1 closing, 0 at rest.
    pub fn dir(&self) -> f64 {
        match self.motion {
            Motion::Opening => 1.0,
            Motion::Closing => -1.0,
            _ => 0.0,
        }
    }
    /// The last motion went towards open.
    pub fn heading_open(&self) -> bool {
        self.last_dir > 0.0
    }
    /// Takes over another process's state of this leaf (a guest's copy of the host's). Obstruction
    /// is that process's to decide.
    pub fn follow(&mut self, pos: f64, motion: Motion, heading_open: bool, blocked: bool) {
        self.pos = if pos.is_finite() { pos.clamp(0.0, 1.0) } else { self.pos };
        self.motion = motion;
        self.returning = false;
        self.blocked_left = if blocked { BLOCKED_SHOW_S } else { 0.0 };
        self.last_dir = if heading_open { 1.0 } else { -1.0 };
    }
    /// Position after `dt` more of the current motion (for the obstruction look-ahead).
    pub fn pos_ahead(&self, dt: f64) -> f64 {
        (self.pos + self.dir() * dt / self.travel_s).clamp(0.0, 1.0)
    }

    /// The control's one command: closed or closing opens, open or opening closes, a stopped
    /// leaf moves away from where it was going. Opening needs `may_open`.
    pub fn toggle(&mut self, may_open: bool) -> Result<Motion, Refusal> {
        self.command(self.toggle_opens(), may_open)
    }

    /// Whether `toggle` would drive towards open.
    pub fn toggle_opens(&self) -> bool {
        match self.motion {
            Motion::Closed | Motion::Closing => true,
            Motion::Open | Motion::Opening => false,
            Motion::Stopped => self.last_dir < 0.0,
        }
    }

    /// Drive towards open (`true`) or closed. A no-op when already there or on the way.
    pub fn command(&mut self, open: bool, may_open: bool) -> Result<Motion, Refusal> {
        if open && !may_open {
            return Err(Refusal::Interlock);
        }
        self.returning = false;
        self.motion = match (open, self.motion) {
            (true, Motion::Open) => Motion::Open,
            (false, Motion::Closed) => Motion::Closed,
            (true, _) if self.pos >= 1.0 => Motion::Open,
            (false, _) if self.pos <= 0.0 => Motion::Closed,
            (true, _) => Motion::Opening,
            (false, _) => Motion::Closing,
        };
        if self.moving() {
            self.last_dir = self.dir();
        }
        Ok(self.motion)
    }

    /// One step. `obstructed`: the leaf's next pose would close in on a body (the caller's
    /// look-ahead). `may_open`: the interlock.
    pub fn step(&mut self, dt: f64, obstructed: bool, may_open: bool) -> Option<Event> {
        self.blocked_left = (self.blocked_left - dt).max(0.0);
        if !self.moving() {
            return None;
        }
        if self.motion == Motion::Opening && !may_open {
            self.motion = Motion::Closing;
            self.last_dir = -1.0;
            self.returning = false;
            return Some(Event::InterlockReturn);
        }
        if obstructed {
            self.blocked_left = BLOCKED_SHOW_S;
            if self.returning {
                self.motion = Motion::Stopped;
                self.returning = false;
                return Some(Event::Stopped);
            }
            // Back towards the end it came from; opening back is subject to the interlock.
            let back_open = self.motion == Motion::Closing;
            if back_open && !may_open {
                self.motion = Motion::Stopped;
                return Some(Event::Stopped);
            }
            self.motion = if back_open { Motion::Opening } else { Motion::Closing };
            self.last_dir = self.dir();
            self.returning = true;
            return Some(Event::Reversed);
        }
        self.pos = self.pos_ahead(dt);
        if self.motion == Motion::Opening && self.pos >= 1.0 {
            self.motion = Motion::Open;
            self.returning = false;
            return Some(Event::Opened);
        }
        if self.motion == Motion::Closing && self.pos <= 0.0 {
            self.motion = Motion::Closed;
            self.returning = false;
            return Some(Event::Closed);
        }
        None
    }

    /// Indication for lamps and prompts.
    pub fn lamp(&self) -> Lamp {
        if self.blocked() {
            Lamp::Blocked
        } else if self.moving() {
            Lamp::Moving
        } else if self.motion == Motion::Closed {
            Lamp::Closed
        } else {
            Lamp::Open
        }
    }
}

/// What a control lamp shows: green closed and locked, amber moving, red blocked, blue-ish open.
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub enum Lamp {
    Closed,
    Moving,
    Blocked,
    Open,
}

#[cfg(test)]
mod tests {
    use super::*;

    const DT: f64 = 1.0 / 60.0;

    fn run(l: &mut Leaf, secs: f64, obstructed: bool, may_open: bool) -> Vec<Event> {
        let mut ev = Vec::new();
        let n = (secs / DT).round() as usize;
        for _ in 0..n {
            ev.extend(l.step(DT, obstructed, may_open));
            assert!(l.pos().is_finite() && (0.0..=1.0).contains(&l.pos()), "position out of range: {}", l.pos());
        }
        ev
    }

    #[test]
    fn opens_and_closes_in_travel_time() {
        let mut l = Leaf::new(false, 3.0);
        assert_eq!(l.toggle(true), Ok(Motion::Opening));
        let ev = run(&mut l, 3.1, false, true);
        assert_eq!(ev, vec![Event::Opened]);
        assert!(l.is_open() && l.pos() == 1.0);
        l.toggle(true).unwrap();
        let ev = run(&mut l, 3.1, false, true);
        assert_eq!(ev, vec![Event::Closed]);
        assert!(l.is_closed() && l.pos() == 0.0);
    }

    #[test]
    fn spam_toggles_never_leave_the_range_or_jump() {
        let mut l = Leaf::new(false, 3.0);
        let mut prev = l.pos();
        for i in 0..600 {
            // F every tick for 10 s, sometimes twice a tick.
            let _ = l.toggle(true);
            if i % 3 == 0 {
                let _ = l.toggle(true);
            }
            l.step(DT, false, true);
            assert!((l.pos() - prev).abs() <= DT / 3.0 + 1e-12, "jumped {} -> {}", prev, l.pos());
            prev = l.pos();
        }
        // An even number of toggles per tick pair keeps it near where it started; it is a valid state.
        assert!(matches!(l.motion(), Motion::Opening | Motion::Closing | Motion::Open | Motion::Closed));
    }

    #[test]
    fn reversal_mid_motion_goes_back_from_where_it_is() {
        let mut l = Leaf::new(false, 4.0);
        l.toggle(true).unwrap();
        run(&mut l, 2.0, false, true);
        let mid = l.pos();
        assert!((mid - 0.5).abs() < 0.02);
        assert_eq!(l.toggle(true), Ok(Motion::Closing));
        run(&mut l, 1.0, false, true);
        assert!((l.pos() - (mid - 0.25)).abs() < 0.02);
        // Retry: open again from mid-travel.
        assert_eq!(l.toggle(true), Ok(Motion::Opening));
        let ev = run(&mut l, 3.5, false, true);
        assert_eq!(ev, vec![Event::Opened]);
    }

    #[test]
    fn blocked_closing_reopens_and_shows_blocked() {
        let mut l = Leaf::new(true, 3.0);
        l.toggle(true).unwrap();
        run(&mut l, 1.0, false, true);
        let at = l.pos();
        assert_eq!(l.step(DT, true, true), Some(Event::Reversed));
        assert_eq!(l.motion(), Motion::Opening);
        assert_eq!(l.pos(), at, "the obstructed step does not move the leaf");
        assert_eq!(l.lamp(), Lamp::Blocked);
        let ev = run(&mut l, 1.5, false, true);
        assert_eq!(ev, vec![Event::Opened]);
        // The blocked lamp goes out after a while; then the leaf shows open.
        run(&mut l, BLOCKED_SHOW_S, false, true);
        assert_eq!(l.lamp(), Lamp::Open);
    }

    #[test]
    fn blocked_opening_returns_closed() {
        let mut l = Leaf::new(false, 3.0);
        l.toggle(true).unwrap();
        run(&mut l, 0.5, false, true);
        assert_eq!(l.step(DT, true, true), Some(Event::Reversed));
        assert_eq!(l.motion(), Motion::Closing);
        let ev = run(&mut l, 1.0, false, true);
        assert_eq!(ev, vec![Event::Closed]);
    }

    #[test]
    fn blocked_both_ways_stops_and_a_command_moves_it_again() {
        let mut l = Leaf::new(true, 3.0);
        l.toggle(true).unwrap();
        run(&mut l, 1.0, false, true);
        l.step(DT, true, true);
        assert_eq!(l.step(DT, true, true), Some(Event::Stopped));
        assert_eq!(l.motion(), Motion::Stopped);
        let at = l.pos();
        run(&mut l, 2.0, true, true);
        assert_eq!(l.pos(), at, "a stopped leaf holds");
        assert!(l.blocked());
        // It was last going open (the return): F closes again.
        assert_eq!(l.toggle(true), Ok(Motion::Closing));
        run(&mut l, 2.5, false, true);
        assert!(l.is_closed());
    }

    #[test]
    fn interlock_refuses_opening_and_allows_closing() {
        let mut l = Leaf::new(false, 3.0);
        assert_eq!(l.toggle(false), Err(Refusal::Interlock));
        assert!(l.is_closed());
        run(&mut l, 1.0, false, false);
        assert!(l.is_closed() && l.pos() == 0.0);
        // Open, then the interlock goes off: closing still works.
        let mut l = Leaf::new(true, 3.0);
        assert_eq!(l.toggle(false), Ok(Motion::Closing));
        // A reversal towards open is refused while the interlock holds.
        assert_eq!(l.toggle(false), Err(Refusal::Interlock));
        assert_eq!(l.motion(), Motion::Closing);
    }

    #[test]
    fn interlock_during_opening_returns_to_closed() {
        let mut l = Leaf::new(false, 3.0);
        l.toggle(true).unwrap();
        run(&mut l, 1.0, false, true);
        assert_eq!(l.step(DT, false, false), Some(Event::InterlockReturn));
        let ev = run(&mut l, 1.5, false, false);
        assert_eq!(ev, vec![Event::Closed]);
    }

    #[test]
    fn obstructed_closing_under_interlock_stops_instead_of_opening() {
        let mut l = Leaf::new(true, 3.0);
        l.toggle(false).unwrap();
        run(&mut l, 0.5, false, false);
        assert_eq!(l.step(DT, true, false), Some(Event::Stopped));
        assert_eq!(l.motion(), Motion::Stopped);
    }

    #[test]
    fn obstruction_at_rest_does_nothing() {
        let mut l = Leaf::new(true, 3.0);
        assert_eq!(run(&mut l, 1.0, true, true), vec![]);
        assert!(l.is_open() && !l.blocked());
    }
}
