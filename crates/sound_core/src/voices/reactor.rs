//! The ship's heart. While it runs the whole frame hums, warm and low, with its fans: heard in
//! every room. Beside the reactor the pot throbs and gurgles. A STOP takes the hum at once and
//! leaves the fans to run down; priming is a whine that climbs with the trap's charge.
use crate::dsp::{Stereo, Band, Bank, Mode, Rng, SR, Smooth, Strike, samples, sane, soft_limit};
use crate::hear::{Carry, Path};
use std::f32::consts::{PI, TAU};

const HUM: f32 = 0.011;
const FANS: f32 = 0.0275;
const POT_LEVEL: f32 = 0.015;
const WHINE: f32 = 0.028;
/// The hum's partials: Hz and share. The upper ones are what small speakers give back.
const PARTIALS: [(f32, f32); 5] = [(55.0, 0.9), (82.6, 0.6), (110.4, 1.0), (165.3, 0.55), (220.9, 0.3)];
/// Resonances of the vessel: Hz, decay time in s, gain.
const POT: [(f32, f32, f32); 5] = [(127.0, 0.03, 0.45), (188.0, 0.028, 0.55), (273.0, 0.024, 0.5), (401.0, 0.018, 0.4), (622.0, 0.012, 0.25)];
/// Up and down, in s.
const HUM_RISE_S: f32 = 1.5;
const HUM_FALL_S: f32 = 0.25;
const FANS_RISE_S: f32 = 1.6;
const FANS_FALL_S: f32 = 4.5;

pub struct Reactor {
    seed: u64,
    rng: Rng,
    /// The plating beside the listener: the hum and the fans.
    frame: Path,
    /// The reactor itself.
    pot_path: Path,
    /// The start stand.
    stand: Path,
    on: bool,
    /// Hum and fan speed, 0 = standing, 1 = running.
    hum: f32,
    fan: f32,
    load: Smooth,
    trap: Smooth,
    whine: Smooth,
    phase: [f32; 5],
    drift: [f32; 5],
    drift_to: [f32; 5],
    air: Band,
    blade: f32,
    motor: f32,
    whine_phase: f32,
    n: u32,
    throb: f32,
    pot: [Mode; 5],
    bubble: Mode,
    plop: Strike,
    bubble_in: u32,
    coil: Bank<3>,
}

fn paths(s: &crate::Reactor) -> (Path, Path, Path) {
    (Path::new(s.hull, Carry::Deck).with_wet(0.15), Path::new(s.hear, Carry::Air).with_wet(0.2), Path::new(s.stand, Carry::Knock).with_wet(0.4))
}

impl Reactor {
    pub fn new(seed: u64) -> Reactor {
        let mut rng = Rng::new(seed);
        let (frame, pot_path, stand) = paths(&Default::default());
        Reactor {
            seed,
            frame,
            pot_path,
            stand,
            on: false,
            hum: 0.0,
            fan: 0.0,
            load: Smooth::new(0.0, 0.5, 0.8),
            trap: Smooth::new(0.0, 0.08, 0.08),
            whine: Smooth::new(0.0, 0.1, 0.05),
            phase: std::array::from_fn(|_| rng.range(0.0, 1.0)),
            drift: [1.0; 5],
            drift_to: [1.0; 5],
            air: Band::new(160.0, 900.0),
            blade: 0.0,
            motor: 0.0,
            whine_phase: 0.0,
            n: 0,
            throb: 0.0,
            pot: POT.map(|(f, tau, g)| Mode::driven(f, tau, g)),
            bubble: Mode::struck(400.0, 0.018, 1.0),
            plop: Strike::default(),
            bubble_in: 0,
            coil: Bank::driven([(2130.0, 0.0012, 0.5), (2770.0, 0.001, 0.4), (3410.0, 0.0008, 0.3)]),
            rng,
        }
    }

    /// `edges` is false for the first state, which finds the reactor as it is.
    pub fn set(&mut self, s: &crate::Reactor, edges: bool) {
        self.on = s.running;
        self.load.target = sane(s.load, 0.0, 1.0);
        let trap = if s.running { 0.0 } else { sane(s.trap, 0.0, 1.0) };
        // Discharged: the whine stops where it was.
        if trap > 0.0 {
            self.trap.target = trap;
        }
        self.whine.target = if trap > 0.0 { 1.0 } else { 0.0 };
        if edges {
            self.frame.set(s.hull);
            self.pot_path.set(s.hear);
            self.stand.set(s.stand);
        } else {
            (self.frame, self.pot_path, self.stand) = paths(s);
            self.load.snap(self.load.target);
            (self.hum, self.fan) = if s.running { (1.0, 1.0) } else { (0.0, 0.0) };
        }
    }

