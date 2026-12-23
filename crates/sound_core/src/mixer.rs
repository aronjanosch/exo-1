use crate::dsp::{Rng, SR, Smooth, Stereo, samples, sane, soft_limit};
use crate::voices::{alarm::Alarm, break_loose::BreakLoose, coffee::Coffee, door::Door, extinguisher::Extinguisher, fire::Fire, ramp::Ramp, engines::Engines, hull::Hull, impact::Impact, junction::Junction, landing::Landing, latch::LatchShot, pool::{Pool, Shot}, reactor::Reactor, reactor_start::ReactorStart, scram::Scram, dark::Dark, slide::Slides, sparks::Sparks, thump::Thump, lamp::Lamp, click::ClickShot};
use crate::hear::{Carry, audible};
use crate::reverb::{ROOMS, Reverb};
use crate::voices::set_down::SetDown;
use crate::voices::catch::Catch;
use crate::voices::slam::Slam;
use crate::{Event, Hear, Latch, Mix, Part, ShipState, ShotId, Take};

/// The range `Mix` is held to: its levels (dB) and the speed where a slam starts (m/s).
const MIX_DB: (f32, f32) = (-30.0, 12.0);
const SLAM_MPS_RANGE: (f32, f32) = (2.0, 15.0);
/// A second hit this soon after a slam is part of it, and only thuds.
const SLAM_GAP_S: f32 = 0.45;
/// A slam at least this audible to the listener pushes everything that lasts down.
const SLAM_HEARD: f32 = 0.2;
const SLAM_DUCK: f32 = 0.15;
const SLAM_HOLD_S: f32 = 0.15;
const SLAM_RETURN_S: f32 = 1.0;
/// Latches within this time of the last one climb the scale.
const COMBO_S: f32 = 4.0;

/// Decibels as a factor.
fn gain(db: f32) -> f32 {
    10f32.powf(db / 20.0)
}

