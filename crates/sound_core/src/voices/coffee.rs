//! The mess's coffee machine, one whole brew: switch, wheezing pump, gurgles climbing, drips, steam,
//! and then it is terribly pleased with itself: a spring, two struck cups and a contented sigh.
use crate::{Hear, ShotId};
use crate::dsp::{Stereo, Band, Bank, Lp, Mode, Rng, SR, Strike, decay, samples, soft_limit};
use crate::hear::{Carry, Path};
use std::f32::consts::PI;

const LEVEL: f32 = 0.095;
const LEN_S: f32 = 8.4;
const SPRING_AT: f32 = 6.65;
const TA_AT: f32 = 6.9;
const DAA_AT: f32 = 7.14;
const SIGH_AT: f32 = 7.55;

struct Brew {
    rng: Rng,
    path: Path,
    n: u32,
    switch: [Strike; 2],
    casing: Bank<3>,
    /// Start and length of the running wheeze.
    stroke: (f32, f32),
    wheeze: Band,
    thud: Strike,
    pipes: Bank<2>,
    bubble: Mode,
    plop: Strike,
    bubble_at: f32,
    drop: Strike,
    drop_body: Mode,
    drop_hz: f32,
    drop_at: f32,
    drop_age: f32,
    steam: Band,
    spit: f32,
    spring: Mode,
    cups: [Strike; 2],
    cup_low: Bank<3>,
    cup_high: Bank<4>,
    sigh: Lp,
    sigh_floor: Lp,
}

#[derive(Default)]
pub struct Coffee(Option<Brew>, Option<ShotId>);

impl Coffee {
    /// A machine already brewing does not start over.
    pub fn brew(&mut self, hear: Hear, seed: u64, id: ShotId) -> Option<ShotId> {
        if self.0.is_some() {
            return None;
        }
        self.0 = Some(Brew::new(hear, seed));
        self.1 = Some(id);
        self.1
    }

    pub fn place(&mut self, id: ShotId, hear: Hear) -> bool {
        match &mut self.0 {
            Some(b) if self.1 == Some(id) => {
                b.path.set(hear);
                true
            }
            _ => false,
        }
    }

    pub fn active(&self) -> bool {
        self.0.is_some()
    }

    pub fn next(&mut self) -> Stereo {
        let Some(b) = &mut self.0 else { return Stereo::default() };
        match b.next() {
            Some(x) => x,
            None => {
                self.0 = None;
                Stereo::default()
            }
        }
    }
}

impl Brew {
    fn new(hear: Hear, seed: u64) -> Brew {
        Brew {
            rng: Rng::new(seed),
            path: Path::new(hear, Carry::Air),
            n: 0,
            switch: [Strike::new(0.0, 0.002, 0.9), Strike::new(0.09, 0.0012, 0.6)],
            casing: Bank::struck([(196.0, 0.035, 0.8), (690.0, 0.015, 0.6), (1980.0, 0.006, 0.4)]),
            stroke: (0.5, 0.45),
            wheeze: Band::new(400.0, 1400.0),
            thud: Strike::default(),
            pipes: Bank::struck([(116.0, 0.04, 0.8), (243.0, 0.025, 0.6)]),
            bubble: Mode::struck(250.0, 0.02, 1.0),
            plop: Strike::default(),
            bubble_at: 1.5,
            drop: Strike::default(),
            drop_body: Mode::struck(1000.0, 0.02, 1.0),
            drop_hz: 1000.0,
            drop_at: 4.5,
            drop_age: 0.0,
            steam: Band::new(2200.0, 8000.0),
            spit: 0.0,
            spring: Mode::driven(300.0, 0.03, 1.0),
            cups: [Strike::new(TA_AT, 0.0005, 0.6), Strike::new(DAA_AT, 0.0006, 1.0)],
            // Stoneware, not bells: short and clanky.
            cup_low: Bank::struck([(1040.0, 0.06, 0.6), (2390.0, 0.035, 0.4), (3870.0, 0.015, 0.25)]),
            cup_high: Bank::struck([(1390.0, 0.14, 0.6), (1745.0, 0.11, 0.45), (3210.0, 0.05, 0.3), (4630.0, 0.025, 0.2)]),
            sigh: Lp::new(2000.0),
            sigh_floor: Lp::new(250.0),
        }
    }

