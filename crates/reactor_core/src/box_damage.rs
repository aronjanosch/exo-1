//! The junction box in the hold as cargo treats it (#395): a hard hit damages it, load heats a
//! damaged box, a hot box burns. No dice: the same hit does the same damage, and nothing happens
//! without a hit.
use serde::{Deserialize, Serialize};

#[derive(Copy, Clone, Debug, PartialEq, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct BoxTuning {
    /// A hit below this does nothing (J), and the energy that takes the most one hit can.
    pub hit_from_j: f64,
    pub hit_full_j: f64,
    /// A landing that sinks faster than this (m/s) shakes the box like a hit, at `jolt_full_mps` like
    /// the hardest one. The ship brakes itself to about 1 m/s: only a real drop does this.
    pub jolt_from_mps: f64,
    pub jolt_full_mps: f64,
    /// Condition one hit takes at least and at most (of 1).
    pub hit_least: f64,
    pub hit_most: f64,
    /// Seconds without a new hit counting: a case that bounces is one hit.
    pub hit_again_s: f64,
    /// Share of the engines' power a box at condition 0 still passes.
    pub pass_least: f64,
    /// Seconds from the damage to the fire at full load, for a box at `hit_most` damage.
    pub heat_full_s: f64,
    /// Seconds a hot box without load takes to cool.
    pub cool_s: f64,
    /// Up to this load the box cools, above it a damaged box heats in proportion to the load.
    pub ease_load: f64,
    /// Its heat when the flames at it go out; below the 0.5 of `Smoking`, so it warns once more.
    pub doused_heat: f64,
    /// Seconds from there to the next fire at full load.
    pub again_s: f64,
    /// Seconds between two bursts of sparks of a damaged, cool box: at random from .. to.
    pub spark_from_s: f64,
    pub spark_to_s: f64,
    /// For this long after a blow it sparks often: seconds between two bursts from .. to.
    pub fresh_s: f64,
    pub fresh_from_s: f64,
    pub fresh_to_s: f64,
}

impl BoxTuning {
    pub fn from_json(text: &str) -> Result<BoxTuning, String> {
        let t: BoxTuning = content_core::parse_strict("junction_box.json", text)?;
        let rises = |from: f64, to: f64| from > 0.0 && to > from && to.is_finite();
        if !rises(t.hit_from_j, t.hit_full_j) || !rises(t.jolt_from_mps, t.jolt_full_mps) {
            return Err("junction_box.json: hit_from_j below hit_full_j and jolt_from_mps below jolt_full_mps, all above 0".into());
        }
        if !(t.hit_least > 0.0 && t.hit_least <= t.hit_most && t.hit_most <= 1.0 && (0.0..=1.0).contains(&t.pass_least)) {
            return Err("junction_box.json: 0 < hit_least <= hit_most <= 1, pass_least 0..1".into());
        }
        if ![t.hit_again_s, t.heat_full_s, t.cool_s, t.again_s].into_iter().all(|v| v.is_finite() && v > 0.0) {
            return Err("junction_box.json: hit_again_s, heat_full_s, cool_s and again_s must be positive".into());
        }
        let span = |from: f64, to: f64| from > 0.0 && from <= to && to.is_finite();
        if !span(t.spark_from_s, t.spark_to_s) || !span(t.fresh_from_s, t.fresh_to_s) || !(t.fresh_s >= 0.0 && t.fresh_s.is_finite()) {
            return Err("junction_box.json: 0 < spark_from_s <= spark_to_s, the same for fresh_from_s and fresh_to_s, fresh_s 0 or more".into());
        }
        if !((0.0..1.0).contains(&t.ease_load) && (0.0..0.5).contains(&t.doused_heat)) {
            return Err("junction_box.json: ease_load 0..1, doused_heat 0 to below 0.5".into());
        }
        Ok(t)
    }
}

/// What shook the box, as the host saw it. The caller passes on only what met the box or its foot,
/// and no case that somebody holds.
#[derive(Copy, Clone, Debug, PartialEq)]
pub enum Blow {
    /// A loose case: `mass` kg, `speed` m/s into the box just before the contact.
    Case { mass: f64, speed: f64 },
    /// The ship touched down sinking at `sink` m/s.
    Landing { sink: f64 },
}

#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub enum BoxEvent {
    Damaged,
    /// The heat passed half: smoke and a glowing cover, the last warning.
    Smoking,
    /// It burns now; said once, until the flames at it are out or the box is cool again.
    Ignite,
}

