//! A case put down on purpose: short, soft, heavy. A damped thump, the dull knock of its wall and
//! one small settle. The heavier the case, the lower. It pushes nothing else down.
use super::layers::{Layer, Layers};
use crate::Hear;
use crate::dsp::{Rng, Stereo, samples, sane, soft_limit};
use crate::hear::{Carry, Path};

const LEVEL: f32 = 0.028;
const LEN_S: f32 = 0.4;

pub struct SetDown {
    rng: Rng,
    path: Path,
    layers: Layers<6>,
    n: u32,
}

impl SetDown {
    pub fn new(mass_kg: f32, hear: Hear, seed: u64) -> SetDown {
        let mut rng = Rng::new(seed);
        // 1 for the light case of 15 kg, lower for every heavier one.
        let size = (15.0 / sane(mass_kg, 1.0, 2000.0)).powf(0.25).clamp(0.4, 1.5) * rng.range(0.93, 1.07);
        let mut l = Layers::new();
        let f = 185.0 * size;
        l.push(Layer::sine(0.0, f, 0.065, 1.0).bend(f * 0.55, 0.04).swell(0.006));
        // Above the engines' rumble, or they would swallow it.
        l.push(Layer::sine(0.0, 470.0 * size * rng.range(0.92, 1.08), 0.028, 0.5).swell(0.004));
        l.push(Layer::noise(0.0, 180.0, 1300.0 * size, 0.024, 2.4).swell(0.004));
        let settle = rng.range(0.085, 0.14);
        l.push(Layer::noise(settle, 500.0, 2200.0, 0.008, 0.7).swell(0.002));
        l.push(Layer::sine(settle, 330.0 * size, 0.022, 0.2).swell(0.003));
        SetDown { rng, path: Path::new(hear, Carry::Deck).with_wet(0.2), layers: l, n: 0 }
    }

    /// The first to make room in a full pool.
    pub fn level(&self) -> f32 {
        0.05 * (1.0 - self.n as f32 / samples(LEN_S) as f32)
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
        Some(self.path.process(soft_limit(LEVEL * (heavy + rest), 0.3, 0.4)))
    }
}
