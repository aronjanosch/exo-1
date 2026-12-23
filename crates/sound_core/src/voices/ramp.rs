//! The loading ramp: a big slow hydraulic groan, a chain clattering over its wheel and a thunk that
//! shakes the deck when it seats.
use crate::Motor;
use crate::dsp::{Stereo, Bank, Lp, Mode, Rng, SR, Smooth, Strike, decay, samples, soft_limit};
use crate::hear::{Carry, Path};
use std::f32::consts::{PI, TAU};

const LEVEL: f32 = 0.043;
/// Longest ring after the last clunk.
const TAIL_S: f32 = 1.2;
/// The cylinder's resonances: Hz, decay time in s, gain.
const CYLINDER: [(f32, f32, f32); 3] = [(118.0, 0.05, 0.8), (197.0, 0.035, 0.9), (342.0, 0.02, 0.8)];

pub struct Ramp {
    seed: u64,
    rng: Rng,
    path: Path,
    moving: bool,
    run: Smooth,
    n: u32,
    tail: u32,
    clunks: [Strike; 2],
    thunk: Strike,
    frame: Bank<5>,
    boom: [Lp; 2],
    boom_env: f32,
    slip: f32,
    push: f32,
    cylinder: [Mode; 3],
    swing: f32,
    swing_hz: f32,
    pump: [Lp; 2],
    link: Strike,
    link_in: u32,
    /// Links still shaking out after the stop.
    links_left: u32,
    chain: Bank<4>,
}

impl Ramp {
    pub fn new(seed: u64) -> Ramp {
        Ramp {
            seed,
            rng: Rng::new(seed),
            path: Path::new(Default::default(), Carry::Deck).with_wet(0.6),
            moving: false,
            run: Smooth::new(0.0, 0.3, 0.05),
            n: 0,
            tail: 0,
            clunks: Default::default(),
            thunk: Strike::default(),
            frame: Bank::struck([(46.0, 0.17, 0.9), (83.0, 0.13, 0.8), (178.0, 0.08, 0.7), (412.0, 0.04, 0.4), (1040.0, 0.02, 0.3)]),
            boom: [Lp::new(90.0); 2],
            boom_env: 0.0,
            slip: 0.0,
            push: 0.0,
            cylinder: CYLINDER.map(|(f, tau, g)| Mode::driven(f, tau, g)),
            swing: 0.0,
            swing_hz: 0.8,
            pump: [Lp::new(160.0); 2],
            link: Strike::default(),
            link_in: 0,
            links_left: 0,
            chain: Bank::struck([(590.0, 0.014, 0.6), (1130.0, 0.01, 0.55), (2080.0, 0.007, 0.4), (3350.0, 0.004, 0.25)]),
        }
    }

    pub fn set(&mut self, s: &Motor, edges: bool) {
        if self.active() {
            self.path.set(s.hear);
        } else {
            self.path = Path::new(s.hear, Carry::Deck).with_wet(0.6);
        }
        if !edges {
            self.run.snap(if s.moving { 1.0 } else { 0.0 });
        } else if s.moving != self.moving {
            self.run.target = if s.moving { 1.0 } else { 0.0 };
            self.tail = samples(TAIL_S);
            if s.moving {
                self.clunks = [Strike::new(0.0, 0.004, 0.7), Strike::new(0.11, 0.0025, 0.4)];
            } else {
                self.thunk = Strike::new(0.02, 0.007, 1.0);
                self.clunks[1] = Strike::new(0.13, 0.004, 0.3);
                self.boom_env = 1.0;
                self.links_left = 7;
            }
        }
        self.moving = s.moving;
    }

    pub fn active(&self) -> bool {
        self.moving || self.run.y > 0.0 || self.tail > 0
    }

    pub fn next(&mut self) -> Stereo {
        if !self.active() {
            return Stereo::default();
        }
        self.tail = self.tail.saturating_sub(1);
        let run = self.run.next();
        // The cylinder labours in slow heaves.
        self.swing += self.swing_hz / SR;
        if self.swing >= 1.0 {
            self.swing -= 1.0;
            self.swing_hz = self.rng.range(0.55, 1.2);
        }
        let heave = (TAU * self.swing).sin();
        if self.n.is_multiple_of(64) {
            for (m, (f, tau, g)) in self.cylinder.iter_mut().zip(CYLINDER) {
                m.retune(Mode::driven(f * (1.0 + 0.12 * heave), tau, g));
            }
        }
        self.n = self.n.wrapping_add(1);

        let white = self.rng.noise();
        self.slip += (31.0 + 11.0 * heave) / SR;
        if self.slip >= 1.0 {
            self.slip = self.rng.range(-0.25, 0.25);
            self.push = self.rng.range(0.4, 1.0);
        }
        self.push *= decay(0.004);
        let drive = self.push * (0.5 + white) * 2.0;
        let groan: f32 = self.cylinder.iter_mut().map(|m| m.process(drive)).sum();
        let low = self.pump[0].process(white);
        let pump = self.pump[1].process(low) * (0.8 + 0.3 * (PI * self.swing * 2.0).sin().abs());

        if self.link_in == 0 {
            if self.moving {
                self.link = Strike::new(0.0, 0.0007, self.rng.range(0.25, 0.8));
                // Now and then a tooth catches twice.
                let gap = if self.rng.u32().is_multiple_of(4) { 0.028 } else { self.rng.range(0.09, 0.13) };
                self.link_in = samples(gap);
            } else if self.links_left > 0 {
                self.link = Strike::new(0.0, 0.0007, 0.08 * self.links_left as f32);
                self.links_left -= 1;
                self.link_in = samples(self.rng.range(0.03, 0.07));
            }
        }
        self.link_in = self.link_in.saturating_sub(1);
        let link = self.link.next(&mut self.rng);
        let chain = self.chain.process(link);

        let mut hit = self.thunk.next(&mut self.rng) * 1.8;
        for s in &mut self.clunks {
            hit += s.next(&mut self.rng);
        }
        self.boom_env *= decay(0.16);
        let b = self.boom[0].process(white);
        let boom = self.boom[1].process(b) * self.boom_env * 3.5;

        let x = run * (groan * 0.9 + pump * 0.55) + chain * 2.4 + 2.2 * (self.frame.process(hit) + hit) + boom;
        let x = LEVEL * x;
        if !self.moving && self.tail == 0 && self.run.y < 1e-3 {
            *self = Ramp { path: self.path, ..Ramp::new(self.seed) };
            return Stereo::default();
        }
        self.path.process(soft_limit(x, 0.3, 0.55))
    }
}
