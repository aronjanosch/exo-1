//! STOP: the big relay bangs open and the hum is torn out of the frame, sinking as it goes. What
//! is left after it belongs to the reactor's fans and the dark ship.
use super::layers::{Layer, Layers};
use crate::Hear;
use crate::dsp::{Rng, Stereo, samples, soft_limit};
use crate::hear::{Carry, Path};

const LEVEL: f32 = 0.34;
const LEN_S: f32 = 2.0;

pub struct Scram {
    rng: Rng,
    path: Path,
    layers: Layers<16>,
    n: u32,
}

impl Scram {
    pub fn new(hear: Hear, seed: u64) -> Scram {
        let mut rng = Rng::new(seed);
        let mut l = Layers::new();
        let tune = rng.range(0.9, 1.12);
        // Blades part, then the second set.
        let second = rng.range(0.05, 0.09);
        for (at, amp) in [(0.0, 1.0), (second, 0.6)] {
            l.push(Layer::noise(at, 500.0, 7000.0, 0.012, 2.4 * amp));
            l.push(Layer::sine(at, rng.range(130.0, 160.0) * tune, 0.07, amp).bend(48.0, 0.03).heavy());
            for (f, a) in [(338.0, 0.45), (815.0, 0.3), (2040.0, 0.2)] {
                l.push(Layer::sine(at, f * tune * rng.range(0.95, 1.05), 0.05, a * amp));
            }
        }
        // The hum dying.
        l.push(Layer::sine(0.04, 165.0 * tune, 0.4, 0.5).bend(34.0, 0.45).swell(0.02));
        l.push(Layer::sine(0.04, 110.0 * tune, 0.45, 0.6).bend(24.0, 0.5).swell(0.02));
        Scram { rng, path: Path::new(hear, Carry::Knock).with_wet(0.5), layers: l, n: 0 }
    }

    pub fn level(&self) -> f32 {
        2.0 * (1.0 - self.n as f32 / samples(LEN_S) as f32)
    }

    pub fn place(&mut self, hear: Hear) {
        self.path.set(hear);
    }

    pub fn next(&mut self) -> Option<Stereo> {
        if self.n >= samples(LEN_S) {
            return None;
        }
        let left = ((samples(LEN_S) - self.n) as f32 / samples(0.3) as f32).min(1.0);
        self.n += 1;
        let (heavy, rest) = self.layers.next(&mut self.rng);
        let x = 0.8 * (2.2 * heavy).tanh() + rest;
        Some(self.path.process(soft_limit(LEVEL * x * left, 0.45, 0.75)))
    }
}
