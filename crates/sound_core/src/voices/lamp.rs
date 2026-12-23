//! One of the start stand's five lamps: a relay tick and a note, each a step above the last, so the
//! wait can be counted from anywhere aboard.
use super::layers::{Layer, Layers};
use crate::Hear;
use crate::dsp::{Rng, Stereo, samples, soft_limit};
use crate::hear::{Carry, Path};

const LEVEL: f32 = 0.085;
const LEN_S: f32 = 0.8;
/// E, G, B, D, G: unmistakably upward.
const NOTES: [f32; 5] = [329.6, 392.0, 493.9, 587.3, 784.0];

pub struct Lamp {
    rng: Rng,
    path: Path,
    layers: Layers<8>,
    n: u32,
}

impl Lamp {
    /// `step`: 1..=5.
    pub fn new(step: u8, hear: Hear, seed: u64) -> Lamp {
        let mut rng = Rng::new(seed);
        let mut l = Layers::new();
        let f = NOTES[usize::from(step.clamp(1, 5)) - 1] * rng.range(0.99, 1.01);
        l.push(Layer::noise(0.0, 1500.0, 7000.0, 0.004, rng.range(1.0, 1.6)));
        l.push(Layer::sine(0.004, f, rng.range(0.1, 0.14), 0.8).swell(0.003));
        l.push(Layer::sine(0.004, f * 2.0, 0.06, 0.25).swell(0.003));
        l.push(Layer::sine(0.004, f * 2.76, 0.025, 0.2));
        // The last one rings on: charged.
        if step >= 5 {
            l.push(Layer::sine(0.09, f * 1.5, 0.12, 0.45).swell(0.004));
        }
        Lamp { rng, path: Path::new(hear, Carry::Knock).with_wet(0.3), layers: l, n: 0 }
    }

    pub fn level(&self) -> f32 {
        0.6 * (1.0 - self.n as f32 / samples(LEN_S) as f32)
    }

    pub fn place(&mut self, hear: Hear) {
        self.path.set(hear);
    }

    pub fn next(&mut self) -> Option<Stereo> {
        if self.n >= samples(LEN_S) {
            return None;
        }
        let left = ((samples(LEN_S) - self.n) as f32 / samples(0.1) as f32).min(1.0);
        self.n += 1;
        let (heavy, rest) = self.layers.next(&mut self.rng);
        Some(self.path.process(soft_limit(LEVEL * (heavy + rest) * left, 0.4, 0.65)))
    }
}
