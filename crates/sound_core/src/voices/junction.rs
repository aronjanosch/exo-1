//! A damaged junction box: a transformer contact that rasps and sputters, snapping now and then,
//! and sizzling when hot.
use crate::dsp::{Stereo, Band, Bank, Rng, SR, Smooth, Strike, decay, samples, sane, soft_limit};
use crate::hear::{Carry, Path};

const LEVEL: f32 = 0.19;

pub struct Junction {
    seed: u64,
    rng: Rng,
    path: Path,
    damage: Smooth,
    load: Smooth,
    heat: Smooth,
    /// Position within one half-wave of the mains.
    mains: f32,
    mains_hz: f32,
    arc: f32,
    /// The contact holds or lets go for a while.
    segment: u32,
    held: bool,
    contact: Smooth,
    case: Bank<4>,
    snap: Strike,
    snap_ring: Bank<2>,
    sizzle: Band,
    crackle: f32,
}

impl Junction {
    pub fn new(seed: u64) -> Junction {
        Junction {
            seed,
            rng: Rng::new(seed),
            path: Path::new(Default::default(), Carry::Conduit).with_wet(0.5),
            damage: Smooth::new(0.0, 0.05, 0.1),
            load: Smooth::new(0.0, 0.2, 0.2),
            heat: Smooth::new(0.0, 0.3, 0.3),
            mains: 0.0,
            mains_hz: 100.0,
            arc: 0.0,
            segment: 0,
            held: false,
            contact: Smooth::new(0.0, 0.002, 0.004),
            case: Bank::struck([(317.0, 0.006, 0.45), (742.0, 0.004, 0.6), (1380.0, 0.003, 0.45), (2590.0, 0.0015, 0.3)]),
            snap: Strike::default(),
            snap_ring: Bank::struck([(1900.0, 0.004, 0.5), (4300.0, 0.002, 0.5)]),
            sizzle: Band::new(2500.0, 7000.0),
            crackle: 0.0,
        }
    }

    pub fn set(&mut self, s: &crate::Junction, edges: bool) {
        if edges && self.active() {
            self.path.set(s.hear);
        } else {
            self.path = Path::new(s.hear, Carry::Conduit).with_wet(0.5);
        }
        for (v, x) in [(&mut self.damage, s.damage), (&mut self.load, s.load), (&mut self.heat, s.heat)] {
            v.target = sane(x, 0.0, 1.0);
            if !edges {
                v.snap(v.target);
            }
        }
    }

    pub fn active(&self) -> bool {
        [&self.damage, &self.heat].iter().any(|v| v.target > 0.0 || v.y > 0.0)
    }

    pub fn next(&mut self) -> Stereo {
        if !self.active() {
            return Stereo::default();
        }
        let (damage, load, heat) = (self.damage.next(), self.load.next(), self.heat.next());
        if damage < 1e-3 && heat < 1e-3 && self.damage.target == 0.0 && self.heat.target == 0.0 {
            *self = Junction { path: self.path, ..Junction::new(self.seed) };
            return Stereo::default();
        }
        // Heat makes the contact chatter quicker.
        let frantic = 1.0 + 2.5 * heat;
        if self.segment == 0 {
            self.held = !self.held;
            let (lo, hi, level) = if self.held { (0.05, 0.45, self.rng.range(0.45, 1.0)) } else { (0.015, 0.18, self.rng.range(0.0, 0.12)) };
            self.segment = samples(self.rng.range(lo, hi) / frantic).max(1);
            self.contact.target = level;
        }
        self.segment -= 1;

        self.mains += self.mains_hz / SR;
        if self.mains >= 1.0 {
            self.mains -= 1.0;
            self.mains_hz = self.rng.range(92.0, 109.0);
            self.arc = self.rng.range(0.2, 1.0);
        }
        self.arc *= decay(0.0011);
        let white = self.rng.noise();
        let rasp = self.case.process(self.arc * (0.35 + white) * 0.3) * self.contact.next();

        if self.rng.range(0.0, 1.0) < (0.3 + 4.0 * damage * damage + 2.0 * heat) * damage.max(heat) / SR {
            self.snap = Strike::new(0.0, 0.0005, self.rng.range(0.4, 1.0));
        }
        let hit = self.snap.next(&mut self.rng);
        let snap = self.snap_ring.process(hit) + hit * 3.0;

        if self.rng.range(0.0, 1.0) < 45.0 * heat / SR {
            self.crackle = self.rng.range(0.3, 1.0);
        }
        self.crackle *= decay(0.0025);
        let sizzle = self.sizzle.process(white) * heat * (0.16 + 1.3 * self.crackle);

        let amount = damage * (0.45 + 0.55 * load) + 0.5 * heat * (0.5 + 0.5 * load);
        let x = rasp * amount + snap * 0.45 * damage.max(heat) + 0.4 * sizzle;
        self.path.process(soft_limit(LEVEL * x, 0.2, 0.4))
    }
}
