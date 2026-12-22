//! The spaces the ship's sounds happen in: one small reverb per room, fed by every source in it.
//! A few early taps (the walls) and, indoors, eight feedback delays (the tail). Buffers are made
//! once; rendering does not allocate.
use crate::dsp::{Mode, samples};

pub const ROOMS: usize = 4;

/// Below this a value in a feedback line is dropped: a tail must not end in denormals.
const FLUSH: f32 = 1e-12;
const LINES: usize = 8;
/// Share of the input each delay takes.
const FEED: f32 = 0.12;

struct Shape {
    /// Early reflections: ms, level left, level right.
    taps: &'static [(f32, f32, f32)],
    /// Feedback delays in ms; none outdoors.
    lines: Option<[f32; LINES]>,
    /// Seconds to fall 60 dB.
    rt60: f32,
    /// Low-pass in the feedback (Hz): how bright the tail stays.
    damp_hz: f32,
    /// Resonances of the room itself: Hz, decay s, level.
    ring: [(f32, f32, f32); 4],
    early: f32,
    tail: f32,
}

const NO_RING: [(f32, f32, f32); 4] = [(100.0, 0.01, 0.0); 4];

/// Hold, corridor, mess, outside: the order of `Room` after `Dry`.
const SHAPES: [Shape; ROOMS] = [
    // Big and steel: walls far apart, a long bright tail that rings on a few notes.
    Shape {
        taps: &[(8.0, 0.55, 0.2), (13.0, 0.15, 0.6), (21.0, 0.45, 0.25), (29.0, 0.2, 0.45), (38.0, 0.35, 0.15), (47.0, 0.1, 0.35), (58.0, 0.25, 0.12), (69.0, 0.1, 0.22)],
        lines: Some([31.3, 37.9, 41.7, 47.3, 53.1, 58.9, 63.7, 71.9]),
        rt60: 2.0,
        damp_hz: 6500.0,
        ring: [(113.0, 0.45, 0.022), (187.0, 0.4, 0.022), (431.0, 0.3, 0.03), (1180.0, 0.18, 0.04)],
        early: 1.7,
        tail: 2.0,
    },
    // Narrow: short, close walls that flutter.
    Shape {
        taps: &[(3.5, 0.6, 0.3), (7.0, 0.3, 0.6), (10.5, 0.45, 0.2), (14.0, 0.2, 0.4), (17.5, 0.3, 0.15), (21.0, 0.12, 0.25)],
        lines: Some([7.0, 7.1, 10.5, 10.7, 14.0, 14.2, 17.5, 17.8]),
        rt60: 0.45,
        damp_hz: 5000.0,
        ring: NO_RING,
        early: 1.5,
        tail: 1.0,
    },
    // Small, warm, dark.
    Shape {
        taps: &[(2.5, 0.5, 0.35), (4.3, 0.3, 0.5), (6.9, 0.3, 0.2), (9.7, 0.15, 0.25)],
        lines: Some([5.3, 6.7, 7.9, 9.1, 10.3, 11.7, 13.1, 14.9]),
        rt60: 0.27,
        damp_hz: 1800.0,
        ring: [(160.0, 0.12, 0.03), (100.0, 0.01, 0.0), (100.0, 0.01, 0.0), (100.0, 0.01, 0.0)],
        early: 1.3,
        tail: 1.0,
    },
    // Open: the ground right there and one faint answer from far off.
    Shape { taps: &[(11.0, 0.45, 0.4), (430.0, 0.1, 0.05), (447.0, 0.04, 0.09)], lines: None, rt60: 0.5, damp_hz: 2500.0, ring: NO_RING, early: 1.0, tail: 0.0 },
];

struct Line {
    buf: Vec<f32>,
    at: usize,
    lp: f32,
    gain: f32,
}

pub struct Reverb {
    pre: Vec<f32>,
    at: usize,
    taps: [(usize, f32, f32); 8],
    lines: Option<[Line; LINES]>,
    damp: f32,
    ring: [Mode; 4],
    early_lp: [f32; 2],
    early: f32,
    tail: f32,
    /// Samples without input; after `life` the room is empty and costs nothing.
    idle: u32,
    life: u32,
}

