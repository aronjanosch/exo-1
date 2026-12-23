//! The host's rules for crewmates and cases (#391). The asker's place always comes from what the
//! host itself knows; a request carries none. All positions of one call are in one frame.
use glam::DVec3;

use crate::holders::{CrateId, Holders, PlayerId, Refusal};
use crate::GrabConfig;

/// A released case may be this far from the last pose the holder streamed (m): a throw at the
/// speed cap covers it in the time two lost datagrams take, with room to spare.
pub const RELEASE_JUMP_M: f64 = 2.0;
/// A case hitting slower than this (m/s) is no hit: a resting or chattering contact picks up
/// about 0.2 m/s per step from gravity.
pub const HIT_MPS: f64 = 1.0;
/// At most one hit per case in this time (s).
pub const HIT_GAP_S: f64 = 0.25;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Denial {
    Gone,
    /// Locked in a rail spot: release it first.
    Secured,
    Taken(PlayerId),
    HandsFull,
    OutOfReach,
    /// The host has no fresh pose of the asker.
    Unknown,
}

/// From the eye to the centre of a case that hands can take (m), as the pick-up prompt offers it.
pub fn take_reach(cfg: &GrabConfig, half: DVec3) -> f64 {
    let base = if cfg.tool_enabled { cfg.tool_max_range } else { cfg.hand_range };
    base + half.max_element()
}

/// How far a held case can be from the holder's eye (m): the hold point plus the error at which
/// the hold breaks, and never less than where it was picked up.
pub fn hold_reach(cfg: &GrabConfig, half: DVec3) -> f64 {
    take_reach(cfg, half).max(cfg.hold_gap + half.z + cfg.break_distance)
}

/// `at` is within `reach` of `eye`. No eye and no number are out of reach.
pub fn within(eye: Option<DVec3>, at: DVec3, reach: f64) -> bool {
    eye.is_some_and(|e| e.distance(at) <= reach)
}

/// A crewmate asks to hold a case. Books it on success.
pub fn take(book: &mut Holders, id: CrateId, player: PlayerId, secured: bool, eye: Option<DVec3>, at: DVec3, reach: f64) -> Result<(), Denial> {
    if !book.knows(id) {
        return Err(Denial::Gone);
    }
    if secured {
        return Err(Denial::Secured);
    }
    if let Some(p) = book.holder(id).filter(|p| *p != player) {
        return Err(Denial::Taken(p));
    }
    if eye.is_none() {
        return Err(Denial::Unknown);
    }
    if !within(eye, at, reach) {
        return Err(Denial::OutOfReach);
    }
    book.ask(id, player).map_err(|e| match e {
        Refusal::Taken(p) => Denial::Taken(p),
        Refusal::HandsFull(_) => Denial::HandsFull,
        Refusal::Unknown => Denial::Gone,
    })
}

/// Whether the holder's release pose is believed: near the holder and near the case's last
/// streamed pose. Otherwise the case stays at that last pose.
pub fn release_ok(eye: Option<DVec3>, pose: DVec3, last: DVec3, reach: f64) -> bool {
    within(eye, pose, reach) && pose.distance(last) <= RELEASE_JUMP_M
}

/// Whether this step of a case is a hit worth telling: fast or damaging, and not within the gap
/// of the last one told.
pub fn hit_due(last: Option<f64>, now: f64, speed: f64, loss: f64) -> bool {
    (speed >= HIT_MPS || loss > 0.0) && last.is_none_or(|t| now - t >= HIT_GAP_S)
}

#[cfg(test)]
mod tests {
    use super::*;

    const EYE: Option<DVec3> = Some(DVec3::new(0.0, 1.7, 0.0));
    const NEAR: DVec3 = DVec3::new(0.0, 0.3, -1.0);
    const FAR: DVec3 = DVec3::new(0.0, 0.3, -6.0);

    fn book() -> (Holders, CrateId) {
        let mut h = Holders::default();
        let c = h.register();
        (h, c)
    }

    #[test]
    fn the_first_of_two_asks_wins_and_the_loser_hears_who() {
        let (mut h, c) = book();
        assert_eq!(take(&mut h, c, 2, false, EYE, NEAR, 2.5), Ok(()));
        assert_eq!(take(&mut h, c, 3, false, EYE, NEAR, 2.5), Err(Denial::Taken(2)));
        assert_eq!(h.holder(c), Some(2));
    }

    #[test]
    fn secured_unreachable_unknown_and_gone_cases_are_refused_and_stay_free() {
        let (mut h, c) = book();
        assert_eq!(take(&mut h, c, 2, true, EYE, NEAR, 2.5), Err(Denial::Secured));
        assert_eq!(take(&mut h, c, 2, false, EYE, FAR, 2.5), Err(Denial::OutOfReach));
        assert_eq!(take(&mut h, c, 2, false, EYE, DVec3::NAN, 2.5), Err(Denial::OutOfReach));
        assert_eq!(take(&mut h, c, 2, false, None, NEAR, 2.5), Err(Denial::Unknown));
        assert_eq!(h.holder(c), None);
        h.forget(c);
        assert_eq!(take(&mut h, c, 2, false, EYE, NEAR, 2.5), Err(Denial::Gone));
    }

    #[test]
    fn a_leaver_frees_only_its_own_case() {
        let (mut h, a) = book();
        let b = h.register();
        take(&mut h, a, 2, false, EYE, NEAR, 2.5).unwrap();
        take(&mut h, b, 1, false, EYE, NEAR, 2.5).unwrap();
        assert_eq!(h.player_left(2), vec![a]);
        assert_eq!((h.holder(a), h.holder(b)), (None, Some(1)));
    }

    #[test]
    fn a_release_is_believed_near_the_holder_and_the_stream_only() {
        let last = DVec3::new(0.0, 1.2, -1.0);
        assert!(release_ok(EYE, last + DVec3::new(0.0, 0.0, -0.3), last, 3.0), "a set-down or a throw's first step");
        assert!(!release_ok(EYE, FAR, last, 3.0), "not near the holder");
        assert!(!release_ok(EYE, DVec3::new(0.0, 1.2, 1.5), last, 3.0), "within reach but not where the case was");
        assert!(!release_ok(None, last, last, 3.0), "a stale holder proves nothing");
        assert!(!release_ok(EYE, DVec3::NAN, last, 3.0));
    }

    #[test]
    fn resting_contact_is_no_hit_and_hits_are_capped() {
        assert!(!hit_due(None, 1.0, 0.3, 0.0));
        assert!(hit_due(None, 1.0, 1.2, 0.0));
        assert!(hit_due(None, 1.0, 0.1, 0.05), "damage is always a hit");
        assert!(!hit_due(Some(1.0), 1.1, 3.0, 0.1), "inside the gap");
        assert!(hit_due(Some(1.0), 1.0 + HIT_GAP_S, 3.0, 0.0));
        assert!(!hit_due(None, 1.0, f64::NAN, 0.0));
    }
}
