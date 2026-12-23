//! Building blocks shared by the voices. All of them run per sample, so the output does not depend
//! on the size of the chunks the game asks for.
use crate::SAMPLE_RATE;
use crate::reverb::ROOMS;
use std::f32::consts::{PI, TAU};

pub const SR: f32 = SAMPLE_RATE as f32;

/// One sample for each ear, and what goes into each room's reverb.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Stereo {
    pub l: f32,
    pub r: f32,
    pub send: [f32; ROOMS],
}

impl std::ops::Add for Stereo {
    type Output = Stereo;
    fn add(self, o: Stereo) -> Stereo {
        Stereo { l: self.l + o.l, r: self.r + o.r, send: std::array::from_fn(|i| self.send[i] + o.send[i]) }
    }
}

impl std::ops::AddAssign for Stereo {
    fn add_assign(&mut self, o: Stereo) {
        *self = *self + o;
    }
}

impl std::ops::Mul<f32> for Stereo {
    type Output = Stereo;
    fn mul(self, k: f32) -> Stereo {
        Stereo { l: self.l * k, r: self.r * k, send: self.send.map(|x| x * k) }
    }
}

/// `clamp` that also maps NaN to the low end.
pub fn sane(x: f32, lo: f32, hi: f32) -> f32 {
    if x.is_nan() { lo } else { x.clamp(lo, hi) }
}

pub fn samples(seconds: f32) -> u32 {
    (seconds * SR) as u32
}

/// Per-sample factor of an exponential decay with time constant `tau_s`.
pub fn decay(tau_s: f32) -> f32 {
    (-1.0 / (tau_s * SR)).exp()
}

/// xorshift32.
#[derive(Clone, Debug)]
pub struct Rng(u32);

impl Rng {
    pub fn new(seed: u64) -> Rng {
        let mixed = seed.wrapping_add(0x9E37_79B9_7F4A_7C15).wrapping_mul(0xBF58_476D_1CE4_E5B9);
        Rng(((mixed >> 32) as u32).max(1))
    }

    pub fn u32(&mut self) -> u32 {
        let mut x = self.0;
        x ^= x << 13;
        x ^= x >> 17;
        x ^= x << 5;
        self.0 = x;
        x
    }

    /// White noise in [-1, 1].
    pub fn noise(&mut self) -> f32 {
        self.u32() as f32 / u32::MAX as f32 * 2.0 - 1.0
    }

    pub fn range(&mut self, lo: f32, hi: f32) -> f32 {
        lo + (hi - lo) * (self.u32() >> 8) as f32 / (1 << 24) as f32
    }
}

/// One-pole low-pass.
#[derive(Clone, Copy, Debug, Default)]
pub struct Lp {
    y: f32,
    k: f32,
}

impl Lp {
    pub fn new(cutoff_hz: f32) -> Lp {
        Lp { y: 0.0, k: Lp::coefficient(cutoff_hz) }
    }

    pub fn coefficient(cutoff_hz: f32) -> f32 {
        1.0 - (-TAU * sane(cutoff_hz, 5.0, SR * 0.45) / SR).exp()
    }

    pub fn set(&mut self, cutoff_hz: f32) {
        self.k = Lp::coefficient(cutoff_hz);
    }

    pub fn process(&mut self, x: f32) -> f32 {
        self.process_with(x, self.k)
    }

    pub fn process_with(&mut self, x: f32, k: f32) -> f32 {
        self.y += (x - self.y) * k;
        self.y
    }
}

/// Difference of two low-passes: a broad band that cannot go unstable.
#[derive(Clone, Copy, Debug, Default)]
pub struct Band {
    hi: Lp,
    lo: Lp,
}

impl Band {
    pub fn new(lo_hz: f32, hi_hz: f32) -> Band {
        Band { hi: Lp::new(hi_hz), lo: Lp::new(lo_hz) }
    }

    pub fn set(&mut self, lo_hz: f32, hi_hz: f32) {
        self.lo.set(lo_hz);
        self.hi.set(hi_hz);
    }

    pub fn process(&mut self, x: f32) -> f32 {
        let y = self.hi.process(x);
        y - self.lo.process(y)
    }
}

/// One resonance of a body: a two-pole filter that rings when excited.
#[derive(Clone, Copy, Debug, Default)]
pub struct Mode {
    b: f32,
    a1: f32,
    a2: f32,
    y1: f32,
    y2: f32,
}

