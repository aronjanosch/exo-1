//! A pressure bottle: it spits before it flows, boils to steam on a fire, and empty it only clicks
//! and coughs.
use crate::dsp::{Stereo, Band, Bank, Mode, Rng, Smooth, Strike, decay, samples, soft_limit};
use crate::hear::{Carry, Path};

const LEVEL: f32 = 0.125;
/// How long the start spits.
const SPUTTER_S: f32 = 0.45;
/// Between clicks while the trigger is held on an empty bottle.
const AGAIN_S: f32 = 0.9;
const TAIL_S: f32 = 0.5;

pub struct Extinguisher {
    seed: u64,
    rng: Rng,
    path: Path,
    spraying: bool,
    dry: bool,
    stream: Smooth,
    steam: Smooth,
    tail: u32,
    sputter: u32,
    gate: Smooth,
    gate_in: u32,
    jet: Band,
    body: Band,
    flutter: Smooth,
    flutter_in: u32,
    hiss: Band,
    bubble: Mode,
    plop: Strike,
    plop_in: u32,
    valve: Strike,
    clicks: [Strike; 2],
    trigger: Bank<3>,
    again_in: u32,
    puff: Band,
    puff_env: f32,
    puff_in: u32,
}

impl Extinguisher {
    pub fn new(seed: u64) -> Extinguisher {
        Extinguisher {
            seed,
            rng: Rng::new(seed),
            path: Path::new(Default::default(), Carry::Air).with_wet(0.5),
            spraying: false,
            dry: false,
            stream: Smooth::new(0.0, 0.02, 0.07),
            steam: Smooth::new(0.0, 0.25, 0.3),
            tail: 0,
            sputter: 0,
            gate: Smooth::new(1.0, 0.002, 0.006),
            gate_in: 0,
            jet: Band::new(600.0, 3800.0),
            body: Band::new(180.0, 700.0),
            flutter: Smooth::new(1.0, 0.03, 0.03),
            flutter_in: 0,
            hiss: Band::new(3500.0, 10_000.0),
            bubble: Mode::struck(500.0, 0.012, 1.0),
            plop: Strike::default(),
            plop_in: 0,
            valve: Strike::default(),
            clicks: Default::default(),
            trigger: Bank::struck([(540.0, 0.012, 0.6), (1520.0, 0.006, 0.6), (3100.0, 0.003, 0.4)]),
            again_in: 0,
            puff: Band::new(500.0, 2200.0),
            puff_env: 0.0,
            puff_in: 0,
        }
    }

    fn click(&mut self) {
        self.clicks = [Strike::new(0.0, 0.0007, 1.0), Strike::new(0.13, 0.0009, 0.7)];
        self.puff_in = samples(0.2);
        self.again_in = samples(AGAIN_S);
        self.tail = samples(TAIL_S + 0.2);
    }

    pub fn set(&mut self, s: &crate::Extinguisher, edges: bool) {
        if self.active() {
            self.path.set(s.hear);
        } else {
            self.path = Path::new(s.hear, Carry::Air).with_wet(0.5);
        }
        let flowing = s.spraying && !s.dry;
        self.stream.target = if flowing { 1.0 } else { 0.0 };
        self.steam.target = if flowing && s.on_fire { 1.0 } else { 0.0 };
        if !edges {
            self.stream.snap(self.stream.target);
            self.steam.snap(self.steam.target);
        } else {
            if flowing && !self.spraying {
                self.sputter = samples(SPUTTER_S);
                self.valve = Strike::new(0.0, 0.001, 0.8);
            }
            if !flowing && self.spraying {
                self.valve = Strike::new(0.0, 0.0015, 0.5);
                self.tail = samples(TAIL_S);
            }
            if s.dry && !self.dry {
                self.click();
            }
        }
        self.spraying = flowing;
        self.dry = s.dry;
        // Only a held trigger keeps clicking; a bottle that just reports empty is quiet.
        if !(s.dry && s.spraying) {
            self.again_in = 0;
        } else if self.again_in == 0 {
            if edges {
                self.click();
            } else {
                self.again_in = samples(AGAIN_S);
            }
        }
    }

    pub fn active(&self) -> bool {
        self.spraying || self.stream.y > 0.0 || self.tail > 0 || self.again_in > 0
    }

    pub fn next(&mut self) -> Stereo {
        if !self.active() {
            return Stereo::default();
        }
        self.tail = self.tail.saturating_sub(1);
        if self.again_in > 0 {
            self.again_in -= 1;
            if self.again_in == 0 {
                self.click();
            }
        }
        let stream = self.stream.next();
        let steam = self.steam.next();
        if !self.spraying && self.tail == 0 && self.again_in == 0 && stream < 1e-3 {
            *self = Extinguisher { path: self.path, dry: self.dry, ..Extinguisher::new(self.seed) };
            return Stereo::default();
        }
        let white = self.rng.noise();

        if self.sputter > 0 {
            self.sputter -= 1;
            if self.gate_in == 0 {
                // Gaps get rarer as the liquid reaches the nozzle.
                let flowing = 1.0 - self.sputter as f32 / samples(SPUTTER_S) as f32;
                self.gate.target = if self.rng.range(0.0, 1.0) < 0.3 + 0.6 * flowing { self.rng.range(0.7, 1.4) } else { 0.05 };
                self.gate_in = samples(self.rng.range(0.012, 0.045));
            }
            self.gate_in -= 1;
        } else {
            self.gate.target = 1.0;
        }
        let gate = self.gate.next();
        if self.flutter_in == 0 {
            self.flutter.target = self.rng.range(0.75, 1.2);
            self.flutter_in = samples(self.rng.range(0.03, 0.1));
        }
        self.flutter_in -= 1;
        let rush = (self.jet.process(white) + 1.4 * self.body.process(white)) * self.flutter.next() * gate * stream;

        if self.plop_in == 0 && steam > 0.0 {
            self.bubble.retune(Mode::struck(self.rng.range(230.0, 950.0), 0.012, 1.0));
            self.plop = Strike::new(0.0, 0.0012, self.rng.range(0.4, 1.0));
            self.plop_in = samples(self.rng.range(0.008, 0.06));
        }
        self.plop_in = self.plop_in.saturating_sub(1);
        let plop = self.plop.next(&mut self.rng);
        let boil = steam * (self.bubble.process(plop) * 2.6 + self.hiss.process(white) * (1.6 - self.flutter.y) * 1.6);

        let mut hit = self.valve.next(&mut self.rng);
        for s in &mut self.clicks {
            hit += s.next(&mut self.rng);
        }
        if self.puff_in > 0 {
            self.puff_in -= 1;
            if self.puff_in == 0 {
                self.puff_env = 1.0;
            }
        }
        self.puff_env *= decay(0.07);
        let puff = self.puff.process(white) * self.puff_env * 0.9;

        let x = rush + boil + 2.2 * (self.trigger.process(hit) + hit) + puff;
        self.path.process(soft_limit(LEVEL * x, 0.25, 0.45))
    }
}