#[derive(Copy, Clone, Debug, PartialEq)]
pub struct JunctionDamage {
    /// 1 whole .. 0.
    condition: f64,
    /// 0 cool .. 1 burning.
    heat: f64,
    since_hit: f64,
    lit: bool,
    burnt: bool,
    /// Flames stand at it now.
    flames: bool,
    /// It burned and is not whole since: it catches fire again sooner, but never under a low load.
    singed: bool,
}

impl Default for JunctionDamage {
    fn default() -> Self {
        JunctionDamage { condition: 1.0, heat: 0.0, since_hit: f64::INFINITY, lit: false, burnt: false, flames: false, singed: false }
    }
}

impl JunctionDamage {
    pub fn condition(&self) -> f64 {
        self.condition
    }

    pub fn heat(&self) -> f64 {
        self.heat
    }

    /// It has burned once: the soot stays, a wrench does not wash it off.
    pub fn burnt(&self) -> bool {
        self.burnt
    }

    /// Share of the engines' power that gets through.
    pub fn passes(&self, t: &BoxTuning) -> f64 {
        t.pass_least + (1.0 - t.pass_least) * self.condition
    }

    /// The same blow always does the same damage; a light one, or a bounce of the last one, none.
    pub fn take(&mut self, blow: Blow, t: &BoxTuning) -> Option<BoxEvent> {
        let (force, from, full) = match blow {
            Blow::Case { mass, speed } => (0.5 * mass * speed * speed, t.hit_from_j, t.hit_full_j),
            Blow::Landing { sink } => (sink, t.jolt_from_mps, t.jolt_full_mps),
        };
        if !force.is_finite() || force < from || self.since_hit < t.hit_again_s {
            return None;
        }
        self.damage((force - from) / (full - from).max(1e-9), t)
    }

    /// `k`: 0 the lightest hit that counts .. 1 the hardest.
    fn damage(&mut self, k: f64, t: &BoxTuning) -> Option<BoxEvent> {
        let k = k.clamp(0.0, 1.0);
        self.condition = (self.condition - (t.hit_least + (t.hit_most - t.hit_least) * k)).max(0.0);
        self.since_hit = 0.0;
        Some(BoxEvent::Damaged)
    }

    /// The wrench: `share` of a whole repair.
    pub fn repair(&mut self, share: f64) {
        if share.is_finite() {
            self.condition = (self.condition + share.max(0.0)).min(1.0);
        }
    }

    /// Flames at the box took `share` of its condition.
    pub fn burn(&mut self, share: f64) {
        if share.is_finite() {
            self.condition = (self.condition - share.max(0.0)).max(0.0);
        }
    }

    /// Whether flames stand at the box now, told every step: they keep it hot, and what they leave
    /// behind is hot enough to start again.
    pub fn flames(&mut self, on: bool, t: &BoxTuning) {
        if on {
            (self.heat, self.lit, self.burnt, self.singed) = (1.0, true, true, true);
        } else if self.flames {
            (self.heat, self.lit) = (t.doused_heat, false);
        }
        self.flames = on;
    }

    /// `load`: what the engines draw through the box, 0..1 (0 with its switch off).
    pub fn step(&mut self, dt: f64, load: f64, t: &BoxTuning) -> Option<BoxEvent> {
        if !dt.is_finite() || dt <= 0.0 {
            return None;
        }
        self.since_hit += dt;
        let load = if load.is_finite() { load.clamp(0.0, 1.0) } else { 0.0 };
        if self.flames {
            return None;
        }
        if self.condition >= 1.0 {
            self.singed = false;
        }
        let was = self.heat;
        let full = if self.singed { (1.0 - t.doused_heat) / t.again_s } else { (1.0 - self.condition) / t.hit_most / t.heat_full_s };
        let heats = load > t.ease_load && self.condition < 1.0;
        let (gain, cool) = if heats { (load * full, 0.0) } else { (0.0, 1.0 / t.cool_s) };
        self.heat = (self.heat + (gain - cool) * dt).clamp(0.0, 1.0);
        if self.heat <= 0.0 {
            self.lit = false;
        }
        if self.heat >= 1.0 && !self.lit {
            self.lit = true;
            self.burnt = true;
            return Some(BoxEvent::Ignite);
        }
        (was < 0.5 && self.heat >= 0.5).then_some(BoxEvent::Smoking)
    }
}

