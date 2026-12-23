//! A fire on board: a turbulent roar, crackle and now and then a pop, all growing with it.
use crate::dsp::{Stereo, Band, Bank, Lp, Mode, Rng, Smooth, Strike, samples, sane, soft_limit};
use crate::hear::{Carry, Path};

const LEVEL: f32 = 0.29;

/// Each crackle is another splinter, or they would tick at one pitch.
fn splinters(size: f32) -> Bank<3> {
    Bank::struck([(1650.0, 0.003, 0.5), (3150.0, 0.002, 0.5), (5400.0, 0.0012, 0.4)].map(|(f, tau, gain)| (f * size, tau, gain)))
}

pub struct Fire {
    seed: u64,
    rng: Rng,
    path: Path,
    intensity: Smooth,
    n: u32,
    roar: [Lp; 2],
    tongues: Band,
    gust: Smooth,
    gust_in: u32,
    crackle: Strike,
    crackle_in: u32,
    splinters: Bank<3>,
    /// Keeps the roar from spending headroom on what no speaker plays.
    floor: Lp,
    pop: Strike,
    pop_in: u32,
    knot: Mode,
}

impl Fire {
    pub fn new(seed: u64) -> Fire {
        Fire {
            seed,
            rng: Rng::new(seed),
            path: Path::new(Default::default(), Carry::Air).with_wet(0.5),
            intensity: Smooth::new(0.0, 0.3, 0.6),
            n: 0,
            roar: Default::default(),
            tongues: Band::new(220.0, 900.0),
            gust: Smooth::new(1.0, 0.06, 0.09),
            gust_in: 0,
            crackle: Strike::default(),
            crackle_in: 0,
            splinters: splinters(1.0),
            floor: Lp::new(45.0),
            pop: Strike::default(),
            pop_in: 0,
            knot: Mode::struck(500.0, 0.012, 1.0),
        }
    }

    pub fn set(&mut self, s: &crate::Fire, edges: bool) {
        if self.active() {
            self.path.set(s.hear);
        } else {
            self.path = Path::new(s.hear, Carry::Air).with_wet(0.5);
        }
        self.intensity.target = sane(s.intensity, 0.0, 1.0);
        if !edges {
            self.intensity.snap(self.intensity.target);
        }
    }

    pub fn active(&self) -> bool {
        self.intensity.target > 0.0 || self.intensity.y > 0.0
    }

    pub fn next(&mut self) -> Stereo {
        if !self.active() {
            return Stereo::default();
        }
        let i = self.intensity.next();
        if self.intensity.target == 0.0 && i < 1e-3 {
            *self = Fire { path: self.path, ..Fire::new(self.seed) };
            return Stereo::default();
        }
        if self.n.is_multiple_of(64) {
            for f in &mut self.roar {
                f.set(130.0 + 420.0 * i);
            }
        }
        self.n = self.n.wrapping_add(1);
        if self.gust_in == 0 {
            self.gust.target = self.rng.range(0.45, 1.4);
            self.gust_in = samples(self.rng.range(0.05, 0.22));
        }
        self.gust_in -= 1;
        let gust = self.gust.next();

        let white = self.rng.noise();
        let low = self.roar[0].process(white);
        let low = self.roar[1].process(low);
        let roar = (low * 3.5 + self.tongues.process(white) * (0.15 + 0.5 * i)) * gust;

        let roar = roar - self.floor.process(roar);

        if self.crackle_in == 0 {
            let amp = self.rng.range(0.1, 1.0);
            // Squared: most are faint, a few stand out.
            self.crackle = Strike::new(0.0, self.rng.range(0.0002, 0.0006), amp * amp);
            self.splinters = splinters(self.rng.range(0.6, 1.5));
            self.crackle_in = samples(self.rng.range(0.2, 1.8) / (5.0 + 30.0 * i)).max(1);
        }
        self.crackle_in -= 1;
        let snap = self.crackle.next(&mut self.rng);

        if self.pop_in == 0 {
            self.knot.retune(Mode::struck(self.rng.range(260.0, 850.0), 0.012, 1.0));
            self.pop = Strike::new(0.0, 0.0012, self.rng.range(0.4, 1.0));
            self.pop_in = samples(self.rng.range(0.4, 1.6) / (0.5 + 2.2 * i));
        }
        self.pop_in -= 1;
        let pop = self.pop.next(&mut self.rng);

        let x = roar * 0.85 + 4.0 * self.splinters.process(snap) + 6.0 * snap + 2.2 * self.knot.process(pop) + 3.0 * pop;
        // A dying flame fades to nothing instead of stopping.
        let size = (i / 0.08).min(1.0) * (0.35 + 0.65 * i);
        self.path.process(soft_limit(LEVEL * size * x, 0.4, 0.65))
    }
}
