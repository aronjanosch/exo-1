//! Deck rails (#382): a cargo floor with several restraint spots. Each spot locks one case where it
//! already rests on the deck, with a small squaring-up inside the spot's footprint; nothing is
//! carried into a pocket. Pure rules in ship-local space (x starboard, y up); the glue moves the
//! body, sets the lock flag and draws the latch.
//!
//! Securing takes a case that is set down (not in anyone's hands), at rest, upright, with its
//! centre inside a free spot's footprint. The case keeps its place; only its heading snaps to the
//! nearest quarter turn of the spot and its box is pushed back inside the footprint by at most
//! `align_max_m`. The swept box of that correction must not touch another case or the walker.
use glam::DVec3;
use serde::Deserialize;

/// One restraint spot: a rectangle on the deck. Its axes are the ship's x and z (rails run along
/// the hull), so every box here is axis-aligned in ship space.
#[derive(Deserialize, Clone, Debug, PartialEq)]
#[serde(deny_unknown_fields)]
pub struct RailSpot {
    /// Name for prompts, reports and the latch node (`latch_<id>` in the model).
    pub id: String,
    /// Floor point at the middle of the footprint, ship-local (m).
    pub centre: [f64; 3],
    /// Half size of the legal footprint on the deck: x, z (m).
    pub half: [f64; 2],
}

impl RailSpot {
    pub fn floor(&self) -> DVec3 {
        DVec3::from_array(self.centre)
    }

    /// The case centre (x, z) lies inside the footprint.
    pub fn contains(&self, p: DVec3) -> bool {
        let c = self.floor();
        (p.x - c.x).abs() <= self.half[0] && (p.z - c.z).abs() <= self.half[1]
    }
}

#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub enum SpotState {
    Free,
    /// Opaque key of the case locked here.
    Secured(u64),
    /// Free, and this case was just let go here: F at it picks it up instead of locking it again,
    /// until it is lifted or leaves the footprint (`RailBay::note_moved`).
    Released(u64),
}

#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub enum RailRefusal {
    NotInThisShip,
    /// In someone's hands (the actor's too): set it down first.
    InHands,
    /// Already locked in a spot.
    AlreadySecured,
    /// Still sliding or falling.
    Moving,
    /// Not standing upright on the deck (tipped, or on top of another case).
    NotOnDeck,
    /// Its centre is not inside any spot's footprint.
    NoSpot,
    /// The spot holds another case.
    Occupied,
    /// Just released here: F picks it up.
    JustReleased,
    /// Bigger than the footprint.
    TooBig,
    /// Further out of the footprint than the alignment may push it.
    TooFarOff,
    OutOfReach,
    /// Another case or the walker is in the way of the squared-up box.
    Blocked,
}

#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub enum UnlatchRefusal {
    NotSecured,
    OutOfReach,
}

/// A case as the rules see it, ship-local.
#[derive(Copy, Clone, Debug)]
pub struct DeckCase {
    pub key: u64,
    pub in_ship: bool,
    /// Held by anyone, the actor included.
    pub held: bool,
    pub pos: DVec3,
    pub forward: DVec3,
    pub up: DVec3,
    pub half: DVec3,
    pub vel: DVec3,
}

/// Something the squared-up case must not touch: an axis-aligned box, ship-local.
#[derive(Copy, Clone, Debug, PartialEq)]
pub struct Obstacle {
    pub min: DVec3,
    pub max: DVec3,
}

impl Obstacle {
    /// Bounding box of a box with half extents `half`, rotated so its -z points along `forward`.
    pub fn of_box(pos: DVec3, forward: DVec3, up: DVec3, half: DVec3) -> Obstacle {
        let e = extent(forward, up, half);
        Obstacle { min: pos - e, max: pos + e }
    }

    /// Volume shared with `o`, each side shrunk by `skin` (m³; 0 when apart or only touching).
    fn shared(&self, o: &Obstacle, skin: f64) -> f64 {
        (0..3).map(|i| (self.max[i].min(o.max[i]) - self.min[i].max(o.min[i]) - skin).max(0.0)).product()
    }
}

/// Half extents along ship x, y, z of a box with heading `forward` and up `up`.
fn extent(forward: DVec3, up: DVec3, half: DVec3) -> DVec3 {
    let up = up.try_normalize().unwrap_or(DVec3::Y);
    let f = (forward - up * forward.dot(up)).try_normalize().unwrap_or(up.any_orthonormal_vector());
    let (ax, ay, az) = (f.cross(up), up, -f);
    DVec3::new(
        ax.x.abs() * half.x + ay.x.abs() * half.y + az.x.abs() * half.z,
        ax.y.abs() * half.x + ay.y.abs() * half.y + az.y.abs() * half.z,
        ax.z.abs() * half.x + ay.z.abs() * half.y + az.z.abs() * half.z,
    )
}

