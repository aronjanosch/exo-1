//! How the ship answers the stick, without a window: turn and release, a pilot aiming at a point, a curve let go,
//! battery flight: `cargo run --release -p flight_core --example feel`.
#[path = "../tests/sc_common/mod.rs"]
mod sc_common;
use flight_core::sc::{ModeCmds, ScShip, ScTuning};
use flight_core::{BodyState, FlightInput, PlanetEnv};
use glam::{DQuat, DVec2, DVec3};
use sc_common::*;

fn at_speed(v: f64) -> BodyState {
    BodyState { pos: DVec3::Y * 900.0, lin_vel: DVec3::NEG_Z * v, ..Default::default() }
}

/// Stick on one axis (0 pitch, 1 yaw, 2 roll) for `hold` s, then let go.
fn stick(axis: usize, x: f64, base: FlightInput) -> FlightInput {
    match axis {
        0 => FlightInput { turn: DVec2::new(x, 0.0), ..base },
        1 => FlightInput { turn: DVec2::new(0.0, x), ..base },
        _ => FlightInput { roll: x, ..base },
    }
}

fn answer(t: &ScTuning, kg: f64, v: f64, axis: usize, hold: f64, e: &impl PlanetEnv) -> String {
    let mut s = ScShip::new(t.clone());
    s.set_cargo_mass(kg);
    let mut b = at_speed(v);
    let base = if v > 0.0 { thrust(DVec3::NEG_Z) } else { thrust(DVec3::ZERO) };
    let mut trace = vec![];
    let (mut angle, mut at_release, mut stop, mut back) = (0.0, 0.0, f64::NAN, 0.0f64);
    for n in 0..(12.0 / DT) as usize {
        let secs = n as f64 * DT;
        fly(&mut s, &mut b, &stick(axis, if secs < hold { 1.0 } else { 0.0 }, base), &ModeCmds::default(), e, DT);
        let w = (b.rot.inverse() * b.ang_vel).to_array()[axis];
        angle += w * DT;
        if secs < hold {
            trace.push((secs + DT, w));
            at_release = angle;
        } else {
            back = back.min(w);
            if w.abs() < 0.01 && stop.is_nan() { stop = secs + DT - hold; }
            if w.abs() >= 0.01 { stop = f64::NAN; }
        }
    }
    let peak = trace.iter().map(|p| p.1).fold(0.0, f64::max);
    let end = trace.last().unwrap().1;
    let reach = |k: f64| trace.iter().find(|p| p.1 >= k * peak).map_or(f64::NAN, |p| p.0);
    format!("peak {:.0} deg/s (end {:.0}), 10/50/90 % at {:.2}/{:.2}/{:.2} s, after release {:.1} deg in {:.2} s, back {:.1} deg/s", peak.to_degrees(), end.to_degrees(), reach(0.1), reach(0.5), reach(0.9), (angle - at_release).to_degrees(), stop, back.to_degrees())
}

/// A pilot who sees the error 0.2 s late moves the stick to point the nose `deg` aside: seconds until it stays within 1 deg.
fn aim(t: &ScTuning, v: f64, deg: f64, axis: usize, gain: f64, e: &impl PlanetEnv) -> String {
    let mut s = ScShip::new(t.clone());
    let mut b = at_speed(v);
    let base = if v > 0.0 { thrust(DVec3::NEG_Z) } else { thrust(DVec3::ZERO) };
    let target = if axis == 0 { DQuat::from_rotation_x(deg.to_radians()) } else { DQuat::from_rotation_y(deg.to_radians()) } * DVec3::NEG_Z;
    let mut seen = std::collections::VecDeque::from(vec![0.0; 12]);
    let (mut last, mut over) = (0.0, 0.0f64);
    let mut x = 0.0f64;
    for n in 0..(12.0 / DT) as usize {
        let l = b.rot.inverse() * target;
        let err = if axis == 0 { l.y.atan2(-l.z) } else { (-l.x).atan2(-l.z) };
        seen.push_back(err);
        // The hand moves the stick at most from the middle to the edge in 0.25 s.
        let want = (gain * seen.pop_front().unwrap()).clamp(-1.0, 1.0);
        x += (want - x).clamp(-4.0 * DT, 4.0 * DT);
        fly(&mut s, &mut b, &stick(axis, x, base), &ModeCmds::default(), e, DT);
        over = over.min(err);
        if err.to_degrees().abs() > 1.0 { last = n as f64 * DT; }
    }
    format!("{last:.1} s, {:.1} deg over", -over.to_degrees())
}

/// A turn held for `hold` s and let go: how long until the path follows the nose again, and what it cost.
fn curve(t: &ScTuning, v: f64, bank: f64, hold: f64, e: &impl PlanetEnv) -> String {
    let mut s = ScShip::new(t.clone());
    let mut b = at_speed(v);
    b.rot = DQuat::from_rotation_z(bank.to_radians());
    let axis = if bank == 0.0 { 1 } else { 0 };
    let (mut slip_max, mut settle, mut slow, mut nose, mut path) = (0.0f64, f64::NAN, v, 0.0, 0.0);
    for n in 0..(20.0 / DT) as usize {
        let secs = n as f64 * DT;
        fly(&mut s, &mut b, &stick(axis, if secs < hold { 1.0 } else { 0.0 }, thrust(DVec3::NEG_Z)), &ModeCmds::default(), e, DT);
        let n = b.rot * DVec3::NEG_Z;
        let slip = n.angle_between(b.lin_vel).to_degrees();
        slip_max = slip_max.max(slip);
        slow = slow.min(b.lin_vel.length());
        if secs < hold { nose = n.angle_between(DVec3::NEG_Z).to_degrees(); path = b.lin_vel.angle_between(DVec3::NEG_Z).to_degrees(); }
        else if slip > 3.0 { settle = f64::NAN } else if settle.is_nan() { settle = secs - hold }
    }
    format!("nose {nose:.0} path {path:.0} deg at release, slip up to {slip_max:.0}, path on the nose {settle:.1} s later, slowest {slow:.0} m/s")
}