/// Voices are of two kinds with a bus each: "drones" hum while a machine runs, "happenings" are
/// things that move, hit or give way.
pub struct ShipSound {
    seed: u64,
    rng: Rng,
    volume: Smooth,
    /// False until the first `set_state`, which adopts the state without edge sounds.
    adopted: bool,
    // Drones.
    engines: Engines,
    reactor: Reactor,
    dark: Dark,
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
    rooms: [Reverb; ROOMS],
    takes: [Take; Part::ALL.len()],
    mix: Mix,
    /// Level of engines, creaks and slides as `mix` asks.
    lasting_gain: Smooth,
    hum_gain: Smooth,
    quiet_gain: Smooth,
    whine_gain: Smooth,
    /// Samples rendered.
    now: u64,
    last_slam: Option<u64>,
    /// Level of everything that lasts, and samples it stays pushed down.
    slam_duck: f32,
    slam_hold: u32,
    last_secure: Option<u64>,
    combo: u32,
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
            reactor: Reactor::new(seed ^ 0x52EA_C708),
            dark: Dark::new(seed ^ 0x00DA_4C00),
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
            rooms: std::array::from_fn(Reverb::new),
            takes: Default::default(),
            mix: Mix::default(),
            lasting_gain: Smooth::new(1.0, 0.03, 0.03),
            hum_gain: Smooth::new(1.0, 0.03, 0.03),
            quiet_gain: Smooth::new(1.0, 0.03, 0.03),
            whine_gain: Smooth::new(1.0, 0.03, 0.03),
            now: 0,
            last_slam: None,
            slam_duck: 1.0,
            slam_hold: 0,
            last_secure: None,
            combo: 0,
            rng,
        }
    }

    /// May be called at any time. What lasts glides to its new level; a one-shot keeps the level
    /// it started with.
    pub fn set_mix(&mut self, mix: Mix) {
        let d = Mix::default();
        let held = |x: f32, (lo, hi): (f32, f32), or: f32| if x.is_finite() { x.clamp(lo, hi) } else { or };
        self.mix = Mix {
            set_down_db: held(mix.set_down_db, MIX_DB, d.set_down_db),
            latch_db: held(mix.latch_db, MIX_DB, d.latch_db),
            catch_db: held(mix.catch_db, MIX_DB, d.catch_db),
            slam_db: held(mix.slam_db, MIX_DB, d.slam_db),
            hum_db: held(mix.hum_db, MIX_DB, d.hum_db),
            quiet_db: held(mix.quiet_db, MIX_DB, d.quiet_db),
            stop_db: held(mix.stop_db, MIX_DB, d.stop_db),
            lamp_db: held(mix.lamp_db, MIX_DB, d.lamp_db),
            start_db: held(mix.start_db, MIX_DB, d.start_db),
            click_db: held(mix.click_db, MIX_DB, d.click_db),
            lasting_db: held(mix.lasting_db, MIX_DB, d.lasting_db),
            slam_mps: held(mix.slam_mps, SLAM_MPS_RANGE, d.slam_mps),
        };
        let now = self.now == 0;
        for (smooth, db) in [(&mut self.lasting_gain, self.mix.lasting_db), (&mut self.hum_gain, self.mix.hum_db), (&mut self.quiet_gain, self.mix.quiet_db), (&mut self.whine_gain, self.mix.lamp_db)] {
            if now {
                smooth.snap(gain(db));
            } else {
                smooth.target = gain(db);
            }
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
        self.reactor.set(&s.reactor, self.adopted);
        self.dark.set(s.reactor.dark, s.reactor.hull, self.adopted);
        self.junction.set(&s.junction, self.adopted);
        self.hull.set(&s.hull, self.adopted);
        let loose = self.slides.set(&s.slides, self.adopted, &mut self.rng);
        for (i, s) in loose.iter().flatten().enumerate() {
            let knock = BreakLoose::new(self.takes[Part::Slam as usize], s.case, s.mass_kg, s.hear, 0.07 * i as f32, self.rng.u32().into());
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
            Event::Impact { speed_mps, mass_kg, hear } => self.impact(speed_mps, mass_kg, hear)?,
            Event::SetDown { mass_kg, hear } => Shot::SetDown(SetDown::new(mass_kg, hear, self.rng.u32().into())),
            Event::Catch { speed_mps, mass_kg, hear } => Shot::Catch(Catch::new(speed_mps, mass_kg, hear, self.rng.u32().into())),
            Event::Latch { latch, hear } => self.latch(latch, hear),
            Event::Landing { sink_mps, hear } => Shot::Landing(Landing::new(sink_mps, hear, self.rng.u32().into())?),
            Event::ReactorStart { hear } => Shot::ReactorStart(ReactorStart::new(hear, self.rng.u32().into())),
            Event::Scram { hear } => {
                self.shots.cut_starts();
                Shot::Scram(Scram::new(hear, self.rng.u32().into()))
            }
            Event::Sparks { strength, hear } => Shot::Sparks(Sparks::new(strength, hear, self.rng.u32().into())?),
            Event::Lamp { step, hear } => Shot::Lamp(Lamp::new(step, hear, self.rng.u32().into())),
            Event::Click { click, hear } => Shot::Click(ClickShot::new(click, hear, self.rng.u32().into())),
            Event::TableThump { hear } => Shot::Thump(Thump::new(hear, self.rng.u32().into())),
            Event::Coffee { hear } => return self.coffee.brew(hear, self.rng.u32().into(), id),
        };
        let db = match shot {
            Shot::SetDown(_) | Shot::Impact(_) => self.mix.set_down_db,
            Shot::Latch(_) => self.mix.latch_db,
            Shot::Catch(_) => self.mix.catch_db,
            Shot::Slam(_) => self.mix.slam_db,
            Shot::Scram(_) => self.mix.stop_db,
            Shot::Lamp(_) => self.mix.lamp_db,
            Shot::ReactorStart(_) => self.mix.start_db,
            Shot::Click(_) => self.mix.click_db,
            _ => 0.0,
        };
        Some(self.shots.add_at(id, shot, gain(db)))
    }

    fn impact(&mut self, speed_mps: f32, mass_kg: f32, hear: Hear) -> Option<Shot> {
        let fresh = self.last_slam.is_none_or(|t| self.now - t >= u64::from(samples(SLAM_GAP_S)));
        if sane(speed_mps, 0.0, 100.0) < self.mix.slam_mps || !fresh {
            return Some(Shot::Impact(Impact::new(speed_mps, mass_kg, hear, self.rng.u32().into())?));
        }
        self.last_slam = Some(self.now);
        if audible(hear, Carry::Slam) >= SLAM_HEARD {
            self.slam_hold = samples(SLAM_HOLD_S);
        }
        Some(Shot::Slam(Slam::new(self.takes[Part::Slam as usize], speed_mps, self.mix.slam_mps, mass_kg, hear, self.rng.u32().into())))
    }

    fn latch(&mut self, latch: Latch, hear: Hear) -> Shot {
        if latch == Latch::Secure {
            let in_a_row = self.last_secure.is_some_and(|t| self.now - t < u64::from(samples(COMBO_S)));
            self.combo = if in_a_row { self.combo + 1 } else { 0 };
            self.last_secure = Some(self.now);
        }
        Shot::Latch(LatchShot::new(self.takes[Part::Latch as usize], latch, self.combo, hear, self.rng.u32().into()))
    }

    /// Picks a take for what sounds from now on; a sound already playing keeps its own. False (and
    /// no change) while there is no such take.
    pub fn set_take(&mut self, part: Part, take: Take) -> bool {
        if part.take_name(take).is_none() {
            return false;
        }
        self.takes[part as usize] = take;
        true
    }

    pub fn take(&self, part: Part) -> Take {
        self.takes[part as usize]
    }

    /// Where a sounding one-shot is now, as heard from where the head is now. False once it ended.
    pub fn update_shot(&mut self, id: ShotId, hear: Hear) -> bool {
        self.shots.place(id, hear) || self.coffee.place(id, hear)
    }

    /// Fills interleaved stereo frames, left then right.
    pub fn render(&mut self, out: &mut [f32]) {
        out.chunks_exact_mut(2).for_each(|frame| {
            // A slam: down in 3 ms, a breath, then back.
            self.slam_duck = if self.slam_hold > 0 {
                self.slam_hold -= 1;
                (self.slam_duck - 1.0 / (0.003 * SR)).max(SLAM_DUCK)
            } else {
                (self.slam_duck + (1.0 - SLAM_DUCK) / (SLAM_RETURN_S * SR)).min(1.0)
            };
            self.now += 1;
            let level = self.lasting_gain.next();
            let reactor = self.reactor.next(self.hum_gain.next(), self.whine_gain.next()) + self.dark.next() * self.quiet_gain.next();
            let drones = self.engines.next() * level + reactor + self.junction.next();
            let machines = self.ramp.next() + self.door.next() + self.extinguisher.next() + self.coffee.next();
            let lasting = (self.hull.next() + self.slides.next()) * level + machines + self.fire.next();
            let mut mix: Stereo = (drones + lasting) * self.slam_duck + self.shots.next() + self.alarm.next();
            for (room, send) in self.rooms.iter_mut().zip(mix.send) {
                let (l, r) = room.process(send);
                mix.l += l;
                mix.r += r;
            }
            // Volume after the limiter, so it scales the whole mix linearly.
            let volume = self.volume.next();
            frame[0] = soft_limit(mix.l, 0.7, 0.98) * volume;
            frame[1] = soft_limit(mix.r, 0.7, 0.98) * volume;
        });
    }

    /// Silent until the next `set_state` or `event`. The volume stays: it is the player's setting.
    pub fn reset(&mut self) {
        let volume = self.volume.target;
        let takes = self.takes;
        let mix = self.mix;
        *self = ShipSound::new(self.seed);
        self.takes = takes;
        self.set_mix(mix);
        self.volume.snap(volume);
    }

    pub fn active_voices(&self) -> usize {
        self.engines.active() as usize + self.reactor.active() as usize + self.dark.active() as usize + self.junction.active() as usize + self.hull.active() + self.slides.active() + self.shots.active()
            + [self.ramp.active(), self.door.active(), self.extinguisher.active(), self.fire.active(), self.alarm.active(), self.coffee.active()].iter().filter(|&&a| a).count()
    }
}