/// What a granted secure does: put the case exactly here, at rest against the deck, and lock it.
#[derive(Copy, Clone, Debug, PartialEq)]
pub struct RailSecure {
    pub spot: usize,
    pub key: u64,
    pub pos: DVec3,
    pub forward: DVec3,
    /// How far the alignment moved the centre (m), for the report.
    pub shift: f64,
    /// Zero: the case sits still against the deck.
    pub vel_local: DVec3,
}

/// What a granted release does: unlock the case where it is.
#[derive(Copy, Clone, Debug, PartialEq)]
pub struct RailRelease {
    pub spot: usize,
    pub key: u64,
    /// Zero in the cabin frame: the case leaves at rest relative to the deck, whatever the ship
    /// does, so a release in flight does not fling it with a stale velocity.
    pub vel_local: DVec3,
}

#[derive(Clone, Debug, PartialEq)]
pub struct RailBay {
    pub spots: Vec<RailSpot>,
    pub state: Vec<SpotState>,
    /// How far the actor's feet may be from the case centre (m), as for the pocket restraint.
    pub reach_m: f64,
    /// Largest push of the case centre back into the footprint (m).
    pub align_max_m: f64,
}

/// Faster than this against the deck (m/s) is not at rest.
pub const REST_SPEED: f64 = 0.15;
/// The case's up may lean this far from the deck's up (deg) and still count as upright.
pub const MAX_TILT_DEG: f64 = 8.0;
/// How far above the deck (beyond its half height) a resting case may sit (m): crates rest a few
/// millimetres above the floor collider.
const DECK_SLACK: f64 = 0.03;
/// Touching contacts are allowed: boxes must overlap by more than this to block (m).
const SKIN: f64 = 0.005;

impl RailBay {
    /// Default reach and alignment. TODO(initiator): 0.15 m alignment is a starting value.
    pub fn new(spots: Vec<RailSpot>) -> Result<RailBay, String> {
        for (i, s) in spots.iter().enumerate() {
            if !DVec3::from_array(s.centre).is_finite() || !(s.half[0] > 0.0 && s.half[1] > 0.0) {
                return Err(format!("rail spot '{}': centre must be finite, half sizes positive", s.id));
            }
            if spots[..i].iter().any(|o| o.id == s.id) {
                return Err(format!("rail spot '{}': id used twice", s.id));
            }
            if let Some(o) = spots[..i].iter().find(|o| (o.centre[0] - s.centre[0]).abs() < o.half[0] + s.half[0] && (o.centre[2] - s.centre[2]).abs() < o.half[1] + s.half[1]) {
                return Err(format!("rail spots '{}' and '{}' overlap", o.id, s.id));
            }
        }
        let n = spots.len();
        Ok(RailBay { spots, state: vec![SpotState::Free; n], reach_m: 2.0, align_max_m: 0.15 })
    }

    pub fn spot_at(&self, p: DVec3) -> Option<usize> {
        self.spots.iter().position(|s| s.contains(p))
    }

    /// The spot holding this case, if any.
    pub fn spot_of(&self, key: u64) -> Option<usize> {
        self.state.iter().position(|s| *s == SpotState::Secured(key))
    }

