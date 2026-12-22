//! The ship's heart: a big pot that throbs, coolant gurgling through it and a coil that starts to
//! shimmer under load. It lives above the engines' range.
use crate::dsp::{Stereo, Bank, Mode, Rng, SR, Smooth, Strike, samples, sane};
use crate::hear::{Carry, Path};
use std::f32::consts::{PI, TAU};

const LEVEL: f32 = 0.03;
/// Resonances of the vessel: Hz, decay time in s, gain.
const POT: [(f32, f32, f32); 5] = [(127.0, 0.03, 0.45), (188.0, 0.028, 0.55), (273.0, 0.024, 0.5), (401.0, 0.018, 0.4), (622.0, 0.012, 0.25)];
/// How fast it comes up by itself, after `ReactorStart`, and runs down, in s.
const RISE_S: f32 = 1.5;
const START_S: f32 = 3.8;
const FALL_S: f32 = 4.0;
const CUT_S: f32 = 0.02;

pub struct Reactor {
    seed: u64,
    rng: Rng,
    path: Path,
    on: bool,
    /// 0 = standing, 1 = running.
    run: f32,
    starting: bool,
    /// Samples left of the SCRAM cut.
    cut: u32,
    load: Smooth,
    n: u32,
    throb: f32,
    tune: [f32; 5],
    pot: [Mode; 5],
    bubble: Mode,
    plop: Strike,
    bubble_in: u32,
    coil: Bank<3>,
    shimmer: f32,
}

impl Reactor {
    pub fn new(seed: u64) -> Reactor {
        Reactor {
            seed,
            rng: Rng::new(seed),
            path: Path::new(Default::default(), Carry::Air).with_wet(0.2),
            on: false,
            run: 0.0,
            starting: false,
            cut: 0,
            load: Smooth::new(0.0, 0.5, 0.8),
            n: 0,
            throb: 0.0,
            tune: [1.0; 5],
            pot: POT.map(|(f, tau, g)| Mode::driven(f, tau, g)),
            bubble: Mode::struck(400.0, 0.018, 1.0),
            plop: Strike::default(),
            bubble_in: 0,
            coil: Bank::driven([(2130.0, 0.0012, 0.5), (2770.0, 0.001, 0.4), (3410.0, 0.0008, 0.3)]),
            shimmer: 0.0,
        }
    }

    /// `edges` is false for the first state, which finds the reactor as it is.
    pub fn set(&mut self, s: &crate::Reactor, edges: bool) {
        self.on = s.running;
        self.load.target = sane(s.load, 0.0, 1.0);
        if edges {
            self.path.set(s.hear);
        } else {
            self.path = Path::new(s.hear, Carry::Air).with_wet(0.2);
            self.load.snap(self.load.target);
            // A start heard before the first state still fades in.
            self.run = if s.running && !self.starting { 1.0 } else { 0.0 };
        }
    }

    /// Come up slowly, along the start sound.
    pub fn start(&mut self) {
        self.run = 0.0;
        self.cut = 0;
        self.starting = true;
    }

    pub fn scram(&mut self) {
        self.on = false;
        self.starting = false;
        if self.run > 0.0 && self.cut == 0 {
            self.cut = samples(CUT_S);
        }
    }

    pub fn active(&self) -> bool {
        self.run > 0.0 || self.on
    }

    /// Cold again, keeping what the last state said about where and how hard.
    fn stand(&mut self) {
        *self = Reactor { path: self.path, load: self.load, on: self.on, starting: self.starting, ..Reactor::new(self.seed) };
    }

    pub fn next(&mut self) -> Stereo {
        if !self.active() {
            return Stereo::default();
        }
        let load = self.load.next();
        let mut fade = 1.0;
        if self.cut > 0 {
            self.cut -= 1;
            if self.cut == 0 {
                self.run = 0.0;
                self.stand();
                return Stereo::default();
            }
            fade = self.cut as f32 / samples(CUT_S) as f32;
        } else if self.on {
            self.run = (self.run + 1.0 / (SR * if self.starting { START_S } else { RISE_S })).min(1.0);
            self.starting &= self.run < 1.0;
        } else {
            self.run -= 1.0 / (SR * FALL_S);
            if self.run <= 0.0 {
                self.run = 0.0;
                self.stand();
                return Stereo::default();
            }
        }
        let run = self.run;
        // Running down, it beats slower and sags.
        let pace = 0.3 + 0.7 * run;
        if self.n.is_multiple_of(64) {
            for (i, (f, tau, g)) in POT.into_iter().enumerate() {
                self.tune[i] = (self.tune[i] + self.rng.range(-0.004, 0.004) - 0.01 * (self.tune[i] - 1.0)).clamp(0.95, 1.05);
                self.pot[i].retune(Mode::driven(f * self.tune[i] * (0.75 + 0.25 * run), tau, g));
            }
        }
        self.n = self.n.wrapping_add(1);

        self.throb += (0.8 + 1.1 * load) * pace / SR;
        self.throb -= self.throb.floor();
        let beat = (PI * self.throb).sin().powi(4);

        if self.bubble_in == 0 {
            self.bubble_in = samples(self.rng.range(0.4, 1.6) / ((3.0 + 8.0 * load) * pace));
            self.bubble.retune(Mode::struck(self.rng.range(240.0, 690.0), 0.018, 1.0));
            self.plop = Strike::new(0.0, 0.0012, self.rng.range(0.3, 1.0));
        }
        self.bubble_in -= 1;

        let white = self.rng.noise();
        let pot: f32 = self.pot.iter_mut().map(|m| m.process(white)).sum();
        let plop = self.plop.next(&mut self.rng);
        let gurgle = self.bubble.process(plop);
        self.shimmer += 7.3 / SR;
        self.shimmer -= self.shimmer.floor();
        let coil = self.coil.process(white) * load * load * (0.6 + 0.4 * (TAU * self.shimmer).sin());

        let x = pot * (0.45 + 1.1 * beat) + 0.9 * gurgle + 0.28 * coil;
        self.path.process(LEVEL * (0.75 + 0.9 * load) * run * run.sqrt() * fade * x)
    }
}
