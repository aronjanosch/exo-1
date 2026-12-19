//! When the crew hears and sees "power is short" (#344): one onset for a constraint that
//! persists, a stable indication while it lasts, one recovery. Pure, no Bevy.
//!
//! The reactor gives short, harmless dips (a spool-up after a full command, a `Shed` of about
//! 0.5 s); those must stay silent, so every state change goes through a debounce.

use crate::crew_trial::Constraint;

/// Seconds a constraint must hold without a break before it counts. TODO(initiator): starting
/// values. A burn from idle is below 90 % for about 1.5 s, so `Limited` waits longer than that.
pub const ONSET_LIMITED_S: f64 = 3.0;
pub const ONSET_CUT_S: f64 = 1.0;
/// Seconds without a constraint before the indication clears.
pub const RECOVER_S: f64 = 1.5;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Cue {
    Onset(Constraint),
    Recovered,
}

#[derive(Clone, Copy, Debug, PartialEq)]
enum State {
    Clear,
    /// A constraint was seen; `held` s without a break so far.
    Pending { kind: Constraint, held: f64 },
    /// The indication is on. `clean` s without a constraint so far; `worse` s of a worse one.
    Active { kind: Constraint, clean: f64, worse: f64 },
}

#[derive(Clone, Debug, Default)]
pub struct CueTracker {
    generation: Option<u32>,
    state: Option<State>,
}

fn rank(c: Constraint) -> u8 {
    match c {
        Constraint::None => 0,
        Constraint::Limited => 1,
        Constraint::Cut => 2,
    }
}

fn onset_s(c: Constraint) -> f64 {
    if c == Constraint::Cut { ONSET_CUT_S } else { ONSET_LIMITED_S }
}

impl CueTracker {
    /// The constraint the screens show (stable), `None` when clear or still settling.
    pub fn indication(&self) -> Option<Constraint> {
        match self.state {
            Some(State::Active { kind, .. }) => Some(kind),
            _ => None,
        }
    }

    /// One snapshot step of `dt` s. `generation` changes (a retry) drop everything without a cue.
    pub fn step(&mut self, generation: u32, observed: Constraint, dt: f64) -> Option<Cue> {
        if self.generation != Some(generation) {
            self.generation = Some(generation);
            self.state = Some(State::Clear);
        }
        let dt = if dt.is_finite() { dt.max(0.0) } else { 0.0 };
        let state = self.state.unwrap_or(State::Clear);
        let (next, cue) = match (state, observed) {
            (State::Clear, Constraint::None) => (State::Clear, None),
            (State::Clear, kind) => (State::Pending { kind, held: dt }, None),
            (State::Pending { .. }, Constraint::None) => (State::Clear, None),
            (State::Pending { kind, held }, seen) => {
                // A change of kind restarts the wait: it is a different event.
                let held = if seen == kind { held + dt } else { dt };
                if held >= onset_s(seen) {
                    (State::Active { kind: seen, clean: 0.0, worse: 0.0 }, Some(Cue::Onset(seen)))
                } else {
                    (State::Pending { kind: seen, held }, None)
                }
            }
            (State::Active { kind, clean, .. }, Constraint::None) => {
                let clean = clean + dt;
                if clean >= RECOVER_S { (State::Clear, Some(Cue::Recovered)) } else { (State::Active { kind, clean, worse: 0.0 }, None) }
            }
            (State::Active { kind, .. }, seen) if rank(seen) < rank(kind) => (State::Active { kind: seen, clean: 0.0, worse: 0.0 }, None),
            (State::Active { kind, .. }, seen) if rank(seen) == rank(kind) => (State::Active { kind, clean: 0.0, worse: 0.0 }, None),
            (State::Active { kind, worse, .. }, seen) => {
                // Worse than shown (Limited -> Cut): the indication and one cue follow after the wait.
                let worse = worse + dt;
                if worse >= onset_s(seen) { (State::Active { kind: seen, clean: 0.0, worse: 0.0 }, Some(Cue::Onset(seen))) } else { (State::Active { kind, clean: 0.0, worse }, None) }
            }
        };
        self.state = Some(next);
        cue
    }
}
