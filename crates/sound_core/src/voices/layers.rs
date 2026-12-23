//! A sound as a short story: layers that start at their own moment, each a tone that may glide and
//! wobble, or a band of noise, with its own decay. Both takes of a slam or a latch are built from
//! these, drawn anew for every hit.
use crate::dsp::{Lp, Rng, SR, decay, samples};
use std::f32::consts::TAU;

#[derive(Clone, Copy, Debug, Default, PartialEq)]
enum Wave {
    #[default]
    Sine,
    Square,
    Noise,
}

#[derive(Clone, Copy, Debug, Default)]
pub struct Layer {
    wave: Wave,
    wait: u32,
    n: u32,
    len: u32,
    attack: u32,
    env: f32,
    k: f32,
    amp: f32,
    freq: f32,
    to: f32,
    glide: f32,
    phase: f32,
    wobble_hz: f32,
    wobble: f32,
    wobble_phase: f32,
    low: Lp,
    high: Lp,
    /// Goes through the saturation of the voice.
    pub heavy: bool,
}

impl Layer {
    /// A tone from `at_s`, decaying with time constant `tau_s`.
    pub fn sine(at_s: f32, freq: f32, tau_s: f32, amp: f32) -> Layer {
        let attack = samples(0.0008);
        Layer { wait: samples(at_s), len: attack + samples(tau_s * 6.0), attack, env: 1.0, k: decay(tau_s), amp, freq, to: freq, glide: 1.0, ..Default::default() }
    }

    /// Hollow and sour.
    pub fn square(at_s: f32, freq: f32, tau_s: f32, amp: f32) -> Layer {
        Layer { wave: Wave::Square, ..Layer::sine(at_s, freq, tau_s, amp) }
    }

    /// Noise between `lo_hz` and `hi_hz`.
    pub fn noise(at_s: f32, lo_hz: f32, hi_hz: f32, tau_s: f32, amp: f32) -> Layer {
        Layer { wave: Wave::Noise, low: Lp::new(lo_hz), high: Lp::new(hi_hz), ..Layer::sine(at_s, 0.0, tau_s, amp) }
    }

    /// The pitch bends toward `to` with time constant `tau_s`.
    pub fn bend(mut self, to: f32, tau_s: f32) -> Layer {
        self.to = to;
        self.glide = 1.0 - decay(tau_s);
        self
    }

    /// The pitch wobbles `depth` (share of itself) at `hz`.
    pub fn wobble(mut self, hz: f32, depth: f32) -> Layer {
        (self.wobble_hz, self.wobble) = (hz, depth);
        self
    }

    pub fn swell(mut self, attack_s: f32) -> Layer {
        let was = self.attack;
        self.attack = samples(attack_s).max(1);
        self.len += self.attack - was.min(self.attack);
        self
    }

    pub fn heavy(mut self) -> Layer {
        self.heavy = true;
        self
    }

    fn done(&self) -> bool {
        self.wait == 0 && self.n >= self.len
    }

    fn next(&mut self, rng: &mut Rng) -> f32 {
        if self.wait > 0 {
            self.wait -= 1;
            return 0.0;
        }
        if self.n >= self.len {
            return 0.0;
        }
        let rise = if self.n < self.attack {
            self.n as f32 / self.attack as f32
        } else {
            self.env *= self.k;
            1.0
        };
        // The last stretch runs out to zero.
        let out = ((self.len - self.n) as f32 / (0.15 * self.len as f32)).min(1.0);
        self.n += 1;
        let x = match self.wave {
            Wave::Noise => {
                let y = self.high.process(rng.noise());
                y - self.low.process(y)
            }
            wave => {
                self.freq += (self.to - self.freq) * self.glide;
                self.wobble_phase = (self.wobble_phase + self.wobble_hz / SR).fract();
                let f = self.freq * (1.0 + self.wobble * (TAU * self.wobble_phase).sin());
                self.phase = (self.phase + f / SR).fract();
                let s = (TAU * self.phase).sin();
                if wave == Wave::Square { (4.0 * s).clamp(-1.0, 1.0) } else { s }
            }
        };
        x * self.amp * self.env * rise * out
    }
}

/// Up to `N` layers; no allocation.
#[derive(Clone, Copy, Debug)]
pub struct Layers<const N: usize> {
    list: [Layer; N],
    n: usize,
}

impl<const N: usize> Layers<N> {
    pub fn new() -> Self {
        Layers { list: [Layer::default(); N], n: 0 }
    }

    pub fn push(&mut self, layer: Layer) {
        if let Some(slot) = self.list.get_mut(self.n) {
            *slot = layer;
            self.n += 1;
        }
    }

    /// The heavy layers and the rest.
    pub fn next(&mut self, rng: &mut Rng) -> (f32, f32) {
        let (mut heavy, mut rest) = (0.0, 0.0);
        for l in &mut self.list[..self.n] {
            if !l.done() {
                let x = l.next(rng);
                if l.heavy { heavy += x } else { rest += x }
            }
        }
        (heavy, rest)
    }
}
