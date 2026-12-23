//! It catches: a deep whoomp and a warm chord that swells up through the frame. We live.
use super::layers::{Layer, Layers};
use crate::Hear;
use crate::dsp::{Rng, Stereo, samples, soft_limit};
use crate::hear::{Carry, Path};

const LEVEL: f32 = 0.085;
const LEN_S: f32 = 4.0;

pub struct ReactorStart {
    rng: Rng,
    path: Path,
    layers: Layers<16>,
    n: u32,
    /// Samples left once a STOP cuts it off.
    cut: Option<u32>,
}

impl ReactorStart {
    pub fn new(hear: Hear, seed: u64) -> ReactorStart {
        let mut rng = Rng::new(seed);
        let mut l = Layers::new();
        let root = rng.range(98.0, 123.0);
        l.push(Layer::sine(0.0, 38.0, 0.35, 1.4).bend(root * 0.5, 0.25).swell(0.05));
        l.push(Layer::noise(0.0, 60.0, 500.0, 0.25, 1.2).swell(0.08));
        // A major chord, voice after voice.
        for (i, ratio) in [1.0, 1.5, 2.0, 2.52, 3.0, 4.0].into_iter().enumerate() {
            let at = 0.12 * i as f32 + rng.range(0.0, 0.06);
            let f = root * ratio;
            let amp = 0.55 / (1.0 + 0.2 * i as f32);
            l.push(Layer::sine(at, f * 0.94, rng.range(0.55, 0.75), amp).bend(f, 0.25).wobble(rng.range(3.5, 6.0), 0.004).swell(rng.range(0.4, 0.7)));
        }
        // The fans take their breath.
        l.push(Layer::noise(0.2, 700.0, 3500.0, 0.45, 0.35).swell(1.0));
        ReactorStart { rng, path: Path::new(hear, Carry::Knock).with_wet(0.5), layers: l, n: 0, cut: None }
    }

    pub fn cut(&mut self) {
        self.cut.get_or_insert(samples(0.02));
    }

    pub fn level(&self) -> f32 {
        if self.cut.is_some() { 0.0 } else { 1.0 - self.n as f32 / samples(LEN_S) as f32 }
    }

    pub fn place(&mut self, hear: Hear) {
        self.path.set(hear);
    }

    pub fn next(&mut self) -> Option<Stereo> {
        if self.n >= samples(LEN_S) || self.cut == Some(0) {
            return None;
        }
        let left = ((samples(LEN_S) - self.n) as f32 / samples(0.8) as f32).min(1.0);
        let fade = match &mut self.cut {
            Some(left) => {
                *left -= 1;
                *left as f32 / samples(0.02) as f32
            }
            None => 1.0,
        };
        self.n += 1;
        let (heavy, rest) = self.layers.next(&mut self.rng);
        Some(self.path.process(soft_limit(LEVEL * (heavy + rest) * left, 0.4, 0.65)) * fade)
    }
}