    pub fn secured(&self) -> impl Iterator<Item = (usize, u64)> + '_ {
        self.state.iter().enumerate().filter_map(|(i, s)| match s {
            SpotState::Secured(k) => Some((i, *k)),
            _ => None,
        })
    }

    pub fn try_secure(&self, case: DeckCase, actor_local: DVec3, obstacles: &[Obstacle]) -> Result<RailSecure, RailRefusal> {
        if !case.in_ship {
            return Err(RailRefusal::NotInThisShip);
        }
        if case.held {
            return Err(RailRefusal::InHands);
        }
        if self.spot_of(case.key).is_some() {
            return Err(RailRefusal::AlreadySecured);
        }
        if !(case.pos.is_finite() && case.vel.is_finite() && case.half.is_finite() && case.forward.is_finite() && case.up.is_finite()) {
            return Err(RailRefusal::NotOnDeck);
        }
        if case.vel.length() > REST_SPEED {
            return Err(RailRefusal::Moving);
        }
        let up = case.up.try_normalize().ok_or(RailRefusal::NotOnDeck)?;
        if up.angle_between(DVec3::Y).to_degrees() > MAX_TILT_DEG {
            return Err(RailRefusal::NotOnDeck);
        }
        let i = self.spot_at(case.pos).ok_or(RailRefusal::NoSpot)?;
        let spot = &self.spots[i];
        let floor = spot.floor();
        let lift = case.pos.y - case.half.y - floor.y;
        if !(-DECK_SLACK..=DECK_SLACK).contains(&lift) {
            return Err(RailRefusal::NotOnDeck);
        }
        match self.state[i] {
            SpotState::Secured(_) => return Err(RailRefusal::Occupied),
            SpotState::Released(k) if k == case.key => return Err(RailRefusal::JustReleased),
            _ => {}
        }
        // Heading: the nearest quarter turn to the rail; its half extents on the deck follow.
        let f = DVec3::new(case.forward.x, 0.0, case.forward.z).try_normalize().ok_or(RailRefusal::NotOnDeck)?;
        let quarter = (f.x.atan2(-f.z) / std::f64::consts::FRAC_PI_2).round();
        let q = quarter * std::f64::consts::FRAC_PI_2;
        let forward = DVec3::new(q.sin(), 0.0, -q.cos());
        let forward = DVec3::new(forward.x.round(), 0.0, forward.z.round());
        let (ex, ez) = if forward.x != 0.0 { (case.half.z, case.half.x) } else { (case.half.x, case.half.z) };
        let (rx, rz) = (spot.half[0] - ex, spot.half[1] - ez);
        if rx < -1e-9 || rz < -1e-9 {
            return Err(RailRefusal::TooBig);
        }
        let (rx, rz) = (rx.max(0.0), rz.max(0.0));
        let pos = DVec3::new(case.pos.x.clamp(floor.x - rx, floor.x + rx), case.pos.y, case.pos.z.clamp(floor.z - rz, floor.z + rz));
        let shift = pos.distance(case.pos);
        if shift > self.align_max_m + 1e-9 {
            return Err(RailRefusal::TooFarOff);
        }
        let d = actor_local.distance(case.pos);
        if !(d.is_finite() && d <= self.reach_m) {
            return Err(RailRefusal::OutOfReach);
        }
        // Swept box: the squared-up box at the start and at the end, and everything between. It
        // blocks where it reaches further into a case or the walker than the case already does
        // where it stands (a walker beside a case that does not move is no obstacle).
        let e = DVec3::new(ex, case.half.y, ez);
        let swept = Obstacle { min: case.pos.min(pos) - e, max: case.pos.max(pos) + e };
        let now = Obstacle::of_box(case.pos, case.forward, case.up, case.half);
        if obstacles.iter().any(|o| swept.shared(o, SKIN) > now.shared(o, SKIN) + 1e-9) {
            return Err(RailRefusal::Blocked);
        }
        Ok(RailSecure { spot: i, key: case.key, pos, forward, shift, vel_local: DVec3::ZERO })
    }

    /// Records a granted secure. A stale action (spot taken, case secured elsewhere) changes nothing.
    pub fn apply_secure(&mut self, a: &RailSecure) -> bool {
        let free = matches!(self.state.get(a.spot), Some(SpotState::Free | SpotState::Released(_)));
        if !free || self.spot_of(a.key).is_some() {
            return false;
        }
        self.state[a.spot] = SpotState::Secured(a.key);
        true
    }

    pub fn try_release(&self, key: u64, case_pos: DVec3, actor_local: DVec3) -> Result<RailRelease, UnlatchRefusal> {
        let spot = self.spot_of(key).ok_or(UnlatchRefusal::NotSecured)?;
        let d = actor_local.distance(case_pos);
        if !(d.is_finite() && d <= self.reach_m) {
            return Err(UnlatchRefusal::OutOfReach);
        }
        Ok(RailRelease { spot, key, vel_local: DVec3::ZERO })
    }

    pub fn apply_release(&mut self, r: &RailRelease) -> bool {
        if self.state.get(r.spot) != Some(&SpotState::Secured(r.key)) {
            return false;
        }
        self.state[r.spot] = SpotState::Released(r.key);
        true
    }

    /// The case was lifted or left the footprint: a spot it was just released from is plain free.
    pub fn note_moved(&mut self, key: u64) {
        for s in &mut self.state {
            if *s == SpotState::Released(key) {
                *s = SpotState::Free;
            }
        }
    }

    /// The case is gone (delivered, despawned): no spot keeps it.
    pub fn forget(&mut self, key: u64) {
        for s in &mut self.state {
            if matches!(*s, SpotState::Secured(k) | SpotState::Released(k) if k == key) {
                *s = SpotState::Free;
            }
        }
    }
}
