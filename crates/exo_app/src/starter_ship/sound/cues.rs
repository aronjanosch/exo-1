//! When something happens, from what the game shows each fixed tick. Pure: no queries here.
use bevy::math::DVec3;

/// A case starts to slide above this speed and stops below the other (m/s).
const SLIDE_START: f64 = 0.25;
const SLIDE_END: f64 = 0.1;
/// ... and it must have left the spot it rested on by this much (m): contact jitter does not.
const SLIDE_LEAVE: f64 = 0.05;
/// Ticks below `SLIDE_END` that end a slide.
const SLIDE_REST_TICKS: u32 = 9;
/// Ticks after a case was held or latched in which it cannot start to slide: it was put there.
const PUT_DOWN_TICKS: u32 = 36;
/// Smoothing of the speed (s); a guest's poses come in uneven steps.
const SPEED_TAU: f64 = 0.08;
/// A step this long (m) in one tick is a hand-over or a correction, not motion.
const JUMP: f64 = 0.5;
/// Above this vertical speed (m/s) a case is falling or flying, not on the deck.
const FALLING: f64 = 0.6;

/// One case's motion against its ship.
#[derive(Default)]
pub struct CaseMotion {
    last: Option<DVec3>,
    anchor: DVec3,
    speed: f64,
    pub sliding: bool,
    rest: u32,
    grace: u32,
}

impl CaseMotion {
    /// Held, latched or otherwise not loose this tick: it cannot slide.
    pub fn taken(&mut self) {
        *self = CaseMotion { grace: PUT_DOWN_TICKS, ..Default::default() };
    }

    /// A loose case at `pos` (ship space). `on_deck`: it stands on a floor. The speed while it slides.
    pub fn step(&mut self, pos: DVec3, on_deck: bool, dt: f64) -> Option<f64> {
        let step = self.last.map(|l| pos - l).filter(|d| d.length() < JUMP);
        self.last = Some(pos);
        let Some(d) = step else {
            self.anchor = pos;
            self.speed = 0.0;
            self.sliding = false;
            return None;
        };
        let raw = if on_deck { d.x.hypot(d.z) / dt } else { 0.0 };
        self.speed += (raw - self.speed) * (1.0 - (-dt / SPEED_TAU).exp());
        self.grace = self.grace.saturating_sub(1);
        self.rest = if self.speed < SLIDE_END { self.rest + 1 } else { 0 };
        if self.sliding {
            self.sliding = self.rest < SLIDE_REST_TICKS;
        } else {
            let left = (pos - self.anchor).with_y(0.0).length() > SLIDE_LEAVE;
            self.sliding = self.grace == 0 && on_deck && self.speed > SLIDE_START && left && (d.y / dt).abs() < FALLING;
        }
        if !self.sliding && (self.speed < SLIDE_END || self.grace > 0) {
            self.anchor = pos;
        }
        self.sliding.then_some(self.speed)
    }
}

/// How long after a case is let go its first contact counts as a set-down (s): the fall, and on a
/// guest the news of it.
const SETDOWN_S: f64 = 1.5;
/// Into the deck faster than this it fell (m/s). A set-down from the hands arrives at about 4.4.
const SETDOWN_MPS: f64 = 5.5;
/// Someone else let go, and it has moved sideways faster than this since: thrown, or torn loose.
const SETDOWN_DRIFT_MPS: f64 = 2.0;

/// A case someone has just let go of, until it has come to the deck.
pub struct LetGo {
    tick: u64,
    at: DVec3,
    /// The case's up then: sideways is across it.
    up: DVec3,
    /// This player's own F: meant, however the case moves. Of others only the motion tells.
    own: bool,
    sounded: bool,
}

/// What a contact of a case that was let go is.
#[derive(Debug, PartialEq)]
pub enum Contact {
    SetDown,
    /// A small second touch of a set-down: nothing to hear.
    Settling,
    /// Anything else, as any other hit.
    Hit,
}

impl LetGo {
    pub fn new(tick: u64, at: DVec3, up: DVec3, own: bool) -> LetGo {
        LetGo { tick, at, up, own, sounded: false }
    }

    pub fn contact(&mut self, tick: u64, dt: f64, speed: f64, pos: DVec3) -> Contact {
        let since = tick.saturating_sub(self.tick) as f64 * dt;
        // A quarter second at least: a few ticks' jitter is no speed.
        let drift = (pos - self.at).reject_from(self.up).length() / since.max(0.25);
        if since > SETDOWN_S || speed > SETDOWN_MPS || (!self.own && !self.sounded && drift > SETDOWN_DRIFT_MPS) {
            return Contact::Hit;
        }
        if std::mem::replace(&mut self.sounded, true) { Contact::Settling } else { Contact::SetDown }
    }
}

/// Airborne this long (s) and this high (support plane above the ground, m) before a touchdown counts.
const AIRBORNE_S: f64 = 1.0;
const AIRBORNE_M: f64 = 0.4;
/// Ticks over which the downward speed before contact is taken.
const SINK_TICKS: usize = 15;

