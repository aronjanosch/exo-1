//! The host's rule for a crewmate who asks to work a leaf (#391). The actor's place comes from
//! what the host itself knows, never from the request.
use crate::leaf::{Leaf, Motion};

/// A pose older than this (s) is not trusted: the peer went quiet.
pub const POSE_MAX_AGE_S: f64 = 1.0;
/// Slack on the reach (m): the asker's eye and the host's picture of it never match exactly.
const SLACK_M: f64 = 0.3;
/// A walking asker is covered for this much pose age (s); older poses get no more slack.
const COVERED_AGE_S: f64 = 0.2;

/// Another player's motion counts as the presser's own intent for this long (s): the prompt the
/// presser acted on was from before it started.
pub const SAME_INTENT_S: f64 = 0.4;

/// What a press means: `pressed_open` as the presser's toggle reads it now, unless another player
/// started the leaf's motion (towards `heading_open`) `other_started_ago` seconds ago.
pub fn press_intent(pressed_open: bool, heading_open: bool, other_started_ago: Option<f64>) -> bool {
    if other_started_ago.is_some_and(|s| s < SAME_INTENT_S) { heading_open } else { pressed_open }
}

/// Metres added to a control's reach for a pose `age_s` old.
pub fn reach_margin(age_s: f64, walk_speed: f64) -> f64 {
    SLACK_M + walk_speed * age_s.clamp(0.0, COVERED_AGE_S)
}

/// One ask, everything in the ship frame.
#[derive(Clone, Copy, Debug)]
pub struct Ask {
    /// The actor's eye as the host last heard it; `None` when it does not know.
    pub eye: Option<[f64; 3]>,
    pub age_s: f64,
    pub control: [f64; 3],
    pub reach: f64,
    pub margin: f64,
    /// Drive towards open or closed.
    pub open: bool,
    pub powered: bool,
    /// The control is a manual release: it works without power.
    pub manual: bool,
    /// Opening waits for a landed ship.
    pub interlocked: bool,
    pub landed: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Denial {
    Unknown,
    OutOfReach,
    NoPower,
    Interlock,
}

/// Whether an actor at `eye`, as the host last heard it, reaches `at` (one frame for both). The
/// rule for every ask of a crewmate: no fresh pose is unknown, no number is out of reach.
pub fn reaches(eye: Option<[f64; 3]>, age_s: f64, at: [f64; 3], reach: f64) -> Result<(), Denial> {
    let Some(eye) = eye.filter(|_| age_s <= POSE_MAX_AGE_S) else { return Err(Denial::Unknown) };
    let d = (0..3).map(|i| (eye[i] - at[i]).powi(2)).sum::<f64>().sqrt();
    // Written so that a NaN distance is out of reach.
    if !matches!(d.partial_cmp(&reach), Some(std::cmp::Ordering::Less | std::cmp::Ordering::Equal)) {
        return Err(Denial::OutOfReach);
    }
    Ok(())
}

/// Commands the leaf when the ask holds, else says why not and leaves it alone.
pub fn operate(leaf: &mut Leaf, ask: &Ask) -> Result<Motion, Denial> {
    reaches(ask.eye, ask.age_s, ask.control, ask.reach + ask.margin)?;
    if !ask.powered && !ask.manual {
        return Err(Denial::NoPower);
    }
    leaf.command(ask.open, !ask.interlocked || ask.landed).map_err(|_| Denial::Interlock)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ask(open: bool) -> Ask {
        Ask { eye: Some([0.0, 1.7, 1.0]), age_s: 0.05, control: [0.0, 1.5, 0.0], reach: 2.2, margin: reach_margin(0.05, 5.0), open, powered: true, manual: false, interlocked: true, landed: true }
    }

    fn refused(a: Ask, why: Denial) {
        let mut l = Leaf::new(false, 3.0);
        assert_eq!(operate(&mut l, &a), Err(why));
        assert_eq!(l, Leaf::new(false, 3.0), "{why:?}: the leaf is untouched");
    }

    #[test]
    fn out_of_reach_stale_and_unknown_are_refused() {
        refused(Ask { eye: Some([0.0, 1.7, 6.0]), ..ask(true) }, Denial::OutOfReach);
        refused(Ask { eye: Some([f64::NAN, 0.0, 0.0]), ..ask(true) }, Denial::OutOfReach);
        refused(Ask { age_s: POSE_MAX_AGE_S + 0.1, ..ask(true) }, Denial::Unknown);
        refused(Ask { eye: None, ..ask(true) }, Denial::Unknown);
        refused(Ask { powered: false, ..ask(true) }, Denial::NoPower);
        assert!(reach_margin(100.0, 5.0) < 1.5, "an old pose does not widen the reach without end");
    }

    #[test]
    fn the_interlock_refuses_opening_and_allows_closing() {
        refused(Ask { landed: false, ..ask(true) }, Denial::Interlock);
        let mut l = Leaf::new(true, 3.0);
        assert_eq!(operate(&mut l, &Ask { landed: false, ..ask(false) }), Ok(Motion::Closing));
    }

    #[test]
    fn a_press_just_after_another_players_start_does_not_reverse_it() {
        let mut l = Leaf::new(false, 3.0);
        l.command(true, true).unwrap();
        l.step(0.2, false, true);
        assert!(!l.toggle_opens(), "a plain toggle would close it now");
        assert!(press_intent(l.toggle_opens(), l.heading_open(), Some(0.2)), "the other player's intent stands");
        assert!(!press_intent(l.toggle_opens(), l.heading_open(), Some(SAME_INTENT_S)), "later it reverses");
        assert!(!press_intent(l.toggle_opens(), l.heading_open(), None), "the one who started it reverses at once");
    }

    #[test]
    fn two_asks_with_one_intent_give_one_motion() {
        let mut l = Leaf::new(false, 3.0);
        assert_eq!(operate(&mut l, &ask(true)), Ok(Motion::Opening));
        assert_eq!(operate(&mut l, &ask(true)), Ok(Motion::Opening), "it does not reverse");
    }

    #[test]
    fn of_two_opposite_asks_the_later_wins_and_a_follower_gets_the_same() {
        let mut host = Leaf::new(false, 3.0);
        host.command(true, true).unwrap();
        host.step(1.0, false, true);
        operate(&mut host, &ask(true)).unwrap();
        operate(&mut host, &ask(false)).unwrap();
        assert_eq!(host.motion(), Motion::Closing);
        let mut guest = Leaf::new(false, 3.0);
        guest.command(true, true).unwrap();
        guest.follow(host.pos(), host.motion(), host.heading_open(), host.blocked());
        for _ in 0..30 {
            host.step(0.1, false, true);
            guest.step(0.1, false, true);
            assert_eq!((guest.motion(), guest.pos()), (host.motion(), host.pos()));
        }
        assert!(host.is_closed());
    }
}
