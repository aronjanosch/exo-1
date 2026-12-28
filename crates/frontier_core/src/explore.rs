//! Two crew members looking round, as bots. They follow what they notice and what they like, and
//! know nothing of the matter. They stand in for "is there a way to find this out from here", not
//! for whether finding it out is fun.
use crate::Rng;
use crate::layout::built::EASY_MAX_DEG;
use crate::measure::WALK;
use crate::story::{GULP_EVERY_H, HOUR_S, Sense, Sight, Stage, Tells};
use crate::town::{Spot, Town};
use glam::DVec2;
use std::collections::BTreeMap;

/// A leaning, not a role: anyone may look at anything.
#[derive(Clone, Copy, Debug)]
pub struct Taste {
    pub machines: f64,
    pub people: f64,
    pub views: f64,
}

pub const TINKERER: Taste = Taste { machines: 3.0, people: 1.0, views: 1.0 };
pub const CHATTER: Taste = Taste { machines: 1.0, people: 3.0, views: 1.0 };
pub const STROLLER: Taste = Taste { machines: 1.0, people: 1.0, views: 3.0 };

/// What someone noticed: what it said, when (s after stepping out), what it told.
#[derive(Clone, Debug, Default)]
pub struct Notes {
    pub seen: BTreeMap<&'static str, (f64, Tells, String)>,
    /// Halves of a moment: which gulp of the day, and whether from the dock's end.
    pub beats: Vec<(i64, bool, f64)>,
    /// The way walked, a point a second.
    pub trail: Vec<DVec2>,
}

impl Notes {
    pub fn when(&self, t: Tells) -> Option<f64> {
        self.seen.values().filter(|n| n.1 == t).map(|n| n.0).min_by(f64::total_cmp)
    }
    /// When all of it was clear to this one alone: short, where it goes, and why.
    pub fn solved(&self) -> Option<f64> {
        Some(self.when(Tells::Short)?.max(self.when(Tells::Why)?).max(self.leak()?))
    }

    /// The tap itself, or both halves of the beat, one gulp after the other.
    fn leak(&self) -> Option<f64> {
        let half = |dock| self.beats.iter().filter(|b| b.1 == dock).map(|b| b.2).min_by(f64::total_cmp);
        let both = half(true).zip(half(false)).map(|(a, b)| a.max(b));
        [self.when(Tells::Leak), both].into_iter().flatten().min_by(f64::total_cmp)
    }

    pub fn knows(&self, t: Tells) -> bool {
        self.when(t).is_some()
    }
}

fn liking(taste: &Taste, s: &Sight) -> f64 {
    match (s.sense, s.key) {
        (_, k) if k.starts_with("talk") => taste.people,
        (_, "bucket" | "keeper" | "queue" | "crowd") => taste.people * 1.5,
        (_, "gauge" | "price" | "tap" | "frost" | "sails" | "shutter") => taste.machines,
        (Sense::Hear, _) => 2.0,
        (_, "lump") => 4.0,
        _ => 1.0,
    }
}

