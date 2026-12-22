//! `starter_ship_field` (#392): a fixed set of manoeuvres, each from the same start state, with
//! both delivery cases loose (small in front, then medium in front) and then secured on the deck
//! rails. It measures what the cases do and what the ship does, so two builds can be compared
//! row by row (`field_table.csv` and `field_table.md` in `--out`).
//!
//! Direct (test shortcuts, reported as such): before each manoeuvre the ship is placed level and
//! at rest with the same heading (on the ground, or above the take-off spot) and its flight state
//! is made new with a full boost charge; loose cases go back to their start poses; every case
//! gets condition 1.0 and a new fragility meter. For `cruise`, `wide_turn` and
//! `brake_from_cruise` the cases go back after the run-up, at cruise speed. Securing is F taps
//! through `Controls`; the flight is keys and the pad stick through `Controls`. Hover assist off
//! is set on the ship's modes (the same switch as its key).
//!
//! `drop_landing` also switches proximity assist off: with it on, the descent is cut near the
//! ground and `hard_landing` touches down at about 1 m/s.
//!
//! Each manoeuvre is measured over a fixed number of ticks, so its rows do not depend on when a
//! case comes to rest. The last columns count the case's slide starts and ends (`CaseSlide`).
use super::starter_ship_rails::{cases, deck_pose, f_at, floor_y, reset, spawn, spot_of, to_seat, MEDIUM_AT, SMALL_AT};
use super::warp::teleport_ship;
use super::*;
use bevy::ecs::message::{MessageCursor, Messages};
use crate::cargo::{CargoStats, Crate, Crates};
use crate::cargo_motion::{CaseSlide, SlidePhase, SlidingCases};
use crate::restraint::{CaseKind, CaseStruck, Fragile, Secured};
use flight_core::GroundRules;
use grab_core::fragility::ImpactMeter;
use std::fmt::Write as _;
use std::path::Path;

/// Loose start poses (ship x, z, yaw deg): mid hold, left of the stair, 5 m apart along z.
const FRONT: (f64, f64, f64) = (-0.8, 6.5, 0.0);
const BACK: (f64, f64, f64) = (-0.8, 11.5, 0.0);
/// Height of the airborne start (m): clear of the ground turbulence and of hills on the run.
const HIGH_M: f64 = 500.0;
/// W held this long from rest reaches the cruise speed (s).
const RUNUP_S: f64 = 6.0;
/// Pad stick deflection of the wide turn (raw, before dead zone and curve).
const WIDE_STICK: f32 = 0.2;
const SIZES: [&str; 2] = ["small", "medium"];

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Man {
    Takeoff,
    Runup,
    Cruise,
    WideTurn,
    SoftLanding,
    Sideways1s,
    Roll1s,
    YawTurn1s,
    SidewaysSustained,
    BrakeFromCruise,
    HardLanding,
    DropLanding,
    Hardest,
    // Only in `starter_ship_box`.
    Left1s,
    Left3s,
    Back1s,
    RightThenBrake,
    LeftThenBrake,
    /// Hard brake from a cruise held at 40 and 80 m/s with the speed limiter.
    BrakeFrom40,
    BrakeFrom80,
}

/// The manoeuvres of `starter_ship_box`.
const BOX: [Man; 13] = [
    Man::Runup,
    Man::Sideways1s,
    Man::Left1s,
    Man::SidewaysSustained,
    Man::Left3s,
    Man::Back1s,
    Man::YawTurn1s,
    Man::BrakeFromCruise,
    Man::RightThenBrake,
    Man::LeftThenBrake,
    Man::BrakeFrom40,
    Man::BrakeFrom80,
    Man::DropLanding,
];

/// The gentle rows, then medium, then hard.
const ALL: [Man; 13] = [
    Man::Takeoff,
    Man::Cruise,
    Man::WideTurn,
    Man::SoftLanding,
    Man::Runup,
    Man::Sideways1s,
    Man::Roll1s,
    Man::YawTurn1s,
    Man::SidewaysSustained,
    Man::BrakeFromCruise,
    Man::HardLanding,
    Man::DropLanding,
    Man::Hardest,
];