    pub fn active(&self) -> bool {
        self.on || self.hum > 0.0 || self.fan > 0.0 || self.whine.target > 0.0 || self.whine.y > 1e-3
    }

    /// `hum_gain`: the running reactor; `whine_gain`: priming.
    pub fn next(&mut self, hum_gain: f32, whine_gain: f32) -> Stereo {
        if !self.active() {
            return Stereo::default();
        }
        let step = |x: f32, on: bool, up: f32, down: f32| if on { (x + 1.0 / (SR * up)).min(1.0) } else { (x - 1.0 / (SR * down)).max(0.0) };
        self.hum = step(self.hum, self.on, HUM_RISE_S, HUM_FALL_S);
        self.fan = step(self.fan, self.on, FANS_RISE_S, FANS_FALL_S);
        let (hum, fan) = (self.hum, self.fan);
        let load = self.load.next();
        if self.n.is_multiple_of(4096) {
            // No two seconds quite alike.
            self.drift_to = std::array::from_fn(|_| self.rng.range(0.994, 1.006));
        }
        if self.n.is_multiple_of(64) {
            for (d, to) in self.drift.iter_mut().zip(self.drift_to) {
                *d += (to - *d) * 0.02;
            }
            self.air.set(60.0 + 100.0 * fan, 200.0 + 800.0 * fan);
        }
        self.n = self.n.wrapping_add(1);

        let mut tone = 0.0;
        for (i, (f, share)) in PARTIALS.into_iter().enumerate() {
            self.phase[i] = (self.phase[i] + f * self.drift[i] * (0.6 + 0.4 * hum) / SR).fract();
            tone += share * (TAU * self.phase[i]).sin();
        }
        // The fans: their air, and a motor note that sinks as they run down.
        self.blade = (self.blade + 17.0 * fan / SR).fract();
        self.motor = (self.motor + 310.0 * fan * self.drift[0] / SR).fract();
        let flutter = 1.0 + 0.35 * (1.0 - hum) * (TAU * self.blade).sin() + 0.08 * (TAU * self.blade).sin();
        let white = self.rng.noise();
        let note = (TAU * self.motor).sin() + 0.4 * (2.0 * TAU * self.motor).sin();
        let fans = (self.air.process(white) * flutter + 0.09 * note) * fan.sqrt() * fan.min(0.2) * 5.0;
        let frame = self.frame.process((HUM * (0.85 + 0.3 * load) * hum * hum * tone + FANS * fans) * hum_gain);

        // The pot, near by.
        let pace = 0.3 + 0.7 * hum;
        self.throb = (self.throb + (0.8 + 1.1 * load) * pace / SR).fract();
        let beat = (PI * self.throb).sin().powi(4);
        if self.bubble_in == 0 {
            self.bubble_in = samples(self.rng.range(0.4, 1.6) / ((3.0 + 8.0 * load) * pace));
            self.bubble.retune(Mode::struck(self.rng.range(240.0, 690.0), 0.018, 1.0));
            self.plop = Strike::new(0.0, 0.0012, self.rng.range(0.3, 1.0));
        }
        self.bubble_in -= 1;
        let pot: f32 = self.pot.iter_mut().map(|m| m.process(white)).sum();
        let plop = self.plop.next(&mut self.rng);
        let gurgle = self.bubble.process(plop);
        let coil = self.coil.process(white) * load * load;
        let near = pot * (0.45 + 1.6 * beat) + 0.9 * gurgle + 0.2 * coil;
        let near = self.pot_path.process(POT_LEVEL * (0.75 + 0.9 * load) * hum * hum.sqrt() * near * hum_gain);

        // Priming: up two octaves and more, trembling faster as it fills.
        let trap = self.trap.next();
        let whine = self.whine.next();
        self.whine_phase = (self.whine_phase + (180.0 + 760.0 * trap * trap) / SR).fract();
        let tremble = 1.0 + 0.3 * (TAU * self.throb * (3.0 + 9.0 * trap)).sin();
        let p = TAU * self.whine_phase;
        let w = (p.sin() + 0.35 * (2.0 * p).sin() + 0.15 * (3.0 * p).sin()) * tremble;
        if !self.on {
            self.throb = (self.throb + 1.0 / SR).fract();
        }
        let stand = self.stand.process(soft_limit(WHINE * (0.35 + 0.65 * trap) * whine * w * whine_gain, 0.3, 0.5));

        if !self.on && hum == 0.0 && fan == 0.0 && self.whine.target == 0.0 && whine < 1e-3 {
            // Start the next run from rest.
            *self = Reactor { frame: self.frame, pot_path: self.pot_path, stand: self.stand, load: self.load, ..Reactor::new(self.seed) };
        }
        frame + near + stand
    }
}