/// The sparks of a damaged box while it is cool: often right after a blow, then one short burst now
/// and then, so that nobody forgets it in quiet flight. It changes nothing about the box; a hot one shows enough by itself.
#[derive(Copy, Clone, Debug, Default, PartialEq)]
pub struct Reminder {
    wait_s: Option<f64>,
}

impl Reminder {
    /// One tick; `roll` 0..1 picks the next interval. True: a burst now.
    pub fn step(&mut self, dt: f64, b: &JunctionDamage, roll: f64, t: &BoxTuning) -> bool {
        if b.condition >= 1.0 || b.heat >= 0.5 {
            self.wait_s = None;
            return false;
        }
        let fresh = b.since_hit < t.fresh_s;
        let (from, to) = if fresh { (t.fresh_from_s, t.fresh_to_s) } else { (t.spark_from_s, t.spark_to_s) };
        let next = from + (to - from) * roll.clamp(0.0, 1.0);
        let wait = self.wait_s.unwrap_or(next);
        // A new blow does not wait for the long interval to run out.
        let left = if fresh { wait.min(to) } else { wait } - dt.max(0.0);
        let now = left <= 0.0;
        self.wait_s = Some(if now { next } else { left });
        now
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const T: BoxTuning = BoxTuning { hit_from_j: 150.0, hit_full_j: 650.0, jolt_from_mps: 9.0, jolt_full_mps: 14.0, hit_least: 0.35, hit_most: 0.6, hit_again_s: 1.0, pass_least: 0.35, heat_full_s: 25.0, cool_s: 60.0, ease_load: 0.35, doused_heat: 0.4, again_s: 10.0, spark_from_s: 20.0, spark_to_s: 40.0, fresh_s: 10.0, fresh_from_s: 1.0, fresh_to_s: 2.0 };

    /// Seconds to `want` at a steady load, at most `limit`.
    fn time_to(b: &mut JunctionDamage, want: BoxEvent, load: f64, limit: f64) -> Option<f64> {
        let mut s = 0.0;
        while s < limit {
            s += 1.0 / 60.0;
            if b.step(1.0 / 60.0, load, &T) == Some(want) {
                return Some(s);
            }
        }
        None
    }

    /// The delivery's cases (kg); in flight they meet the walls at 2.9 to 5.6 m/s.
    const INSTRUMENT: f64 = 15.0;
    const BOLTS: f64 = 60.0;

    #[test]
    fn nothing_happens_without_a_cause() {
        let mut b = JunctionDamage::default();
        assert_eq!(time_to(&mut b, BoxEvent::Ignite, 1.0, 3600.0), None);
        for v in [0.5, 1.5, 2.2] {
            assert_eq!((b.take(Blow::Case { mass: BOLTS, speed: v }, &T), b.take(Blow::Case { mass: INSTRUMENT, speed: 2.0 * v }, &T)), (None, None), "a light bump");
        }
        assert_eq!(b.take(Blow::Landing { sink: 1.1 }, &T), None, "an ordinary hard landing");
        assert_eq!((b.condition(), b.heat(), b.passes(&T)), (1.0, 0.0, 1.0));
    }

    #[test]
    fn the_same_hit_does_the_same_damage_and_a_bounce_is_one_hit() {
        let (mut a, mut b) = (JunctionDamage::default(), JunctionDamage::default());
        assert_eq!(a.take(Blow::Case { mass: BOLTS, speed: 5.0 }, &T), Some(BoxEvent::Damaged));
        assert_eq!(b.take(Blow::Case { mass: BOLTS, speed: 5.0 }, &T), Some(BoxEvent::Damaged));
        assert_eq!(b.take(Blow::Case { mass: BOLTS, speed: 5.0 }, &T), None);
        assert_eq!(a, b);
        assert!(a.passes(&T) > 0.35 && a.passes(&T) < 0.9);
    }

    #[test]
    fn one_hard_hit_burns_after_20_to_40_s_at_full_load_and_gentle_flying_buys_time() {
        let hurt = |hit: &dyn Fn(&mut JunctionDamage) -> Option<BoxEvent>| {
            let mut b = JunctionDamage::default();
            assert_eq!(hit(&mut b), Some(BoxEvent::Damaged));
            b
        };
        let hits: [(&str, &dyn Fn(&mut JunctionDamage) -> Option<BoxEvent>); 5] = [
            ("bolts at 2.9 m/s", &|b| b.take(Blow::Case { mass: BOLTS, speed: 2.9 }, &T)),
            ("bolts at 4.5 m/s", &|b| b.take(Blow::Case { mass: BOLTS, speed: 4.5 }, &T)),
            ("bolts at 5.6 m/s", &|b| b.take(Blow::Case { mass: BOLTS, speed: 5.6 }, &T)),
            ("instrument at 5.6 m/s", &|b| b.take(Blow::Case { mass: INSTRUMENT, speed: 5.6 }, &T)),
            ("a drop at 12.7 m/s", &|b| b.take(Blow::Landing { sink: 12.7 }, &T)),
        ];
        for (what, hit) in hits {
            let s = time_to(&mut hurt(hit), BoxEvent::Ignite, 1.0, 120.0).unwrap();
            println!("{what}: fire after {s:.0} s at full load");
            assert!((20.0..=42.0).contains(&s), "{what}: {s:.0} s");
            let half = time_to(&mut hurt(hit), BoxEvent::Ignite, 0.5, 120.0).unwrap();
            assert!((half - 2.0 * s).abs() < 0.1, "{what}: half the load takes twice as long, {half:.0} s");
            // Hovering, cruising and the engine switch stay at or below 0.30.
            assert_eq!(time_to(&mut hurt(hit), BoxEvent::Ignite, 0.35, 3600.0), None, "{what}: gentle flying never burns");
        }
    }

    #[test]
    fn broken_tuning_is_refused() {
        const GOOD: &str = r#"{"_comment": "", "hit_from_j": 150.0, "hit_full_j": 650.0, "jolt_from_mps": 9.0, "jolt_full_mps": 14.0,
            "hit_least": 0.35, "hit_most": 0.6, "hit_again_s": 1.0, "pass_least": 0.35, "heat_full_s": 25.0, "cool_s": 60.0, "ease_load": 0.35, "doused_heat": 0.4, "again_s": 10.0, "spark_from_s": 20.0, "spark_to_s": 40.0, "fresh_s": 10.0, "fresh_from_s": 1.0, "fresh_to_s": 2.0}"#;
        assert_eq!(BoxTuning::from_json(GOOD), Ok(T));
        for (good, bad) in [
            ("\"hit_most\": 0.6", "\"hit_most\": 0.0"),
            ("\"heat_full_s\": 25.0", "\"heat_full_s\": 0.0"),
            ("\"cool_s\": 60.0", "\"cool_s\": -1.0"),
            ("\"hit_full_j\": 650.0", "\"hit_full_j\": 100.0"),
            ("\"pass_least\": 0.35", "\"pass_least\": 1.5"),
            ("\"doused_heat\": 0.4", "\"doused_heat\": 0.6"),
            ("\"ease_load\": 0.35", "\"ease_load\": 1.0"),
            ("\"spark_to_s\": 40.0", "\"spark_to_s\": 10.0"),
            ("\"fresh_from_s\": 1.0", "\"fresh_from_s\": 0.0"),
        ] {
            assert!(GOOD.contains(good) && BoxTuning::from_json(&GOOD.replace(good, bad)).is_err(), "{bad}");
        }
    }

