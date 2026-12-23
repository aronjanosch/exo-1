//! A fixed number of one-shots. When it is full, the quietest one makes room.
use crate::{Hear, ShotId, Slide};
use crate::dsp::Stereo;
use super::{break_loose::BreakLoose, impact::Impact, landing::Landing, latch::LatchShot, reactor_start::ReactorStart, scram::Scram, set_down::SetDown, catch::Catch, slam::Slam, sparks::Sparks, thump::Thump, lamp::Lamp, click::ClickShot};

pub const SHOTS: usize = 16;

// Unboxed on purpose: adding a shot must not allocate.
#[allow(clippy::large_enum_variant)]
pub enum Shot {
    BreakLoose(BreakLoose),
    Impact(Impact),
    Slam(Slam),
    SetDown(SetDown),
    Catch(Catch),
    Latch(LatchShot),
    Landing(Landing),
    ReactorStart(ReactorStart),
    Scram(Scram),
    Sparks(Sparks),
    Thump(Thump),
    Lamp(Lamp),
    Click(ClickShot),
}

impl Shot {
    /// The next sample, or `None` once it has rung out.
    fn next(&mut self) -> Option<Stereo> {
        match self {
            Shot::BreakLoose(v) => v.next(),
            Shot::Impact(v) => v.next(),
            Shot::Slam(v) => v.next(),
            Shot::SetDown(v) => v.next(),
            Shot::Catch(v) => v.next(),
            Shot::Latch(v) => v.next(),
            Shot::Landing(v) => v.next(),
            Shot::ReactorStart(v) => v.next(),
            Shot::Scram(v) => v.next(),
            Shot::Sparks(v) => v.next(),
            Shot::Thump(v) => v.next(),
            Shot::Lamp(v) => v.next(),
            Shot::Click(v) => v.next(),
        }
    }

    fn place(&mut self, hear: Hear) {
        match self {
            Shot::BreakLoose(v) => v.place(hear),
            Shot::Impact(v) => v.place(hear),
            Shot::Slam(v) => v.place(hear),
            Shot::SetDown(v) => v.place(hear),
            Shot::Catch(v) => v.place(hear),
            Shot::Latch(v) => v.place(hear),
            Shot::Landing(v) => v.place(hear),
            Shot::ReactorStart(v) => v.place(hear),
            Shot::Scram(v) => v.place(hear),
            Shot::Sparks(v) => v.place(hear),
            Shot::Thump(v) => v.place(hear),
            Shot::Lamp(v) => v.place(hear),
            Shot::Click(v) => v.place(hear),
        }
    }

    /// Roughly how loud the rest of it is.
    fn level(&self) -> f32 {
        match self {
            Shot::BreakLoose(v) => v.level(),
            Shot::Impact(v) => v.level(),
            Shot::Slam(v) => v.level(),
            Shot::SetDown(v) => v.level(),
            Shot::Catch(v) => v.level(),
            Shot::Latch(v) => v.level(),
            Shot::Landing(v) => v.level(),
            Shot::ReactorStart(v) => v.level(),
            Shot::Scram(v) => v.level(),
            Shot::Sparks(v) => v.level(),
            Shot::Thump(v) => v.level(),
            Shot::Lamp(v) => v.level(),
            Shot::Click(v) => v.level(),
        }
    }
}

/// Each shot with the level it was started at.
pub struct Pool([Option<(ShotId, Shot, f32)>; SHOTS]);

impl Pool {
    pub fn new() -> Pool {
        Pool(std::array::from_fn(|_| None))
    }

    pub fn add(&mut self, id: ShotId, shot: Shot) -> ShotId {
        self.add_at(id, shot, 1.0)
    }

    pub fn add_at(&mut self, id: ShotId, shot: Shot, gain: f32) -> ShotId {
        let level = |s: &Option<(ShotId, Shot, f32)>| s.as_ref().map_or(-1.0, |s| s.1.level() * s.2);
        if let Some(slot) = self.0.iter_mut().min_by(|a, b| level(a).total_cmp(&level(b))) {
            *slot = Some((id, shot, gain));
        }
        id
    }

    /// Moves a shot that is still sounding.
    pub fn place(&mut self, id: ShotId, hear: Hear) -> bool {
        let found = self.0.iter_mut().flatten().find(|s| s.0 == id);
        found.map(|s| s.1.place(hear)).is_some()
    }

    /// Knocks go where their case goes.
    pub fn follow(&mut self, slides: &[Slide]) {
        for (_, shot, _) in self.0.iter_mut().flatten() {
            if let Shot::BreakLoose(v) = shot
                && let Some(s) = slides.iter().find(|s| s.case == v.case)
            {
                v.place(s.hear);
            }
        }
    }

    /// A SCRAM takes a start-up down with it.
    pub fn cut_starts(&mut self) {
        for (_, shot, _) in self.0.iter_mut().flatten() {
            if let Shot::ReactorStart(v) = shot {
                v.cut();
            }
        }
    }

    pub fn next(&mut self) -> Stereo {
        let mut sum = Stereo::default();
        for slot in &mut self.0 {
            match slot.as_mut().map(|s| s.1.next().map(|x| x * s.2)) {
                Some(Some(x)) => sum += x,
                Some(None) => *slot = None,
                None => {}
            }
        }
        sum
    }

    pub fn active(&self) -> usize {
        self.0.iter().flatten().count()
    }
}
