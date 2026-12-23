//! The start stand's small hardware: a toggle's snap, the lever's two-part clack, the STOP cover's
//! plastic flap. Local sounds; nobody on the bridge needs them.
use super::layers::{Layer, Layers};
use crate::dsp::{Rng, Stereo, samples, soft_limit};
use crate::hear::{Carry, Path};
use crate::{Click, Hear};

const LEVEL: f32 = 0.07;
const LEN_S: f32 = 0.3;

pub struct ClickShot {
    rng: Rng,
    path: Path,
    layers: Layers<8>,
    n: u32,
}

impl ClickShot {
    pub fn new(click: Click, hear: Hear, seed: u64) -> ClickShot {
        let mut rng = Rng::new(seed);
        let mut l = Layers::new();
        let tune = rng.range(0.9, 1.12);
        let mut part = |at: f32, lo: f32, hi: f32, f: f32, amp: f32| {
            l.push(Layer::noise(at, lo, hi, 0.004, 2.0 * amp));
            l.push(Layer::sine(at, f * tune, 0.018, amp));
        };
        match click {
            Click::Switch => part(0.0, 1800.0, 8000.0, 1450.0, 0.8),
            Click::Lever => {
                part(0.0, 500.0, 3500.0, 420.0, 1.0);
                part(rng.range(0.07, 0.11), 300.0, 2500.0, 260.0, 1.3);
            }
            Click::Cover => {
                part(0.0, 900.0, 5000.0, 760.0, 0.7);
                part(rng.range(0.04, 0.07), 1200.0, 6000.0, 980.0, 0.4);
            }
        }
        ClickShot { rng, path: Path::new(hear, Carry::Air).with_wet(0.3), layers: l, n: 0 }
    }

    pub fn level(&self) -> f32 {
        0.1 * (1.0 - self.n as f32 / samples(LEN_S) as f32)
    }

    pub fn place(&mut self, hear: Hear) {
        self.path.set(hear);
    }

    pub fn next(&mut self) -> Option<Stereo> {
        if self.n >= samples(LEN_S) {
            return None;
        }
        self.n += 1;
        let (heavy, rest) = self.layers.next(&mut self.rng);
        Some(self.path.process(soft_limit(LEVEL * (heavy + rest), 0.4, 0.65)))
    }
}
