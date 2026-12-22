//! The hit on the junction box: a bang of arcing, then snaps that thin out.
use crate::Hear;
use crate::dsp::{Stereo, Band, Bank, Rng, Strike, decay, samples, sane, soft_limit};
use crate::hear::{Carry, Path};

const LEVEL: f32 = 0.28;
const LEN_S: f32 = 1.3;

pub struct Sparks {
    rng: Rng,
    path: Path,
    n: u32,
    strength: f32,
    snap: Strike,
    snap_at: u32,
    case: Bank<4>,
    arc: Band,
    arc_env: f32,
}

impl Sparks {
    pub fn new(strength: f32, hear: Hear, seed: u64) -> Option<Sparks> {
        let strength = sane(strength, 0.0, 1.0);
        (strength > 0.0).then(|| Sparks {
            rng: Rng::new(seed),
            path: Path::new(hear, Carry::Conduit),
            n: 0,
            strength,
            snap: Strike::default(),
            snap_at: 0,
            case: Bank::struck([(330.0, 0.02, 0.4), (910.0, 0.01, 0.5), (2350.0, 0.005, 0.5), (5200.0, 0.002, 0.4)]),
            arc: Band::new(1200.0, 8000.0),
            arc_env: 1.0,
        })
    }

    pub fn level(&self) -> f32 {
        0.5 * self.strength * (1.0 - self.n as f32 / samples(LEN_S) as f32)
    }

    pub fn place(&mut self, hear: Hear) {
        self.path.set(hear);
    }

    pub fn next(&mut self) -> Option<Stereo> {
        if self.n >= samples(LEN_S) {
            return None;
        }
        let t = self.n as f32 / samples(LEN_S) as f32 * LEN_S;
        if self.n == self.snap_at && t < 0.35 + 0.65 * self.strength {
            let amp = if self.n == 0 { 2.0 } else { self.rng.range(0.3, 1.2) * (-2.5 * t).exp() };
            self.snap = Strike::new(0.0, self.rng.range(0.0003, 0.0012), amp);
            // The buzz of the arc flares with each snap.
            self.arc_env = self.arc_env.max(amp.min(1.0) * 0.5);
            self.snap_at += samples(self.rng.range(0.008, 0.07) * (1.0 + 3.0 * t) / (0.3 + 0.7 * self.strength)).max(1);
        }
        let hit = self.snap.next(&mut self.rng);
        self.arc_env *= decay(0.025);
        let x = self.case.process(hit) + hit * 4.0 + self.arc.process(self.rng.noise()) * self.arc_env;
        let left = (samples(LEN_S) - self.n) as f32 / samples(0.1) as f32;
        self.n += 1;
        Some(self.path.process(soft_limit(LEVEL * (0.35 + 0.65 * self.strength) * x * left.min(1.0), 0.3, 0.55)))
    }
}
