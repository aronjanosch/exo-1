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
