//! The frame of a tired freighter under hard manoeuvres: creaks and groans, now and then a plate
//! settling with a tick or a bang.
use super::groan::Groan;
use crate::dsp::{Stereo, Bank, Rng, Smooth, Strike, samples, sane, soft_limit};
use crate::hear::{Carry, Path};

/// Below this the cabin field takes it all.
const QUIET: f32 = 0.15;
const LEVEL: f32 = 0.078;

pub struct Hull {
    rng: Rng,
    path: Path,
    stress: Smooth,
    /// Builds up with stress; at `due` something gives.
    strain: f32,
    due: f32,
    groans: [Option<Groan>; 3],
    plate: Bank<4>,
    strike: Strike,
    /// Samples the plate still rings.
    ringing: u32,
}

impl Hull {
    pub fn new(seed: u64) -> Hull {
        Hull {
            rng: Rng::new(seed),
            path: Path::new(Default::default(), Carry::Deck).with_wet(0.5),
            stress: Smooth::new(0.0, 0.15, 0.4),
            strain: 0.0,
            due: 0.35,
            groans: [None; 3],
            plate: Bank::struck([(100.0, 0.05, 0.0); 4]),
            strike: Strike::default(),
            ringing: 0,
        }
    }

    pub fn set(&mut self, s: &crate::Hull, edges: bool) {
        let stress = sane(s.stress, 0.0, 1.0);
        if edges {
            self.stress.target = stress;
            self.path.set(s.hear);
        } else {
            self.stress.snap(stress);
            self.path = Path::new(s.hear, Carry::Deck).with_wet(0.5);
        }
    }

    pub fn active(&self) -> usize {
        self.groans.iter().flatten().count() + (self.ringing > 0) as usize
    }

    fn give(&mut self, over: f32) {
        if self.rng.range(0.0, 1.0) < 0.3 {
            let f = self.rng.range(0.75, 1.3) * (1.0 - 0.3 * over);
            let tail = 0.04 + 0.12 * over;
            self.plate = Bank::struck([(96.0 * f, tail * 1.5, 0.9), (387.0 * f, tail, 0.5), (1040.0 * f, tail * 0.4, 0.3), (2150.0 * f, 0.015, 0.2)]);
            self.strike = Strike::new(0.0, 0.0012 + 0.003 * over, 0.5 + 1.8 * over);
            self.ringing = samples(1.0);
        } else if let Some(slot) = self.groans.iter_mut().find(|g| g.is_none()) {
            *slot = Some(Groan::new(over, &mut self.rng));
        }
    }

    pub fn next(&mut self) -> Stereo {
        let before = self.stress.y;
        let stress = self.stress.next();
        // 0 at the threshold, 1 at full stress.
        let over = ((stress - QUIET) / (1.0 - QUIET)).max(0.0);
        if over > 0.0 {
            // Rising stress loads the frame faster than steady stress.
            self.strain += (0.22 + 0.65 * over) / crate::dsp::SR + 1.2 * (stress - before).max(0.0);
            if self.strain >= self.due {
                self.strain = 0.0;
                self.due = self.rng.range(0.55, 1.35);
                self.give(over);
            }
        } else {
            self.strain = 0.0;
            self.due = 0.35;
        }
        if self.active() == 0 {
            return Stereo::default();
        }
        let mut x = 0.0;
        for slot in &mut self.groans {
            match slot.as_mut().map(|g| g.next(&mut self.rng)) {
                Some(Some(y)) => x += y,
                Some(None) => *slot = None,
                None => {}
            }
        }
        if self.ringing > 0 {
            self.ringing -= 1;
            let hit = self.strike.next(&mut self.rng);
            x += self.plate.process(hit) * (self.ringing as f32 / samples(0.1) as f32).min(1.0);
        }
        self.path.process(soft_limit(LEVEL * x, 0.2, 0.4))
    }
}
