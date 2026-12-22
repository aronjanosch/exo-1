//! A fixed number of one-shots. When it is full, the quietest one makes room.
use super::{impact::Impact, latch::LatchShot};

pub const SHOTS: usize = 16;

// Unboxed on purpose: adding a shot must not allocate.
#[allow(clippy::large_enum_variant)]
pub enum Shot {
    Impact(Impact),
    Latch(LatchShot),
}

impl Shot {
    /// The next sample, or `None` once it has rung out.
    fn next(&mut self) -> Option<f32> {
        match self {
            Shot::Impact(v) => v.next(),
            Shot::Latch(v) => v.next(),
        }
    }

    /// Roughly how loud the rest of it is.
    fn level(&self) -> f32 {
        match self {
            Shot::Impact(v) => v.level(),
            Shot::Latch(v) => v.level(),
        }
    }
}

pub struct Pool([Option<Shot>; SHOTS]);

impl Pool {
    pub fn new() -> Pool {
        Pool(std::array::from_fn(|_| None))
    }

    pub fn add(&mut self, shot: Shot) {
        let level = |s: &Option<Shot>| s.as_ref().map_or(-1.0, Shot::level);
        if let Some(slot) = self.0.iter_mut().min_by(|a, b| level(a).total_cmp(&level(b))) {
            *slot = Some(shot);
        }
    }

    pub fn next(&mut self) -> f32 {
        let mut sum = 0.0;
        for slot in &mut self.0 {
            match slot.as_mut().map(Shot::next) {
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