/// One person's walk through the port from the pad, `limit` seconds long, starting at `hour`.
pub fn visit(stage: &Stage, town: &Town, hour: f64, limit: f64, taste: &Taste, seed: u64) -> Notes {
    let mut rng = Rng::derive(seed, 0xe_a1);
    let mut notes = Notes::default();
    let mut at = stage.layout.pad.at;
    let mut t = 0.0;
    let mut been: Vec<DVec2> = Vec::new();
    // Every 2 s is often enough: a gulp lasts 8, people move 3 m meanwhile.
    let mut now: (i64, Vec<Sight>) = (-1, Vec::new());
    let mut look = |t: f64, at: DVec2, notes: &mut Notes| -> Vec<Sight> {
        let slot = (t / 2.0) as i64;
        if now.0 != slot {
            now = (slot, stage.sights(town, (hour + t / HOUR_S).rem_euclid(24.0)));
        }
        let got: Vec<Sight> = now.1.iter().filter(|s| stage.notices(at, s)).cloned().collect();
        for s in &got {
            if s.tells == Tells::Beat {
                let beat = (((hour + t / HOUR_S) / GULP_EVERY_H) as i64, s.key == "needle", t);
                if !notes.beats.iter().any(|b| (b.0, b.1) == (beat.0, beat.1)) {
                    notes.beats.push(beat);
                }
            }
            notes.seen.entry(s.key).or_insert_with(|| (t, s.tells, s.text.clone()));
        }
        notes.trail.push(at);
        got
    };
    while t < limit {
        let got = look(t, at, &mut notes);
        // What draws them: things noticed but not yet gone up to, houses in sight, the pipe.
        let mut goals: Vec<(f64, DVec2)> = Vec::new();
        for s in &got {
            goals.push((3.0 * liking(taste, s), s.at));
        }
        for (spot, like) in [(Spot::Dock, taste.machines * 1.5), (Spot::Canteen, taste.people * 1.5), (Spot::Store, taste.people), (Spot::Workshop, taste.machines), (Spot::Plaza, 1.0), (Spot::Catcher, taste.machines + taste.views), (Spot::Lookout, 2.0 * taste.views), (Spot::Shed, 0.7)] {
            let p = stage.spot(spot);
            if stage.built.sees(at, p, 3.0) || at.distance(p) < 12.0 {
                goals.push((like, p));
            }
        }
        // Following something: the pipe from the dock, the one with the bucket.
        if notes.knows(Tells::Short) && at.distance(stage.spot(Spot::Dock)) < 12.0 {
            goals.push((2.5 * taste.machines, stage.tap));
        }
        if got.iter().any(|s| s.key == "bucket") {
            goals.push((3.0 * taste.people, stage.spot(Spot::Shed)));
        }
        // A way leads on, too: some point along one.
        for _ in 0..3 {
            if let Some(p) = rng.pick(&stage.layout.paths).and_then(|w| rng.pick(&w.pts)) {
                goals.push((0.6 + 0.4 * taste.views, *p));
            }
        }
        goals.retain(|g| been.iter().all(|b| b.distance(g.1) > 5.0));
        let sum: f64 = goals.iter().map(|g| g.0 / (12.0 + at.distance(g.1))).sum();
        let mut pick = rng.unit() * sum;
        let Some(goal) = goals.iter().find(|g| { pick -= g.0 / (12.0 + at.distance(g.1)); pick <= 0.0 }).map(|g| g.1) else { break };
        been.push(goal);
        let Some(way) = stage.built.walk_to(at, goal, EASY_MAX_DEG) else { continue };
        let mut left = WALK;
        for w in way.windows(2) {
            left -= w[0].distance(w[1]);
            at = w[1];
            if left <= 0.0 {
                left += WALK;
                t += 1.0;
                look(t, at, &mut notes);
                if t >= limit {
                    return notes;
                }
            }
        }
        // A moment at the thing itself.
        t += 4.0;
    }
    notes
}

/// When the two would have it together if they talk: every piece from whoever has it first, and
/// where the fizz goes also from a needle and a gulp in the same moment at two places.
pub fn solved_together(a: &Notes, b: &Notes) -> Option<f64> {
    let first = |t| [a.when(t), b.when(t)].into_iter().flatten().min_by(f64::total_cmp);
    let beat = a.beats.iter().flat_map(|x| b.beats.iter().filter(move |y| x.0 == y.0 && x.1 != y.1).map(|y| x.2.max(y.2))).min_by(f64::total_cmp);
    let leak = [a.leak(), b.leak(), beat].into_iter().flatten().min_by(f64::total_cmp)?;
    Some(first(Tells::Short)?.max(leak).max(first(Tells::Why)?))
}

/// What acting on a hunch costs once the crew knows the dock is short and one has been at the
/// shed: (as two, one waits at each end for the next gulp; alone, one gulp at one end, then over
/// to the other for the next). Seconds after stepping out, None when they never got that far.
pub fn on_a_hunch(stage: &Stage, hour: f64, a: &Notes, b: &Notes) -> Option<(f64, f64)> {
    let first = |t| [a.when(t), b.when(t)].into_iter().flatten().min_by(f64::total_cmp);
    let start = first(Tells::Short)?.max([first(Tells::Odd), first(Tells::Why)].into_iter().flatten().min_by(f64::total_cmp)?);
    let (dock, shed) = (stage.spot(Spot::Dock), stage.spot(Spot::Shed));
    let way = stage.built.walk_to(dock, shed, EASY_MAX_DEG)?;
    let over = way.windows(2).map(|w| w[0].distance(w[1])).sum::<f64>() / WALK;
    let gulp = |t: f64| (((hour + t / HOUR_S) / GULP_EVERY_H).ceil() * GULP_EVERY_H - hour) * HOUR_S;
    // At worst the wrong end first: everyone has to cross the port once.
    let two = gulp(start + over);
    Some((two, gulp(gulp(start + over) + over)))
}
