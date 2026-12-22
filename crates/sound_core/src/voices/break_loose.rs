//! A case lurching off its spot: a sharp knock that runs through the structure, so the pilot hears
//! it over the engines. The slam's little brother, in the slam's take, and short. It does not depend
//! on how fast the case is yet.
use super::layers::{Layer, Layers};
use crate::dsp::{Rng, Stereo, samples, sane, soft_limit};
use crate::hear::{Carry, Path};
use crate::{Hear, Take};

const LEVEL: [f32; 2] = [0.28, 0.28];
const LEN_S: f32 = 0.45;

pub struct BreakLoose {
    /// The case that broke loose: the knock stays with it.
    pub case: u32,
    rng: Rng,
    path: Path,
    n: u32,
    amp: f32,
    layers: Layers<12>,
}

impl BreakLoose {
    pub fn new(take: Take, case: u32, mass_kg: f32, hear: Hear, delay_s: f32, seed: u64) -> BreakLoose {
        let mut rng = Rng::new(seed);
        let mass = sane(mass_kg, 1.0, 2000.0);
        let size = (15.0 / mass).powf(0.18) * rng.range(0.92, 1.08);
        let d = delay_s;
        let second = d + rng.range(0.04, 0.065);
        let mut l = Layers::new();
        l.push(Layer::noise(d, 900.0, 7000.0, 0.006, 1.8));
        l.push(Layer::sine(d, 190.0 * size, 0.06, 0.9).bend(58.0, 0.035).heavy());
        match take {
            Take::A => {
                l.push(Layer::noise(second, 300.0, 3000.0, 0.012, 1.4));
                for (f, tau, amp) in [(233.0, 0.08, 0.4), (431.0, 0.06, 0.35), (820.0, 0.035, 0.25)] {
                    l.push(Layer::sine(second, f * size * rng.range(0.94, 1.06), tau, amp));
                }
            }
            Take::B => {
                let base = 210.0 * size;
                for (r, amp) in [(1.0, 0.45), (2.09, 0.35), (3.62, 0.2)] {
                    l.push(Layer::sine(d, base * r * 1.18, 0.09, amp).bend(base * r, 0.05).wobble(rng.range(9.0, 15.0), 0.04));
                }
                l.push(Layer::noise(second + 0.04, 1000.0, 6000.0, 0.005, 1.0));
                l.push(Layer::sine(second + 0.04, base * 2.6, 0.035, 0.25));
            }
        }
        BreakLoose { case, path: Path::new(hear, Carry::Knock).with_wet(0.5), n: 0, amp: LEVEL[(take == Take::B) as usize], layers: l, rng }
    }

    pub fn level(&self) -> f32 {
        1.0 - self.n as f32 / samples(LEN_S) as f32
    }

    pub fn place(&mut self, hear: Hear) {
        self.path.set(hear);
    }

    pub fn next(&mut self) -> Option<Stereo> {
        if self.n >= samples(LEN_S) {
            return None;
        }
        let left = (samples(LEN_S) - self.n) as f32 / samples(0.1) as f32;
        self.n += 1;
        let (heavy, rest) = self.layers.next(&mut self.rng);
        let x = 0.6 * (2.0 * heavy).tanh() + rest;
        Some(self.path.process(soft_limit(self.amp * x * left.min(1.0), 0.28, 0.42)))
    }
}
