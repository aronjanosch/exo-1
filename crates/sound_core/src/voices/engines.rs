//! A warm, old drive: low rumble, a few resonances that beat against each other, a pump that does
//! not quite keep time, and breathy chuffs from the jets.
use crate::dsp::{Stereo, Band, Bank, Lp, Mode, Rng, SR, Smooth, sane};
use crate::hear::{Carry, Path};
use std::f32::consts::PI;

/// The drive shakes the whole frame, so the bridge hears how hard it works.
const LEVEL: f32 = 0.038;

pub struct Engines {
    seed: u64,
    rng: Rng,
    path: Path,
    /// Swell and settle.
    run: Smooth,
    effort: Smooth,
    jets: Smooth,
    starve: Smooth,
    /// Starved, it catches and drops: the level it is heading for, and where it is.
    sag_to: f32,
    sag: f32,
    sag_in: u32,
    n: u32,
    rumble: [Lp; 2],
    floor: Lp,
    drums: Bank<5>,
    pipes: Mode,
    /// Loose, worn parts: uneven knocks through heavily damped housings, too quick to count.
    gears: Bank<3>,
    tooth_in: u32,
    tooth: f32,
    ceiling: [Lp; 2],
    pump: f32,
    pump_hz: f32,
    pump_amp: f32,
    breath: Band,
    chuff: f32,
    chuff_hz: f32,
    chuff_amp: f32,
}

impl Engines {
    pub fn new(seed: u64) -> Engines {
        Engines {
            seed,
            rng: Rng::new(seed),
            path: Path::new(Default::default(), Carry::Deck).with_wet(0.2),
            run: Smooth::new(0.0, 0.6, 0.45),
            effort: Smooth::new(0.0, 0.4, 0.7),
            jets: Smooth::new(0.0, 0.08, 0.25),
            starve: Smooth::new(0.0, 0.15, 0.6),
            sag_to: 1.0,
            sag: 1.0,
            sag_in: 0,
            n: 0,
            rumble: Default::default(),
            floor: Lp::new(28.0),
            drums: Bank::driven([(41.0, 0.20, 0.22), (43.3, 0.22, 0.22), (67.0, 0.14, 0.18), (70.9, 0.15, 0.16), (109.0, 0.09, 0.10)]),
            pipes: Mode::driven(187.0, 0.04, 0.05),
            gears: Bank::driven([(176.0, 0.006, 0.6), (263.0, 0.005, 0.6), (391.0, 0.004, 0.45)]),
            tooth_in: 0,
            tooth: 0.0,
            ceiling: [Lp::new(520.0); 2],
            pump: 0.0,
            pump_hz: 2.3,
            pump_amp: 1.0,
            breath: Band::new(420.0, 1700.0),
            chuff: 0.0,
            chuff_hz: 4.0,
            chuff_amp: 1.0,
        }
    }

    pub fn set(&mut self, s: &crate::Engines) {
        if s.on && !self.active() {
            self.path = Path::new(s.hear, Carry::Deck).with_wet(0.2);
        }
        self.path.set(s.hear);
        self.run.target = if s.on { 1.0 } else { 0.0 };
        self.effort.target = sane(s.effort, 0.0, 1.0);
        self.jets.target = sane(s.jets, 0.0, 1.0);
        self.starve.target = sane(s.starve, 0.0, 1.0);
        if self.run.y == 0.0 {
            self.starve.snap(self.starve.target);
        }
    }

    pub fn active(&self) -> bool {
        self.run.y > 0.0 || self.run.target > 0.0
    }

    pub fn next(&mut self) -> Stereo {
        if !self.active() {
            return Stereo::default();
        }
        let run = self.run.next();
        if self.run.target == 0.0 && run < 3e-4 {
            // Start the next run from rest.
            *self = Engines::new(self.seed);
            return Stereo::default();
        }
        let (effort, jets) = (self.effort.next(), self.jets.next());
        if self.n.is_multiple_of(32) {
            for f in &mut self.rumble {
                f.set(65.0 + 150.0 * effort);
            }
        }
        self.n = self.n.wrapping_add(1);

        self.pump += self.pump_hz / SR;
        if self.pump >= 1.0 {
            self.pump -= 1.0;
            // Starved, the pump loses its time.
            self.pump_hz = self.rng.range(2.0 - 1.2 * self.starve.y, 2.6);
            self.pump_amp = self.rng.range(0.5, 1.0);
        }
        let stroke = (PI * self.pump).sin().powi(4) * self.pump_amp;

        let white = self.rng.noise();
        let low = self.rumble[0].process(white);
        let low = self.rumble[1].process(low);
        let drums = self.drums.process(white);
        let engine = low - self.floor.process(low);
        let engine = engine * (7.0 - 2.5 * effort) + drums * (0.8 + 0.3 * effort) + self.pipes.process(white) * (0.4 + stroke);
        if self.tooth_in == 0 {
            self.tooth_in = (SR * self.rng.range(0.018, 0.055)) as u32;
            self.tooth = self.rng.range(0.25, 1.0);
        }
        self.tooth_in -= 1;
        self.tooth *= crate::dsp::decay(0.014);
        let grumble = self.gears.process(white * (0.25 + 1.5 * self.tooth));
        let grumble = self.ceiling[0].process(grumble);
        let grumble = self.ceiling[1].process(grumble);
        let engine = (engine + 0.8 * grumble) * (0.85 + 0.3 * stroke);

        self.chuff += self.chuff_hz / SR;
        if self.chuff >= 1.0 {
            self.chuff -= 1.0;
            self.chuff_hz = self.rng.range(3.0, 6.0);
            self.chuff_amp = self.rng.range(0.4, 1.0);
        }
        let puff = 0.25 + 0.75 * (PI * self.chuff).sin().powi(2) * self.chuff_amp;
        let breath = self.breath.process(white) * jets * puff;

        let starve = self.starve.next();
        if self.sag_in == 0 {
            self.sag_in = (SR * self.rng.range(0.12, 0.6)) as u32;
            self.sag_to = self.rng.range(0.35, 1.45);
        }
        self.sag_in -= 1;
        self.sag += (self.sag_to - self.sag) * 0.001;
        let power = (1.0 - starve).max(0.08).powf(1.3) * (1.0 + starve * (self.sag - 1.0));

        self.path.process(power * LEVEL * run * ((0.75 + 1.1 * effort) * engine + 0.9 * breath))
    }
}