impl Man {
    fn name(self) -> &'static str {
        match self {
            Man::Takeoff => "takeoff",
            Man::Runup => "runup",
            Man::Cruise => "cruise",
            Man::WideTurn => "wide_turn",
            Man::SoftLanding => "soft_landing",
            Man::Sideways1s => "sideways_1s",
            Man::Roll1s => "roll_1s",
            Man::YawTurn1s => "yaw_turn_1s",
            Man::SidewaysSustained => "sideways_sustained",
            Man::BrakeFromCruise => "brake_from_cruise",
            Man::HardLanding => "hard_landing",
            Man::DropLanding => "drop_landing",
            Man::Hardest => "hardest",
            Man::Left1s => "left_1s",
            Man::Left3s => "left_3s",
            Man::Back1s => "back_1s",
            Man::RightThenBrake => "right_1s_then_brake",
            Man::LeftThenBrake => "left_1s_then_brake",
            Man::BrakeFrom40 => "brake_from_40",
            Man::BrakeFrom80 => "brake_from_80",
        }
    }

    /// Height of the start above the take-off spot (m); None: standing on it.
    fn height(self) -> Option<f64> {
        match self {
            Man::Takeoff => None,
            Man::SoftLanding => Some(6.0),
            Man::HardLanding | Man::DropLanding => Some(10.0),
            _ => Some(HIGH_M),
        }
    }

    /// Take-off starts on the ground, so only the landings have a first contact.
    fn lands(self) -> bool {
        matches!(self, Man::SoftLanding | Man::HardLanding | Man::DropLanding)
    }

    fn from_cruise(self) -> bool {
        matches!(self, Man::Cruise | Man::WideTurn | Man::BrakeFromCruise | Man::RightThenBrake | Man::LeftThenBrake | Man::BrakeFrom40 | Man::BrakeFrom80)
    }

    /// Share of the full cruise speed (120 m/s) the limiter holds in the run-up.
    fn limiter(self) -> f64 {
        match self {
            Man::BrakeFrom40 => 1.0 / 3.0,
            Man::BrakeFrom80 => 2.0 / 3.0,
            _ => 1.0,
        }
    }

    /// Measured time from the first key (s).
    fn window_s(self) -> f64 {
        match self {
            Man::Cruise => 3.0,
            Man::Takeoff => 8.0,
            Man::Runup | Man::WideTurn | Man::Sideways1s | Man::Roll1s | Man::YawTurn1s | Man::BrakeFromCruise | Man::Left1s | Man::Back1s | Man::BrakeFrom40 | Man::BrakeFrom80 => 6.0,
            Man::SidewaysSustained | Man::HardLanding | Man::DropLanding | Man::Hardest | Man::Left3s | Man::RightThenBrake | Man::LeftThenBrake => 8.0,
            Man::SoftLanding => 20.0,
        }
    }
}

#[derive(Clone, Copy, Default)]
struct CaseRow {
    moved_max: f64,
    moved_end: f64,
    impact: f64,
    hits: u32,
    lost: f64,
    t_move: Option<f64>,
    t_impact: Option<f64>,
    t_loss: Option<f64>,
    left: bool,
    nonfinite: bool,
    asleep_end: bool,
    felt: f64,
    felt_side: f64,
    felt_vert: f64,
    slide_starts: u32,
    slide_ends: u32,
}

#[derive(Clone, Copy, Default)]
struct ShipRow {
    speed_start: f64,
    speed_max: f64,
    speed_end: f64,
    acc_side: f64,
    acc_vert: f64,
    angvel: f64,
    angacc: f64,
    sink: Option<f64>,
    jolt: Option<f64>,
    field_stops: u64,
    boosted: bool,
}

struct Row {
    run: &'static str,
    man: Man,
    case: &'static str,
    place: &'static str,
    c: CaseRow,
    s: ShipRow,
}

/// The measurement of one manoeuvre while it runs.
struct Cur {
    ticks: u64,
    k: u64,
    ship: ShipRow,
    cases: [CaseRow; 2],
    start: [DVec3; 2],
    v: DVec3,
    w: DVec3,
    sinks: [f64; 4],
    vert: [f64; 4],
    grounded0: bool,
    contact_k: Option<u64>,
    stops0: u64,
    agl_top: f64,
    done_thrust: bool,
    slides: MessageCursor<CaseSlide>,
    struck: MessageCursor<CaseStruck>,
    /// Hardest hit of each case on junction box 1: speed, time, place.
    on_box: [Option<(f64, f64, DVec3)>; 2],
    /// The same for the whole wall it hangs on (box included).
    on_wall: [Option<(f64, f64, DVec3)>; 2],
}

#[derive(Resource, Default)]
struct Field {
    ground: Option<(DVec3, DQuat)>,
    cur: Option<Cur>,
    rows: Vec<Row>,
    boxes: Vec<String>,
}

/// Direct: level, at rest, same place and heading, new flight state. `height` above the take-off
/// spot; None: standing on it.
fn place_ship(w: &mut World, height: Option<f64>) {
    let (pos, rot) = w.resource::<Field>().ground.unwrap();
    let up = planet(w).up(pos);
    teleport_ship(w, pos + up * height.unwrap_or(0.02), rot);
    let ground = w.resource::<crate::tuning::Tuning>().ground.clone();
    with_ship(w, |s| {
        s.sc.reset_state();
        s.sc.drive.boost.charge = 1.0;
        s.ground = GroundRules::new(ground);
    });
}

