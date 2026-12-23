//! A sliding cabin door: air let out of its piston, small rollers trundling, a little motor that
//! rasps, and the soft thump of the seal.
use crate::Motor;
use crate::dsp::{Stereo, Band, Bank, Rng, SR, Smooth, Strike, decay, samples, soft_limit};
use crate::hear::{Carry, Path};

const LEVEL: f32 = 0.38;
const TAIL_S: f32 = 0.7;

pub struct Door {
    seed: u64,
    rng: Rng,
    path: Path,
    moving: bool,
    run: Smooth,
    tail: u32,
    tick: Strike,
    tick_body: Bank<2>,
    hiss: Band,
    hiss_env: f32,
    pfft: Band,
    pfft_env: f32,
    thump: Strike,
    seal: Bank<3>,
    slide: Band,
    roller: Strike,
    roller_in: u32,
    roller_body: Bank<2>,
    commutator: f32,
    spark: f32,
    motor: Bank<2>,
}

impl Door {
    pub fn new(seed: u64) -> Door {
        Door {
            seed,
            rng: Rng::new(seed),
            path: Path::new(Default::default(), Carry::Air),
            moving: false,
            run: Smooth::new(0.0, 0.08, 0.03),
            tail: 0,
            tick: Strike::default(),
            tick_body: Bank::struck([(1250.0, 0.006, 0.5), (2900.0, 0.003, 0.3)]),
            hiss: Band::new(2600.0, 7500.0),
            hiss_env: 0.0,
            pfft: Band::new(900.0, 3200.0),
            pfft_env: 0.0,
            thump: Strike::default(),
            seal: Bank::struck([(96.0, 0.045, 1.0), (173.0, 0.03, 0.7), (318.0, 0.018, 0.4)]),
            slide: Band::new(280.0, 1300.0),
            roller: Strike::default(),
            roller_in: 0,
            roller_body: Bank::struck([(830.0, 0.006, 0.6), (1690.0, 0.004, 0.4)]),
            commutator: 0.0,
            spark: 0.0,
            motor: Bank::driven([(640.0, 0.004, 0.5), (1480.0, 0.002, 0.3)]),
        }
    }

    pub fn set(&mut self, s: &Motor, edges: bool) {
        if self.active() {
            self.path.set(s.hear);
        } else {
            self.path = Path::new(s.hear, Carry::Air);
        }
        if !edges {
            self.run.snap(if s.moving { 1.0 } else { 0.0 });
        } else if s.moving != self.moving {
            self.run.target = if s.moving { 1.0 } else { 0.0 };
            self.tail = samples(TAIL_S);
            if s.moving {
                self.tick = Strike::new(0.0, 0.001, 0.6);
                self.hiss_env = 1.0;
            } else {
                self.thump = Strike::new(0.03, 0.012, 1.0);
                self.pfft_env = 1.0;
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
        if !self.moving && self.tail == 0 && run < 1e-3 {
            *self = Door { path: self.path, ..Door::new(self.seed) };
            return Stereo::default();
        }
        let white = self.rng.noise();

        if self.moving && self.roller_in == 0 {
            self.roller = Strike::new(0.0, 0.0009, self.rng.range(0.2, 0.6));
            self.roller_in = samples(self.rng.range(0.055, 0.075));
        }
        self.roller_in = self.roller_in.saturating_sub(1);
        let roller = self.roller.next(&mut self.rng);

        // The brushes of an old motor: a ragged pulse train, never a clean whine.
        self.commutator += 165.0 / SR;
        if self.commutator >= 1.0 {
            self.commutator -= 1.0 + self.rng.range(-0.2, 0.2);
            self.spark = self.rng.range(0.3, 1.0);
        }
        self.spark *= decay(0.0008);
        let motor = self.motor.process(self.spark * (0.4 + white));

        let rumble = self.slide.process(white);
        self.hiss_env *= decay(0.16);
        self.pfft_env *= decay(0.07);
        let air = self.hiss.process(white) * self.hiss_env * 0.7 + self.pfft.process(white) * self.pfft_env * 0.45;
        let tick = self.tick.next(&mut self.rng);
        let thump = self.thump.next(&mut self.rng);

        let sliding = run * (rumble * 0.55 + self.roller_body.process(roller) + motor * 0.55);
        let x = sliding + air + self.tick_body.process(tick) + 1.1 * self.seal.process(thump);
        self.path.process(soft_limit(LEVEL * x, 0.3, 0.55))
    }
}
