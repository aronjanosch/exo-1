//! A restraint: a fixed pocket in the cabin that holds one case, in ship-local space. Pure rules
//! for securing and releasing; the glue moves the body and the lock flag.
//!
//! Kackfass-1 pose: centre (-1.75, 0.55, 0.5), facing +x. The cabin's inner port wall is at
//! x = -2.0 and the floor top at y = 0.3, so a 0.5 m case (half 0.25) sits flush on the wall
//! and floor. The lock grid spans x -1.5..1.5, so the pocket lies just outside it; the helm
//! seat is at z = -3 and the ramp starts at z = 4, so z = 0.5 is clear of both.
use glam::DVec3;

#[derive(Copy, Clone, Debug, PartialEq)]
pub struct Restraint {
    /// Centre of the secured case, ship-local.
    pub pose: DVec3,
    pub forward: DVec3,
    /// How far the actor may stand from `pose` (m).
    pub reach_m: f64,
    /// Half extents of the case the pocket takes (it must match: the pose assumes them).
    pub fit: [f64; 3],
}

impl Restraint {
    pub const KACKFASS_1: Restraint = Restraint { pose: DVec3::new(-1.75, 0.55, 0.5), forward: DVec3::X, reach_m: 2.0, fit: [0.25, 0.25, 0.25] };

    /// A pocket for a case of half extents `fit` standing on the floor point `floor` (ship-local),
    /// its front along `forward` (made horizontal). Same reach as the Kackfass-1's.
    pub fn on_floor(floor: DVec3, forward: DVec3, fit: [f64; 3]) -> Restraint {
        let f = DVec3::new(forward.x, 0.0, forward.z).try_normalize().unwrap_or(DVec3::NEG_Z);
        Restraint { pose: floor + DVec3::Y * fit[1], forward: f, reach_m: Self::KACKFASS_1.reach_m, fit }
    }

    /// Floor point under the case (where the model's origin goes).
    pub fn floor(&self) -> DVec3 {
        self.pose - DVec3::Y * self.fit[1]
    }
}

#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub enum RestraintState {
    Empty,
    /// Opaque key of the secured case.
    Secured(u64),
}

#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub enum SecureRefusal {
    OutOfReach,
    Occupied,
    NotInThisShip,
    /// Held by another player. The actor's own hold is let go by the action.
    CaseHeld,
    /// Something else (player, case) stands in the pocket; the glue tests it.
    PoseBlocked,
    WrongSize,
}

#[derive(Copy, Clone, Debug)]
pub struct CaseQuery {
    pub key: u64,
    pub in_ship: bool,
    pub held_by_other: bool,
    /// The actor holds it: allowed, the glue must end the hold (`SecureAction::release_hold`).
    pub held_by_actor: bool,
    pub half: DVec3,
    pub pose_clear: bool,
}

#[derive(Copy, Clone, Debug, PartialEq)]
pub struct SecureAction {
    pub key: u64,
    /// Place the body exactly here, ship-local, at rest in the cabin.
    pub pose: DVec3,
    pub forward: DVec3,
    pub vel_local: DVec3,
    /// End the actor's hold and clear the body's held marker.
    pub release_hold: bool,
    pub state: RestraintState,
}

#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub enum ReleaseRefusal {
    Empty,
    OutOfReach,
}

#[derive(Copy, Clone, Debug, PartialEq)]
pub struct ReleaseAction {
    pub key: u64,
    pub pose: DVec3,
    pub forward: DVec3,
    /// Zero in the cabin frame: the case leaves at rest relative to the ship, so ship
    /// acceleration does not fling it.
    pub vel_local: DVec3,
    pub state: RestraintState,
}

fn within(r: &Restraint, actor: DVec3) -> bool {
    let d = actor.distance(r.pose);
    d.is_finite() && d <= r.reach_m
}

pub fn try_secure(r: &Restraint, state: &RestraintState, case: CaseQuery, actor_pos_local: DVec3) -> Result<SecureAction, SecureRefusal> {
    if !case.in_ship {
        return Err(SecureRefusal::NotInThisShip);
    }
    if case.held_by_other {
        return Err(SecureRefusal::CaseHeld);
    }
    if *state != RestraintState::Empty {
        return Err(SecureRefusal::Occupied);
    }
    let fit = DVec3::from_array(r.fit);
    if !case.half.is_finite() || (case.half - fit).abs().max_element() > 1e-3 {
        return Err(SecureRefusal::WrongSize);
    }
    if !within(r, actor_pos_local) {
        return Err(SecureRefusal::OutOfReach);
    }
    if !case.pose_clear {
        return Err(SecureRefusal::PoseBlocked);
    }
    Ok(SecureAction { key: case.key, pose: r.pose, forward: r.forward, vel_local: DVec3::ZERO, release_hold: case.held_by_actor, state: RestraintState::Secured(case.key) })
}

pub fn try_release(r: &Restraint, state: &RestraintState, actor_pos_local: DVec3) -> Result<ReleaseAction, ReleaseRefusal> {
    let RestraintState::Secured(key) = *state else { return Err(ReleaseRefusal::Empty) };
    if !within(r, actor_pos_local) {
        return Err(ReleaseRefusal::OutOfReach);
    }
    Ok(ReleaseAction { key, pose: r.pose, forward: r.forward, vel_local: DVec3::ZERO, state: RestraintState::Empty })
}