/// Direct: a loose case back to its start pose; every case with full condition and a new meter.
pub(super) fn fresh_cases(w: &mut World, c: &Ctx, at: Option<[(f64, f64, f64); 2]>) {
    let ship = ship_e(w);
    let profile = w.resource::<crate::tuning::Tuning>().grab.fragile;
    for (k, e) in cases(c).into_iter().enumerate() {
        if let Some(at) = at {
            reset(w, e, SIZES[k], at[k]);
            let mut cr = w.get_mut::<Crate>(e).unwrap();
            cr.ship = Some(ship);
            cr.planet = None;
            cr.body.impact = 0.0;
        } else {
            w.get_mut::<Crate>(e).unwrap().condition = 1.0;
        }
        if w.get::<Fragile>(e).is_some() {
            w.entity_mut(e).insert(Fragile(ImpactMeter::new(profile)));
        }
    }
}

/// The controls of tick `k` of the manoeuvre. Everything not named is released.
fn steer(w: &mut World, man: Man, k: u64, dt: f64, cur: &mut Cur) {
    let t = k as f64 * dt;
    let grounded = with_ship(w, |s| s.grounded);
    let speed = ship_vel(w).length();
    let ship = ship_frame_of(w);
    let pl = planet(w);
    let agl = pl.above_ground(ship.origin);
    let sink = (-ship_vel(w).dot(pl.up(ship.origin))).max(0.0);
    let mut held: Vec<KeyCode> = Vec::new();
    let mut yaw = 0.0f32;
    match man {
        Man::Takeoff => {
            cur.done_thrust |= agl > 20.0;
            if !cur.done_thrust {
                held.push(KeyCode::Space);
            }
        }
        Man::Runup | Man::Cruise => held.push(KeyCode::KeyW),
        Man::WideTurn => {
            held.push(KeyCode::KeyW);
            if t < 4.0 {
                yaw = WIDE_STICK;
            }
        }
        // Short holds of Ctrl with hover assist on; near the ground the landing feet settle it.
        Man::SoftLanding => {
            cur.done_thrust |= grounded || agl < 0.5;
            if !cur.done_thrust && sink < 0.2 {
                held.push(KeyCode::ControlLeft);
            }
        }
        Man::Sideways1s if t < 1.0 => held.push(KeyCode::KeyD),
        Man::Roll1s if t < 1.0 => held.push(KeyCode::KeyE),
        Man::YawTurn1s if t < 1.0 => yaw = 1.0,
        Man::SidewaysSustained if t < 5.0 => held.push(if (t as u64).is_multiple_of(2) { KeyCode::KeyD } else { KeyCode::KeyA }),
        Man::BrakeFromCruise | Man::BrakeFrom40 | Man::BrakeFrom80 => {
            cur.done_thrust |= speed < 0.5;
            if !cur.done_thrust {
                held.push(KeyCode::KeyX);
            }
        }
        Man::HardLanding => {
            cur.done_thrust |= grounded;
            if !cur.done_thrust {
                held.push(KeyCode::ControlLeft);
            }
        }
        Man::Left1s if t < 1.0 => held.push(KeyCode::KeyA),
        Man::Left3s if t < 3.0 => held.push(KeyCode::KeyA),
        Man::Back1s if t < 1.0 => held.push(KeyCode::KeyS),
        Man::RightThenBrake if t < 1.0 => held.extend([KeyCode::KeyW, KeyCode::KeyD]),
        Man::LeftThenBrake if t < 1.0 => held.extend([KeyCode::KeyW, KeyCode::KeyA]),
        Man::RightThenBrake | Man::LeftThenBrake => {
            cur.done_thrust |= speed < 0.5;
            if !cur.done_thrust {
                held.push(KeyCode::KeyX);
            }
        }
        Man::Hardest if t < 3.0 => held.extend([KeyCode::ShiftLeft, KeyCode::KeyD, KeyCode::KeyE]),
        _ => {}
    }
    let mut c = w.resource_mut::<Controls>();
    c.held.clear();
    c.held.extend(held);
    c.pad_axes.clear();
    if yaw != 0.0 {
        c.pad_axes.insert(GamepadAxis::RightStickX, yaw);
    }
}

struct Body {
    pos: DVec3,
    impact: f64,
    condition: f64,
    in_ship: bool,
    finite: bool,
    asleep: bool,
}

fn body(w: &mut World, e: Entity) -> Body {
    let ship = ship_e(w);
    let c = w.get::<Crate>(e).expect("case");
    let in_ship = c.ship == Some(ship);
    Body {
        pos: c.body.pos,
        impact: c.body.impact,
        condition: c.condition,
        in_ship,
        finite: c.body.pos.is_finite() && c.body.vel.is_finite() && c.condition.is_finite(),
        asleep: c.body.asleep,
    }
}

/// Junction box 1 with its foot, as drawn in geometry.json (ship frame).
const JB1: (DVec3, DVec3) = (DVec3::new(-3.05, 1.2, 4.1), DVec3::new(-2.15, 2.55, 4.39));

