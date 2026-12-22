//! What distance, walls and the turn of the head do to a source on its way to the listener's ears.
use crate::dsp::{Lp, SR, Smooth, Stereo, sane};
use crate::reverb::ROOMS;
use crate::{Barrier, Hear, Room};

#[derive(Clone, Copy, Debug)]
pub enum Carry {
    /// Through the air.
    Air,
    /// Cargo shakes the deck it lies on, so it carries far and through walls.
    Deck,
    /// Electrics and pipes: conducted along the ship, so a fault is noticed a deck away.
    Conduit,
    /// A hard knock on the deck plates rings through the whole frame, hardly dulled.
    Knock,
    /// A crate into a bulkhead: the same frame takes it, and it has to tower over that knock.
    Slam,
}

/// How far to the side the loudest placement goes: -1..1 would leave the far ear silent.
const PAN_MAX: f32 = 0.85;
/// Longest time between the ears, in samples (0.6 ms).
const EAR_DELAY: f32 = 0.0006 * SR;
/// Delay line of the far ear; longer than `EAR_DELAY` plus one for the interpolation.
const LINE: usize = 32;
/// The far ear sits in the head's shadow, a source behind is heard past the ear's back.
const SHADOW_HZ: f32 = 3500.0;
const BEHIND_HZ: f32 = 4500.0;

/// Where the source sits: left/right (-1..1) and how much it is dulled for being behind or, as a
/// hint only (two ears cannot tell), below. Walls widen it: less side to side.
fn place(hear: Hear) -> (f32, f32) {
    let [x, y, z] = hear.dir;
    let most = x.abs().max(y.abs()).max(z.abs());
    if !(x.is_finite() && y.is_finite() && z.is_finite() && most > 1e-6) {
        return (0.0, 0.0);
    }
    // Scaled first, or squaring a huge vector overflows.
    let [x, y, z] = [x / most, y / most, z / most];
    let len = (x * x + y * y + z * z).sqrt();
    let width = match hear.barrier {
        Barrier::Clear => 1.0,
        Barrier::Door { open } => 0.55 + 0.45 * sane(open, 0.0, 1.0),
        Barrier::Hull => 0.5,
        Barrier::Outside => 0.6,
    };
    (x / len * PAN_MAX * width, ((z / len).max(0.0) + 0.5 * (-y / len).max(0.0)).min(1.0))
}

/// Gain and low-pass cut-off.
fn route(hear: Hear, carry: Carry) -> (f32, f32) {
    let (half_at_m, hull, hull_hz) = match carry {
        Carry::Air => (8.0, 0.22, 320.0),
        Carry::Deck => (40.0, 0.75, 550.0),
        Carry::Conduit => (20.0, 0.45, 850.0),
        Carry::Knock => (80.0, 0.9, 1800.0),
        Carry::Slam => (80.0, 0.95, 900.0),
    };
    let far = 1.0 / (1.0 + (sane(hear.distance_m, 0.0, 10_000.0) - 1.5).max(0.0) / half_at_m);
    let (gain, cutoff) = match hear.barrier {
        Barrier::Clear => (1.0, 20_000.0),
        // Through the air or through the frame, whichever carries more: an opening door never
        // makes a source quieter or duller than the shut bulkhead.
        Barrier::Door { open } => {
            let o = sane(open, 0.0, 1.0);
            ((0.3 + 0.7 * o).max(hull), (450.0 * (20_000.0f32 / 450.0).powf(o)).max(hull_hz))
        }
        Barrier::Hull => (hull, hull_hz),
        Barrier::Outside => (0.02, 200.0),
    };
    (far * gain, cutoff)
}

/// How much of a source reaches the listener, 0..1.
pub fn audible(hear: Hear, carry: Carry) -> f32 {
    route(hear, carry).0
}

/// How much goes into the source's room: through the same walls, but falling off far less with
/// distance than the direct sound, so far things sound wetter.
fn send(hear: Hear, carry: Carry) -> [f32; ROOMS] {
    let near = Hear { distance_m: 0.0, ..hear };
    let walls = route(near, carry).0;
    let far = if walls > 0.0 { route(hear, carry).0 / walls } else { 0.0 };
    // Less of a room comes through its walls than of the sound that made it.
    let doorway = match hear.barrier {
        Barrier::Clear => 1.0,
        Barrier::Door { open } => 0.55 + 0.45 * sane(open, 0.0, 1.0),
        Barrier::Hull | Barrier::Outside => 0.55,
    };
    let level = doorway * walls * far.max(0.0).powf(0.35);
    let room = match hear.room {
        Room::Dry => None,
        Room::Hold => Some(0),
        Room::Corridor => Some(1),
        Room::Mess => Some(2),
        Room::Outside => Some(3),
    };
    std::array::from_fn(|i| if room == Some(i) { level } else { 0.0 })
}

