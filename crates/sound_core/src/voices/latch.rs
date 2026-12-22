//! The cargo latch. Take A, "bolt clunk": ratchet ticks, a heavy bolt, a spring, settling air.
//! Take B, "spring bell": a click, a rising spring and a bell, each further latch in a row one step
//! up the scale.
use super::layers::{Layer, Layers};
use crate::dsp::{Lp, Rng, Stereo, samples, soft_limit};
use crate::hear::{Carry, Path};
use crate::{Hear, Latch, Take};

/// Matched by measure, per take and kind (secure, release, refused).
const LEVEL: [[f32; 3]; 2] = [[0.134, 0.144, 0.128], [0.215, 0.19, 0.099]];
/// The major scale, in semitones, one step per latch in a row.
const SCALE: [f32; 8] = [0.0, 2.0, 4.0, 5.0, 7.0, 9.0, 11.0, 12.0];
const C5: f32 = 523.25;

pub struct LatchShot {
    rng: Rng,
    path: Path,
    layers: Layers<24>,
    n: u32,
    len: u32,
    amp: f32,
    tone: Lp,
}

impl LatchShot {
    /// `step`: how many latches came shortly before this one.
    pub fn new(take: Take, latch: Latch, step: u32, hear: Hear, seed: u64) -> LatchShot {
        let mut rng = Rng::new(seed);
        let mut l = Layers::new();
        let kind = match latch {
            Latch::Secure => 0,
            Latch::Release => 1,
            Latch::Refused => 2,
        };
        let (mut len, mut tone) = (0.9, 14_000.0);
        match take {
            Take::A => clunk(&mut l, &mut rng, latch),
            Take::B => {
                spring_bell(&mut l, &mut rng, latch, step);
                len = 1.5;
                if latch == Latch::Refused {
                    (len, tone) = (0.8, 1500.0);
                }
            }
        }
        LatchShot {
            // Bolted to the deck: it runs through the frame.
            path: Path::new(hear, Carry::Knock),
            layers: l,
            n: 0,
            len: samples(len),
            amp: LEVEL[(take == Take::B) as usize][kind],
            tone: Lp::new(tone),
            rng,
        }
    }

    pub fn level(&self) -> f32 {
        let rest = 1.0 - self.n as f32 / self.len as f32;
        0.6 * rest * rest
    }

    pub fn place(&mut self, hear: Hear) {
        self.path.set(hear);
    }

    pub fn next(&mut self) -> Option<Stereo> {
        if self.n >= self.len {
            return None;
        }
        let left = (self.len - self.n) as f32 / samples(0.1) as f32;
        self.n += 1;
        let (heavy, rest) = self.layers.next(&mut self.rng);
        let x = self.tone.process(0.7 * (2.5 * heavy).tanh() + rest);
        Some(self.path.process(soft_limit(self.amp * x * left.min(1.0), 0.45, 0.8)))
    }
}

/// A metal part struck: a click and a few partials.
fn metal(l: &mut Layers<24>, rng: &mut Rng, at: f32, partials: &[f32], tau: f32, amp: f32) {
    l.push(Layer::noise(at, 700.0, 6000.0, 0.007, amp * 2.0));
    for (i, f) in partials.iter().enumerate() {
        l.push(Layer::sine(at, f * rng.range(0.94, 1.06), tau * rng.range(0.7, 1.3), amp / (1.0 + 0.4 * i as f32)));
    }
}