/// The struck surface is the box's: its front or a flank, not the wall behind or the deck.
fn touches_box(s: &CaseStruck, half: DVec3) -> bool {
    if s.normal.y.abs() > 0.5 {
        return false;
    }
    let (lo, hi) = (JB1.0 - DVec3::splat(0.04), JB1.1 + DVec3::splat(0.04));
    // `at` is the middle of the case's side: the side reaches half a case along the surface.
    let across = DVec3::new(1.0 - s.normal.x.abs(), 1.0, 1.0 - s.normal.z.abs()).max(DVec3::ZERO) * half;
    let over = (s.at + across).cmpge(lo).all() && (s.at - across).cmple(hi).all();
    over && (s.normal.z < 0.5 || s.at.z > 4.3)
}

/// The port half of the hold's forward bulkhead (x -3.6 to -0.8, its hold side at z 4.1).
fn touches_wall(s: &CaseStruck, half: DVec3) -> bool {
    s.normal.z > 0.9 && (4.0..4.45).contains(&s.at.z) && s.at.x + half.x > -3.6 && s.at.x - half.x < -0.8
}

/// One tick of the measurement: what the last tick did to the ship and the cases.
fn sample(w: &mut World, c: &Ctx, man: Man, cur: &mut Cur) {
    let e = ship_e(w);
    let (dt, k) = (c.dt, cur.k);
    let t = k as f64 * dt;
    let v = w.get::<LinearVelocity>(e).unwrap().0;
    let om = w.get::<AngularVelocity>(e).unwrap().0;
    let com = w.get::<CenterOfMass>(e).unwrap().0.as_dvec3();
    let f = ship_frame_of(w);
    let up = planet(w).up(f.origin);
    let sink = (-v.dot(up)).max(0.0);
    let grounded = with_ship(w, |s| s.grounded);
    cur.ship.boosted |= with_ship(w, |s| s.boost_active());
    let (acc, alpha) = if k > 0 { ((v - cur.v) / dt, (om - cur.w) / dt) } else { (DVec3::ZERO, DVec3::ZERO) };
    (cur.v, cur.w) = (v, om);
    let local = f.rot.inverse() * acc;
    let s = &mut cur.ship;
    if k == 0 {
        s.speed_start = v.length();
    }
    s.speed_max = s.speed_max.max(v.length());
    s.speed_end = v.length();
    s.acc_side = s.acc_side.max(local.x.hypot(local.z));
    s.acc_vert = s.acc_vert.max(local.y.abs());
    s.angvel = s.angvel.max(om.length());
    s.angacc = s.angacc.max(alpha.length());
    cur.sinks = [cur.sinks[1], cur.sinks[2], cur.sinks[3], sink];
    cur.vert = [cur.vert[1], cur.vert[2], cur.vert[3], local.y.abs()];
    if grounded && !cur.grounded0 && cur.contact_k.is_none() && man.lands() {
        cur.contact_k = Some(k);
        // The contact flag comes a tick or two after the impact: look back a few ticks.
        s.sink = Some(cur.sinks.into_iter().fold(0.0, f64::max));
        s.jolt = Some(cur.vert.into_iter().fold(0.0, f64::max));
    } else if cur.contact_k.is_some_and(|at| k - at <= 15) {
        s.jolt = s.jolt.map(|j| j.max(local.y.abs()));
    }
    cur.grounded0 = grounded;
    cur.agl_top = cur.agl_top.max(planet(w).above_ground(f.origin));
    let com_w = f.to_world(com);
    let slides: Vec<CaseSlide> = cur.slides.read(w.resource::<Messages<CaseSlide>>()).copied().collect();
    // What is buffered at the first tick is from before the manoeuvre.
    if k > 0 {
        for (i, ent) in cases(c).into_iter().enumerate() {
            let count = |p: SlidePhase| slides.iter().filter(|s| s.case == ent && s.phase == p).count() as u32;
            cur.cases[i].slide_starts += count(SlidePhase::Start);
            cur.cases[i].slide_ends += count(SlidePhase::End);
        }
    }
    let struck: Vec<CaseStruck> = cur.struck.read(w.resource::<Messages<CaseStruck>>()).copied().collect();
    if k > 0 {
        for (i, ent) in cases(c).into_iter().enumerate() {
            let half = w.get::<Crate>(ent).unwrap().body.half;
            for s in struck.iter().filter(|s| s.case == ent) {
                let hit = Some((s.speed, t, s.at));
                let on_box = touches_box(s, half);
                if on_box && cur.on_box[i].is_none_or(|o| s.speed > o.0) {
                    cur.on_box[i] = hit;
                }
                if (on_box || touches_wall(s, half)) && cur.on_wall[i].is_none_or(|o| s.speed > o.0) {
                    cur.on_wall[i] = hit;
                }
            }
        }
    }
    for (i, ent) in cases(c).into_iter().enumerate() {
        let b = body(w, ent);
        let r = &mut cur.cases[i];
        r.nonfinite |= !b.finite;
        r.left |= !b.in_ship;
        r.asleep_end = b.asleep;
        if k == 0 {
            continue;
        }
        if b.in_ship {
            let d = b.pos.distance(cur.start[i]);
            r.moved_max = r.moved_max.max(d);
            r.moved_end = d;
            if d > 0.01 {
                r.t_move.get_or_insert(t);
            }
            // What a point of the ship at the case feels: -(a + alpha x r + w x (w x r)).
            let arm = f.to_world(b.pos) - com_w;
            let felt = f.rot.inverse() * -(acc + alpha.cross(arm) + om.cross(om.cross(arm)));
            r.felt = r.felt.max(felt.length());
            r.felt_side = r.felt_side.max(felt.x.hypot(felt.z));
            r.felt_vert = r.felt_vert.max(felt.y.abs());
        }
        r.impact = r.impact.max(b.impact);
        if b.impact > 0.25 {
            r.hits += 1;
            r.t_impact.get_or_insert(t);
        }
        r.lost = 1.0 - b.condition;
        if r.lost > 1e-12 {
            r.t_loss.get_or_insert(t);
        }
    }
    cur.ship.field_stops = w.resource::<CargoStats>().field_stops - cur.stops0;
}

