//! The fire in the flying ship's hold (#395): it starts at the junction box, spreads over a patch of
//! deck round it and nowhere else, fills the hold with smoke and burns the box. The patch leaves the
//! extinguisher and the way to the stair free, however long nobody comes.
//! Ship space: x to starboard, y up, z aft; the grid's floor is x and z.
use crate::grid::{BurningCell, Grid, GridEvent, GridTuning};
use crate::{cone_landing, Deck, FireTuning, RoomId, Target, TargetKind};
use gameplay_core::rng::Rng;
use glam::{DVec2, DVec3};
use serde::{Deserialize, Serialize};

const HOLD: RoomId = RoomId(0);
const REST: RoomId = RoomId(1);
/// The flames' middle above the deck (m), for the spray's aim.
const FLAME_LIFT: f64 = 0.3;
/// Beyond the patch the flames still burn this far (m).
const EDGE_M: f64 = 0.4;

/// `content/tuning/hold_fire.json`.
#[derive(Copy, Clone, Debug, PartialEq, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct HoldTuning {
    pub grid: GridTuning,
    /// Seconds until the fire takes one more square: a steady pace a crew can learn. Only which
    /// square is chance, so the grid's own dice (`spread_chance`) stay off.
    pub spread_every_s: f64,
    /// Air (m³) in the hold and in the rest of the ship, and the opening at the stair (m²).
    pub hold_m3: f64,
    pub ship_m3: f64,
    pub stair_m2: f64,
    /// Seconds one fully burning cell takes to fill the hold with smoke.
    pub smoke_fill_s: f64,
    /// Seconds smoke takes to thin out (to a third) with the ramp shut, and with it open.
    pub smoke_clear_s: f64,
    pub smoke_ramp_s: f64,
    /// Seconds a full flame at the box takes from whole to nothing.
    pub box_burn_s: f64,
    /// How thick the full smoke is to look through, per metre: 1 / this is where a third is left.
    pub smoke_density: f64,
    pub spray_reach: f64,
    pub spray_half_angle_deg: f64,
}

impl HoldTuning {
    pub fn from_json(text: &str) -> Result<HoldTuning, String> {
        let t: HoldTuning = content_core::parse_strict("hold_fire.json", text)?;
        let g = &t.grid;
        let above = [t.hold_m3, t.ship_m3, t.smoke_fill_s, t.smoke_clear_s, t.smoke_ramp_s, t.box_burn_s, t.spray_reach, t.spray_half_angle_deg, g.cell_m, g.spread_interval_s, t.spread_every_s];
        if !above.into_iter().all(|v| v.is_finite() && v > 0.0) {
            return Err("hold_fire.json: volumes, times, cell and spray must be above 0".into());
        }
        let least = [t.stair_m2, t.smoke_density, g.growth, g.oxygen_use, g.stall, g.extinguish, g.spray_radius, g.burn_person];
        if !least.into_iter().all(|v| v.is_finite() && v >= 0.0) || g.grow_full <= g.stall {
            return Err("hold_fire.json: rates must be at least 0, grow_full above stall".into());
        }
        if !(g.spread_chance == 0.0 && g.start_intensity > g.out_below && g.start_intensity <= 1.0) {
            return Err("hold_fire.json: spread_chance must be 0 (spread_every_s sets the pace), start_intensity above out_below and at most 1".into());
        }
        Ok(t)
    }
}

/// Where things are in the hold; the caller reads it from the hull's anchors.
#[derive(Copy, Clone, Debug, PartialEq)]
pub struct HoldPlan {
    /// The patch of deck that can burn: its corner with the smallest x and z, and its size.
    pub min: DVec2,
    pub size: DVec2,
    /// The junction box on the deck, and the deck's height.
    pub junction: DVec2,
    pub deck_y: f64,
}

/// What one step did to the crew and the box.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Burned {
    /// (person, health per second).
    pub people: Vec<(u64, f64)>,
    /// Share of the box's condition burnt off in this step.
    pub junction: f64,
    /// The last flame went out in this step.
    pub out: bool,
}

#[derive(Clone, Debug)]
pub struct HoldFire {
    t: HoldTuning,
    plan: HoldPlan,
    air: Deck,
    grid: Grid,
    smoke: f64,
    rng: Rng,
    spread_in: f64,
}