    fn next(&mut self) -> Option<Stereo> {
        if self.n >= samples(LEN_S) {
            return None;
        }
        let t = self.n as f32 / SR;
        let white = self.rng.noise();
        let mut hit = 0.0;
        for s in &mut self.switch {
            hit += s.next(&mut self.rng);
        }
        let casing = self.casing.process(hit) + hit;

        // The pump wheezes, quicker as the water warms.
        let (from, len) = self.stroke;
        let phase = (t - from) / len;
        if phase >= 1.0 && t < 5.3 {
            let len = self.rng.range(0.85, 1.15) * (0.68 - 0.06 * t);
            self.stroke = (t, len);
            self.thud = Strike::new(0.0, 0.006, self.rng.range(0.4, 0.7));
        }
        let breath = if (0.0..1.0).contains(&phase) { (PI * phase).sin().powi(2) } else { 0.0 };
        if self.n.is_multiple_of(32) {
            // Each wheeze rises as the piston goes: "hee-uh".
            let p = phase.clamp(0.0, 1.0);
            self.wheeze.set(300.0 + 700.0 * p, 900.0 + 1600.0 * p);
        }
        let wheeze = self.wheeze.process(white) * breath;
        let thud = self.thud.next(&mut self.rng);
        let pump = wheeze * 0.55 + self.pipes.process(thud);

        // Gurgles climb in pitch and hurry as the pot fills.
        let filled = ((t - 1.5) / 4.0).clamp(0.0, 1.0);
        if t >= self.bubble_at && t < 5.8 {
            let f = (170.0 + 520.0 * filled) * self.rng.range(0.8, 1.3);
            self.bubble.retune(Mode::struck(f, 0.02, 1.0));
            self.plop = Strike::new(0.0, 0.002, self.rng.range(0.4, 1.0));
            self.bubble_at = t + self.rng.range(0.6, 1.4) / (6.0 + 14.0 * filled);
        }
        let plop = self.plop.next(&mut self.rng);
        let gurgle = self.bubble.process(plop);

        // Drips, ever further apart, each a "plip" that bends upward.
        if t >= self.drop_at && t < 6.5 {
            self.drop_hz = self.rng.range(850.0, 1250.0);
            self.drop_age = 0.0;
            self.drop = Strike::new(0.0, 0.0012, self.rng.range(0.5, 0.9));
            self.drop_at = t + 0.12 + 0.12 * (t - 4.5) + self.rng.range(0.0, 0.08);
        }
        if self.n.is_multiple_of(16) {
            self.drop_body.retune(Mode::struck(self.drop_hz * (1.0 + 0.7 * (self.drop_age / 0.05).min(1.0)), 0.018, 1.0));
        }
        self.drop_age += 1.0 / SR;
        let drop = self.drop.next(&mut self.rng);
        let drip = self.drop_body.process(drop);

        self.spit *= decay(0.025);
        if (5.5..6.5).contains(&t) && self.rng.u32().is_multiple_of(2500) {
            self.spit = self.rng.range(0.4, 1.0);
        }
        let steam = self.steam.process(white) * self.spit;

        // "boing": the spring is let go.
        let s = t - SPRING_AT;
        let mut boing = 0.0;
        if (0.0..0.45).contains(&s) {
            if self.n.is_multiple_of(32) {
                let wobble = 1.0 + 0.22 * (s * 75.0).sin() * (1.0 - s / 0.45);
                self.spring.retune(Mode::driven((230.0 + 900.0 * s) * wobble, 0.03, 1.0));
            }
            boing = self.spring.process(white) * (s / 0.01).min(1.0) * (1.0 - s / 0.45).powi(2);
        }
        let ta = self.cups[0].next(&mut self.rng);
        let daa = self.cups[1].next(&mut self.rng);
        let cups = self.cup_low.process(ta + 0.5 * daa) + self.cup_high.process(daa) + 1.5 * (ta + daa);

        let s = (t - SIGH_AT) / (LEN_S - SIGH_AT);
        if s > 0.0 && self.n.is_multiple_of(32) {
            self.sigh.set(2600.0 - 2000.0 * s);
        }
        let air = self.sigh.process(white);
        let air = air - self.sigh_floor.process(air);
        let sigh = if s > 0.0 { air * (s / 0.2).min(1.0) * (1.0 - s).max(0.0).powf(1.5) } else { 0.0 };

        let x = casing + pump + gurgle * 1.4 + drip * 0.9 + steam * 0.8 + boing * 1.1 + cups * 1.7 + sigh * 0.9;
        self.n += 1;
        Some(self.path.process(soft_limit(LEVEL * x, 0.2, 0.4)))
    }
}