fn measure(run: &'static str, man: Man, places: [&'static str; 2]) -> Step {
    Box::new(move |w, c| {
        if c.t == 0.0 {
            begin(w, c, &format!("{run}: {}", man.name()));
            with_ship(w, |s| {
                s.sc.modes.grav_comp = !matches!(man, Man::HardLanding | Man::DropLanding);
                s.sc.modes.proximity = man != Man::DropLanding;
            });
            let seated = with_player(w, |p| p.seated);
            check(c, seated, format!("{run} {}: pilot seated", man.name()));
            let start = cases(c).map(|e| body(w, e).pos);
            let grounded0 = with_ship(w, |s| s.grounded);
            let stops0 = w.resource::<CargoStats>().field_stops;
            w.resource_mut::<Field>().cur = Some(Cur {
                ticks: (man.window_s() / c.dt).round() as u64,
                k: 0,
                ship: ShipRow::default(),
                cases: [CaseRow::default(); 2],
                start,
                v: DVec3::ZERO,
                w: DVec3::ZERO,
                sinks: [0.0; 4],
                vert: [0.0; 4],
                grounded0,
                contact_k: None,
                stops0,
                agl_top: 0.0,
                done_thrust: false,
                slides: MessageCursor::default(),
                struck: MessageCursor::default(),
                on_box: [None; 2],
                on_wall: [None; 2],
            });
        }
        let mut cur = w.resource_mut::<Field>().cur.take().unwrap();
        sample(w, c, man, &mut cur);
        if cur.k < cur.ticks {
            steer(w, man, cur.k, c.dt, &mut cur);
            cur.k += 1;
            w.resource_mut::<Field>().cur = Some(cur);
            return false;
        }
        release_all(w);
        with_ship(w, |s| (s.sc.modes.grav_comp, s.sc.modes.proximity) = (true, true));
        finish(w, c, run, man, places, cur);
        true
    })
}

fn release_all(w: &mut World) {
    let mut c = w.resource_mut::<Controls>();
    c.held.clear();
    c.pad_axes.clear();
}