/// Stick and W held until the nose, then the path, has come round by `deg`.
fn round(t: &ScTuning, v: f64, deg: f64, axis: usize, e: &impl PlanetEnv) -> String {
    let mut s = ScShip::new(t.clone());
    let mut b = at_speed(v);
    // In the air a pull goes sideways, not into the ground.
    b.rot = DQuat::from_rotation_z(if axis == 0 { 80f64.to_radians() } else { 0.0 });
    let (mut nose, mut path, mut slow, mut fast) = (f64::NAN, f64::NAN, v, v);
    let (mut turned, mut n0, mut secs) = (0.0, b.rot * DVec3::NEG_Z, 0.0);
    while path.is_nan() && secs < 40.0 {
        // The stick is let go in time, as a pilot does.
        let x = if nose.is_nan() { 1.0 } else { 0.0 };
        fly(&mut s, &mut b, &stick(axis, x, thrust(DVec3::NEG_Z)), &ModeCmds::default(), e, DT);
        secs += DT;
        let n = b.rot * DVec3::NEG_Z;
        turned += n.angle_between(n0).to_degrees();
        n0 = n;
        slow = slow.min(b.lin_vel.length());
        fast = fast.max(b.lin_vel.length());
        if nose.is_nan() && turned >= deg - 4.0 { nose = secs; }
        if b.lin_vel.angle_between(n).to_degrees() < 10.0 && !nose.is_nan() { path = secs; }
    }
    format!("nose {nose:.1} s, path {path:.1} s, {slow:.0} to {fast:.0} m/s, {:+.0} m", b.pos.y - 900.0)
}

fn battery(t: &ScTuning, v: f64, w: bool) -> String {
    let mut s = ScShip::new(t.clone());
    s.set_lift_first(true);
    let mut b = at_speed(v);
    b.pos.y = 80.0;
    let mut secs = 0.0;
    while b.pos.y > 0.0 && secs < 180.0 {
        s.set_power(0.3 - 0.08 * (secs / 20.0f64).min(1.0));
        fly(&mut s, &mut b, &thrust(if w { DVec3::NEG_Z } else { DVec3::ZERO }), &ModeCmds::default(), &Air::default(), DT);
        secs += DT;
    }
    format!("{secs:.0} s, {:.0} m far, {:.0} m high, sinking {:.0} m/s, {:.0} m/s", -b.pos.z, b.pos.y, -b.lin_vel.y, b.lin_vel.length())
}

fn main() {
    let (air, space) = (Air::default(), Space::default());
    for (name, t) in [("stock", tuning()), ("heavy", heavy())] {
        println!("== {name}");
        for (axis, what) in ["pitch", "yaw", "roll"].into_iter().enumerate() {
            println!("{what:5} rest,  held 0.1 s: {}", answer(&t, 0.0, 0.0, axis, 0.1, &space));
            println!("{what:5} rest,  held 2 s:   {}", answer(&t, 0.0, 0.0, axis, 2.0, &space));
            println!("{what:5} 85 air, held 2 s:  {}", answer(&t, 0.0, 85.0, axis, 2.0, &air));
            println!("{what:5} 145 space, 2 s:    {}", answer(&t, 0.0, 145.0, axis, 2.0, &space));
        }
        for gain in [2.0, 4.0] {
            for (v, e) in [(0.0, "space"), (145.0, "space"), (85.0, "air")] {
                let f = |deg, axis| if e == "air" { aim(&t, v, deg, axis, gain, &air) } else { aim(&t, v, deg, axis, gain, &space) };
                println!("aim, gain {gain}, {v} m/s {e}: 5 deg yaw {}, 30 deg yaw {}, 30 deg pitch {}", f(5.0, 1), f(30.0, 1), f(30.0, 0));
            }
        }
        for deg in [90.0, 180.0] {
            for (axis, what) in [(0, "pull"), (1, "yaw")] {
                println!("{what} {deg} deg: space 145: {} | air 85: {}", round(&t, 145.0, deg, axis, &space), round(&t, 85.0, deg, axis, &air));
            }
        }
        for hold in [1.0, 3.0] {
            println!("curve {hold} s, air flat:     {}", curve(&t, 85.0, 0.0, hold, &air));
            println!("curve {hold} s, air banked:   {}", curve(&t, 85.0, 70.0, hold, &air));
            println!("curve {hold} s, space flat:   {}", curve(&t, 145.0, 0.0, hold, &space));
            println!("curve {hold} s, space banked: {}", curve(&t, 145.0, 90.0, hold, &space));
        }
        for (v, w) in [(0.0, false), (60.0, false), (60.0, true), (85.0, true)] {
            println!("batteries from {v} m/s, W {w}: {}", battery(&t, v, w));
        }
    }
}
