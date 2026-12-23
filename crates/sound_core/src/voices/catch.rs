//! A sliding case caught: two hands slap onto it, a heavy stop, a small ring of triumph. Everybody
//! in the hold hears it, over the engines and well above a set-down, under any slam. No two alike.
use super::layers::{Layer, Layers};
use crate::Hear;
use crate::dsp::{Rng, Stereo, samples, sane, soft_limit};
use crate::hear::{Carry, Path};

const LEVEL: f32 = 0.13;
const LEN_S: f32 = 0.7;

pub struct Catch {
    rng: Rng,
    path: Path,
    layers: Layers<16>,
    n: u32,
}

impl Catch {
    /// A faster case hits the hands harder, by a few dB.
    pub fn new(speed_mps: f32, mass_kg: f32, hear: Hear, seed: u64) -> Catch {
        let mut rng = Rng::new(seed);
        let size = (30.0 / sane(mass_kg, 1.0, 2000.0)).powf(0.2).clamp(0.6, 1.3) * rng.range(0.92, 1.08);
        let mut l = Layers::new();
        let hard = 0.7 + 0.15 * sane(speed_mps, 0.0, 4.0);
        // Two hands, never quite together.
        let second = rng.range(0.028, 0.055);
        for (at, amp) in [(0.0, 0.8), (second, 1.0)] {
            l.push(Layer::noise(at, 700.0, rng.range(3800.0, 5600.0), rng.range(0.009, 0.014), 2.4 * amp * hard));
            l.push(Layer::sine(at, rng.range(230.0, 300.0) * size, 0.022, 0.5 * amp * hard));
        }
        // The weight stops.
        let f = rng.range(125.0, 150.0) * size;
        l.push(Layer::sine(second, f, 0.075, hard).bend(f * 0.55, 0.035).swell(0.004));
        l.push(Layer::noise(second, 150.0, 900.0, 0.045, 1.3 * hard).swell(0.006));
        // Got it: two notes up, a fourth or a fifth apart.
        let ring = second + rng.range(0.085, 0.12);
        let note = rng.range(780.0, 940.0);
        let up = if rng.u32() % 2 == 0 { 1.335 } else { 1.498 };
        l.push(Layer::sine(ring, note, 0.09, 0.22).swell(0.004));
        l.push(Layer::sine(ring + rng.range(0.055, 0.075), note * up, 0.14, 0.24).swell(0.004));
        Catch { rng, path: Path::new(hear, Carry::Knock).with_wet(0.4), layers: l, n: 0 }
    }

    pub fn level(&self) -> f32 {
        0.5 * (1.0 - self.n as f32 / samples(LEN_S) as f32)
    }

    pub fn place(&mut self, hear: Hear) {
        self.path.set(hear);
    }

    pub fn next(&mut self) -> Option<Stereo> {
        if self.n >= samples(LEN_S) {
            return None;
        }
        let left = ((samples(LEN_S) - self.n) as f32 / samples(0.1) as f32).min(1.0);
        self.n += 1;
        let (heavy, rest) = self.layers.next(&mut self.rng);
        Some(self.path.process(soft_limit(LEVEL * (heavy + rest) * left, 0.45, 0.8)))
    }
}
