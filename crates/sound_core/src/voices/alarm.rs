//! The old ship's alarms. Warn is a motor bell that rattles briefly; danger is a klaxon, a toothed
//! wheel beating a diaphragm into a horn. Both leave gaps to talk in.
use crate::AlarmLevel;
use crate::dsp::{Stereo, Bank, Lp, Rng, SR, Strike, decay, samples, soft_limit};
use crate::hear::{Carry, Path};

const BELL_LEVEL: f32 = 0.1;
const HORN_LEVEL: f32 = 0.11;
/// The cadence of the dev game's tone.
const WARN_EVERY_S: f32 = 2.0;
const DANGER_EVERY_S: f32 = 1.0;
/// Hammer blows of one ring.
const BLOWS: u32 = 7;
/// The klaxon's "a-OO-ga": time in s, teeth per second.
const HORN: [(f32, f32); 6] = [(0.0, 130.0), (0.14, 330.0), (0.36, 345.0), (0.42, 250.0), (0.55, 235.0), (0.64, 120.0)];

pub struct Alarm {
    seed: u64,
    rng: Rng,
    path: Path,
    level: AlarmLevel,
    /// What the running cycle sounds.
    sounding: AlarmLevel,
    /// Samples into the cycle.
    n: u32,
    blow: Strike,
    blows_left: u32,
    blow_in: u32,
    bell: Bank<5>,
    tooth: f32,
    beat: f32,
    horn: Bank<4>,
    /// The pulses all push one way; this takes the offset out.
    offset: Lp,
    /// Lets the bell ring out after the last cycle.
    tail: u32,
}

impl Alarm {
    pub fn new(seed: u64) -> Alarm {
        Alarm {
            seed,
            rng: Rng::new(seed),
            path: Path::new(Default::default(), Carry::Conduit).with_wet(0.4),
            level: AlarmLevel::Off,
            sounding: AlarmLevel::Off,
            n: 0,
            blow: Strike::default(),
            blows_left: 0,
            blow_in: 0,
            // A cracked old gong: partials far from any chord, damped before they can sing.
            bell: Bank::struck([(367.0, 0.09, 0.7), (851.0, 0.07, 0.6), (1389.0, 0.05, 0.5), (2243.0, 0.03, 0.35), (188.0, 0.06, 0.3)]),
            tooth: 0.0,
            beat: 0.0,
            horn: Bank::struck([(470.0, 0.004, 0.8), (1040.0, 0.0028, 0.9), (1730.0, 0.0018, 0.6), (2900.0, 0.001, 0.4)]),
            offset: Lp::new(120.0),
            tail: 0,
        }
    }

    pub fn set(&mut self, s: &crate::Alarm) {
        if self.active() {
            self.path.set(s.hear);
        } else {
            self.path = Path::new(s.hear, Carry::Conduit).with_wet(0.4);
        }
        if s.level != self.level && s.level != AlarmLevel::Off {
            // A new level speaks at once.
            self.sounding = AlarmLevel::Off;
            self.n = 0;
        }
        self.level = s.level;
    }

    pub fn active(&self) -> bool {
        self.level != AlarmLevel::Off || self.sounding != AlarmLevel::Off || self.tail > 0
    }

    pub fn next(&mut self) -> Stereo {
        if !self.active() {
            return Stereo::default();
        }
        if self.sounding == AlarmLevel::Off && self.level != AlarmLevel::Off {
            self.sounding = self.level;
            self.n = 0;
            self.blows_left = if self.level == AlarmLevel::Warn { BLOWS } else { 0 };
            self.blow_in = 0;
            self.tooth = 0.0;
        }
        let t = self.n as f32 / SR;
        let mut horn = 0.0;
        if self.sounding != AlarmLevel::Off {
            self.tail = samples(0.6);
            let every = if self.sounding == AlarmLevel::Warn { WARN_EVERY_S } else { DANGER_EVERY_S };
            if self.sounding == AlarmLevel::Danger
                && let Some(w) = HORN.windows(2).find(|w| t >= w[0].0 && t < w[1].0)
            {
                let rate = w[0].1 + (w[1].1 - w[0].1) * (t - w[0].0) / (w[1].0 - w[0].0);
                self.tooth += rate / SR;
                if self.tooth >= 1.0 {
                    self.tooth -= 1.0 + self.rng.range(-0.06, 0.06);
                    self.beat = self.rng.range(0.6, 1.0);
                }
                horn = (t / 0.03).min(1.0) * ((HORN[5].0 - t) / 0.05).min(1.0);
            }
            self.n += 1;
            if self.n >= samples(every) {
                self.sounding = AlarmLevel::Off;
            }
        } else {
            self.tail = self.tail.saturating_sub(1);
            if self.tail == 0 {
                *self = Alarm { path: self.path, ..Alarm::new(self.seed) };
                return Stereo::default();
            }
        }

        if self.blows_left > 0 && self.blow_in == 0 {
            self.blow = Strike::new(0.0, 0.0008, self.rng.range(0.6, 1.0));
            self.blow_in = samples(self.rng.range(0.058, 0.07));
            self.blows_left -= 1;
        }
        self.blow_in = self.blow_in.saturating_sub(1);
        let blow = self.blow.next(&mut self.rng);

        self.beat *= decay(0.0005);
        let white = self.rng.noise();
        let pulse = self.beat * (0.7 + 0.6 * white);
        // The diaphragm slams its stop: the clipping is the rasp.
        let honk = soft_limit((self.horn.process(pulse * 0.2) + pulse * 0.15) * 2.0, 0.3, 0.9) * horn;
        let honk = honk - self.offset.process(honk);
        let bell = self.bell.process(blow) + 2.0 * blow;
        self.path.process(soft_limit(BELL_LEVEL * bell + HORN_LEVEL * honk, 0.3, 0.55))
    }
}
