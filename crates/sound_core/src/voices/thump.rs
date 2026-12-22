//! A flat hand on the terrain table: the sheet metal booms and the pins under it rattle and settle.
//! Every one is drawn anew.
use super::layers::{Layer, Layers};
use crate::Hear;
use crate::dsp::{Rng, Stereo, samples, soft_limit};
use crate::hear::{Carry, Path};

const LEVEL: f32 = 0.3;
const LEN_S: f32 = 1.4;
const PINS: usize = 22;

pub struct Thump {
    rng: Rng,
    path: Path,
    layers: Layers<32>,
    n: u32,
}

impl Thump {
    pub fn new(hear: Hear, seed: u64) -> Thump {
        let mut rng = Rng::new(seed);
        let mut l = Layers::new();
        let tune = rng.range(0.9, 1.12);
        // The palm: a slap and the body behind it.
        l.push(Layer::noise(0.0, 250.0, 2600.0, 0.014, rng.range(1.3, 1.8)));
        l.push(Layer::sine(0.0, 150.0 * tune, 0.06, 1.0).bend(85.0, 0.04).heavy());
        // The sheet.
        for (f, a) in [(233.0, 0.45), (521.0, 0.3), (1187.0, 0.16)] {
            l.push(Layer::sine(0.004, f * tune * rng.range(0.94, 1.06), rng.range(0.09, 0.2), a).wobble(rng.range(9.0, 16.0), 0.012));
        }
        // Pins: quick at first, then fewer and fainter until the last one finds its hole.
        let mut at = 0.035;
        for i in 0..PINS {
            let fade = 1.0 - i as f32 / PINS as f32;
            let amp = rng.range(0.25, 1.0) * (0.15 + 0.85 * fade * fade);
            if i % 3 == 0 {
                l.push(Layer::noise(at, 3000.0, 8000.0, 0.003, 1.2 * amp));
            } else {
                l.push(Layer::sine(at, rng.range(1800.0, 5200.0), rng.range(0.004, 0.014), 0.4 * amp));
            }
            at += rng.range(0.008, 0.03) * (1.0 + 2.2 * (1.0 - fade));
        }
        Thump { rng, path: Path::new(hear, Carry::Knock).with_wet(0.4), layers: l, n: 0 }
    }

    pub fn level(&self) -> f32 {
        1.2 * (1.0 - self.n as f32 / samples(LEN_S) as f32)
    }

    pub fn place(&mut self, hear: Hear) {
        self.path.set(hear);
    }

    pub fn next(&mut self) -> Option<Stereo> {
        if self.n >= samples(LEN_S) {
            return None;
        }
        let left = ((samples(LEN_S) - self.n) as f32 / samples(0.2) as f32).min(1.0);
        self.n += 1;
        let (heavy, rest) = self.layers.next(&mut self.rng);
        let x = 0.8 * (2.0 * heavy).tanh() + rest;
        Some(self.path.process(soft_limit(LEVEL * x * left, 0.45, 0.75)))
    }
}
