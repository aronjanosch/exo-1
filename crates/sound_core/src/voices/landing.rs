//! Touchdown, heard from above the gear: two legs a moment apart, the struts sighing and
//! squeaking, then the frame's answer. A hard one booms and shakes the fittings.
use super::groan::Groan;
use crate::Hear;
use crate::dsp::{Stereo, Band, Bank, Lp, Mode, Rng, SR, Strike, decay, samples, sane, soft_limit};
use crate::hear::{Carry, Path};
use std::f32::consts::PI;

const LEVEL: f32 = 0.4;

pub struct Landing {
    rng: Rng,
    path: Path,
    n: u32,
    len: u32,
    hard: f32,
    legs: [Strike; 2],
    gear: [Bank<4>; 2],
    /// Gas and oil leaving the struts.
    sigh: Band,
    sigh_len: u32,
    squeak: Mode,
    squeak_from: f32,
    slip: f32,
    push: f32,
    boom: [Lp; 2],
    boom_env: f32,
    fittings: Bank<3>,
    rattle: Strike,
    rattle_in: u32,
    complaint: Groan,
}

impl Landing {
    pub fn new(sink_mps: f32, hear: Hear, seed: u64) -> Option<Landing> {
        let sink = sane(sink_mps, 0.0, 8.0);
        if sink < 0.3 {
            return None;
        }
        let mut rng = Rng::new(seed);
        let hard = (sink - 0.3) / 7.7;
        let apart = rng.range(0.014, 0.03);
        let tail = 1.0 + 1.5 * hard;
        let leg = |detune: f32| Bank::struck([(54.0 * detune, 0.09 * tail, 0.8), (93.0 * detune, 0.07 * tail, 0.6), (217.0 * detune, 0.035 * tail, 0.55), (368.0 * detune, 0.025 * tail, 0.4)]);
        Some(Landing {
            path: Path::new(hear, Carry::Deck),
            n: 0,
            len: samples(1.3 + 1.7 * hard),
            hard,
            legs: [Strike::new(0.0, 0.012 - 0.008 * hard, 1.0), Strike::new(apart, 0.012 - 0.008 * hard, 0.8)],
            gear: [leg(rng.range(0.96, 1.0)), leg(rng.range(1.05, 1.12))],
            sigh: Band::new(1100.0, 4200.0),
            sigh_len: samples(0.75 - 0.3 * hard),
            squeak: Mode::driven(800.0, 0.006, 1.0),
            squeak_from: rng.range(720.0, 950.0),
            slip: 1.0,
            push: 0.0,
            boom: [Lp::new(85.0); 2],
            boom_env: hard * hard,
            fittings: Bank::struck([(690.0, 0.03, 0.4), (1470.0, 0.02, 0.35), (2780.0, 0.012, 0.25)]),
            rattle: Strike::default(),
            rattle_in: samples(0.05),
            complaint: Groan::new(0.3 + 0.7 * hard, &mut rng),
            rng,
        })
    }

    pub fn level(&self) -> f32 {
        let rest = 1.0 - self.n as f32 / self.len as f32;
        (0.1 + 0.9 * self.hard) * rest * rest
    }

    pub fn place(&mut self, hear: Hear) {
        self.path.set(hear);
    }

    pub fn next(&mut self) -> Option<Stereo> {
        if self.n >= self.len {
            return None;
        }
        let hard = self.hard;
        let white = self.rng.noise();
        let mut thud = 0.0;
        for i in 0..2 {
            let hit = self.legs[i].next(&mut self.rng);
            thud += self.gear[i].process(hit);
        }
        let thud = thud * (0.12 + 0.88 * hard);

        let mut hydraulics = 0.0;
        if self.n < self.sigh_len {
            let t = self.n as f32 / self.sigh_len as f32;
            hydraulics = self.sigh.process(white) * (t * 12.0).min(1.0) * (1.0 - t) * (1.0 - t) * (0.14 + 0.1 * hard);
            if self.n.is_multiple_of(32) {
                // Juddering, or it would whistle.
                let f = self.squeak_from * (1.0 - 0.55 * t) * self.rng.range(0.82, 1.2);
                self.squeak.retune(Mode::driven(f, 0.006, 1.0));
            }
            self.slip += (38.0 + 50.0 * (1.0 - t)) / SR;
            if self.slip >= 1.0 {
                self.slip = self.rng.range(-0.3, 0.3);
                self.push = self.rng.range(0.4, 1.0);
            }
        }
        self.push *= decay(0.0015);
        let strut = self.squeak.process(self.push * (0.5 + white)) * (PI * (self.n as f32 / self.sigh_len as f32).min(1.0)).sin() * (0.25 + 0.3 * hard);

        self.boom_env *= decay(0.15 + 0.45 * hard);
        let low = self.boom[0].process(white);
        let boom = self.boom[1].process(low) * self.boom_env * 6.0;

        if self.rattle_in == 0 && hard > 0.35 && self.n < samples(0.9 * hard) {
            self.rattle = Strike::new(0.0, 0.0008, self.rng.range(0.2, 0.9) * (hard - 0.35));
            self.rattle_in = samples(self.rng.range(0.018, 0.07));
        }
        self.rattle_in = self.rattle_in.saturating_sub(1);
        let rattle = self.rattle.next(&mut self.rng);
        let fittings = self.fittings.process(rattle);

        // The frame answers a moment after the legs.
        let complaint = if self.n > samples(0.12) { self.complaint.next(&mut self.rng).unwrap_or(0.0) } else { 0.0 };

        let x = thud + hydraulics + strut + boom + fittings + complaint * (hard - 0.08).max(0.0) * 0.8;
        let left = (self.len - self.n) as f32 / samples(0.2) as f32;
        self.n += 1;
        Some(self.path.process(soft_limit(LEVEL * x * left.min(1.0), 0.45, 0.75)))
    }
}