fn clunk(l: &mut Layers<24>, rng: &mut Rng, latch: Latch) {
    match latch {
        Latch::Secure => {
            // The ratchet, quickening.
            let mut at = 0.0;
            for k in 0..2 + rng.u32() % 2 {
                l.push(Layer::noise(at, 2200.0, 8000.0, 0.004, 1.4 + 0.2 * k as f32));
                l.push(Layer::sine(at, rng.range(1700.0, 2400.0), 0.012, 0.3));
                at += rng.range(0.04, 0.06);
            }
            // The bolt lands.
            let bolt = at + rng.range(0.04, 0.07);
            l.push(Layer::sine(bolt, rng.range(125.0, 155.0), 0.085, 1.0).bend(52.0, 0.035).heavy());
            metal(l, rng, bolt, &[215.0, 345.0, 790.0, 1630.0], 0.055, 0.42);
            // The spring twangs.
            let f = rng.range(480.0, 720.0);
            l.push(Layer::sine(bolt + 0.035, f, rng.range(0.11, 0.17), 0.24).bend(f * 0.9, 0.2).wobble(rng.range(21.0, 33.0), 0.09));
            // The air settles.
            l.push(Layer::noise(bolt + 0.09, 1500.0, 6000.0, 0.11, 0.28).swell(0.07));
        }
        Latch::Release => {
            l.push(Layer::noise(0.0, 2600.0, 10_000.0, rng.range(0.055, 0.08), 1.1).swell(0.035));
            let clank = rng.range(0.18, 0.24);
            l.push(Layer::sine(clank, rng.range(105.0, 135.0), 0.07, 0.75).bend(60.0, 0.03).heavy());
            metal(l, rng, clank, &[268.0, 415.0, 905.0, 1540.0], 0.09, 0.45);
            let again = clank + rng.range(0.06, 0.1);
            metal(l, rng, again, &[415.0, 1180.0], 0.03, 0.14);
        }
        Latch::Refused => {
            // Stubborn: two dead clunks, then the sour buzz.
            let second = rng.range(0.11, 0.14);
            for (at, f) in [(0.0, 165.0), (second, 138.0)] {
                l.push(Layer::sine(at, f * rng.range(0.95, 1.05), 0.05, 0.9).bend(f * 0.6, 0.03).heavy());
                l.push(Layer::noise(at, 200.0, 1500.0, 0.014, 2.0));
                l.push(Layer::sine(at, f * 2.53, 0.02, 0.35));
            }
            let f = rng.range(94.0, 102.0);
            l.push(Layer::square(second + 0.09, f, 0.13, 0.22).swell(0.02));
            l.push(Layer::square(second + 0.09, f * 1.07, 0.13, 0.22).swell(0.02));
        }
    }
}

fn spring_bell(l: &mut Layers<24>, rng: &mut Rng, latch: Latch, step: u32) {
    let semi = |s: f32| (s / 12.0).exp2();
    let step = (step as usize).min(SCALE.len() - 1);
    let note = C5 * semi(SCALE[step]);
    let bell = |l: &mut Layers<24>, at: f32, f: f32, tau: f32, amp: f32| {
        l.push(Layer::sine(at, f, tau, amp));
        l.push(Layer::sine(at, f * 2.76, tau * 0.25, amp * 0.3));
    };
    let wobble = rng.range(17.0, 27.0);
    let depth = rng.range(0.13, 0.24);
    match latch {
        Latch::Secure => {
            l.push(Layer::noise(0.0, 3000.0, 9000.0, 0.004, 1.6));
            // The spring: up to the note, wobbling.
            l.push(Layer::sine(0.045, rng.range(160.0, 210.0), 0.14, 0.62).bend(note, 0.06).wobble(wobble, depth).swell(0.006));
            // The bell.
            let ding = rng.range(0.17, 0.2);
            l.push(Layer::noise(ding, 4000.0, 10_000.0, 0.003, 0.7));
            bell(l, ding, note * 2.0, rng.range(0.34, 0.46), 0.4);
            l.push(Layer::sine(ding, note * 4.0, 0.14, 0.07));
            // Third in a row and after: a flourish.
            if step >= 2 {
                for (k, up) in [4.0, 7.0, 12.0].into_iter().enumerate() {
                    bell(l, ding + 0.085 * (k + 1) as f32, note * 2.0 * semi(up), 0.2, 0.22);
                }
            }
        }
        Latch::Release => {
            bell(l, 0.0, note * 2.0, 0.09, 0.35);
            l.push(Layer::sine(0.05, note, 0.13, 0.62).bend(rng.range(140.0, 190.0), 0.07).wobble(wobble, depth));
            l.push(Layer::noise(rng.range(0.22, 0.27), 3000.0, 9000.0, 0.004, 2.0));
        }
        Latch::Refused => {
            // Two falling low notes.
            let f = rng.range(190.0, 205.0);
            l.push(Layer::square(0.0, f, 0.08, 0.6).bend(f * 0.93, 0.08).swell(0.012));
            l.push(Layer::sine(0.0, f * 0.5, 0.09, 0.5).heavy());
            let second = rng.range(0.17, 0.2);
            for at in [0.0, second] {
                l.push(Layer::noise(at, 300.0, 3500.0, 0.005, 4.0));
            }
            l.push(Layer::square(second, f * 0.79, 0.14, 0.6).bend(f * 0.6, 0.12).swell(0.012));
            l.push(Layer::sine(second, f * 0.4, 0.15, 0.5).heavy());
        }
    }
}