impl Reverb {
    pub fn new(room: usize) -> Reverb {
        let s = &SHAPES[room];
        let ms = |t: f32| samples(t * 0.001) as usize;
        let longest = s.taps.iter().map(|t| ms(t.0)).max().unwrap_or(0);
        let mut taps = [(0, 0.0, 0.0); 8];
        for (to, from) in taps.iter_mut().zip(s.taps) {
            *to = (ms(from.0), from.1, from.2);
        }
        let life = samples(s.rt60 * 1.5 + 0.5);
        Reverb {
            pre: vec![0.0; longest + 1],
            at: 0,
            taps,
            lines: s.lines.map(|l| l.map(|t| Line { buf: vec![0.0; ms(t)], at: 0, lp: 0.0, gain: 10f32.powf(-3.0 * t * 0.001 / s.rt60) })),
            damp: crate::dsp::Lp::coefficient(s.damp_hz),
            ring: s.ring.map(|(f, t, g)| Mode::driven(f, t, g)),
            early_lp: [0.0; 2],
            early: s.early,
            tail: s.tail,
            idle: life,
            life,
        }
    }

    fn clear(&mut self) {
        self.pre.fill(0.0);
        for l in self.lines.iter_mut().flatten() {
            l.buf.fill(0.0);
            l.lp = 0.0;
        }
        self.ring.iter_mut().for_each(Mode::silence);
        self.early_lp = [0.0; 2];
    }

    /// One sample of everything sent here; the wet signal for both ears.
    pub fn process(&mut self, x: f32) -> (f32, f32) {
        let x = if x.is_finite() && x.abs() > 1e-6 { x.clamp(-4.0, 4.0) } else { 0.0 };
        if x != 0.0 {
            self.idle = 0;
        } else if self.idle >= self.life {
            return (0.0, 0.0);
        } else {
            self.idle += 1;
            if self.idle == self.life {
                self.clear();
                return (0.0, 0.0);
            }
        }

        let ring: f32 = self.ring.iter_mut().map(|m| m.process(x)).sum();
        let n = self.pre.len();
        self.pre[self.at] = x;
        let (mut l, mut r) = (0.0, 0.0);
        for &(delay, gl, gr) in &self.taps {
            if delay > 0 {
                let y = self.pre[(self.at + n - delay) % n];
                l += y * gl;
                r += y * gr;
            }
        }
        self.at = (self.at + 1) % n;
        // Walls do not give back the very top.
        for (state, v) in self.early_lp.iter_mut().zip([&mut l, &mut r]) {
            *state += (*v - *state) * 0.6;
            *state = flush(*state);
            *v = *state * self.early;
        }

        if let Some(lines) = &mut self.lines {
            let out: [f32; LINES] = std::array::from_fn(|i| lines[i].buf[lines[i].at]);
            let mut back: [f32; LINES] = std::array::from_fn(|i| {
                let line = &mut lines[i];
                line.lp = flush(line.lp + (out[i] - line.lp) * self.damp);
                line.lp * line.gain
            });
            // Hadamard: every delay feeds every other, without gaining or losing energy.
            let mut step = 1;
            while step < LINES {
                for i in (0..LINES).filter(|i| i & step == 0) {
                    (back[i], back[i + step]) = (back[i] + back[i + step], back[i] - back[i + step]);
                }
                step *= 2;
            }
            let input = x + ring;
            for (i, line) in lines.iter_mut().enumerate() {
                // Signs alternate so the first echoes do not pile up on one side.
                let sign = if i % 3 == 0 { -1.0 } else { 1.0 };
                line.buf[line.at] = flush(back[i] * (1.0 / (LINES as f32).sqrt()) + input * sign * FEED);
                line.at = (line.at + 1) % line.buf.len();
            }
            // Left and right take the delays with different signs: wide, not doubled.
            l += self.tail * (out[0] - out[1] + out[2] - out[3] + out[4] - out[5] + out[6] - out[7]);
            r += self.tail * (out[0] + out[1] - out[2] - out[3] + out[4] + out[5] - out[6] - out[7]);
        }
        (l + 0.3 * ring, r + 0.3 * ring)
    }
}

fn flush(x: f32) -> f32 {
    if x.abs() < FLUSH { 0.0 } else { x }
}