impl Mode {
    /// For strikes: a pulse of area 1 rings with an amplitude of about `gain`.
    pub fn struck(freq_hz: f32, tau_s: f32, gain: f32) -> Mode {
        let w = TAU * sane(freq_hz, 20.0, SR * 0.45) / SR;
        let r = decay(sane(tau_s, 0.001, 5.0));
        Mode { b: gain * w.sin(), a1: 2.0 * r * w.cos(), a2: r * r, y1: 0.0, y2: 0.0 }
    }

    /// For a steady noise input: the output RMS is about `gain` times the input RMS.
    pub fn driven(freq_hz: f32, tau_s: f32, gain: f32) -> Mode {
        let mut m = Mode::struck(freq_hz, tau_s, gain);
        m.b *= (2.0 * (1.0 - m.a2)).sqrt();
        m
    }

    /// Takes over the tuning of `to` and keeps ringing. Only for small steps.
    pub fn retune(&mut self, to: Mode) {
        (self.b, self.a1, self.a2) = (to.b, to.a1, to.a2);
    }

    /// Forgets what still rings.
    pub fn silence(&mut self) {
        (self.y1, self.y2) = (0.0, 0.0);
    }

    pub fn process(&mut self, x: f32) -> f32 {
        let y = self.b * x + self.a1 * self.y1 - self.a2 * self.y2;
        self.y2 = self.y1;
        self.y1 = y;
        y
    }
}

/// The resonances of one object, fed by the same excitation.
#[derive(Clone, Copy, Debug)]
pub struct Bank<const N: usize>([Mode; N]);

impl<const N: usize> Bank<N> {
    /// `modes`: frequency in Hz, decay time in s, gain.
    pub fn struck(modes: [(f32, f32, f32); N]) -> Bank<N> {
        Bank(modes.map(|(f, t, g)| Mode::struck(f, t, g)))
    }

    pub fn driven(modes: [(f32, f32, f32); N]) -> Bank<N> {
        Bank(modes.map(|(f, t, g)| Mode::driven(f, t, g)))
    }

    pub fn process(&mut self, x: f32) -> f32 {
        self.0.iter_mut().map(|m| m.process(x)).sum()
    }
}

/// A contact: a raised-cosine pulse of area `amp`, roughened with noise. A longer pulse is a softer
/// contact and excites fewer high modes.
#[derive(Clone, Copy, Debug, Default)]
pub struct Strike {
    wait: u32,
    n: u32,
    len: u32,
    amp: f32,
}

impl Strike {
    pub fn new(at_s: f32, len_s: f32, amp: f32) -> Strike {
        Strike { wait: samples(at_s), n: 0, len: samples(len_s).max(2), amp }
    }

    pub fn next(&mut self, rng: &mut Rng) -> f32 {
        if self.wait > 0 {
            self.wait -= 1;
            return 0.0;
        }
        if self.n >= self.len {
            return 0.0;
        }
        let s = (PI * (self.n as f32 + 0.5) / self.len as f32).sin();
        self.n += 1;
        self.amp * s * s * 2.0 / self.len as f32 * (1.0 + 0.6 * rng.noise())
    }
}

/// A control value that glides to its target, so a change never clicks or zips.
#[derive(Clone, Copy, Debug, Default)]
pub struct Smooth {
    pub y: f32,
    pub target: f32,
    up: f32,
    down: f32,
}

impl Smooth {
    pub fn new(value: f32, up_s: f32, down_s: f32) -> Smooth {
        Smooth { y: value, target: value, up: 1.0 - decay(up_s), down: 1.0 - decay(down_s) }
    }

    pub fn snap(&mut self, value: f32) {
        self.y = value;
        self.target = value;
    }

    pub fn next(&mut self) -> f32 {
        let d = self.target - self.y;
        self.y += d * if d > 0.0 { self.up } else { self.down };
        // Ends the approach, or a tail would creep through denormals for ever.
        if d.abs() < 1e-6 {
            self.y = self.target;
        }
        self.y
    }
}

/// Linear up to `knee`, then bends toward `ceiling`.
pub fn soft_limit(x: f32, knee: f32, ceiling: f32) -> f32 {
    if !x.is_finite() {
        return 0.0;
    }
    let (a, head) = (x.abs(), ceiling - knee);
    if a <= knee { x } else { (knee + head * ((a - knee) / head).tanh()).copysign(x) }
}
