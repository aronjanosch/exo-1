//! The slam of a case in the hold, the loudest story the ship tells: a sharp hit, a body that bends
//! down, the hull answering, loose bits settling, silence. Take A, "heavy crash", is heavy freight;
//! take B, "ringing gong", rings the hold like a struck tank.
use super::layers::{Layer, Layers};
use crate::dsp::{Rng, Stereo, samples, sane, soft_limit};
use crate::hear::{Carry, Path};
use crate::{Hear, Take};

/// Matched by ear-less measure: peak and loudest 100 ms of both takes within a dB.
const LEVEL_A: f32 = 0.56;
const LEVEL_B: f32 = 0.55;
const LEN_S: [f32; 2] = [2.4, 2.8];

pub struct Slam {
    rng: Rng,
    path: Path,
    layers: Layers<48>,
    n: u32,
    len: u32,
    amp: f32,
}

impl Slam {
    /// `from_mps`: the speed where slams start.
    pub fn new(take: Take, speed_mps: f32, from_mps: f32, mass_kg: f32, hear: Hear, seed: u64) -> Slam {
        let mut rng = Rng::new(seed);
        // The whole story from the threshold on, but 16 dB under the hardest hits, rising fast
        // at first: 4.4 m/s is 11 dB under, 5.7 m/s 9, a shove (10 m/s) 5.
        let force = ((sane(speed_mps, 0.0, 30.0) - from_mps) / (18.0 - from_mps)).clamp(0.0, 1.0);
        let loud = 10f32.powf(0.8 * (force.sqrt() - 1.0));
        let mass = sane(mass_kg, 1.0, 2000.0);
        let size = (60.0 / mass).powf(0.12).clamp(0.8, 1.25);
        let heft = (mass / 60.0).powf(0.1).clamp(0.85, 1.1);
        let layers = match take {
            Take::A => crash(&mut rng, size),
            Take::B => ringing(&mut rng, size),
        };
        let i = (take == Take::B) as usize;
        // Less into the room than it could: the hit has to stand out from its own tail.
        Slam { path: Path::new(hear, Carry::Slam).with_wet(0.6), layers, n: 0, len: samples(LEN_S[i]), amp: [LEVEL_A, LEVEL_B][i] * loud * heft, rng }
    }

    pub fn level(&self) -> f32 {
        let rest = 1.0 - self.n as f32 / self.len as f32;
        2.0 * rest * rest
    }

    pub fn place(&mut self, hear: Hear) {
        self.path.set(hear);
    }

    pub fn next(&mut self) -> Option<Stereo> {
        if self.n >= self.len {
            return None;
        }
        let left = ((self.len - self.n) as f32 / samples(0.6) as f32).min(1.0);
        self.n += 1;
        let (heavy, rest) = self.layers.next(&mut self.rng);
        // Driven hard: weight that also comes out of small speakers.
        let x = 0.75 * (2.8 * heavy).tanh() + rest;
        Some(self.path.process(soft_limit(self.amp * x * left, 0.6, 0.95)))
    }
}

/// A small piece landing: a knock with a bit of metal in it.
fn bit(layers: &mut Layers<48>, rng: &mut Rng, at: f32, freq: f32, amp: f32) {
    layers.push(Layer::noise(at, 900.0, 7000.0, 0.004, amp * 1.6));
    layers.push(Layer::sine(at, freq, rng.range(0.018, 0.06), amp));
    layers.push(Layer::sine(at, freq * rng.range(1.4, 2.4), 0.018, amp * 0.6));
}