/// One source's way to the listener.
#[derive(Clone, Copy, Debug)]
pub struct Path {
    carry: Carry,
    gain: Smooth,
    k: Smooth,
    lp: [Lp; 2],
    pan: Smooth,
    dull: Smooth,
    send: [Smooth; ROOMS],
    /// Share of the room this kind of source takes: a steady drone would only fill it with wash.
    wet: f32,
    /// Filter states of the dulling behind and of the far ear, and their strongest coefficients.
    behind: f32,
    shadow: f32,
    behind_k: f32,
    shadow_k: f32,
    line: [f32; LINE],
    at: usize,
}

impl Path {
    pub fn new(hear: Hear, carry: Carry) -> Path {
        let (gain, cutoff) = route(hear, carry);
        let (pan, dull) = place(hear);
        Path {
            carry,
            gain: Smooth::new(gain, 0.08, 0.08),
            k: Smooth::new(Lp::coefficient(cutoff), 0.08, 0.08),
            lp: Default::default(),
            pan: Smooth::new(pan, 0.04, 0.04),
            dull: Smooth::new(dull, 0.04, 0.04),
            send: send(hear, carry).map(|x| Smooth::new(x, 0.12, 0.12)),
            wet: 1.0,
            behind: 0.0,
            shadow: 0.0,
            behind_k: Lp::coefficient(BEHIND_HZ),
            shadow_k: Lp::coefficient(SHADOW_HZ),
            line: [0.0; LINE],
            at: 0,
        }
    }

    pub fn with_wet(mut self, wet: f32) -> Path {
        self.wet = wet;
        self
    }

    /// Glide to a new position.
    pub fn set(&mut self, hear: Hear) {
        let (gain, cutoff) = route(hear, self.carry);
        self.gain.target = gain;
        self.k.target = Lp::coefficient(cutoff);
        (self.pan.target, self.dull.target) = place(hear);
        for (s, to) in self.send.iter_mut().zip(send(hear, self.carry)) {
            s.target = to;
        }
    }

    /// Both ears. A centred source in front comes out of each exactly as it went through the walls.
    pub fn process(&mut self, x: f32) -> Stereo {
        let k = self.k.next();
        let y = self.lp[0].process_with(x, k);
        let y = self.lp[1].process_with(y, k);
        let filtered = y * self.wet;
        let into = std::array::from_fn(|i| filtered * self.send[i].next());
        let y = y * self.gain.next();
        let y = smear(&mut self.behind, y, 1.0 - self.dull.next() * (1.0 - self.behind_k));

        let pan = self.pan.next();
        let side = pan.abs();
        self.line[self.at] = y;
        let delay = side * EAR_DELAY;
        let (whole, part) = (delay as usize, delay.fract());
        let back = |n: usize| self.line[(self.at + LINE - n) % LINE];
        let late = back(whole) * (1.0 - part) + back(whole + 1) * part;
        self.at = (self.at + 1) % LINE;
        let far = smear(&mut self.shadow, late, 1.0 - side / PAN_MAX * (1.0 - self.shadow_k));

        let (l, r) = if pan > 0.0 { (far, y) } else { (y, far) };
        Stereo { l: l * (1.0 - pan).sqrt(), r: r * (1.0 + pan).sqrt(), send: into }
    }
}

/// A one-pole low-pass that is exactly out of the way at coefficient 1.
fn smear(state: &mut f32, x: f32, k: f32) -> f32 {
    *state = if k >= 1.0 { x } else { *state + (x - *state) * k };
    *state
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_door_is_never_worse_than_the_shut_bulkhead() {
        for carry in [Carry::Air, Carry::Deck, Carry::Conduit, Carry::Knock, Carry::Slam] {
            let (gain, cutoff) = route(Hear::new(10.0, Barrier::Hull), carry);
            for step in 0..=20 {
                let open = step as f32 / 20.0;
                let (g, c) = route(Hear::new(10.0, Barrier::Door { open }), carry);
                assert!(g >= gain && c >= cutoff, "{carry:?} door {open}: {g} {c} below {gain} {cutoff}");
            }
        }
    }
}
