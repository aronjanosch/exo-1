//! Metal under strain: a stick-slip pulse train through resonances that bend as the part gives.
//! The hull complains with it, and so does a hard landing.
use crate::dsp::{Mode, Rng, SR, decay, samples};
use std::f32::consts::PI;

#[derive(Clone, Copy)]
pub struct Groan {
    n: u32,
    len: u32,
    amp: f32,
    /// Slips per second at the start and at the end.
    rate: [f32; 2],
    slip: f32,
    push: f32,
    push_decay: f32,
    pitch: f32,
    bend: f32,
    modes: [Mode; 3],
}

const PARTS: [(f32, f32, f32); 3] = [(1.0, 0.05, 0.6), (1.62, 0.035, 0.45), (2.87, 0.02, 0.3)];

impl Groan {
    /// `weight` 0..1: heavier strain is lower, longer and louder.
    pub fn new(weight: f32, rng: &mut Rng) -> Groan {
        let pitch = (330.0 - 190.0 * weight) * rng.range(0.8, 1.25);
        let bend = rng.range(0.18, 0.45) * if rng.u32() & 1 == 0 { 1.0 } else { -0.7 };
        Groan {
            n: 0,
            len: samples(rng.range(0.7, 1.2) + 1.3 * weight),
            amp: 0.35 + 0.65 * weight,
            rate: [rng.range(9.0, 22.0), rng.range(24.0, 60.0)],
            slip: 1.0,
            push: 0.0,
            push_decay: decay(0.0025),
            pitch,
            bend,
            modes: PARTS.map(|(r, tau, g)| Mode::driven(pitch * r, tau, g)),
        }
    }

    pub fn next(&mut self, rng: &mut Rng) -> Option<f32> {
        if self.n >= self.len {
            return None;
        }
        let t = self.n as f32 / self.len as f32;
        if self.n.is_multiple_of(32) {
            let pitch = self.pitch * (1.0 + self.bend * t * t);
            for (m, (r, tau, g)) in self.modes.iter_mut().zip(PARTS) {
                m.retune(Mode::driven(pitch * r, tau, g));
            }
        }
        self.n += 1;
        // The part sticks and slips unevenly, quicker toward the middle of the movement.
        let rate = self.rate[0] + (self.rate[1] - self.rate[0]) * (PI * t).sin();
        self.slip += rate / SR;
        if self.slip >= 1.0 {
            self.slip = rng.range(-0.4, 0.3);
            self.push = rng.range(0.3, 1.0);
        }
        self.push *= self.push_decay;
        let drive = self.push * (0.6 + rng.noise()) * 2.5;
        let ring: f32 = self.modes.iter_mut().map(|m| m.process(drive)).sum();
        let env = (t * 6.0).min(1.0) * (1.0 - t).powf(0.8);
        Some(ring * env * self.amp)
    }
}