#[derive(Default)]
pub struct Touchdown {
    last: Option<DVec3>,
    air_s: f64,
    armed: bool,
    down: [f64; SINK_TICKS],
    n: usize,
}

impl Touchdown {
    /// One tick. Returns the sink speed (m/s) when the ship has just touched down.
    pub fn step(&mut self, pos: DVec3, up: DVec3, clearance: f64, contact: bool, parked: bool, dt: f64) -> Option<f64> {
        let step = self.last.map(|l| pos - l);
        self.last = Some(pos);
        // Put somewhere else (parking a guest's copy, a test teleport): not a flight.
        let Some(d) = step.filter(|d| d.length() < 5.0) else {
            *self = Touchdown { last: Some(pos), ..Default::default() };
            return None;
        };
        if parked {
            *self = Touchdown { last: Some(pos), ..Default::default() };
            return None;
        }
        if contact {
            self.air_s = 0.0;
            let sink = self.down.iter().copied().fold(0.0, f64::max);
            return std::mem::take(&mut self.armed).then_some(sink);
        }
        self.down[self.n % SINK_TICKS] = -d.dot(up) / dt;
        self.n += 1;
        self.air_s = if clearance > AIRBORNE_M { self.air_s + dt } else { 0.0 };
        self.armed |= self.air_s >= AIRBORNE_S;
        None
    }
}

/// Ramps (from silent to full share) of what loads the frame: acceleration (m/s²), turn rate
/// (rad/s), turn acceleration (rad/s²) and how fast the acceleration changes (m/s³). Set by the
/// ship's own peaks (`starter_ship_field`): cruise 2 and a wide turn 7 m/s² are silent, full
/// thrust or braking is 40, a full roll 2.5 rad/s. TODO(initiator): every number, by ear.
const ACCEL: (f64, f64, f64) = (12.0, 45.0, 0.6);
const TURN: (f64, f64, f64) = (0.6, 2.5, 0.5);
const TURN_ACCEL: (f64, f64, f64) = (1.5, 7.0, 0.3);
const JERK: (f64, f64, f64) = (50.0, 180.0, 0.3);
/// More than this (m/s²) in one tick is a teleport or a correction, not flying.
const NOT_FLOWN: f64 = 150.0;

/// How hard the ship is flown, from its velocities. A guest's copy has the owner's from the
/// snapshots; differencing its posed position instead turns every network hiccup into a creak.
#[derive(Default)]
pub struct HullLoad {
    motion: Option<(DVec3, DVec3)>,
    accel: DVec3,
    turn_accel: f64,
    jerk: f64,
    stress: f64,
}

impl HullLoad {
    /// One tick with the linear and angular velocity (world); `resting`: parked or touching the
    /// ground. Returns the stress 0..1 and the acceleration (m/s²).
    ///
    /// #392: its felt acceleration would replace `accel` and the two turn terms here.
    pub fn step(&mut self, raw_vel: DVec3, raw_turn: DVec3, resting: bool, dt: f64) -> (f64, DVec3) {
        let smooth = |tau: f64| 1.0 - (-dt / tau).exp();
        let last = self.motion.filter(|(v, _)| !resting && (raw_vel - *v).length() * smooth(0.1) / dt < NOT_FLOWN);
        let Some((v, w)) = last else {
            *self = HullLoad { motion: (!resting).then_some((raw_vel, raw_turn)), ..Default::default() };
            return (0.0, DVec3::ZERO);
        };
        let vel = v.lerp(raw_vel, smooth(0.1));
        let turn = w.lerp(raw_turn, smooth(0.1));
        self.motion = Some((vel, turn));
        let was = self.accel;
        self.accel = was.lerp((vel - v) / dt, smooth(0.2));
        self.jerk += ((self.accel - was).length() / dt - self.jerk) * smooth(0.2);
        self.turn_accel += ((turn - w).length() / dt - self.turn_accel) * smooth(0.2);
        let part = |x: f64, (from, to, share): (f64, f64, f64)| ((x - from) / (to - from)).clamp(0.0, 1.0) * share;
        let target = (part(self.accel.length(), ACCEL) + part(turn.length(), TURN) + part(self.turn_accel, TURN_ACCEL) + part(self.jerk, JERK)).min(1.0);
        self.stress += (target - self.stress) * smooth(if target > self.stress { 0.2 } else { 0.5 });
        (self.stress, self.accel)
    }
}

/// A motor's `moving`, without the gaps a guest's correction can leave.
#[derive(Default)]
pub struct Steady {
    pub on: bool,
    off: u32,
}

impl Steady {
    /// `on` at once, off after `hold` ticks without it. Returns true on a change.
    pub fn step(&mut self, on: bool, hold: u32) -> bool {
        let was = self.on;
        if on {
            self.on = true;
            self.off = 0;
        } else if self.on {
            self.off += 1;
            self.on = self.off < hold;
        }
        was != self.on
    }
}
