//! About four seconds of an old reactor waking: a relay clunks, the pumps catch, it coughs and
//! spins up into the hum.
use crate::Hear;
use crate::dsp::{Stereo, Bank, Mode, Rng, Strike, samples, soft_limit};
use crate::hear::{Carry, Path};

const LEVEL: f32 = 0.2;
const LEN_S: f32 = 4.2;
const COUGHS: [f32; 3] = [1.25, 1.85, 2.2];

pub struct ReactorStart {
    rng: Rng,
    path: Path,
    n: u32,
    relay: [Strike; 2],
    relay_body: Bank<4>,
    pump: Strike,
    pump_body: Bank<3>,
    pump_at: u32,
    coughs: [u32; 3],
    cough_env: f32,
    throat: Mode,
    whirr: [Mode; 2],
    flutter: f32,
    /// Samples left once a SCRAM cuts it off.
    cut: Option<u32>,
}

impl ReactorStart {
    pub fn new(hear: Hear, seed: u64) -> ReactorStart {
        let mut rng = Rng::new(seed);
        ReactorStart {
            path: Path::new(hear, Carry::Conduit),
            n: 0,
            relay: [Strike::new(0.0, 0.003, 1.0), Strike::new(0.16, 0.0012, 0.5)],
            relay_body: Bank::struck([(142.0, 0.05, 0.8), (483.0, 0.03, 0.5), (1210.0, 0.015, 0.4), (2650.0, 0.008, 0.3)]),
            pump: Strike::default(),
            pump_body: Bank::struck([(108.0, 0.04, 0.8), (246.0, 0.03, 0.6), (590.0, 0.015, 0.3)]),
            pump_at: samples(0.5),
            coughs: COUGHS.map(|t| samples(t + rng.range(-0.08, 0.08))),
            cough_env: 0.0,
            throat: Mode::driven(300.0, 0.012, 1.0),
            whirr: [Mode::driven(70.0, 0.03, 0.6), Mode::driven(160.0, 0.02, 0.5)],
            flutter: 0.0,
            cut: None,
            rng,
        }
    }

    pub fn cut(&mut self) {
        self.cut.get_or_insert(samples(0.02));
    }

    pub fn level(&self) -> f32 {
        if self.cut.is_some() { 0.0 } else { 0.5 * (1.0 - self.n as f32 / samples(LEN_S) as f32) }
    }

    pub fn place(&mut self, hear: Hear) {
        self.path.set(hear);
    }

    pub fn next(&mut self) -> Option<Stereo> {
        if self.n >= samples(LEN_S) || self.cut == Some(0) {
            return None;
        }
        let t = self.n as f32 / samples(LEN_S) as f32 * LEN_S;
        let white = self.rng.noise();
        let mut hit = 0.0;
        for s in &mut self.relay {
            hit += s.next(&mut self.rng);
        }
        let relay = self.relay_body.process(hit);

        // Strokes come quicker as the pumps find their feet.
        if self.n == self.pump_at && t < 2.9 {
            self.pump = Strike::new(0.0, 0.006, self.rng.range(0.3, 0.7));
            self.pump_at += samples((0.42 - 0.13 * t).max(0.09) * self.rng.range(0.8, 1.25));
        }
        let stroke = self.pump.next(&mut self.rng);
        let pump = self.pump_body.process(stroke);

        if let Some(i) = self.coughs.iter().position(|&at| at == self.n) {
            self.cough_env = 1.0 - 0.18 * i as f32;
        }
        self.cough_env *= crate::dsp::decay(0.07);
        if self.n.is_multiple_of(32) {
            // Each cough falls in pitch, like a throat clearing.
            self.throat.retune(Mode::driven(190.0 + 420.0 * self.cough_env * self.cough_env, 0.012, 1.0));
            let up = ((t - 1.7) / 2.2).clamp(0.0, 1.0);
            self.whirr[0].retune(Mode::driven(55.0 + 150.0 * up, 0.03, 0.6));
            self.whirr[1].retune(Mode::driven(120.0 + 330.0 * up, 0.02, 0.5));
        }
        let cough = self.throat.process(white) * self.cough_env * 1.5;
        self.flutter += (6.0 + 9.0 * (t - 1.7).max(0.0)) / crate::dsp::SR;
        self.flutter -= self.flutter.floor();
        let swell = ((t - 1.7) / 1.4).clamp(0.0, 1.0) * ((LEN_S - t) / 0.9).clamp(0.0, 1.0);
        let whirr = (self.whirr[0].process(white) + self.whirr[1].process(white)) * swell * (0.45 + 0.55 * (std::f32::consts::PI * self.flutter).sin().powi(2));

        let fade = match &mut self.cut {
            Some(left) => {
                *left -= 1;
                *left as f32 / samples(0.02) as f32
            }
            None => 1.0,
        };
        self.n += 1;
        let x = relay + pump * 0.8 + cough + whirr * 0.8;
        Some(self.path.process(soft_limit(LEVEL * x, 0.3, 0.55)) * fade)
    }
}
