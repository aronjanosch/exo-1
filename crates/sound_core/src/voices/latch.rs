//! The cargo latch: two metal contacts, and for `Refused` a dull double knock.
use crate::dsp::{Bank, Lp, Rng, Strike, decay, samples};
use crate::hear::{Carry, Path};
use crate::{Hear, Latch};

const LEVEL: f32 = 0.29;

pub struct LatchShot {
    rng: Rng,
    path: Path,
    n: u32,
    len: u32,
    amp: f32,
    strikes: [Strike; 2],
    /// Each contact rings its own part.
    parts: [Bank<5>; 2],
    /// Scrape noise of each contact: start, envelope, decay, level.
    ticks: [(u32, f32, f32, f32); 2],
    tone: Lp,
}

impl LatchShot {
    pub fn new(latch: Latch, hear: Hear, seed: u64) -> LatchShot {
        let mut rng = Rng::new(seed);
        let t = rng.range(0.96, 1.04);
        let bank = |m: [(f32, f32, f32); 5]| Bank::struck(m.map(|(f, tau, g)| (f * t, tau, g)));
        // "tchk": the pawl catches.
        let catch = bank([(1180.0, 0.012, 0.35), (1930.0, 0.010, 0.4), (3170.0, 0.007, 0.35), (4420.0, 0.005, 0.25), (310.0, 0.025, 0.45)]);
        // "CLACK": the bolt slams home and its spring rings on.
        let clack = bank([(132.0, 0.055, 0.6), (347.0, 0.11, 0.6), (567.0, 0.12, 0.5), (911.0, 0.030, 0.55), (1880.0, 0.11, 0.45)]);
        let spring = bank([(523.0, 0.02, 0.2), (1451.0, 0.085, 0.22), (1483.0, 0.09, 0.22), (2213.0, 0.06, 0.14), (3050.0, 0.03, 0.08)]);
        // The pawl bouncing off: no bright part at all.
        let knock = |f: f32| bank([(f, 0.035, 0.4), (f * 1.69, 0.04, 0.8), (f * 2.53, 0.025, 0.55), (f * 0.57, 0.03, 0.2), (f * 3.9, 0.007, 0.15)]);
        let gap = rng.range(0.095, 0.135);
        let (parts, hits, ticks, tone, amp) = match latch {
            Latch::Secure => ([catch, clack], [(0.0, 0.0007, 0.55), (gap, 0.0016, 1.0)], [(0.004, 0.6), (0.006, 0.8)], 12_000.0, 1.0),
            Latch::Release => ([clack, spring], [(0.0, 0.002, 0.6), (gap, 0.0009, 0.7)], [(0.004, 0.35), (0.012, 0.4)], 9_000.0, 0.95),
            Latch::Refused => ([knock(148.0), knock(121.0)], [(0.0, 0.004, 0.8), (0.085, 0.005, 0.6)], [(0.006, 0.15), (0.006, 0.1)], 650.0, 1.6),
        };
        LatchShot {
            // Bolted to the deck, so it carries like cargo.
            path: Path::new(hear, Carry::Deck),
            n: 0,
            len: samples(0.75),
            amp,
            strikes: hits.map(|(at, len, a)| Strike::new(at, len, a)),
            parts,
            ticks: [0, 1].map(|i| (samples(hits[i].0), hits[i].2, decay(ticks[i].0), ticks[i].1)),
            tone: Lp::new(tone),
            rng,
        }
    }

    pub fn level(&self) -> f32 {
        let rest = 1.0 - self.n as f32 / self.len as f32;
        0.4 * self.amp * rest * rest * rest
    }

    pub fn next(&mut self) -> Option<f32> {
        if self.n >= self.len {
            return None;
        }
        let white = self.rng.noise();
        let mut x = 0.0;
        for i in 0..2 {
            let hit = self.strikes[i].next(&mut self.rng);
            x += self.parts[i].process(hit);
            let (at, env, k, level) = &mut self.ticks[i];
            if self.n >= *at {
                x += white * *env * *level;
                *env *= *k;
            }
        }
        let left = (self.len - self.n) as f32 / samples(0.1) as f32;
        self.n += 1;
        Some(self.path.process(self.tone.process(x) * self.amp * LEVEL * left.min(1.0)))
    }
}

