//! The big breaker slams; afterwards the reactor ticks as it cools.
use crate::Hear;
use crate::dsp::{Stereo, Band, Bank, Rng, Strike, decay, samples, soft_limit};
use crate::hear::{Carry, Path};

const LEVEL: f32 = 0.3;
const LEN_S: f32 = 7.0;

pub struct Scram {
    rng: Rng,
    path: Path,
    n: u32,
    blades: [Strike; 2],
    breaker: Bank<5>,
    spit: Band,
    spit_env: f32,
    tick: Strike,
    tick_body: Bank<2>,
    tick_at: u32,
}

impl Scram {
    pub fn new(hear: Hear, seed: u64) -> Scram {
        let mut rng = Rng::new(seed);
        Scram {
            path: Path::new(hear, Carry::Deck),
            n: 0,
            blades: [Strike::new(0.0, 0.0025, 1.0), Strike::new(0.035, 0.004, 0.6)],
            breaker: Bank::struck([(63.0, 0.11, 0.8), (147.0, 0.09, 0.6), (338.0, 0.06, 0.55), (815.0, 0.04, 0.4), (2040.0, 0.02, 0.3)]),
            spit: Band::new(1500.0, 6000.0),
            spit_env: 1.0,
            tick: Strike::default(),
            tick_body: Bank::struck([(1730.0, 0.012, 0.5), (3120.0, 0.008, 0.3)]),
            tick_at: samples(rng.range(0.5, 0.9)),
            rng,
        }
    }

    pub fn level(&self) -> f32 {
        if self.n < samples(0.5) { 1.0 } else { 0.01 }
    }

    pub fn place(&mut self, hear: Hear) {
        self.path.set(hear);
    }

    pub fn next(&mut self) -> Option<Stereo> {
        if self.n >= samples(LEN_S) {
            return None;
        }
        let mut hit = 0.0;
        for s in &mut self.blades {
            hit += s.next(&mut self.rng);
        }
        self.spit_env *= decay(0.012);
        let spit = self.spit.process(self.rng.noise()) * self.spit_env;
        if self.n == self.tick_at {
            self.tick = Strike::new(0.0, 0.0006, self.rng.range(0.15, 0.45));
            // Ever rarer as it cools.
            self.tick_at += samples(self.rng.range(0.25, 0.8) * (1.0 + self.n as f32 / samples(2.5) as f32));
        }
        let tick = self.tick.next(&mut self.rng);
        let x = self.breaker.process(hit) + 0.5 * spit + 0.35 * self.tick_body.process(tick);
        let left = (samples(LEN_S) - self.n) as f32 / samples(0.5) as f32;
        self.n += 1;
        Some(self.path.process(soft_limit(LEVEL * x * left.min(1.0), 0.4, 0.65)))
    }
}