fn finish(w: &mut World, c: &mut Ctx, run: &'static str, man: Man, places: [&'static str; 2], cur: Cur) {
    let n = format!("{run} {}", man.name());
    let s = cur.ship;
    let finite = [s.speed_max, s.acc_side, s.acc_vert, s.angvel, s.angacc].iter().all(|x| x.is_finite()) && cur.cases.iter().all(|r| !r.nonfinite);
    check(c, finite, format!("{n}: all numbers finite"));
    let here = cases(c).map(|e| w.get::<Crate>(e).is_some().then(|| body(w, e).in_ship));
    check(c, here == [Some(true); 2], format!("{n}: both cases still aboard ({here:?})"));
    if run == "secured" {
        let worst = cur.cases.iter().map(|r| r.moved_max).fold(0.0, f64::max);
        check(c, worst < 0.002, format!("{n}: secured cases stay put ({:.3} mm)", worst * 1e3));
    }
    let (ok, what) = match man {
        Man::Takeoff => (cur.agl_top >= 20.0, format!("climbed to {:.1} m", cur.agl_top)),
        Man::Runup => (s.speed_start < 1.0 && s.speed_end > 60.0, format!("{:.1} to {:.1} m/s", s.speed_start, s.speed_end)),
        Man::Cruise => (s.speed_start > 60.0 && s.acc_side < 2.0, format!("{:.1} m/s, ship accel {:.2} m/s2", s.speed_start, s.acc_side)),
        Man::WideTurn => (s.speed_start > 60.0 && s.angvel > 0.02, format!("{:.1} m/s, turn {:.3} rad/s", s.speed_start, s.angvel)),
        Man::SoftLanding => (s.sink.is_some_and(|v| v <= 0.55), format!("contact at {:?} m/s sink", s.sink)),
        Man::Sideways1s | Man::SidewaysSustained => (s.acc_side > 10.0, format!("sideways {:.1} m/s2", s.acc_side)),
        Man::Roll1s | Man::YawTurn1s => (s.angvel > 0.5, format!("turn {:.2} rad/s", s.angvel)),
        Man::BrakeFromCruise => (s.speed_start > 60.0 && s.speed_end < 1.0, format!("{:.1} to {:.2} m/s", s.speed_start, s.speed_end)),
        // Proximity assist cuts the descent even with hover assist off, so this one is slow today.
        Man::HardLanding => (s.sink.is_some_and(|v| v > 0.8), format!("contact at {:?} m/s sink", s.sink)),
        Man::DropLanding => (s.sink.is_some_and(|v| v > 8.0), format!("contact at {:?} m/s sink", s.sink)),
        Man::Left1s | Man::Left3s | Man::Back1s => (s.acc_side > 5.0, format!("accel {:.1} m/s2", s.acc_side)),
        Man::RightThenBrake | Man::LeftThenBrake => (s.speed_start > 60.0 && s.speed_end < 1.0, format!("{:.1} to {:.2} m/s", s.speed_start, s.speed_end)),
        Man::BrakeFrom40 | Man::BrakeFrom80 => ((s.speed_start - 120.0 * man.limiter()).abs() < 6.0 && s.speed_end < 1.0, format!("{:.1} to {:.2} m/s", s.speed_start, s.speed_end)),
        Man::Hardest => (s.boosted && s.acc_side > 10.0 && s.angvel > 1.0, format!("boost {}, sideways {:.1} m/s2, roll {:.2} rad/s", s.boosted, s.acc_side, s.angvel)),
    };
    check(c, ok, format!("{n}: the manoeuvre happened ({what})"));
    let events = cur.cases.map(|r| (r.slide_starts, r.slide_ends));
    if matches!(man, Man::Takeoff | Man::Cruise | Man::WideTurn | Man::SoftLanding) {
        check(c, events.iter().all(|e| e.0 == 0), format!("{n}: no slide starts (starts, ends per case {events:?})"));
    }
    let still_sliding = w.resource::<SlidingCases>().0.len();
    check(c, still_sliding == 0, format!("{n}: no case left sliding ({still_sliding}; starts, ends {events:?})"));
    let masses = cases(c).map(|e| w.get::<Crate>(e).unwrap().body.mass);
    let mut f = w.resource_mut::<Field>();
    for i in 0..2 {
        let show = |h: Option<(f64, f64, DVec3)>| h.map_or("-,-,-,-".to_string(), |(v, t, at)| format!("{v:.2},{:.0},{t:.2},{:.2}/{:.2}/{:.2}", 0.5 * masses[i] * v * v, at.x, at.y, at.z));
        let hit = format!("{},{}", show(cur.on_box[i]), show(cur.on_wall[i]));
        f.boxes.push(format!("{},{},{},{},{hit},{:.2}", man.name(), places[i], SIZES[i], masses[i], cur.cases[i].impact));
    }
    for (i, case) in SIZES.into_iter().enumerate() {
        f.rows.push(Row { run, man, case, place: places[i], c: cur.cases[i], s });
    }
    end(w, c, format!("{:.1} s measured", man.window_s()));
}

/// Direct: to the take-off spot from anywhere. The ground there may be gone after a far flight
/// (patches load on threads in wall time): wait above it until it is back.
fn ground_ready(s: &mut Vec<Step>) {
    s.push(Box::new(|w, _| {
        release_all(w);
        place_ship(w, Some(10.0));
        true
    }));
    s.push(Box::new(|w, c| {
        let ready = w.resource::<Ring>().pending() == 0 && w.get_resource::<crate::terrain::Terrain>().is_none_or(|t| t.pending == 0);
        c.t >= 5.0 && (ready || c.t > 30.0)
    }));
}

/// The same start state, then the manoeuvre. `at` None: the cases are secured and stay.
fn manoeuvre(s: &mut Vec<Step>, run: &'static str, man: Man, at: Option<[(f64, f64, f64); 2]>, places: [&'static str; 2]) {
    if man.height().is_none_or(|h| h < HIGH_M) {
        ground_ready(s);
    }
    s.push(Box::new(move |w, _| {
        release_all(w);
        place_ship(w, man.height());
        with_ship(w, |s| s.sc.modes.limiter = man.limiter());
        true
    }));
    s.push(wait(2.0));
    if man.from_cruise() {
        s.push(hold_keys(&[KeyCode::KeyW], RUNUP_S));
    }
    s.push(Box::new(move |w, c| {
        fresh_cases(w, c, at);
        true
    }));
    s.push(wait(1.5));
    s.push(measure(run, man, places));
}

/// Holds `ks` for `secs` and leaves them held for the next steps.
fn hold_keys(ks: &'static [KeyCode], secs: f64) -> Step {
    Box::new(move |w, c| {
        keys(w, ks, true);
        c.t >= secs
    })
}

fn opt(x: Option<f64>) -> String {
    x.map_or(String::new(), |v| format!("{v:.3}"))
}