fn crash(rng: &mut Rng, size: f32) -> Layers<48> {
    let mut l = Layers::new();
    // The crack.
    l.push(Layer::noise(0.0, 1200.0, 11_000.0, 0.012, 2.2));
    l.push(Layer::noise(0.0, 120.0, 1400.0, 0.045, 1.6));
    // The body bends down.
    let (from, to, fall) = (rng.range(135.0, 175.0) * size, rng.range(36.0, 46.0), rng.range(0.06, 0.12));
    let long = rng.range(0.18, 0.3);
    l.push(Layer::sine(0.0, from, long, 1.0).bend(to, fall).heavy());
    l.push(Layer::sine(0.0, from * 2.02, 0.09, 0.45).bend(to * 2.0, fall).heavy());
    // The hull answers.
    let answer = rng.range(0.042, 0.085);
    let tune = rng.range(0.85, 1.2) * size;
    l.push(Layer::noise(answer, 250.0, 2600.0, 0.05, 1.1));
    for (i, f) in [92.0, 147.0, 233.0, 388.0, 611.0, 947.0].into_iter().enumerate() {
        let f = f * tune * rng.range(0.93, 1.08);
        l.push(Layer::sine(answer, f, rng.range(0.16, 0.45), rng.range(0.1, 0.3) / (1.0 + 0.2 * i as f32)).bend(f * 0.97, 0.3));
    }
    // Loose bits settle.
    for _ in 0..2 + rng.u32() % 6 {
        let at = rng.range(0.17, 0.95);
        let f = rng.range(480.0, 2700.0);
        let amp = rng.range(0.16, 0.42) * (1.0 - 0.55 * at);
        bit(&mut l, rng, at, f, amp);
    }
    if rng.range(0.0, 1.0) < 0.5 {
        // Something drags.
        let from = rng.range(0.45, 0.75);
        for k in 0..9 {
            let at = from + 0.036 * k as f32 + rng.range(0.0, 0.02);
            l.push(Layer::noise(at, rng.range(300.0, 700.0), rng.range(2000.0, 4200.0), 0.022, rng.range(0.25, 0.65) * (1.0 - 0.07 * k as f32)).swell(0.012));
        }
    } else {
        // One late part falls.
        let at = rng.range(1.0, 1.45);
        let f = rng.range(260.0, 620.0);
        for (gap, amp) in [(0.0, 0.5), (rng.range(0.09, 0.13), 0.24), (rng.range(0.17, 0.2), 0.11)] {
            bit(&mut l, rng, at + gap, f, amp);
        }
    }
    l
}

fn ringing(rng: &mut Rng, size: f32) -> Layers<48> {
    let mut l = Layers::new();
    l.push(Layer::noise(0.0, 1800.0, 9000.0, 0.008, 1.5));
    let thud = rng.range(200.0, 260.0) * size;
    l.push(Layer::sine(0.0, thud, 0.13, 0.85).bend(62.0, 0.05).heavy());
    // The struck tank: strong partials that are not a chord, sagging and wobbling.
    let base = rng.range(92.0, 138.0) * size;
    let bend = rng.range(0.07, 0.24);
    let (rate, depth) = (rng.range(4.0, 9.0), rng.range(0.012, 0.05));
    const RATIOS: [f32; 10] = [1.0, 1.47, 2.09, 2.56, 2.98, 3.62, 4.17, 4.9, 5.43, 6.8];
    let mut ratio = 0;
    for i in 0..7 {
        let f = base * RATIOS[ratio.min(RATIOS.len() - 1)];
        ratio += 1 + (rng.u32() % 4 == 0) as usize;
        let tau = rng.range(0.4, 0.85) / (1.0 + 0.18 * i as f32);
        l.push(Layer::sine(0.004, f * (1.0 + bend), tau, 0.34 / (1.0 + 0.2 * i as f32)).bend(f, 0.11).wobble(rate * rng.range(0.9, 1.1), depth));
    }
    // It bounces, smaller and higher each time.
    let mut at = rng.range(0.27, 0.43);
    for k in 0..1 + rng.u32() % 2 {
        let (up, amp) = if k == 0 { (1.3, 0.55) } else { (1.75, 0.3) };
        l.push(Layer::noise(at, 1000.0, 6000.0, 0.006, amp * 1.8));
        l.push(Layer::sine(at, thud * up, 0.06, amp).bend(90.0 * up, 0.035).heavy());
        for r in [2.09, 3.62] {
            let f = base * r * up;
            l.push(Layer::sine(at, f * 1.08, 0.14, amp * 0.35).bend(f, 0.06).wobble(rate * 1.4, depth));
        }
        at += rng.range(0.15, 0.23);
    }
    // A pause, then one small, high, late click.
    let late = at + rng.range(0.38, 0.7);
    let f = rng.range(2500.0, 3900.0);
    l.push(Layer::sine(late, f, 0.09, 0.22));
    l.push(Layer::sine(late, f * 2.71, 0.025, 0.09));
    l
}
