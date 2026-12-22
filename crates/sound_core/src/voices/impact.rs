//! A crate meeting the deck without an accident, above all set down from the hands: a soft, short,
//! dull thud that stays under the engines. Accidents are the slam's (`slam.rs`).
use crate::Hear;
use crate::dsp::{Stereo, Band, Bank, Lp, Rng, Strike, decay, samples, sane, soft_limit};
use crate::hear::{Carry, Path};

const LEVEL: f32 = 0.0125;
/// The speed of a normal set-down (m/s): the thud is at its loudest from here on.
const FULL_MPS: f32 = 4.6;
/// How far toward a hard hit the timbre goes: never, so no crack and no splinters.
const SOFT: f32 = 0.08;

pub struct Impact {
    rng: Rng,
    path: Path,
    n: u32,
    len: u32,
    amp: f32,
    hard: f32,
    strike: Strike,
    thump: Bank<2>,
    hollow: Bank<4>,
    ring: Bank<4>,
    loose: Bank<3>,
    /// Deck plate and crate walls shuddering after the hit: most of what one hears, and what gets
    /// through the hull and out of small speakers.
    plate: Bank<6>,
    plate_env: f32,
    plate_decay: f32,
    rattle: Strike,
    rattle_in: u32,
    rattle_until: u32,
    contact: Lp,
    contact_env: f32,
    crack: Band,
    crack_env: f32,
    boom: [Lp; 2],
    boom_env: f32,
    boom_decay: f32,
    debris: f32,
}

impl Impact {
    /// `None` below the speed at which a crate only touches.
    pub fn new(speed_mps: f32, mass_kg: f32, hear: Hear, seed: u64) -> Option<Impact> {
        let speed = sane(speed_mps, 0.0, 12.0);
        if speed < 0.3 {
            return None;
        }
        let mass = sane(mass_kg, 1.0, 2000.0);
        let mut rng = Rng::new(seed);
        let hard = SOFT * (speed / FULL_MPS).min(1.0);
        let heft = ((mass / 15.0).ln() / 16.0f32.ln()).clamp(0.0, 1.0);
        // Lower with mass.
        let f = 215.0 * (15.0 / mass).powf(0.32) * (1.0 - 0.12 * hard) * rng.range(0.95, 1.05);
        let long = 1.0;
        Some(Impact {
            // Little of the room: the echo would make it big.
            path: Path::new(hear, Carry::Slam).with_wet(0.2),
            n: 0,
            len: samples(0.4),
            amp: (speed / FULL_MPS).clamp(0.1, 1.0).powf(1.2) * (0.9 + 0.1 * heft),
            hard,
            // A harder hit is a shorter, brighter contact.
            strike: Strike::new(0.0, 0.009, 1.0),
            thump: Bank::struck([(f * 0.43, 0.07 * long, 0.4), (f * 0.67, 0.05 * long, 0.25)]),
            hollow: Bank::struck([(f, 0.075 * long, 0.9), (f * 1.58, 0.055 * long, 0.85), (f * 2.37, 0.04 * long, 0.7), (f * 3.41, 0.03, 0.55)]),
            ring: Bank::struck([(61.0, 0.16 * long, 0.2), (173.0, 0.24 * long, 0.2), (419.0, 0.2 * long, 0.22), (1087.0, 0.07 * long, 0.1)]),
            loose: Bank::struck([(780.0, 0.022, 0.5), (1330.0, 0.016, 0.4), (2650.0, 0.01, 0.3)]),
            // Heavily damped and tuned anew for each hit, or the slams would play a chord.
            plate: Bank::driven([(f * 1.25, 0.012, 0.7), (233.0, 0.01, 0.7), (347.0, 0.008, 0.7), (486.0, 0.007, 0.6), (655.0, 0.006, 0.5), (905.0, 0.005, 0.4)].map(|(f, tau, gain)| (f * rng.range(0.85, 1.18), tau, gain))),
            plate_env: 1.0,
            plate_decay: decay(0.05),
            rattle: Strike::default(),
            rattle_in: samples(rng.range(0.02, 0.05)),
            rattle_until: samples(0.12 + 0.38 * hard),
            contact: Lp::new(350.0 + 3800.0 * hard),
            contact_env: 1.0,
            crack: Band::new(1200.0, 7000.0),
            crack_env: ((hard - 0.45) * 2.0).max(0.0),
            boom: [Lp::new(110.0 - 40.0 * heft); 2],
            boom_env: hard,
            boom_decay: decay(0.08 + 0.35 * hard),
            debris: 0.0,
            rng,
        })
    }

    pub fn level(&self) -> f32 {
        let rest = 1.0 - self.n as f32 / self.len as f32;
        self.amp * rest * rest * rest
    }

    pub fn place(&mut self, hear: Hear) {
        self.path.set(hear);
    }

    pub fn next(&mut self) -> Option<Stereo> {
        if self.n >= self.len {
            return None;
        }
        let hit = self.strike.next(&mut self.rng);
        let white = self.rng.noise();

        if self.rattle_in == 0 && self.n < self.rattle_until {
            let fading = 1.0 - self.n as f32 / self.rattle_until as f32;
            self.rattle = Strike::new(0.0, 0.0009, self.rng.range(0.2, 0.7) * fading);
            self.rattle_in = samples(self.rng.range(0.012, 0.05));
        }
        self.rattle_in = self.rattle_in.saturating_sub(1);
        let rattle = self.rattle.next(&mut self.rng);

        self.contact_env *= decay(0.018);
        self.crack_env *= decay(0.007);
        self.boom_env *= self.boom_decay;
        let low = self.boom[0].process(white);
        let low = self.boom[1].process(low);
        self.plate_env *= self.plate_decay;
        let plate = self.plate.process(white * self.plate_env);
        // Splinters: sparse ticks after a hard hit.
        self.debris *= decay(0.0015);
        if self.hard > 0.55 && self.n < samples(0.6) && self.rng.u32().is_multiple_of(900) {
            self.debris = self.rng.range(0.1, 0.5) * (self.hard - 0.55);
        }

        let body = self.thump.process(hit) + self.hollow.process(hit) + self.ring.process(hit);
        let noise = self.contact.process(white) * self.contact_env * 0.9 + low * self.boom_env * 2.0;
        let high = self.crack.process(white) * (self.crack_env * 0.8 + self.debris);
        let x = body + noise + high + 1.3 * self.loose.process(rattle) + 2.1 * plate;

        let left = (self.len - self.n) as f32 / samples(0.15) as f32;
        self.n += 1;
        let x = soft_limit(LEVEL * self.amp * x * left.min(1.0), 0.45, 0.78);
        Some(self.path.process(x))
    }
}
