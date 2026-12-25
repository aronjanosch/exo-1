//! The 60 t starter ship (`--handling=heavy`): what must not break, whatever the values are tuned to.
mod sc_common;
use flight_core::sc::{ModeCmds, ScShip};
use flight_core::{BodyState, FlightInput};
use glam::{DQuat, DVec2, DVec3};
use sc_common::*;

/// Every attitude and stick at speeds far past the air's cap: finite, and no G that kills the crew.
#[test]
fn any_attitude_at_any_speed_stays_finite_and_survivable() {
    for density in [0.05, 0.5, 1.0] {
        let env = Air { density, ..Default::default() };
        for v in [0.0, 1.0, 90.0, 480.0, 800.0] {
            for (i, axis) in [DVec3::X, DVec3::Y, DVec3::Z, DVec3::new(1.0, 1.0, 1.0).normalize()].into_iter().enumerate() {
                for turned in [0.3, 1.6, 3.0] {
                    for (decoupled, brake, power) in [(false, false, 1.0), (true, false, 1.0), (false, true, 1.0), (false, false, 0.0), (false, false, 0.3)] {
                        let mut s = ScShip::new(heavy());
                        s.set_power(power);
                        s.set_lift_first(power < 1.0);
                        let mut b = BodyState { pos: DVec3::Y * 900.0, lin_vel: DVec3::NEG_Z * v, rot: DQuat::from_axis_angle(axis, turned), ..Default::default() };
                        let input = FlightInput { turn: DVec2::new(1.0, if i % 2 == 0 { 1.0 } else { -1.0 }), roll: 1.0, brake, boost: true, ..thrust(DVec3::new(1.0, 1.0, -1.0)) };
                        fly(&mut s, &mut b, &input, &ModeCmds { decoupled, ..Default::default() }, &env, 3.0);
                        assert!(b.lin_vel.is_finite() && b.ang_vel.is_finite() && b.rot.is_finite(), "v {v} density {density}");
                        assert!(b.ang_vel.length() < 6.0, "spins at {} rad/s from {v} m/s", b.ang_vel.length());
                    }
                }
            }
        }
    }
}

/// The air alone takes energy from the ship, it never adds any.
#[test]
fn the_hull_never_pushes_along_the_motion() {
    let t = heavy();
    let hull = t.air.hull.as_ref().unwrap();
    for a in 0..36 {
        for b in 0..18 {
            let (a, b) = ((a as f64 * 10.0).to_radians(), (b as f64 * 10.0 - 90.0).to_radians());
            for speed in [10.0, 90.0, 480.0] {
                let v = speed * DVec3::new(a.sin() * b.cos(), b.sin(), a.cos() * b.cos());
                let (force, _) = hull.forces(v, DVec3::ZERO, 1.0);
                assert!(hull.accel(force, v, t.ship.mass).dot(v) < 0.0, "{v}: {force}");
            }
        }
    }
}

/// A turn in the air dies down instead of building up.
#[test]
fn the_hull_damps_every_turn() {
    let hull = heavy().air.hull.unwrap();
    for w in [DVec3::X, DVec3::Y, DVec3::Z] {
        for w in [w * 0.5, w * -0.5] {
            let (_, still) = hull.forces(DVec3::NEG_Z * 90.0, DVec3::ZERO, 1.0);
            let (_, turning) = hull.forces(DVec3::NEG_Z * 90.0, w, 1.0);
            assert!((turning - still).dot(w) < 0.0, "{w}");
        }
    }
}

/// Space held from the ground: the air on the belly must not tip the ship over on the way up.
#[test]
fn a_straight_climb_stays_level() {
    for kg in [0.0, 30_000.0] {
        let mut s = ScShip::new(heavy());
        s.set_cargo_mass(kg);
        let mut b = body_at(DVec3::Y * 5.0);
        fly(&mut s, &mut b, &thrust(DVec3::Y), &ModeCmds::default(), &Air::default(), 60.0);
        let tilt = (b.rot * DVec3::Y).angle_between(DVec3::Y).to_degrees();
        assert!(tilt < 2.0 && b.lin_vel.y > 10.0, "{kg} kg: tilt {tilt:.1} deg, climbs at {:.1} m/s", b.lin_vel.y);
    }
}

/// A turn carries a trace of the drift back into the pushed axis every step: a stop at zero on it switched
/// the thrust on and off 30 times a second, at up to 3 g. Nor may an engine quit from one step to the next.
#[test]
fn thrust_never_flickers_in_a_turn() {
    let mut s = ScShip::new(heavy());
    let mut b = BodyState { pos: DVec3::Y * 900.0, lin_vel: DVec3::new(34.0, -3.0, -139.0), ..Default::default() };
    let input = FlightInput { turn: DVec2::new(0.47, -0.59), ..thrust(DVec3::Y) };
    let (mut before, mut worst) = (None::<DVec3>, 0.0f64);
    for _ in 0..300 {
        let v = b.lin_vel;
        fly(&mut s, &mut b, &input, &ModeCmds::default(), &Space::default(), DT);
        let accel = (b.lin_vel - v) / DT;
        worst = worst.max(before.map_or(0.0, |a| (accel - a).length()));
        before = Some(accel);
    }
    assert!(worst < 8.0, "the push jumps by {worst:.1} m/s2 in one step");
}

/// A flat turn puts the nose ahead of the path; its side thrust must not carry the ship past the speed cap
/// (it did by a fifth). A thrust that takes a moment to die down leaves a few percent.
#[test]
fn a_flat_turn_keeps_the_speed_cap() {
    for (v, space) in [(150.0, true), (90.0, false)] {
        let mut s = ScShip::new(heavy());
        let mut b = BodyState { pos: DVec3::Y * 900.0, lin_vel: DVec3::NEG_Z * v, ..Default::default() };
        let input = FlightInput { turn: DVec2::new(0.0, 1.0), ..thrust(DVec3::NEG_Z) };
        let mut fastest = 0.0f64;
        for _ in 0..600 {
            if space { fly(&mut s, &mut b, &input, &ModeCmds::default(), &Space::default(), 0.1) } else { fly(&mut s, &mut b, &input, &ModeCmds::default(), &Air::default(), 0.1) }
            fastest = fastest.max(b.lin_vel.length());
        }
        println!("cap {v}: fastest {fastest:.1}, after a minute {:.1}", b.lin_vel.length());
        assert!(fastest < 1.05 * v, "{v} m/s became {fastest:.1}");
    }
}
