use crate::dsp::{Rng, Smooth, sane, soft_limit};
use crate::voices::{engines::Engines, impact::Impact, latch::LatchShot, pool::{Pool, Shot}, slide::Slides};
use crate::{Event, ShipState};

/// Voices are of two kinds with a bus each: "drones" hum while a machine runs, "happenings" are
/// things that move or hit. A SCRAM has to silence the first without touching the second.
pub struct ShipSound {
    seed: u64,
    rng: Rng,
    volume: Smooth,
    /// False until the first `set_state`, which adopts the state without edge sounds.
    adopted: bool,
    // Drones.
    engines: Engines,
    // Happenings.
    slides: Slides,
    shots: Pool,
}

impl ShipSound {
    pub fn new(seed: u64) -> Self {
        let mut rng = Rng::new(seed);
        ShipSound {
            seed,
            // Full until the game says otherwise, so an event before the first state is heard.
            volume: Smooth::new(1.0, 0.03, 0.03),
            adopted: false,
            engines: Engines::new(rng.u32().into()),
            slides: Slides::new(),
            shots: Pool::new(),
            rng,
        }
    }

    pub fn set_state(&mut self, s: &ShipState) {
        let volume = sane(s.volume, 0.0, 1.0);
        if self.adopted {
            self.volume.target = volume;
        } else {
            self.volume.snap(volume);
        }
        self.engines.set(&s.engines);
        self.slides.set(&s.slides, self.adopted, &mut self.rng);
        // Next voices plug in here: hull, reactor, junction, ramp, door, extinguisher, fire, alarm.
        self.adopted = true;
    }

    pub fn event(&mut self, e: Event) {
        match e {
            Event::Impact { speed_mps, mass_kg, hear } => {
                if let Some(v) = Impact::new(speed_mps, mass_kg, hear, self.rng.u32().into()) {
                    self.shots.add(Shot::Impact(v));
                }
            }
            Event::Latch { latch, hear } => self.shots.add(Shot::Latch(LatchShot::new(latch, hear, self.rng.u32().into()))),
            // Next voices plug in here. `Scram` also cuts the reactor hum and ducks the drone bus.
            Event::Landing { .. } | Event::ReactorStart { .. } | Event::Scram { .. } | Event::Sparks { .. } | Event::Coffee { .. } => {}
        }
    }

    pub fn render(&mut self, out: &mut [f32]) {
        for x in out {
            let drones = self.engines.next();
            let happenings = self.slides.next() + self.shots.next();
            // Volume after the limiter, so it scales the whole mix linearly.
            *x = soft_limit(drones + happenings, 0.7, 0.98) * self.volume.next();
        }
    }

    /// Silent until the next `set_state` or `event`. The volume stays: it is the player's setting.
    pub fn reset(&mut self) {
        let volume = self.volume.target;
        *self = ShipSound::new(self.seed);
        self.volume.snap(volume);
    }

    pub fn active_voices(&self) -> usize {
        self.engines.active() as usize + self.slides.active() + self.shots.active()
    }
}
