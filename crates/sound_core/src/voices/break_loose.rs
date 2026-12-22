//! A case lurching off its spot: a sharp two-part knock that runs through the structure, so the
//! pilot hears it over the engines. It does not depend on how fast the case is yet.
use crate::Hear;
use crate::dsp::{Stereo, Bank, Rng, Strike, samples, sane, soft_limit};
use crate::hear::{Carry, Path};

const LEVEL: f32 = 0.68;
const LEN_S: f32 = 0.35;

pub struct BreakLoose {
    /// The case that broke loose: the knock stays with it.
    pub case: u32,
    rng: Rng,
    path: Path,
    n: u32,
    strikes: [Strike; 2],
    body: Bank<5>,
}

impl BreakLoose {
    pub fn new(case: u32, mass_kg: f32, hear: Hear, delay_s: f32, seed: u64) -> BreakLoose {
        let mut rng = Rng::new(seed);
        let mass = sane(mass_kg, 1.0, 2000.0);
        let f = 235.0 * (15.0 / mass).powf(0.18) * rng.range(0.94, 1.06);
        BreakLoose {
            case,
            path: Path::new(hear, Carry::Knock),
            n: 0,
            strikes: [Strike::new(delay_s, 0.0012, 0.8), Strike::new(delay_s + rng.range(0.035, 0.055), 0.0018, 0.6)],
            body: Bank::struck([(f, 0.026, 1.2), (f * 1.83, 0.02, 1.0), (f * 3.1, 0.009, 0.6), (f * 5.7, 0.005, 0.45), (74.0, 0.02, 0.5)]),
            rng,
        }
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
        let mut hit = 0.0;
        for s in &mut self.strikes {
            hit += s.next(&mut self.rng);
        }
        let x = self.body.process(hit) + 2.0 * hit;
        let left = (samples(LEN_S) - self.n) as f32 / samples(0.1) as f32;
        self.n += 1;
        Some(self.path.process(soft_limit(LEVEL * x * left.min(1.0), 0.35, 0.5)))
    }
}
