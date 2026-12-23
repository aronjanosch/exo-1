//! The ship without its reactor: wind on the hull, plates ticking as they cool, now and then a
//! long creak. Quiet enough to worry about.
use crate::Hear;
use crate::dsp::{Stereo, Band, Bank, Mode, Rng, SR, Strike, samples};
use crate::hear::{Carry, Path};
use std::f32::consts::PI;

const WIND: f32 = 0.022;
const TICK: f32 = 0.022;
const CREAK: f32 = 0.006;
/// It creeps in as the fans die.
const IN_S: f32 = 3.0;
const OUT_S: f32 = 0.8;

pub struct Dark {
    seed: u64,
    rng: Rng,
    path: Path,
    on: bool,
    level: f32,
    n: u32,
    wind: Band,
    gust: f32,
    gust_to: f32,
    tick: Strike,
    plate: Bank<3>,
    tick_in: u32,
    creak: Mode,
    creak_n: u32,
    creak_len: u32,
    creak_hz: f32,
    creak_in: u32,
}

impl Dark {
    pub fn new(seed: u64) -> Dark {
        let mut rng = Rng::new(seed);
        Dark {
            seed,
            path: Path::new(Default::default(), Carry::Deck).with_wet(0.5),
            on: false,
            level: 0.0,
            n: 0,
            wind: Band::new(180.0, 620.0),
            gust: 0.6,
            gust_to: 0.6,
            tick: Strike::default(),
            plate: Bank::struck([(1730.0, 0.012, 0.6), (2890.0, 0.008, 0.4), (640.0, 0.03, 0.5)]),
            tick_in: samples(rng.range(0.6, 1.4)),
            creak: Mode::driven(260.0, 0.02, 1.0),
            creak_n: 0,
            creak_len: 0,
            creak_hz: 260.0,
            creak_in: samples(rng.range(2.5, 5.0)),
            rng,
        }
    }

    /// `edges` is false for the first state: a ship found dark is quiet at once.
    pub fn set(&mut self, on: bool, hull: Hear, edges: bool) {
        self.on = on;
        if edges {
            self.path.set(hull);
        } else {
            self.path = Path::new(hull, Carry::Deck).with_wet(0.5);
            self.level = if on { 1.0 } else { 0.0 };
        }
    }

    pub fn active(&self) -> bool {
        self.on || self.level > 0.0
    }

    pub fn next(&mut self) -> Stereo {
        if !self.active() {
            return Stereo::default();
        }
        self.level = if self.on { (self.level + 1.0 / (SR * IN_S)).min(1.0) } else { (self.level - 1.0 / (SR * OUT_S)).max(0.0) };
        if self.level == 0.0 {
            *self = Dark { path: self.path, ..Dark::new(self.seed) };
            return Stereo::default();
        }
        if self.n.is_multiple_of(samples(1.1)) {
            self.gust_to = self.rng.range(0.25, 1.0);
        }
        if self.n.is_multiple_of(64) {
            self.gust += (self.gust_to - self.gust) * 0.004;
            self.wind.set(120.0 + 120.0 * self.gust, 300.0 + 700.0 * self.gust);
            if self.creak_n < self.creak_len {
                let f = self.creak_hz * (1.0 - 0.3 * self.creak_n as f32 / self.creak_len as f32) * self.rng.range(0.96, 1.04);
                self.creak.retune(Mode::driven(f, 0.02, 1.0));
            }
        }
        self.n = self.n.wrapping_add(1);

        if self.tick_in == 0 {
            self.tick_in = samples(self.rng.range(0.25, 2.2));
            let pitch = self.rng.range(0.7, 1.4);
            self.plate = Bank::struck([(1730.0 * pitch, 0.012, 0.6), (2890.0 * pitch, 0.008, 0.4), (640.0 * pitch, 0.03, 0.5)]);
            self.tick = Strike::new(0.0, 0.0006, self.rng.range(0.25, 1.0));
        }
        self.tick_in -= 1;
        if self.creak_in == 0 {
            self.creak_in = samples(self.rng.range(4.0, 9.0));
            (self.creak_n, self.creak_len) = (0, samples(self.rng.range(0.5, 1.1)));
            self.creak_hz = self.rng.range(190.0, 420.0);
        }
        self.creak_in -= 1;

        let white = self.rng.noise();
        let wind = self.wind.process(white) * (0.35 + 0.65 * self.gust);
        let tick = self.tick.next(&mut self.rng);
        let tick = self.plate.process(tick);
        let creak = if self.creak_n < self.creak_len {
            let bell = (PI * self.creak_n as f32 / self.creak_len as f32).sin();
            self.creak_n += 1;
            self.creak.process(white) * bell * bell
        } else {
            0.0
        };
        self.path.process(self.level * (WIND * wind + TICK * tick + CREAK * creak))
    }
}