fn csv(rows: &[Row]) -> String {
    let mut out = String::from("run,manoeuvre,case,place,moved_max_mm,moved_end_mm,impact_max_mps,hits,condition_lost,t_move_s,t_impact_s,t_loss_s,left_hull,nonfinite,asleep_end,felt_mps2,felt_side_mps2,felt_vert_mps2,ship_speed_start_mps,ship_speed_max_mps,ship_acc_side_mps2,ship_acc_vert_mps2,ship_angvel_radps,ship_angacc_radps2,ship_sink_mps,ship_jolt_mps2,field_stops,slide_starts,slide_ends\n");
    for r in rows {
        let (c, s) = (&r.c, &r.s);
        let _ = writeln!(
            out,
            "{},{},{},{},{:.1},{:.1},{:.3},{},{:.4},{},{},{},{},{},{},{:.2},{:.2},{:.2},{:.2},{:.2},{:.2},{:.2},{:.3},{:.2},{},{},{},{},{}",
            r.run, r.man.name(), r.case, r.place, c.moved_max * 1e3, c.moved_end * 1e3, c.impact, c.hits, c.lost, opt(c.t_move), opt(c.t_impact), opt(c.t_loss), c.left as u8, c.nonfinite as u8, c.asleep_end as u8, c.felt, c.felt_side, c.felt_vert, s.speed_start, s.speed_max, s.acc_side, s.acc_vert, s.angvel, s.angacc, opt(s.sink), opt(s.jolt), s.field_stops, c.slide_starts, c.slide_ends
        );
    }
    out
}

fn markdown(rows: &[Row]) -> String {
    const COLS: [(&str, &str, &str); 6] = [
        ("loose_a", "small", "loose front small"),
        ("loose_a", "medium", "loose back medium"),
        ("loose_b", "medium", "loose front medium"),
        ("loose_b", "small", "loose back small"),
        ("secured", "small", "secured front small"),
        ("secured", "medium", "secured back medium"),
    ];
    let mut out = String::from("# starter_ship_field\n\nCell: largest displacement against the deck / peak impact speed / condition lost / time of the first impact.\n\n| manoeuvre |");
    for (.., head) in COLS {
        let _ = write!(out, " {head} |");
    }
    out += "\n|---|---|---|---|---|---|---|\n";
    let find = |man: Man, run: &str, case: &str| rows.iter().find(|r| r.man == man && r.run == run && r.case == case);
    for man in ALL {
        let _ = write!(out, "| {} |", man.name());
        for (run, case, _) in COLS {
            match find(man, run, case) {
                Some(r) => {
                    let hit = r.c.t_impact.map_or("-".to_string(), |t| format!("{t:.2} s"));
                    let _ = write!(out, " {:.0} mm / {:.1} m/s / {:.2} / {hit}{} |", r.c.moved_max * 1e3, r.c.impact, r.c.lost, if r.c.left { " LEFT" } else { "" });
                }
                None => out += " |",
            }
        }
        out += "\n";
    }
    out += "\nShip peaks (run loose_a). Felt: at the two case places, ship motion only, no gravity.\n\n| manoeuvre | speed max m/s | accel side m/s² | accel vert m/s² | turn rad/s | turn accel rad/s² | felt front / back m/s² | sink m/s | jolt m/s² | stern field stops |\n|---|---|---|---|---|---|---|---|---|---|\n";
    for man in ALL {
        let (Some(a), Some(b)) = (find(man, "loose_a", "small"), find(man, "loose_a", "medium")) else { continue };
        let s = a.s;
        let dash = |x: Option<f64>| x.map_or("-".to_string(), |v| format!("{v:.2}"));
        let _ = writeln!(out, "| {} | {:.1} | {:.1} | {:.1} | {:.2} | {:.1} | {:.1} / {:.1} | {} | {} | {} |", man.name(), s.speed_max, s.acc_side, s.acc_vert, s.angvel, s.angacc, a.c.felt, b.c.felt, dash(s.sink), dash(s.jolt), s.field_stops);
    }
    out
}

fn secure_both(s: &mut Vec<Step>) {
    ground_ready(s);
    s.push(Box::new(|w, c| {
        place_ship(w, None);
        if with_player(w, |p| p.seated) {
            tap(w, KeyCode::KeyF);
        }
        c.report.push("secured run: walker up from the seat (F)".into());
        true
    }));
    s.push(wait(2.0));
    s.push(Box::new(|w, c| {
        fresh_cases(w, c, Some([SMALL_AT, MEDIUM_AT]));
        true
    }));
    s.push(at_rest("secured run: cases on the rail spots"));
    f_at(s, "small", "secure: F at the small case locks it on the fore spot", |w, e| spot_of(w, e).as_deref() == Some("fore"));
    f_at(s, "medium", "secure: F at the medium case locks it on the aft spot", |w, e| spot_of(w, e).as_deref() == Some("aft"));
    to_seat(s, "secured");
    s.push(Box::new(|w, c| {
        let ok = cases(c).iter().all(|e| w.get::<Secured>(*e).is_some());
        check(c, ok, "secured run: both cases secured".into());
        true
    }));
}

