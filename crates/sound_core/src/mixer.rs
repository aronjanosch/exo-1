use crate::dsp::{Rng, SR, Smooth, Stereo, samples, sane, soft_limit};
use crate::voices::{alarm::Alarm, break_loose::BreakLoose, coffee::Coffee, door::Door, extinguisher::Extinguisher, fire::Fire, ramp::Ramp, engines::Engines, hull::Hull, impact::Impact, junction::Junction, landing::Landing, latch::LatchShot, pool::{Pool, Shot}, reactor::Reactor, reactor_start::ReactorStart, scram::Scram, slide::Slides, sparks::Sparks};
use crate::{Event, Hear, ShipState, ShotId};

/// How long a SCRAM holds the drones down, and ignores `reactor.running`.
const SCRAM_S: f32 = 1.5;
/// What is left of the drones meanwhile.
const DUCKED: f32 = 0.02;

/// Voices are of two kinds with a bus each: "drones" hum while a machine runs, "happenings" are
/// things that move, hit or give way. A SCRAM silences the first without touching the second.
pub struct ShipSound {
    seed: u64,
    rng: Rng,
    volume: Smooth,
    /// False until the first `set_state`, which adopts the state without edge sounds.
    adopted: bool,
    /// Level of the drone bus.
    duck: f32,
    /// Samples left of a SCRAM.
    scrammed: u32,
    /// A `ReactorStart` during a SCRAM: the game means it, so `running` counts again.
    restarted: bool,
    // Drones.
    engines: Engines,
    reactor: Reactor,
    junction: Junction,
    // Happenings.
    hull: Hull,
    slides: Slides,
    shots: Pool,
    /// The last `ShotId` given out.
    last_shot: u64,
    ramp: Ramp,
    door: Door,
    extinguisher: Extinguisher,
    fire: Fire,
    alarm: Alarm,
    /// Its own place: quiet and long, it would be the first the pool drops.
    coffee: Coffee,
}

impl ShipSound {
    pub fn new(seed: u64) -> Self {
        let mut rng = Rng::new(seed);
        ShipSound {
            seed,
            // Full until the game says otherwise, so an event before the first state is heard.
            volume: Smooth::new(1.0, 0.03, 0.03),
            adopted: false,
            duck: 1.0,
            scrammed: 0,
            restarted: false,
            engines: Engines::new(rng.u32().into()),
            reactor: Reactor::new(seed ^ 0x52EA_C708),
            junction: Junction::new(seed ^ 0x001B_0C51),
            hull: Hull::new(seed ^ 0x0048_0117),
            slides: Slides::new(),
            shots: Pool::new(),
            last_shot: 0,
            ramp: Ramp::new(seed ^ 0x0000_4A3B),
            door: Door::new(seed ^ 0x0000_D002),
            extinguisher: Extinguisher::new(seed ^ 0x00F0_A111),
            fire: Fire::new(seed ^ 0x00F1_4E00),
            alarm: Alarm::new(seed ^ 0x000A_1A43),
            coffee: Coffee::default(),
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
        // A game that lags behind its own SCRAM must not bring the hum back.
        let mut reactor = s.reactor;
        reactor.running &= self.scrammed == 0 || self.restarted;
        self.reactor.set(&reactor, self.adopted);
        self.junction.set(&s.junction, self.adopted);
        self.hull.set(&s.hull, self.adopted);
        let loose = self.slides.set(&s.slides, self.adopted, &mut self.rng);
        for (i, s) in loose.iter().flatten().enumerate() {
            let knock = BreakLoose::new(s.case, s.mass_kg, s.hear, 0.07 * i as f32, self.rng.u32().into());
            self.last_shot += 1;
            self.shots.add(ShotId(self.last_shot), Shot::BreakLoose(knock));
        }
        self.shots.follow(&s.slides);
        self.ramp.set(&s.ramp, self.adopted);
        self.door.set(&s.door, self.adopted);
        self.extinguisher.set(&s.extinguisher, self.adopted);
        self.fire.set(&s.fire, self.adopted);
        self.alarm.set(&s.alarm);
        self.adopted = true;
    }

    /// The id moves a one-shot with `update_shot`; `None` when the event makes no sound.
    pub fn event(&mut self, e: Event) -> Option<ShotId> {
        self.last_shot += 1;
        let id = ShotId(self.last_shot);
        let shot = match e {
            Event::Impact { speed_mps, mass_kg, hear } => Shot::Impact(Impact::new(speed_mps, mass_kg, hear, self.rng.u32().into())?),
            Event::Latch { latch, hear } => Shot::Latch(LatchShot::new(latch, hear, self.rng.u32().into())),
            Event::Landing { sink_mps, hear } => Shot::Landing(Landing::new(sink_mps, hear, self.rng.u32().into())?),
            Event::ReactorStart { hear } => {
                self.restarted = true;
                self.reactor.start();
                Shot::ReactorStart(ReactorStart::new(hear, self.rng.u32().into()))
            }
            Event::Scram { hear } => {
                self.scrammed = samples(SCRAM_S);
                self.restarted = false;
                self.reactor.scram();
                self.shots.cut_starts();
                Shot::Scram(Scram::new(hear, self.rng.u32().into()))
            }
            Event::Sparks { strength, hear } => Shot::Sparks(Sparks::new(strength, hear, self.rng.u32().into())?),
            Event::Coffee { hear } => return self.coffee.brew(hear, self.rng.u32().into(), id),
        };
        Some(self.shots.add(id, shot))
    }

    /// Where a sounding one-shot is now, as heard from where the head is now. False once it ended.
    pub fn update_shot(&mut self, id: ShotId, hear: Hear) -> bool {
        self.shots.place(id, hear) || self.coffee.place(id, hear)
    }

    /// Fills interleaved stereo frames, left then right.
    pub fn render(&mut self, out: &mut [f32]) {
        out.chunks_exact_mut(2).for_each(|frame| {
            // Down in 20 ms, back over half a second.
            self.duck = if self.scrammed > 0 {
                self.scrammed -= 1;
                (self.duck - 1.0 / (0.02 * SR)).max(DUCKED)
            } else {
                (self.duck + 1.0 / (0.5 * SR)).min(1.0)
            };
            let drones = self.engines.next() + self.reactor.next() + self.junction.next();
            let machines = self.ramp.next() + self.door.next() + self.extinguisher.next() + self.coffee.next();
            let happenings = self.hull.next() + self.slides.next() + self.shots.next() + machines + self.fire.next() + self.alarm.next();
            let mix: Stereo = drones * self.duck + happenings;
            // Volume after the limiter, so it scales the whole mix linearly.
            let volume = self.volume.next();
            frame[0] = soft_limit(mix.l, 0.7, 0.98) * volume;
            frame[1] = soft_limit(mix.r, 0.7, 0.98) * volume;
        });
    }

    /// Silent until the next `set_state` or `event`. The volume stays: it is the player's setting.
    pub fn reset(&mut self) {
        let volume = self.volume.target;
        *self = ShipSound::new(self.seed);
        self.volume.snap(volume);
    }

    pub fn active_voices(&self) -> usize {
        self.engines.active() as usize + self.reactor.active() as usize + self.junction.active() as usize + self.hull.active() + self.slides.active() + self.shots.active()
            + [self.ramp.active(), self.door.active(), self.extinguisher.active(), self.fire.active(), self.alarm.active(), self.coffee.active()].iter().filter(|&&a| a).count()
    }
}
