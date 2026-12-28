use super::*;
use glam::{DQuat, DVec3};

const G: f64 = 9.81;
const TABLE: &str = include_str!("../../../content/cargo/crates.json");
const GRAB: &str = include_str!("../../../content/tuning/grab.json");

fn table() -> CrateTable {
    CrateTable::from_json(TABLE).unwrap()
}
fn cfg() -> GrabConfig {
    GrabConfig::from_json(GRAB).unwrap()
}


// ---------- crate table ----------

#[test]
fn table_rejects_missing_field() {
    let bad = r#"{"sizes": [{"name": "small", "extents": [0.5, 0.5, 0.5], "mass": 15.0, "hands": 1}]}"#;
    let e = CrateTable::from_json(bad).unwrap_err();
    assert!(e.contains("holders"), "{e}");
}

#[test]
fn table_rejects_bad_rows() {
    let row = |name: &str, ext: f64, mass: f64, hands: u8, holders: u8| {
        format!(r#"{{"name": "{name}", "extents": [{ext}, {ext}, {ext}], "mass": {mass}, "hands": {hands}, "holders": {holders}}}"#)
    };
    let doc = |rows: &[String]| format!(r#"{{"sizes": [{}]}}"#, rows.join(","));
    assert!(CrateTable::from_json(&doc(&[])).is_err(), "empty");
    assert!(CrateTable::from_json(&doc(&[row("a", 0.5, -1.0, 1, 1)])).unwrap_err().contains("mass"));
    assert!(CrateTable::from_json(&doc(&[row("a", 0.0, 1.0, 1, 1)])).unwrap_err().contains("extents"));
    assert!(CrateTable::from_json(&doc(&[row("a", 0.5, 1.0, 3, 1)])).unwrap_err().contains("hands"));
    assert!(CrateTable::from_json(&doc(&[row("a", 0.5, 1.0, 1, 0)])).unwrap_err().contains("holders"));
    assert!(CrateTable::from_json(&doc(&[row("a", 0.5, 1.0, 1, 1), row("a", 1.0, 2.0, 1, 1)])).unwrap_err().contains("twice"));
    assert!(CrateTable::from_json(&doc(&[row("a", 0.5, 1.0, 1, 1), row("b", 0.7, 2.0, 1, 1)])).unwrap_err().contains("double"));
    let unknown = r#"{"sizes": [{"name": "a", "extents": [1,1,1], "mass": 1, "hands": 1, "holders": 1, "colour": 3}]}"#;
    assert!(CrateTable::from_json(unknown).is_err());
}

// ---------- hold ----------

#[test]
fn force_cap_scales_with_falloff() {
    let c = cfg();
    let far = Holder { target: DVec3::ZERO, target_vel: DVec3::ZERO, source: DVec3::new(0.0, 0.0, -8.0), reach: Reach::Tool };
    // A crate at 8 m from the tool, far from the hold point: the force is capped at the falloff share.
    let out = hold_force(&c, 1000.0, DVec3::new(0.0, 0.0, -8.0) + DVec3::new(0.0, 0.0, 0.0), DVec3::ZERO, DVec3::ZERO, &[Holder { source: DVec3::ZERO, ..far }]);
    let share = falloff(&c, Reach::Tool, 8.0);
    assert!((out.force.length() - c.hand_force * share).abs() < 1e-6, "{} vs {}", out.force.length(), c.hand_force * share);
}

#[test]
fn shared_carry_splits_reaction() {
    let c = cfg();
    let h = |x: f64| Holder { target: DVec3::new(x, 1.0, 0.0), target_vel: DVec3::ZERO, source: DVec3::new(x, 1.0, 1.0), reach: Reach::Hands };
    let out = hold_force(&c, 240.0, DVec3::ZERO, DVec3::ZERO, DVec3::new(0.0, -G, 0.0), &[h(-0.5), h(0.5)]);
    assert_eq!(out.reactions.len(), 2);
    let sum = out.reactions[0] + out.reactions[1];
    assert!((sum + out.force).length() < 1e-9, "reactions balance the force");
    assert!((out.reactions[0] - out.reactions[1]).length() < 1e-9, "equal holders share equally");
}

#[test]
fn reaction_pushes_holder_in_zero_g() {
    let c = cfg();
    let h = Holder { target: DVec3::new(0.0, 0.0, -1.0), target_vel: DVec3::ZERO, source: DVec3::ZERO, reach: Reach::Hands };
    let out = hold_force(&c, 60.0, DVec3::new(0.0, 0.0, -2.0), DVec3::ZERO, DVec3::ZERO, &[h]);
    assert!(out.force.z > 0.0);
    let a = holder_accel(&c, out.reactions[0]);
    assert!(a.z < 0.0 && (a.length() - out.force.length() / c.holder_mass).abs() < 1e-9);
}

#[test]
fn carry_states() {
    let c = cfg();
    let one = carry(&c, 1);
    assert_eq!((one.speed_share, one.can_run, one.can_jump), (1.0, true, true));
    let two = carry(&c, 2);
    assert!(two.speed_share < 1.0 && !two.can_run && !two.can_jump);
}

#[test]
fn cone_picks_targets_ahead() {
    let eye = DVec3::ZERO;
    let look = DVec3::NEG_Z;
    let half = 20f64.to_radians();
    assert!(in_cone(eye, look, DVec3::new(0.0, 0.0, -3.0), half, 5.0).is_some());
    assert!(in_cone(eye, look, DVec3::new(3.0, 0.0, -3.0), half, 5.0).is_none(), "45 deg off");
    assert!(in_cone(eye, look, DVec3::new(0.0, 0.0, -6.0), half, 5.0).is_none(), "too far");
    assert!(in_cone(eye, look, DVec3::new(0.0, 0.0, 3.0), half, 5.0).is_none(), "behind");
}

// ---------- crate body ----------

/// Floor at y = 0 and, optionally, walls of a room |x| < wx, |z| < wz (inner faces).
struct Room {
    walls: Option<(f64, f64)>,
}

fn support(half: DVec3, rot: DQuat, n: DVec3) -> f64 {
    let (x, y, z) = (rot * DVec3::X, rot * DVec3::Y, rot * DVec3::Z);
    half.x * x.dot(n).abs() + half.y * y.dot(n).abs() + half.z * z.dot(n).abs()
}

impl Room {
    /// Planes as (normal into the room, offset): points with p·n >= offset are free.
    fn planes(&self) -> Vec<(DVec3, f64)> {
        let mut p = vec![(DVec3::Y, 0.0)];
        if let Some((wx, wz)) = self.walls {
            p.extend([(DVec3::X, -wx), (DVec3::NEG_X, -wx), (DVec3::Z, -wz), (DVec3::NEG_Z, -wz)]);
        }
        p
    }
}

fn sweep_planes(planes: &[(DVec3, f64)], center: DVec3, half: DVec3, rot: DQuat, motion: DVec3) -> Option<walker_core::Hit> {
    let len = motion.length();
    let dir = motion / len;
    let mut best: Option<walker_core::Hit> = None;
    for &(n, off) in planes {
        let gap = center.dot(n) - support(half, rot, n) - off;
        let closing = -dir.dot(n);
        if closing <= 1e-12 {
            continue;
        }
        let d = (gap / closing).max(0.0);
        if d <= len && best.is_none_or(|b| d < b.distance) {
            best = Some(walker_core::Hit { distance: d, normal: n, velocity: DVec3::ZERO });
        }
    }
    best
}

fn depenetrate_planes(planes: &[(DVec3, f64)], center: DVec3, half: DVec3, rot: DQuat) -> DVec3 {
    let mut push = DVec3::ZERO;
    for &(n, off) in planes {
        let gap = (center + push).dot(n) - support(half, rot, n) - off;
        if gap < 0.0 {
            push += n * -gap;
        }
    }
    push
}

impl BoxWorld for Room {
    fn sweep(&self, center: DVec3, half: DVec3, rot: DQuat, motion: DVec3) -> Option<walker_core::Hit> {
        sweep_planes(&self.planes(), center, half, rot, motion)
    }

    fn depenetrate(&self, center: DVec3, half: DVec3, rot: DQuat) -> DVec3 {
        depenetrate_planes(&self.planes(), center, half, rot)
    }
}

/// A flat deck and a stair of 28 degrees that rises towards +x from x = 0 (the starter ship's).
struct DeckAndStair;

impl DeckAndStair {
    fn planes() -> [(DVec3, f64); 2] {
        let (s, c) = 28.2f64.to_radians().sin_cos();
        [(DVec3::Y, 0.0), (DVec3::new(-s, c, 0.0), 0.0)]
    }
}

impl BoxWorld for DeckAndStair {
    fn sweep(&self, center: DVec3, half: DVec3, rot: DQuat, motion: DVec3) -> Option<walker_core::Hit> {
        sweep_planes(&DeckAndStair::planes(), center, half, rot, motion)
    }

    fn depenetrate(&self, center: DVec3, half: DVec3, rot: DQuat) -> DVec3 {
        depenetrate_planes(&DeckAndStair::planes(), center, half, rot)
    }
}

/// #395: a case that had slid for a second struck the stair's foot with the speed it had stored up
/// into the deck, 13 m/s instead of its own 5.
#[test]
fn a_case_strikes_the_stair_foot_only_as_fast_as_it_slides() {
    let c = cfg();
    let mut b = small_body();
    b.pos = DVec3::new(-5.0, b.half.y + 0.006, 0.0);
    let (mut fastest, mut hits) = (0.0f64, Vec::new());
    for i in 0..180 {
        b.step(&c, &walker_core::Frame::IDENTITY, DVec3::Y, G, DVec3::X * 10.0, 0.0, &DeckAndStair, 1.0 / 60.0);
        if b.impact > 0.0 && i > 5 {
            hits.push((i, b.impact, fastest));
        }
        fastest = fastest.max(b.moving_vel().length());
    }
    assert!(hits.first().is_some_and(|h| h.0 > 45), "it slides a while first: {hits:?}");
    assert!(hits.iter().all(|h| h.1 <= h.2), "{hits:?}");
}

fn small_body() -> CrateBody {
    let s = table().get("small").unwrap().clone();
    CrateBody::new(&s, DVec3::new(0.0, 2.0, 0.0), DVec3::NEG_Z)
}

#[test]
fn crate_falls_and_rests_on_floor() {
    let c = cfg();
    let room = Room { walls: None };
    let mut b = small_body();
    let dt = 1.0 / 60.0;
    for _ in 0..180 {
        b.step(&c, &walker_core::Frame::IDENTITY, DVec3::Y, G, DVec3::ZERO, 0.0, &room, dt);
    }
    let bottom = b.pos.y - b.half.y;
    assert!(b.grounded && bottom >= 0.0 && bottom < 0.02, "bottom {bottom}");
    assert!(b.asleep, "at rest it sleeps");
}

/// One step of a crate 1 cm above the floor moving at `vel`, weightless so only the impact acts.
fn after_impact(vel: DVec3) -> DVec3 {
    let mut b = small_body();
    b.pos.y = b.half.y + 0.01;
    b.vel = vel;
    b.step(&cfg(), &walker_core::Frame::IDENTITY, DVec3::Y, 0.0, DVec3::ZERO, 0.0, &Room { walls: None }, 1.0 / 60.0);
    b.vel
}

#[test]
fn impact_friction_cuts_the_slide() {
    let mu = cfg().friction;
    // Fast along the floor, a light touch: it keeps sliding, slower by friction x impact speed.
    let v = after_impact(DVec3::new(6.0, -2.0, 0.0));
    assert!(v.y.abs() < 1e-9, "no bounce: {v}");
    assert!((v.x - (6.0 - mu * 2.0)).abs() < 1e-6, "tangential {v}");
    // Steep and hard: friction eats the whole slide (never reverses it).
    let v = after_impact(DVec3::new(2.0, -4.0, 1.0));
    assert!(v.length() < 1e-9, "stops dead: {v}");
}

#[test]
fn crate_stays_in_room() {
    let c = cfg();
    let room = Room { walls: Some((1.95, 4.0)) };
    let mut b = small_body();
    let dt = 1.0 / 60.0;
    for i in 0..360 {
        let a = if i < 180 { DVec3::new(30.0, 0.0, 20.0) } else { DVec3::new(-30.0, 0.0, -20.0) };
        b.step(&c, &walker_core::Frame::IDENTITY, DVec3::Y, G, a, 2.0, &room, dt);
        let r = b.rot();
        for (n, off) in room.planes() {
            assert!(b.pos.dot(n) - support(b.half, r, n) - off > -1e-6, "outside at tick {i}");
        }
    }
}

#[test]
fn change_frame_keeps_world_pose_and_hands_over_velocity() {
    let mut b = small_body();
    let ship = walker_core::Frame { origin: DVec3::new(100.0, 0.0, 0.0), rot: DQuat::from_rotation_y(0.7) };
    b.vel = DVec3::new(0.0, 0.0, 1.0);
    let world = ship.to_world(b.pos);
    let ship_vel = DVec3::new(50.0, 0.0, 0.0);
    let local_vel_world = ship.rot * b.vel;
    b.change_frame(&ship, &walker_core::Frame::IDENTITY, ship_vel);
    assert!((b.pos - world).length() < 1e-9);
    assert!((b.vel - (local_vel_world + ship_vel)).length() < 1e-9);
    b.change_frame(&walker_core::Frame::IDENTITY, &ship, -ship_vel);
    assert!((ship.to_world(b.pos) - world).length() < 1e-9);
    assert!((ship.rot * b.vel - local_vel_world).length() < 1e-9);
}

// ---------- object budget ----------

const BUDGET: &str = include_str!("../../../content/cargo/budget.json");

fn obj(id: u64, idle: f64) -> budget::Obj {
    budget::Obj { id, protected: false, idle, distance: 10.0, resting: true, here: true }
}

#[test]
fn budget_parses_and_rejects() {
    let b = budget::Budget::from_json(BUDGET).unwrap();
    assert!(b.crates.cap >= b.crates.persistence_cap);
    assert!(budget::Budget::from_json(r#"{"crate": {"cap": 4, "persistence_cap": 5, "timeout_s": 1, "far_m": 1}}"#).is_err());
    assert!(budget::Budget::from_json(r#"{"crate": {"cap": 4, "persistence_cap": 1, "timeout_s": 1}}"#).unwrap_err().contains("far_m"));
}

#[test]
fn budget_cap_drops_longest_untouched_loose() {
    let row = budget::BudgetRow { cap: 3, persistence_cap: 1, timeout_s: 100.0, far_m: 1000.0 };
    let mut objs: Vec<budget::Obj> = (0..5).map(|i| obj(i, i as f64)).collect();
    objs[4].protected = true;
    assert_eq!(budget::over_budget(&row, &objs), vec![3, 2]);
    let all: Vec<budget::Obj> = (0..5).map(|i| budget::Obj { protected: true, ..obj(i, 50.0) }).collect();
    assert!(budget::over_budget(&row, &all).is_empty());
}

#[test]
fn budget_timeout_and_far() {
    let row = budget::BudgetRow { cap: 10, persistence_cap: 1, timeout_s: 100.0, far_m: 1000.0 };
    let objs = [
        obj(1, 101.0),
        obj(2, 99.0),
        budget::Obj { resting: false, distance: 1001.0, ..obj(3, 0.0) },
        budget::Obj { distance: 5000.0, ..obj(4, 5.0) },
        budget::Obj { protected: true, ..obj(5, 1000.0) },
    ];
    assert_eq!(budget::over_budget(&row, &objs), vec![1, 3]);
}

#[test]
fn budget_keeps_persistence_cap_on_a_planet_left_behind() {
    let row = budget::BudgetRow { cap: 10, persistence_cap: 2, timeout_s: 100.0, far_m: 1000.0 };
    let mut objs: Vec<budget::Obj> = (0..5).map(|i| budget::Obj { here: false, ..obj(i, 10.0 * i as f64) }).collect();
    objs[4].idle = 1e6;
    let mut gone = budget::over_budget(&row, &objs);
    gone.sort();
    assert_eq!(gone, vec![2, 3, 4], "the two most recently touched stay");
    let row = budget::BudgetRow { cap: 3, persistence_cap: 2, timeout_s: 100.0, far_m: 1000.0 };
    let objs = [obj(1, 50.0), obj(2, 60.0), budget::Obj { here: false, ..obj(3, 1.0) }, budget::Obj { here: false, ..obj(4, 2.0) }];
    assert_eq!(budget::over_budget(&row, &objs), vec![4]);
}

// ---------- condition ----------

/// Largest impact speed while a small crate falls from `height` (bottom above the floor) and rests.
fn drop_impact(height: f64) -> f64 {
    let c = cfg();
    let room = Room { walls: None };
    let mut b = small_body();
    b.pos.y = b.half.y + height;
    let mut most: f64 = 0.0;
    for _ in 0..240 {
        b.step(&c, &walker_core::Frame::IDENTITY, DVec3::Y, G, DVec3::ZERO, 0.0, &room, 1.0 / 60.0);
        most = most.max(b.impact);
    }
    assert!(b.asleep, "rests after the drop");
    most
}

#[test]
fn impact_speed_matches_the_fall() {
    for h in [0.5, 2.0, 8.0] {
        let want = (2.0 * G * h).sqrt();
        let got = drop_impact(h);
        assert!((got - want).abs() < 0.25, "drop {h} m: impact {got:.2} m/s, free fall {want:.2}");
    }
    assert!(drop_impact(0.0) < 0.5, "settling on the floor is a tiny impact at most");
}

#[test]
fn a_standalone_row_sits_outside_the_doubling() {
    let row = |name: &str, e: f64, standalone: bool| format!(r#"{{"name":"{name}","extents":[{e},{e},{e}],"mass":10.0,"hands":2,"holders":1,"standalone":{standalone}}}"#);
    let doc = |rows: &[String]| format!(r#"{{"sizes":[{}]}}"#, rows.join(","));
    // Between rows of the series, and the next row still doubles from the one before it.
    let ok = CrateTable::from_json(&doc(&[row("a", 0.5, false), row("tub", 0.6, true), row("b", 1.0, false)])).unwrap();
    assert_eq!(ok.sizes.len(), 3);
    assert!(CrateTable::from_json(&doc(&[row("a", 0.5, false), row("tub", 0.6, true), row("b", 1.2, false)])).unwrap_err().contains("double"));
    // Without the flag the row must double.
    assert!(CrateTable::from_json(&doc(&[row("a", 0.5, false), row("tub", 0.6, false)])).unwrap_err().contains("double"));
}

#[test]
fn the_load_speed_share_stays_between_full_and_empty() {
    assert_eq!(load_speed_share(0, 6, 0.7), 1.0);
    assert!((load_speed_share(6, 6, 0.7) - 0.7).abs() < 1e-12);
    assert!((load_speed_share(3, 6, 0.7) - 0.85).abs() < 1e-12, "linear by places used");
    assert_eq!(load_speed_share(9, 6, 0.7), load_speed_share(6, 6, 0.7), "more than full counts as full");
    assert_eq!(load_speed_share(0, 0, 0.7), 1.0, "no places, no load");
    for full in [f64::NAN, f64::INFINITY, -1.0, 2.0, 0.0] {
        for used in 0..8 {
            let s = load_speed_share(used, 6, full);
            assert!(s.is_finite() && (0.0..=1.0).contains(&s), "{full} {used}: {s}");
        }
    }
}

// ---------- restraint ----------

mod restraint_tests {
    use crate::restraint::*;
    use glam::DVec3;

    const R: Restraint = Restraint::KACKFASS_1;
    fn case(key: u64) -> CaseQuery {
        CaseQuery { key, in_ship: true, held_by_other: false, held_by_actor: false, half: DVec3::splat(0.25), pose_clear: true }
    }
    const NEAR: DVec3 = DVec3::new(-0.5, 0.9, 0.5);

    #[test]
    fn on_floor_reproduces_the_rustbucket_pocket() {
        let r = Restraint::on_floor(DVec3::new(-1.75, 0.3, 0.5), DVec3::new(2.0, 0.3, 0.0), [0.25; 3]);
        assert!((r.pose - R.pose).length() < 1e-12);
        assert_eq!(r.forward, DVec3::X);
        assert_eq!(r.reach_m, R.reach_m);
        assert!((r.floor() - DVec3::new(-1.75, 0.3, 0.5)).length() < 1e-12);
        // A medium case (half 0.5) does not fit a small pocket.
        let medium = CaseQuery { half: DVec3::splat(0.5), ..case(3) };
        assert_eq!(try_secure(&r, &RestraintState::Empty, medium, NEAR).unwrap_err(), SecureRefusal::WrongSize);
    }

    #[test]
    fn secure_then_release_keeps_identity_and_pose() {
        let a = try_secure(&R, &RestraintState::Empty, case(7), NEAR).unwrap();
        assert_eq!(a.pose, R.pose);
        assert_eq!(a.vel_local, DVec3::ZERO);
        assert_eq!(a.state, RestraintState::Secured(7));
        let r = try_release(&R, &a.state, NEAR).unwrap();
        assert_eq!(r.key, 7);
        assert_eq!(r.pose, R.pose);
        assert_eq!(r.vel_local, DVec3::ZERO);
        assert_eq!(r.state, RestraintState::Empty);
    }

    #[test]
    fn each_refusal() {
        let e = RestraintState::Empty;
        let far = DVec3::new(1.0, 0.9, 3.5);
        assert_eq!(try_secure(&R, &e, case(1), far).unwrap_err(), SecureRefusal::OutOfReach);
        assert_eq!(try_secure(&R, &RestraintState::Secured(2), case(1), NEAR).unwrap_err(), SecureRefusal::Occupied);
        assert_eq!(try_secure(&R, &RestraintState::Secured(1), case(1), NEAR).unwrap_err(), SecureRefusal::Occupied);
        assert_eq!(try_secure(&R, &e, CaseQuery { in_ship: false, ..case(1) }, NEAR).unwrap_err(), SecureRefusal::NotInThisShip);
        assert_eq!(try_secure(&R, &e, CaseQuery { held_by_other: true, ..case(1) }, NEAR).unwrap_err(), SecureRefusal::CaseHeld);
        assert_eq!(try_secure(&R, &e, CaseQuery { pose_clear: false, ..case(1) }, NEAR).unwrap_err(), SecureRefusal::PoseBlocked);
        assert_eq!(try_secure(&R, &e, CaseQuery { half: DVec3::splat(0.5), ..case(1) }, NEAR).unwrap_err(), SecureRefusal::WrongSize);
        assert_eq!(try_secure(&R, &e, CaseQuery { half: DVec3::NAN, ..case(1) }, NEAR).unwrap_err(), SecureRefusal::WrongSize);
        assert_eq!(try_secure(&R, &e, case(1), DVec3::NAN).unwrap_err(), SecureRefusal::OutOfReach);
        assert_eq!(try_release(&R, &e, NEAR).unwrap_err(), ReleaseRefusal::Empty);
        assert_eq!(try_release(&R, &RestraintState::Secured(1), far).unwrap_err(), ReleaseRefusal::OutOfReach);
    }

    #[test]
    fn never_held_and_secured_at_once() {
        // Held by another: refused. Held by the actor: the action orders the hold ended.
        let e = RestraintState::Empty;
        assert!(try_secure(&R, &e, CaseQuery { held_by_other: true, held_by_actor: true, ..case(1) }, NEAR).is_err());
        let a = try_secure(&R, &e, CaseQuery { held_by_actor: true, ..case(1) }, NEAR).unwrap();
        assert!(a.release_hold);
    }

    #[test]
    fn pocket_is_inside_the_cabin_and_clear() {
        // Cabin: inner x +-2.0, floor top 0.3, helm (0,0.6,-3), ramp from z 4.
        let h = DVec3::from_array(R.fit);
        assert!(R.pose.x - h.x >= -2.0 - 1e-9);
        assert!((R.pose.y - h.y - 0.3).abs() < 1e-9);
        assert!(R.pose.z + h.z < 4.0 && R.pose.z - h.z > -3.0 + 0.5);
    }
}

// ---------- fragility ----------

mod fragility_tests {
    use crate::fragility::*;

    const P: FragileProfile = FragileProfile { safe_mps: 1.5, setdown_safe_mps: 3.5, loss_per_mps: 0.12, max_loss_per_hit: 0.4 };
    const DT: f64 = 1.0 / 60.0;

    fn meter() -> ImpactMeter {
        ImpactMeter::new(P)
    }

    #[test]
    fn config_reads_fragile_block() {
        assert_eq!(super::cfg().fragile, FragileProfile { setdown_safe_mps: 4.6, ..P });
    }

    #[test]
    fn setdown_grace_makes_a_gentle_let_go_free() {
        let mut m = meter();
        m.arm_setdown(1.0);
        assert_eq!(m.observe(2.94, DT), None);
        assert_eq!(m.observe(0.0, DT), None);
        // The grace went with the first contact: the next hit counts in full.
        assert!(m.observe(2.94, DT).is_some());
    }

    #[test]
    fn same_speed_without_grace_costs() {
        assert!(meter().observe(2.94, DT).is_some());
    }

    #[test]
    fn drop_after_the_window_expired_costs() {
        let mut m = meter();
        m.arm_setdown(0.5);
        for _ in 0..40 {
            assert_eq!(m.observe(0.0, DT), None);
        }
        let loss = m.observe(4.4, DT).unwrap();
        assert!((loss - (4.4 - 1.5) * 0.12).abs() < 1e-9);
    }

    #[test]
    fn hard_hit_in_the_grace_counts_from_the_set_down_speed() {
        let mut m = meter();
        m.arm_setdown(1.0);
        let loss = m.observe(5.0, DT).unwrap();
        assert!((loss - (5.0 - 3.5) * 0.12).abs() < 1e-9);
    }

    #[test]
    fn grace_never_gives_negative_or_nan_loss() {
        let mut m = meter();
        m.arm_setdown(f64::NAN);
        m.arm_setdown(-1.0);
        for v in [f64::NAN, -3.0, 0.0, 2.0, 1e9, f64::INFINITY] {
            m.arm_setdown(1.0);
            if let Some(l) = m.observe(v, DT) {
                assert!(l.is_finite() && l >= 0.0);
            }
        }
    }

    #[test]
    fn drop_of_3_mps_costs_once() {
        let mut m = meter();
        let loss = m.observe(3.0, DT).unwrap();
        assert!((loss - 0.18).abs() < 1e-9);
        // Same event lingers, then ends: no second charge.
        assert_eq!(m.observe(3.0, DT), None);
        assert_eq!(m.observe(2.0, DT), None);
        assert_eq!(m.observe(0.0, DT), None);
        // A new hit after re-arming charges again.
        assert!(m.observe(3.0, DT).is_some());
    }

    #[test]
    fn harder_sample_in_same_hit_adds_only_the_difference() {
        let mut m = meter();
        let a = m.observe(2.5, DT).unwrap();
        let b = m.observe(4.0, DT).unwrap();
        assert!((a + b - (4.0 - 1.5) * 0.12).abs() < 1e-9);
    }

    #[test]
    fn one_hit_is_capped() {
        let mut m = meter();
        let mut total = m.observe(100.0, DT).unwrap();
        total += m.observe(200.0, DT).unwrap_or(0.0);
        assert!((total - 0.4).abs() < 1e-9);
    }

    #[test]
    fn gentle_setdown_rest_and_frame_change_cost_nothing() {
        let mut m = meter();
        assert_eq!(m.observe(0.8, DT), None);
        assert_eq!(m.observe(0.0, DT), None);
        assert_eq!(m.observe(-5.0, DT), None);
        // A velocity jump from a frame handover is flagged by the glue and skipped.
        m.note_frame_change();
        assert_eq!(m.observe(40.0, DT), None);
        // Only that one sample was skipped.
        assert!(m.observe(40.0, DT).is_some());
    }

    #[test]
    fn robust_case_never_loses() {
        let mut m = ImpactMeter::new(FragileProfile::ROBUST);
        assert_eq!(m.observe(50.0, DT), None);
    }

    #[test]
    fn non_finite_input_is_ignored_and_never_poisons_state() {
        let mut m = meter();
        for bad in [f64::NAN, f64::INFINITY, f64::NEG_INFINITY] {
            assert_eq!(m.observe(bad, DT), None);
        }
        assert_eq!(m.observe(3.0, f64::NAN), None);
        assert_eq!(m.observe(3.0, 0.0), None);
        assert!(m.observe(3.0, DT).unwrap().is_finite());
        assert!(P.loss(f64::NAN) == 0.0);
    }

    #[test]
    fn condition_never_below_zero_or_nan() {
        assert_eq!(apply_loss(0.1, 0.4), 0.0);
        assert_eq!(apply_loss(f64::NAN, 0.2), 0.8);
        assert_eq!(apply_loss(0.5, f64::NAN), 0.5);
        assert_eq!(apply_loss(0.5, -1.0), 0.5);
    }
}

// ---------- deck rails (#382) ----------

mod rails_tests {
    use crate::rails::*;
    use glam::DVec3;

    const DECK: f64 = 1.2;
    fn bay() -> RailBay {
        let spot = |id: &str, z: f64| RailSpot { id: id.into(), centre: [-2.6, DECK, z], half: [0.7, 0.8] };
        RailBay::new(vec![spot("fore", 7.2), spot("aft", 10.2)]).unwrap()
    }
    /// A case of half edge `h` resting on the deck at (x, z), heading forward (-z).
    fn case(key: u64, h: f64, x: f64, z: f64) -> DeckCase {
        DeckCase { key, in_ship: true, held: false, pos: DVec3::new(x, DECK + h + 0.004, z), forward: DVec3::NEG_Z, up: DVec3::Y, half: DVec3::splat(h), vel: DVec3::ZERO }
    }
    fn actor_by(c: &DeckCase) -> DVec3 {
        DVec3::new(c.pos.x + 1.3, DECK, c.pos.z)
    }
    fn secure(b: &mut RailBay, c: DeckCase) -> RailSecure {
        let a = b.try_secure(c, actor_by(&c), &[]).unwrap();
        assert!(b.apply_secure(&a));
        a
    }

    #[test]
    fn small_and_medium_secure_at_the_same_time_and_release_independently() {
        let mut b = bay();
        let small = case(1, 0.25, -2.5, 7.0);
        let medium = case(2, 0.5, -2.6, 10.3);
        let a1 = secure(&mut b, small);
        let a2 = secure(&mut b, medium);
        assert_eq!((a1.spot, a2.spot), (0, 1));
        // Resting inside the footprint already: secured exactly where it stands.
        assert_eq!(a1.pos, small.pos);
        assert_eq!(a2.pos, medium.pos);
        assert_eq!(b.state, vec![SpotState::Secured(1), SpotState::Secured(2)]);
        let r = b.try_release(1, a1.pos, actor_by(&small)).unwrap();
        assert!(b.apply_release(&r));
        assert_eq!(b.spot_of(1), None);
        assert_eq!(b.spot_of(2), Some(1), "the other case stays secured");
        assert_eq!(b.secured().collect::<Vec<_>>(), vec![(1, 2)]);
    }

    #[test]
    fn wrong_reach_refuses_secure_and_release() {
        let mut b = bay();
        let c = case(1, 0.25, -2.5, 7.0);
        let far = c.pos + DVec3::new(2.5, 0.0, 0.0);
        assert_eq!(b.try_secure(c, far, &[]).unwrap_err(), RailRefusal::OutOfReach);
        assert_eq!(b.try_secure(c, DVec3::NAN, &[]).unwrap_err(), RailRefusal::OutOfReach);
        secure(&mut b, c);
        assert_eq!(b.try_release(1, c.pos, far).unwrap_err(), UnlatchRefusal::OutOfReach);
        assert_eq!(b.spot_of(1), Some(0), "a refused release leaves it locked");
    }

    #[test]
    fn overlap_with_a_case_or_the_walker_blocks() {
        let b = bay();
        // Crooked and partly over the footprint's inner edge: squaring up moves it 0.1 m inboard.
        let c = DeckCase { pos: DVec3::new(-2.6 + 0.45 + 0.1, DECK + 0.254, 7.0), ..case(1, 0.25, 0.0, 0.0) };
        let ok = b.try_secure(c, actor_by(&c), &[]).unwrap();
        assert!((ok.shift - 0.1).abs() < 1e-9 && ok.pos.x < c.pos.x);
        // A neighbour pressed against its port face: the push into it is refused, not done through it.
        let n = Obstacle::of_box(DVec3::new(c.pos.x - 0.5 - 0.02, DECK + 0.254, 7.0), DVec3::NEG_Z, DVec3::Y, DVec3::splat(0.25));
        assert_eq!(b.try_secure(c, actor_by(&c), &[n]).unwrap_err(), RailRefusal::Blocked);
        // The walker standing on the port side, where squaring-up pushes the case.
        let walker = Obstacle { min: DVec3::new(c.pos.x - 0.25 - 0.01 - 0.7, DECK, 6.7), max: DVec3::new(c.pos.x - 0.25 - 0.01, DECK + 1.8, 7.3) };
        assert_eq!(b.try_secure(c, actor_by(&c), &[walker]).unwrap_err(), RailRefusal::Blocked);
        // A walker right beside a case that does not move (its box even grazing the case's) is
        // no obstacle: nothing is pulled anywhere.
        let c2 = case(2, 0.25, -2.6, 7.2);
        let beside = Obstacle { min: DVec3::new(-2.6 + 0.2, DECK, 6.9), max: DVec3::new(-2.6 + 0.9, DECK + 1.8, 7.5) };
        assert!(b.try_secure(c2, actor_by(&c2), &[beside]).is_ok());
        // A neighbour only touching (no overlap beyond the skin) does not block.
        let touching = Obstacle::of_box(DVec3::new(-2.6, DECK + 0.254, 7.2 + 0.5), DVec3::NEG_Z, DVec3::Y, DVec3::splat(0.25));
        assert!(b.try_secure(c2, actor_by(&c2), &[touching]).is_ok());
    }

    #[test]
    fn a_case_in_hands_is_refused() {
        let b = bay();
        let c = DeckCase { held: true, ..case(1, 0.25, -2.5, 7.0) };
        assert_eq!(b.try_secure(c, actor_by(&c), &[]).unwrap_err(), RailRefusal::InHands);
    }

    #[test]
    fn second_attempt_on_an_occupied_spot_leaves_the_first_secured_and_the_second_free() {
        let mut b = bay();
        let first = case(1, 0.25, -2.6, 6.8);
        secure(&mut b, first);
        let second = case(2, 0.25, -2.6, 7.6);
        assert_eq!(b.try_secure(second, actor_by(&second), &[]).unwrap_err(), RailRefusal::Occupied);
        assert_eq!(b.state[0], SpotState::Secured(1));
        // The second is still available: moved to the other spot it locks there.
        let moved = case(2, 0.25, -2.6, 10.2);
        assert_eq!(secure(&mut b, moved).spot, 1);
        assert_eq!(b.state, vec![SpotState::Secured(1), SpotState::Secured(2)]);
    }

    #[test]
    fn release_leaves_the_case_at_rest_against_the_deck() {
        let mut b = bay();
        let c = case(1, 0.25, -2.5, 7.0);
        let a = secure(&mut b, c);
        assert_eq!(a.vel_local, DVec3::ZERO);
        let r = b.try_release(1, a.pos, actor_by(&c)).unwrap();
        assert_eq!(r.vel_local, DVec3::ZERO);
        assert_eq!((r.key, r.spot), (1, 0));
    }

    #[test]
    fn retry_after_release_needs_a_lift_first() {
        let mut b = bay();
        let c = case(1, 0.25, -2.5, 7.0);
        let a = secure(&mut b, c);
        let r = b.try_release(1, a.pos, actor_by(&c)).unwrap();
        b.apply_release(&r);
        // F right after the release picks it up instead of locking it again.
        assert_eq!(b.try_secure(c, actor_by(&c), &[]).unwrap_err(), RailRefusal::JustReleased);
        // Another case may take the spot meanwhile.
        let other = case(2, 0.25, -2.6, 7.6);
        assert!(b.try_secure(other, actor_by(&other), &[]).is_ok());
        b.note_moved(1);
        assert_eq!(b.state[0], SpotState::Free);
        assert_eq!(secure(&mut b, c).spot, 0, "set down again, it locks again");
    }

    #[test]
    fn unload_frees_the_spot_and_forget_drops_a_gone_case() {
        let mut b = bay();
        let c = case(1, 0.25, -2.5, 7.0);
        let a = secure(&mut b, c);
        b.apply_release(&b.try_release(1, a.pos, actor_by(&c)).unwrap());
        b.note_moved(1);
        assert_eq!(b.state[0], SpotState::Free);
        assert_eq!(b.try_release(1, a.pos, actor_by(&c)).unwrap_err(), UnlatchRefusal::NotSecured);
        // A secured case that vanished (delivered elsewhere) frees its spot.
        secure(&mut b, case(5, 0.25, -2.6, 10.0));
        b.forget(5);
        assert!(b.state.iter().all(|s| *s == SpotState::Free));
    }

    #[test]
    fn no_duplicates() {
        let mut b = bay();
        let c = case(1, 0.25, -2.5, 7.0);
        let a = secure(&mut b, c);
        // The same case cannot be secured twice, here or in the other spot.
        assert_eq!(b.try_secure(c, actor_by(&c), &[]).unwrap_err(), RailRefusal::AlreadySecured);
        let elsewhere = case(1, 0.25, -2.6, 10.2);
        assert_eq!(b.try_secure(elsewhere, actor_by(&elsewhere), &[]).unwrap_err(), RailRefusal::AlreadySecured);
        // Stale actions (applied twice, or for a spot taken meanwhile) change nothing.
        assert!(!b.apply_secure(&a));
        assert!(!b.apply_secure(&RailSecure { spot: 1, ..a }));
        let r = b.try_release(1, a.pos, actor_by(&c)).unwrap();
        assert!(b.apply_release(&r));
        assert!(!b.apply_release(&r), "a duplicate release changes nothing");
        assert_eq!(b.state.iter().filter(|s| matches!(s, SpotState::Secured(_))).count(), 0);
    }

    #[test]
    fn crooked_cases_square_up_within_limits() {
        let b = bay();
        // 30 degrees off: snaps to the rail's heading, keeps its place.
        let t = 30f64.to_radians();
        let c = DeckCase { forward: DVec3::new(t.sin(), 0.0, -t.cos()), ..case(1, 0.25, -2.6, 7.2) };
        let a = b.try_secure(c, actor_by(&c), &[]).unwrap();
        assert!((a.forward - DVec3::NEG_Z).length() < 1e-9 && a.pos == c.pos);
        // 60 degrees: the nearest quarter turn is sideways.
        let t = 60f64.to_radians();
        let c = DeckCase { forward: DVec3::new(t.sin(), 0.0, -t.cos()), ..c };
        assert!((b.try_secure(c, actor_by(&c), &[]).unwrap().forward - DVec3::X).length() < 1e-9);
        // Hanging 0.2 m over the footprint's edge: more than the alignment may push.
        let over = case(1, 0.25, -2.6 + 0.45 + 0.2, 7.2);
        assert!(b.spot_at(over.pos).is_some());
        assert_eq!(b.try_secure(over, actor_by(&over), &[]).unwrap_err(), RailRefusal::TooFarOff);
        // A large (2 m) case does not fit a spot.
        let big = case(1, 1.0, -2.6, 7.2);
        assert_eq!(b.try_secure(big, actor_by(&big), &[]).unwrap_err(), RailRefusal::TooBig);
        // Outside every footprint (the crew path in the bay's middle).
        let mid = case(1, 0.25, 0.0, 8.0);
        assert_eq!(b.try_secure(mid, actor_by(&mid), &[]).unwrap_err(), RailRefusal::NoSpot);
    }

    #[test]
    fn moving_tipped_stacked_and_broken_cases_are_refused_without_panic() {
        let b = bay();
        let c = case(1, 0.25, -2.6, 7.2);
        let a = actor_by(&c);
        assert_eq!(b.try_secure(DeckCase { vel: DVec3::new(0.0, 0.0, 0.5), ..c }, a, &[]).unwrap_err(), RailRefusal::Moving);
        let tipped = DeckCase { up: DVec3::new(0.0, 0.7, 0.7), ..c };
        assert_eq!(b.try_secure(tipped, a, &[]).unwrap_err(), RailRefusal::NotOnDeck);
        let stacked = DeckCase { pos: c.pos + DVec3::Y * 0.5, ..c };
        assert_eq!(b.try_secure(stacked, a, &[]).unwrap_err(), RailRefusal::NotOnDeck);
        for bad in [DeckCase { pos: DVec3::NAN, ..c }, DeckCase { vel: DVec3::INFINITY, ..c }, DeckCase { forward: DVec3::ZERO, ..c }, DeckCase { half: DVec3::NAN, ..c }] {
            assert!(b.try_secure(bad, a, &[]).is_err());
        }
        assert_eq!(b.try_secure(DeckCase { in_ship: false, ..c }, a, &[]).unwrap_err(), RailRefusal::NotInThisShip);
    }

    #[test]
    fn bay_definition_is_checked() {
        let s = |id: &str, z: f64| RailSpot { id: id.into(), centre: [0.0, 0.0, z], half: [0.5, 0.5] };
        assert!(RailBay::new(vec![s("a", 0.0), s("a", 5.0)]).is_err());
        assert!(RailBay::new(vec![s("a", 0.0), s("b", 0.8)]).is_err());
        assert!(RailBay::new(vec![RailSpot { half: [0.0, 1.0], ..s("a", 0.0) }]).is_err());
        assert!(RailBay::new(vec![s("a", 0.0), s("b", 1.0)]).is_ok());
    }
}

// ---------- cabin field ----------

mod cabin {
    use super::*;
    use crate::cabin_field::{felt, CabinField, Touchdown};

    const FIELD: &str = include_str!("../../../content/tuning/cabin_field.json");
    const DT: f64 = 1.0 / 60.0;

    fn field() -> CabinField {
        CabinField::from_json(FIELD).unwrap()
    }

    fn step(b: &mut CrateBody, room: &Room, accel: DVec3) {
        b.step(&cfg(), &walker_core::Frame::IDENTITY, DVec3::Y, G, accel, 0.0, room, DT);
    }

    /// Settled and asleep on the floor of `room`.
    fn resting(room: &Room) -> CrateBody {
        let mut b = small_body();
        b.pos.y = b.half.y + 0.006;
        for _ in 0..120 {
            step(&mut b, room, DVec3::ZERO);
        }
        assert!(b.asleep);
        b
    }

    #[test]
    fn felt_is_the_push_of_the_ship_at_the_place() {
        let near = |a: DVec3, b: DVec3| assert!((a - b).length() < 1e-9, "{a} {b}");
        let (x, y, z) = (DVec3::X, DVec3::Y, DVec3::Z);
        near(felt(x * 3.0, DVec3::ZERO, DVec3::ZERO, z * 5.0), -x * 3.0);
        // Spin throws outward, growing with the distance.
        near(felt(DVec3::ZERO, y * 2.0, DVec3::ZERO, x * 3.0), x * 12.0);
        // Spinning up about y moves a point at +x towards -z: it is pushed to +z.
        near(felt(DVec3::ZERO, DVec3::ZERO, y * 2.0, x * 3.0), z * 6.0);
        near(felt(x, y * 2.0, y * 2.0, x * 3.0), -x + x * 12.0 + z * 6.0);
        near(felt(x, y * 2.0, z * 7.0, DVec3::ZERO), -x);
    }

    #[test]
    fn field_holds_below_the_threshold_and_is_capped() {
        let f = field();
        let under = DVec3::new(f.sideways.threshold * 0.7, f.vertical.threshold, f.sideways.threshold * 0.7);
        assert_eq!(f.through(under), DVec3::ZERO);
        let out = f.through(DVec3::new(3e4, -1e6, -4e4));
        assert!((DVec3::new(out.x, 0.0, out.z).length() - f.sideways.cap).abs() < 1e-9, "{out}");
        assert!((out.x / out.z + 0.75).abs() < 1e-9, "direction kept: {out}");
        assert_eq!(out.y, -f.vertical.cap);
        for bad in [f64::NAN, f64::INFINITY, f64::NEG_INFINITY] {
            let v = DVec3::new(bad, 1.0, 1.0);
            assert_eq!(f.through(v), DVec3::ZERO);
            assert_eq!(felt(v, DVec3::ZERO, DVec3::ZERO, DVec3::X), DVec3::ZERO);
            assert_eq!(felt(DVec3::X, v, DVec3::ZERO, DVec3::X), DVec3::ZERO);
            assert_eq!(f.jolt_speed(bad), 0.0);
        }
    }

    #[test]
    fn stress_runs_from_zero_to_one_at_the_cap_and_stays_finite() {
        let f = field();
        assert_eq!(f.stress(DVec3::new(f.sideways.threshold, 0.0, 0.0)), 0.0);
        assert_eq!(f.stress(DVec3::new(0.0, -1e6, 0.0)), 1.0);
        let half = f.sideways.threshold + 0.5 * f.sideways.cap / f.sideways.slope;
        assert!((f.stress(DVec3::new(0.0, 0.0, half)) - 0.5).abs() < 1e-9);
        for bad in [f64::NAN, f64::INFINITY] {
            assert_eq!(f.stress(DVec3::new(bad, 0.0, 0.0)), 0.0);
        }
    }

    #[test]
    fn one_bounded_jolt_per_touchdown() {
        let f = field();
        let fly = |t: &mut Touchdown, secs: f64, sink: f64| {
            for _ in 0..(secs / DT) as usize {
                assert_eq!(t.step(&f, false, sink, DT), None);
            }
        };
        let mut t = Touchdown::default();
        // Starts on the ground: no landing.
        assert_eq!(t.step(&f, true, 20.0, DT), None);
        fly(&mut t, 2.0, 100.0);
        // The hit slowed the ship before the contact flag came.
        assert_eq!(t.step(&f, false, 100.0, DT), None);
        let sink = t.step(&f, true, 0.0, DT).expect("a touchdown");
        assert_eq!((sink, f.jolt_speed(sink)), (100.0, f.jolt.max_speed));
        // Flicker on the feet.
        for i in 0..600 {
            assert_eq!(t.step(&f, i % 7 != 0, 50.0, DT), None, "tick {i}");
        }
        fly(&mut t, 2.0, 0.3);
        assert_eq!(t.step(&f, true, 0.3, DT), Some(0.3), "a soft landing is one too");
        assert_eq!(f.jolt_speed(0.3), 0.0);
        fly(&mut t, 2.0, f.jolt.free_sink + 1.0);
        let sink = t.step(&f, true, 0.0, DT).expect("a touchdown");
        assert!((f.jolt_speed(sink) - f.jolt.gain).abs() < 1e-9);
    }

    #[test]
    fn a_resting_case_gains_nothing_from_contact_noise() {
        let room = Room { walls: None };
        let mut b = resting(&room);
        let start = b.pos;
        for i in 0..1800 {
            // A grounded dynamic ship: its velocity jitters, so differences reach tens of m/s².
            let s = if i % 2 == 0 { 1.0 } else { -1.0 };
            let noise = DVec3::new(7.0 * s, 40.0 * s, -6.0 * s);
            step(&mut b, &room, field().through(noise));
            assert!(b.vel == DVec3::ZERO && b.pos == start, "tick {i}: {} {}", b.pos, b.vel);
        }
    }

    #[test]
    fn a_sliding_case_moves_along_the_deck_only() {
        let room = Room { walls: None };
        let mut b = resting(&room);
        for i in 0..120 {
            step(&mut b, &room, DVec3::X * 10.0);
            assert!(b.moving_vel().y.abs() < 0.5, "tick {i}: {}", b.moving_vel());
        }
        assert!(b.pos.x > 1.0, "it slid: {}", b.pos);
    }

    #[test]
    fn a_case_stays_in_a_closed_box_under_the_strongest_field() {
        let room = Room { walls: Some((1.95, 4.0)) };
        let mut b = resting(&room);
        let f = field();
        for i in 0..1800 {
            let s = if (i / 45) % 2 == 0 { 1.0 } else { -1.0 };
            if i % 120 == 0 {
                b.vel += DVec3::Y * f.jolt.max_speed;
                b.wake();
            }
            step(&mut b, &room, f.through(DVec3::new(1e4 * s, 1e4 * s, -1e4 * s)));
            assert!(b.pos.is_finite() && b.vel.is_finite() && b.vel.length() < 20.0, "tick {i}: {} {}", b.pos, b.vel);
            let r = b.rot();
            for (n, off) in room.planes() {
                assert!(b.pos.dot(n) - support(b.half, r, n) - off > -1e-6, "outside at tick {i}");
            }
            assert!(b.pos.y < 3.0, "tick {i}: {}", b.pos);
        }
    }

    #[test]
    fn a_jolt_lifts_a_resting_case_and_it_lands_once() {
        let room = Room { walls: None };
        let mut b = resting(&room);
        let start = b.pos.y;
        b.vel += DVec3::Y * 3.5;
        b.wake();
        let (mut top, mut hits) = (start, Vec::new());
        for _ in 0..180 {
            step(&mut b, &room, DVec3::ZERO);
            top = top.max(b.pos.y);
            if b.impact > 0.0 {
                hits.push(b.impact);
            }
        }
        assert!(top - start > 0.4, "hopped {}", top - start);
        assert!(hits.len() == 1 && (hits[0] - 3.5).abs() < 0.25, "{hits:?}");
    }

    #[test]
    fn sliding_on_the_deck_and_pressing_on_a_wall_are_not_impacts() {
        let room = Room { walls: Some((1.95, 4.0)) };
        let mut b = resting(&room);
        let push = DVec3::new(10.0, 0.0, 0.0);
        let mut hits = Vec::new();
        for i in 0..240 {
            step(&mut b, &room, push);
            if b.impact > 0.0 {
                hits.push((i, b.impact, b.pos.x));
                // Which wall, and where on it.
                assert!(b.impact_normal.distance(DVec3::NEG_X) < 1e-6, "{:?}", b.impact_normal);
                assert!((b.side_against(b.impact_normal).x - 1.95).abs() < 0.01, "{:?}", b.side_against(b.impact_normal));
            }
        }
        // One real hit, at the wall.
        assert_eq!(hits.len(), 1, "{hits:?}");
        assert!(hits[0].1 > 1.5 && hits[0].2 > 1.5, "{hits:?}");
    }
}

#[test]
fn case_look_follows_the_condition() {
    let c = cfg();
    let look = c.look;
    assert_eq!([1.0, look.battered_below, look.wrecked_below].map(|c| look.state(c)), [CaseState::Intact, CaseState::Intact, CaseState::Battered]);
    assert_eq!([look.battered_below - 1e-9, look.wrecked_below - 1e-9, 0.0].map(|c| look.state(c)), [CaseState::Battered, CaseState::Wrecked, CaseState::Wrecked]);
    // One hit into a wall shows on either case: 3.3 m/s (a burst across the hold) on the fragile
    // one, 5.6 m/s (a hard brake from cruise) on the bolts.
    let mut meter = fragility::ImpactMeter::new(c.fragile);
    let lost = meter.observe(3.3, 1.0 / 60.0).unwrap_or(0.0);
    assert_eq!(look.state(1.0 - lost), CaseState::Battered, "{lost}");
    assert_eq!(c.look_bolts.state(1.0 - impact_loss(&c, 5.6)), CaseState::Battered);
}