fn at_rest(what: &'static str) -> Step {
    Box::new(move |w, c| {
        let ok = cases(c).iter().all(|e| w.get::<Crate>(*e).is_some_and(|k| k.body.asleep));
        if ok && c.t > 0.5 || c.t > 5.0 {
            check(c, ok, format!("{what}: both at rest"));
            return true;
        }
        false
    })
}

pub fn steps(s: &mut Vec<Step>, dir: &Path) {
    s.push(settle());
    s.push(Box::new(|w, c| {
        let sm = spawn(w, "small", CaseKind::Instrument, SMALL_AT);
        let md = spawn(w, "medium", CaseKind::Hardware, MEDIUM_AT);
        c.v.insert("small", sm.to_bits() as f64);
        c.v.insert("medium", md.to_bits() as f64);
        let f = ship_frame_of(w);
        w.insert_resource(Field { ground: Some((f.origin, f.rot)), ..default() });
        let sizes = w.resource::<Crates>().0.clone();
        let deck = floor_y(w);
        // The hold is flat, so a start pose depends on the case's size only.
        let gap = deck_pose(w, "medium", BACK).0.z - deck_pose(w, "small", FRONT).0.z;
        c.report.push(format!("setup (direct): small instrument case {:?} m and medium bolts case {:?} m spawned; deck at y {deck:.2}; loose places {gap:.1} m apart along z", sizes.get("small").map(|s| s.extents), sizes.get("medium").map(|s| s.extents)));
        true
    }));
    to_seat(s, "loose");
    for (run, at, places) in [("loose_a", [FRONT, BACK], ["front", "back"]), ("loose_b", [BACK, FRONT], ["back", "front"])] {
        for man in ALL {
            manoeuvre(s, run, man, Some(at), places);
        }
    }
    secure_both(s);
    for man in ALL {
        manoeuvre(s, "secured", man, None, ["front", "back"]);
    }
    let dir = dir.to_path_buf();
    s.push(Box::new(move |w, c| {
        let f = w.resource::<Field>();
        let (csv, md) = (csv(&f.rows), markdown(&f.rows));
        for l in csv.lines() {
            println!("TABLE {l}");
        }
        let wrote = std::fs::create_dir_all(&dir).and_then(|()| std::fs::write(dir.join("field_table.csv"), &csv)).and_then(|()| std::fs::write(dir.join("field_table.md"), &md));
        check(c, wrote.is_ok() && f.rows.len() == ALL.len() * 3 * 2, format!("table written: {} rows ({wrote:?})", f.rows.len()));
        true
    }));
}

/// `starter_ship_box` (#395): from which places which ordinary manoeuvre brings a loose case into
/// junction box 1, and how fast.
pub fn box_steps(s: &mut Vec<Step>, dir: &Path) {
    type At = (f64, f64, f64);
    /// Two places used at once, apart from each other.
    const PAIRS: [([At; 2], [&str; 2]); 3] = [
        ([SMALL_AT, (-0.8, 11.5, 0.0)], ["port_rail_fore", "mid_back"]),
        ([(-0.8, 6.5, 0.0), MEDIUM_AT], ["mid_front", "port_rail_aft"]),
        ([(0.4, 7.0, 0.0), (0.4, 11.5, 0.0)], ["beside_stair_front", "beside_stair_back"]),
    ];
    s.push(settle());
    s.push(Box::new(|w, c| {
        let sm = spawn(w, "small", CaseKind::Instrument, SMALL_AT);
        let md = spawn(w, "medium", CaseKind::Hardware, MEDIUM_AT);
        c.v.insert("small", sm.to_bits() as f64);
        c.v.insert("medium", md.to_bits() as f64);
        let f = ship_frame_of(w);
        w.insert_resource(Field { ground: Some((f.origin, f.rot)), ..default() });
        true
    }));
    to_seat(s, "loose");
    for (at, names) in PAIRS {
        for man in BOX {
            manoeuvre(s, "box", man, Some(at), names);
            manoeuvre(s, "box", man, Some([at[1], at[0]]), [names[1], names[0]]);
        }
    }
    let dir = dir.to_path_buf();
    s.push(Box::new(move |w, c| {
        let rows = &w.resource::<Field>().boxes;
        let csv = format!("manoeuvre,place,case,mass_kg,box_mps,box_j,box_t_s,box_at,wall_mps,wall_j,wall_t_s,wall_at,hardest_any_mps\n{}\n", rows.join("\n"));
        for l in csv.lines() {
            println!("BOX {l}");
        }
        let wrote = std::fs::create_dir_all(&dir).and_then(|()| std::fs::write(dir.join("box_table.csv"), &csv));
        check(c, wrote.is_ok(), format!("table written ({wrote:?})"));
        true
    }));
}