impl HoldFire {
    pub fn new(t: HoldTuning, plan: HoldPlan, seed: u64) -> HoldFire {
        let mut air = Deck::new(FireTuning::default(), seed);
        let (hold, rest) = (air.add_room(t.hold_m3), air.add_room(t.ship_m3));
        debug_assert_eq!((hold, rest), (HOLD, REST));
        air.add_gap(HOLD, REST, DVec3::ZERO, t.stair_m2, 1.0);
        let mut grid = Grid::new(t.grid, seed);
        grid.add_room(HOLD, plan.min, plan.size);
        HoldFire { t, plan, air, grid, smoke: 0.0, rng: Rng::new(seed), spread_in: t.spread_every_s }
    }

    /// New values while it burns; the squares and the air's volume keep their size.
    pub fn set_tuning(&mut self, t: HoldTuning) {
        self.grid.set_tuning(t.grid);
        self.t = HoldTuning { grid: *self.grid.tuning(), ..t };
    }

    /// The middle of a square on the deck, x and z.
    pub fn centre(&self, index: usize) -> Option<DVec2> {
        self.grid.centre(HOLD, index)
    }

    /// The junction box burns: flames at its foot.
    pub fn ignite(&mut self) {
        if !self.burning() {
            self.spread_in = self.t.spread_every_s;
        }
        self.grid.ignite(HOLD, self.plan.junction.extend(0.0), self.t.grid.start_intensity);
    }

    /// One more square beside a flame that is tall enough, when its time has come.
    fn spread(&mut self, dt: f64) {
        self.spread_in -= dt;
        if self.spread_in > 0.0 {
            return;
        }
        let g = self.t.grid;
        let near: Vec<DVec2> = self.grid.burning().filter(|c| c.intensity >= g.spread_min).map(|c| c.centre).collect();
        let (cols, rows) = self.grid.dims(HOLD).unwrap_or((0, 0));
        let free: Vec<DVec2> = (0..cols * rows)
            .filter(|&i| self.grid.intensity(HOLD, i) == 0.0)
            .filter_map(|i| self.grid.centre(HOLD, i))
            .filter(|p| near.iter().any(|n| n.distance(*p) < g.cell_m * 1.1))
            .collect();
        // Nothing tall enough yet: it takes the square as soon as something is.
        if free.is_empty() {
            self.spread_in = 0.0;
            return;
        }
        self.spread_in = self.t.spread_every_s;
        let pick = self.rng.below(free.len());
        self.grid.ignite(HOLD, free[pick].extend(0.0), g.spread_intensity);
    }

    pub fn burning(&self) -> bool {
        self.grid.burning().next().is_some()
    }