    #[test]
    fn only_a_damaged_cool_box_reminds_the_crew() {
        let bursts = |b: &JunctionDamage, roll: f64| {
            let mut r = Reminder::default();
            (0..60 * 600).filter(|_| r.step(1.0 / 60.0, b, roll, &T)).count()
        };
        // After a blow, second by second: often for 10 s, then the long interval.
        let mut fresh = JunctionDamage::default();
        let mut r = Reminder::default();
        for blow in 0..2 {
            fresh.take(Blow::Case { mass: BOLTS, speed: 2.9 }, &T);
            let at: Vec<f64> = (1..=60 * 45).map(|i| i as f64 / 60.0).filter(|_| { fresh.step(1.0 / 60.0, 0.0, &T); r.step(1.0 / 60.0, &fresh, 0.5, &T) }).collect();
            let often = at.iter().filter(|s| **s < 12.0).count();
            assert!((6..=8).contains(&often) && at.len() == often + 1, "blow {blow}: {at:?}");
            assert!(at[0] < 2.1 && at[often] - at[often - 1] > 20.0, "blow {blow}: {at:?}");
        }
        let mut b = JunctionDamage::default();
        assert_eq!(bursts(&b, 0.0), 0);
        b.take(Blow::Case { mass: BOLTS, speed: 5.6 }, &T);
        for _ in 0..60 * 11 {
            b.step(1.0 / 60.0, 0.0, &T);
        }
        assert!((29..=30).contains(&bursts(&b, 0.0)) && (14..=15).contains(&bursts(&b, 1.0)), "{} {}", bursts(&b, 0.0), bursts(&b, 1.0));
        time_to(&mut b, BoxEvent::Smoking, 1.0, 60.0).unwrap();
        assert_eq!(bursts(&b, 0.0), 0, "a hot box shows it by itself");
        b.repair(1.0);
        assert_eq!(bursts(&b, 0.0), 0);
    }

