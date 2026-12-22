//! The cargo latch: two metal contacts, and for `Refused` a dull double knock.
use crate::dsp::{Stereo, Bank, Lp, Rng, Strike, decay, samples};
use crate::hear::{Carry, Path};
use crate::{Hear, Latch};

const LEVEL: f32 = 0.3;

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
    /// What is left loose shakes a few times after the second contact.
    shake: Strike,
    shake_at: u32,
    shakes: u32,
}

impl LatchShot {
    pub fn new(latch: Latch, hear: Hear, seed: u64) -> LatchShot {
        let mut rng = Rng::new(seed);
        let t = rng.range(0.96, 1.04);
        let bank = |m: [(f32, f32, f32); 5]| Bank::struck(m.map(|(f, tau, g)| (f * t, tau, g)));
        // Every part is damped hard: a ring that lasts reads as a chime.
        // "tchk": the pawl catches.
        let catch = bank([(1180.0, 0.007, 0.35), (1930.0, 0.006, 0.4), (3170.0, 0.004, 0.35), (4420.0, 0.003, 0.25), (310.0, 0.011, 0.5)]);
        // "CLACK": the bolt slams home.
        let clack = bank([(132.0, 0.014, 0.6), (293.0, 0.013, 0.7), (467.0, 0.011, 0.65), (911.0, 0.008, 0.55), (1880.0, 0.006, 0.45)]);
        let spring = bank([(523.0, 0.009, 0.35), (1451.0, 0.008, 0.3), (1710.0, 0.007, 0.25), (2213.0, 0.006, 0.2), (3050.0, 0.004, 0.1)]);
        // The pawl bouncing off: no bright part at all.
        let knock = |f: f32| bank([(f, 0.014, 0.5), (f * 1.69, 0.015, 0.8), (f * 2.53, 0.01, 0.55), (f * 0.57, 0.016, 0.2), (f * 3.9, 0.005, 0.15)]);
        let gap = rng.range(0.095, 0.135);
        let (parts, hits, ticks, tone, amp) = match latch {
            Latch::Secure => ([catch, clack], [(0.0, 0.0007, 0.55), (gap, 0.0016, 1.0)], [(0.004, 0.6), (0.006, 0.8)], 12_000.0, 1.0),
            Latch::Release => ([clack, spring], [(0.0, 0.002, 0.6), (gap, 0.0009, 0.7)], [(0.004, 0.35), (0.012, 0.4)], 9_000.0, 0.95),
            Latch::Refused => ([knock(148.0), knock(121.0)], [(0.0, 0.004, 0.8), (0.085, 0.005, 0.6)], [(0.006, 0.15), (0.006, 0.1)], 650.0, 1.6),
        };
        LatchShot {
            // Bolted to the deck: its knock runs through the frame.
            path: Path::new(hear, Carry::Knock),
            n: 0,
            len: samples(0.45),
            amp,
            strikes: hits.map(|(at, len, a)| Strike::new(at, len, a)),
            parts,
            ticks: [0, 1].map(|i| (samples(hits[i].0), hits[i].2, decay(ticks[i].0), ticks[i].1)),
            tone: Lp::new(tone),
            shake: Strike::default(),
            shake_at: samples(hits[1].0 + 0.016),
            shakes: if latch == Latch::Refused { 0 } else { 3 },
            rng,
        }
    }

    pub fn level(&self) -> f32 {
        let rest = 1.0 - self.n as f32 / self.len as f32;
        0.4 * self.amp * rest * rest * rest
    }

    pub fn place(&mut self, hear: Hear) {
        self.path.set(hear);
    }

    pub fn next(&mut self) -> Option<Stereo> {
        if self.n >= self.len {
            return None;
        }
        let white = self.rng.noise();
        if self.n == self.shake_at && self.shakes > 0 {
            self.shake = Strike::new(0.0, 0.0006, 0.08 * self.shakes as f32);
            self.shake_at += samples(self.rng.range(0.011, 0.02));
            self.shakes -= 1;
        }
        let shake = self.shake.next(&mut self.rng);
        let mut x = 0.0;
        for i in 0..2 {
            let hit = self.strikes[i].next(&mut self.rng);
            x += self.parts[i].process(if i == 1 { hit + shake } else { hit });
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