    pub fn cells(&self) -> impl Iterator<Item = BurningCell> + '_ {
        self.grid.burning()
    }

    /// Flames stand at the junction box itself.
    pub fn at_box(&self) -> bool {
        self.box_flame() > 0.0
    }

    fn box_flame(&self) -> f64 {
        self.grid.cell_at(HOLD, self.plan.junction.extend(0.0)).map_or(0.0, |i| self.grid.intensity(HOLD, i))
    }

    /// All flames together: 1 is one cell at full height.
    pub fn total(&self) -> f64 {
        self.grid.total(HOLD)
    }

    /// 0 clear .. 1 the hold is full.
    pub fn smoke(&self) -> f64 {
        self.smoke
    }

    pub fn oxygen(&self) -> f64 {
        self.air.room(HOLD).oxygen_fraction()
    }

    /// The extinguisher in use for `dt`, in ship space; whether it hit flames.
    pub fn spray(&mut self, eye: DVec3, dir: DVec3, dt: f64) -> bool {
        let dir = dir.normalize_or_zero();
        if dir == DVec3::ZERO || !eye.is_finite() || !dt.is_finite() || dt <= 0.0 {
            return false;
        }
        let (r, y) = (self.t.grid.cell_m * 0.5, self.plan.deck_y + FLAME_LIFT);
        let half = self.t.spray_half_angle_deg.to_radians();
        let near = self.grid.burning().filter_map(|c| cone_landing(eye, dir, DVec3::new(c.centre.x, y, c.centre.y), r, self.t.spray_reach, half)).fold(f64::INFINITY, f64::min);
        if near.is_infinite() {
            return false;
        }
        let at = eye + dir * near;
        self.grid.spray(DVec3::new(at.x, at.z, 0.0), dt) > 0
    }

    /// `ramp`: 0 shut .. 1 open. `people`: who stands on the lower deck, feet in x and z.
    pub fn step(&mut self, dt: f64, ramp: f64, people: &[(u64, DVec2)]) -> Burned {
        if !dt.is_finite() || dt <= 0.0 {
            return Burned::default();
        }
        let ramp = if ramp.is_finite() { ramp.clamp(0.0, 1.0) } else { 0.0 };
        let burning = self.burning();
        if burning {
            self.spread(dt);
        }
        self.air.exchange_air(dt);
        let hold = self.air.room_mut(HOLD);
        hold.oxygen += (hold.volume - hold.oxygen) * (ramp * dt / self.t.smoke_ramp_s).min(1.0);

        // The grid counts whoever is outside the patch to its edge: only who is near enough burns.
        let (lo, hi) = (self.plan.min - DVec2::splat(EDGE_M), self.plan.min + self.plan.size + DVec2::splat(EDGE_M));
        let targets: Vec<Target> = people
            .iter()
            .filter(|(_, p)| p.cmpge(lo).all() && p.cmple(hi).all())
            .map(|(id, p)| Target { id: *id, kind: TargetKind::Person, room: HOLD, pos: p.extend(0.0), half: DVec2::ZERO })
            .collect();
        let at_box = self.box_flame();
        let events = self.grid.step(&mut self.air, dt, &targets);
        let clear = 1.0 / self.t.smoke_clear_s + ramp / self.t.smoke_ramp_s;
        self.smoke = (self.smoke + (self.total() / self.t.smoke_fill_s - self.smoke * clear) * dt).clamp(0.0, 1.0);
        Burned {
            people: events.iter().filter_map(|e| if let GridEvent::Damage { target, amount, .. } = e { Some((*target, amount / dt)) } else { None }).collect(),
            junction: at_box * dt / self.t.box_burn_s,
            out: burning && !self.burning(),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const DT: f64 = 1.0 / 60.0;
    /// From `content/ship/starter_trial/geometry.json`.
    const PLAN: HoldPlan = HoldPlan { min: DVec2::new(-3.6, 4.1), size: DVec2::new(3.0, 4.0), junction: DVec2::new(-2.6, 4.3), deck_y: 1.2 };
    const EXTINGUISHER: DVec2 = DVec2::new(0.1, 4.75);
    const STAIR: DVec2 = DVec2::new(2.35, 10.8);

    fn tuning() -> HoldTuning {
        HoldTuning::from_json(include_str!("../../../content/tuning/hold_fire.json")).unwrap()
    }

    fn lit(seed: u64) -> HoldFire {
        let mut f = HoldFire::new(tuning(), PLAN, seed);
        f.ignite();
        f
    }

    fn run(f: &mut HoldFire, secs: f64, ramp: f64) -> f64 {
        (0..(secs / DT) as usize).map(|_| f.step(DT, ramp, &[]).junction).sum()
    }

    /// Someone at `from` keeps the nozzle on the nearest flame; seconds until it is out.
    fn put_out(f: &mut HoldFire, from: DVec2, limit: f64) -> Option<f64> {
        let eye = DVec3::new(from.x, PLAN.deck_y + 1.6, from.y);
        let mut t = 0.0;
        while t < limit {
            let Some(c) = f.cells().min_by(|a, b| a.centre.distance(from).total_cmp(&b.centre.distance(from))) else { return Some(t) };
            f.spray(eye, DVec3::new(c.centre.x, PLAN.deck_y + FLAME_LIFT, c.centre.y) - eye, DT);
            f.step(DT, 0.0, &[]);
            t += DT;
        }
        None
    }

    #[test]
    fn nothing_burns_until_the_box_does() {
        let mut f = HoldFire::new(tuning(), PLAN, 1);
        assert_eq!(run(&mut f, 600.0, 0.0), 0.0);
        assert!(!f.burning() && f.smoke() == 0.0 && f.oxygen() == 1.0);
    }

    #[test]
    fn an_ignored_fire_fills_the_hold_with_smoke_and_takes_the_box_but_not_the_way_to_the_extinguisher() {
        for seed in 0..40 {
            let mut f = lit(seed);
            let (mut gone, mut thick, mut burnt) = (None, None, 0.0);
            for i in 0..(300.0 / DT) as usize {
                let t = i as f64 * DT;
                let b = f.step(DT, 0.0, &[(1, EXTINGUISHER), (2, STAIR), (3, DVec2::new(-2.6, 5.2))]);
                assert!(b.people.iter().all(|(id, _)| *id == 3), "seed {seed}, {t:.0} s: burnt away from the fire");
                burnt += b.junction;
                if burnt >= 1.0 && gone.is_none() {
                    gone = Some(t);
                }
                if f.smoke() >= 0.6 && thick.is_none() {
                    thick = Some(t);
                }
                if seed == 0 && i % (20.0 / DT) as usize == 0 {
                    println!("{t:4.0} s: {} cells, flames {:.1}, smoke {:.2}, oxygen {:.2}, box -{burnt:.2}", f.cells().count(), f.total(), f.smoke(), f.oxygen());
                }
            }
            println!("seed {seed}: box gone after {gone:.0?} s, smoke thick after {thick:.0?} s");
            let most = f.cells().count();
            assert_eq!(most, 12, "seed {seed}: ignored, the whole patch burns");
            assert!(gone.is_some_and(|t| (15.0..60.0).contains(&t)), "seed {seed}: {gone:?}");
            assert!(thick > gone && thick.is_some_and(|t| t < 120.0), "seed {seed}: the box goes first, then the sight: {gone:?}, {thick:?}");
        }
    }

    #[test]
    fn the_extinguisher_wins_early_and_still_wins_late() {
        for seed in 0..40 {
            let mut f = lit(seed);
            run(&mut f, 8.0, 0.0);
            let early = put_out(&mut f, EXTINGUISHER, 60.0);
            let mut f = lit(seed);
            run(&mut f, 90.0, 0.0);
            let late = put_out(&mut f, DVec2::new(-0.6, 6.0), 120.0);
            println!("seed {seed}: out after {early:.1?} s early, {late:.1?} s late");
            assert!(early.is_some_and(|t| t < 8.0), "seed {seed}: {early:?}");
            assert!(late.is_some_and(|t| t < 60.0), "seed {seed}: {late:?}");
        }
    }

    #[test]
    fn the_smoke_thins_out_and_the_open_ramp_clears_it_fast() {
        let smoky = || {
            let mut f = lit(3);
            run(&mut f, 90.0, 0.0);
            put_out(&mut f, DVec2::new(-0.6, 6.0), 120.0).unwrap();
            f
        };
        let (mut shut, mut open) = (smoky(), smoky());
        let was = shut.smoke();
        run(&mut shut, 20.0, 0.0);
        run(&mut open, 20.0, 1.0);
        println!("smoke {was:.2}: after 20 s {:.2} shut, {:.2} open", shut.smoke(), open.smoke());
        assert!(shut.smoke() > 0.6 * was && open.smoke() < 0.1 * was);
    }

    #[test]
    fn every_fire_spreads_at_the_same_pace() {
        for seed in 0..40 {
            let mut f = lit(seed);
            run(&mut f, 40.5, 0.0);
            assert_eq!(f.cells().count(), 1 + (40.0 / tuning().spread_every_s) as usize, "seed {seed}");
        }
    }

    #[test]
    fn broken_numbers_do_not_spread() {
        let mut f = lit(5);
        for bad in [f64::NAN, f64::INFINITY, -1.0] {
            f.step(bad, 0.0, &[]);
            f.step(DT, bad, &[(1, DVec2::splat(bad))]);
            f.spray(DVec3::splat(bad), DVec3::X, DT);
            f.spray(DVec3::ZERO, DVec3::splat(bad), DT);
        }
        assert!(f.total().is_finite() && f.smoke().is_finite() && f.oxygen().is_finite());
    }
}