    /// Burned for a while, then put out.
    fn doused() -> JunctionDamage {
        let mut b = JunctionDamage::default();
        b.take(Blow::Case { mass: BOLTS, speed: 5.6 }, &T);
        time_to(&mut b, BoxEvent::Ignite, 1.0, 60.0).unwrap();
        for _ in 0..600 {
            b.flames(true, &T);
            assert_eq!(b.step(1.0 / 60.0, 0.0, &T), None);
            assert_eq!(b.heat(), 1.0, "no load, and still hot in the flames");
        }
        b.flames(false, &T);
        b
    }

    #[test]
    fn a_doused_box_smokes_and_burns_again_under_high_load_but_never_when_the_pilot_eases_off() {
        let mut b = doused();
        let warned = time_to(&mut b, BoxEvent::Smoking, 1.0, 60.0).unwrap();
        let burns = time_to(&mut b, BoxEvent::Ignite, 1.0, 60.0).unwrap();
        println!("smokes after {warned:.1} s, burns {burns:.1} s later");
        assert!((9.0..11.0).contains(&(warned + burns)) && burns > 5.0, "{warned} {burns}");
        // Hovering and cruising ask for 0.29 of the thrust, whatever the box lets through.
        for load in [0.0, 0.29, 0.35] {
            let mut b = doused();
            assert_eq!(time_to(&mut b, BoxEvent::Ignite, load, 3600.0), None, "load {load}");
            assert_eq!(b.heat(), 0.0);
        }
        // Easing off in the middle of the warning is in time.
        let mut b = doused();
        time_to(&mut b, BoxEvent::Smoking, 1.0, 60.0).unwrap();
        assert_eq!(time_to(&mut b, BoxEvent::Ignite, 0.29, 600.0), None);
        // A whole box is a whole box, soot or not.
        let mut b = doused();
        b.repair(1.0);
        assert_eq!(time_to(&mut b, BoxEvent::Ignite, 1.0, 600.0), None);
        b.take(Blow::Case { mass: BOLTS, speed: 5.6 }, &T);
        assert!(time_to(&mut b, BoxEvent::Ignite, 1.0, 60.0).unwrap() >= 20.0, "a new hit starts from the beginning");
    }

    #[test]
    fn the_soot_outlasts_the_repair() {
        let mut b = JunctionDamage::default();
        b.take(Blow::Case { mass: BOLTS, speed: 5.6 }, &T);
        assert!(!b.burnt());
        time_to(&mut b, BoxEvent::Ignite, 1.0, 60.0).unwrap();
        b.repair(1.0);
        assert_eq!(time_to(&mut b, BoxEvent::Ignite, 1.0, 600.0), None);
        assert!(b.burnt() && b.heat() == 0.0 && b.condition() == 1.0);
        b.burn(0.4);
        b.burn(f64::NAN);
        assert!((b.condition() - 0.6).abs() < 1e-9);
        b.burn(5.0);
        assert_eq!((b.condition(), b.passes(&T)), (0.0, T.pass_least), "enough to land on");
    }

    #[test]
    fn switching_off_cools_it_and_a_repair_ends_it() {
        let mut b = JunctionDamage::default();
        b.take(Blow::Case { mass: BOLTS, speed: 5.6 }, &T);
        time_to(&mut b, BoxEvent::Smoking, 1.0, 60.0).unwrap();
        assert_eq!(time_to(&mut b, BoxEvent::Ignite, 0.0, 60.0), None);
        assert_eq!(b.heat(), 0.0);
        b.repair(1.0);
        assert_eq!(time_to(&mut b, BoxEvent::Ignite, 1.0, 600.0), None);
        assert_eq!(b.passes(&T), 1.0);
    }
}
