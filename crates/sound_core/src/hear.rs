//! What distance and walls do to a source on its way to the listener.
use crate::dsp::{Lp, Smooth, sane};
use crate::{Barrier, Hear};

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
        Barrier::Door { open } => {
            let o = sane(open, 0.0, 1.0);
            (0.3 + 0.7 * o, 450.0 * (20_000.0f32 / 450.0).powf(o))
        }
        Barrier::Hull => (hull, hull_hz),
        Barrier::Outside => (0.02, 200.0),
    };
    (far * gain, cutoff)
}

/// One source's way to the listener.
#[derive(Clone, Copy, Debug)]
pub struct Path {
    carry: Carry,
    gain: Smooth,
    k: Smooth,
    lp: [Lp; 2],
}

impl Path {
    pub fn new(hear: Hear, carry: Carry) -> Path {
        let (gain, cutoff) = route(hear, carry);
        Path { carry, gain: Smooth::new(gain, 0.08, 0.08), k: Smooth::new(Lp::coefficient(cutoff), 0.08, 0.08), lp: Default::default() }
    }

    /// Glide to a new position.
    pub fn set(&mut self, hear: Hear) {
        let (gain, cutoff) = route(hear, self.carry);
        self.gain.target = gain;
        self.k.target = Lp::coefficient(cutoff);
    }

    pub fn process(&mut self, x: f32) -> f32 {
        let k = self.k.next();
        let y = self.lp[0].process_with(x, k);
        self.lp[1].process_with(y, k) * self.gain.next()
    }
}
