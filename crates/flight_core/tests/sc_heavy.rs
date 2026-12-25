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
