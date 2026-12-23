//! "Hold Ctrl and it lands" (#388): near the ground the down stick alone also levels the ship.
mod sc_common;

use flight_core::sc::{ModeCmds, ScShip};
use flight_core::{BodyState, Field, FlightInput, PlanetEnv};
use glam::{DQuat, DVec2, DVec3};
use sc_common::{body_at, tuning, DT};

const R: f64 = 5000.0;

struct Round(Field);

impl PlanetEnv for Round {
    fn to_planet(&self, world: DVec3) -> DVec3 {
        world
    }
    fn radius(&self) -> f64 {
        R
    }
    fn height_at(&self, _dir: DVec3) -> f64 {
        0.0
    }
    fn field(&self) -> &Field {
        &self.0
    }
}

fn down() -> FlightInput {
    FlightInput { thrust: DVec3::NEG_Y, piloted: true, ..FlightInput::default() }
}

fn tick(s: &mut ScShip, b: &mut BodyState, input: &FlightInput, env: &Round) {
    let out = s.step(b, input, &ModeCmds::default(), env, DT);
    (b.lin_vel, b.ang_vel) = (out.lin_vel, out.ang_vel);
    b.integrate(DT);
}

fn tilt(b: &BodyState) -> f64 {
    (b.rot * DVec3::Y).angle_between(b.pos.normalize()).to_degrees()
}

/// What the supply gives after `t` seconds: whole, one hit, burnt out, batteries.
const SUPPLY: [(&str, fn(f64) -> f64); 4] = [("whole", |_| 1.0), ("hit", |_| 0.734), ("burnt out", |_| 0.35), ("batteries", |t| 0.30 - 0.08 * (t / 21.0).min(1.0))];

#[test]
fn the_down_key_alone_puts_a_tilted_ship_on_its_feet() {
    let env = Round(Field::default());
    let (pitch, roll) = (|d: f64| DQuat::from_rotation_x(d.to_radians()), |d: f64| DQuat::from_rotation_z(d.to_radians()));
    let attitudes = [("level", DQuat::IDENTITY), ("nose up 12", pitch(12.0)), ("nose down 12", pitch(-12.0)), ("roll 12", roll(12.0)), ("nose up 25", pitch(25.0)), ("roll 25", roll(-25.0)), ("both 20", pitch(20.0) * roll(20.0))];
    let mut bad = Vec::new();
    for (what, power) in SUPPLY {
        for height in [100.0, 500.0] {
            for (name, rot) in attitudes {
                for speed in [0.0, 9.0, 60.0] {
                    let (mut s, mut b) = (ScShip::new(tuning()), body_at(DVec3::Y * (R + height)));
                    s.set_lift_first(true);
                    (b.rot, b.lin_vel) = (rot, DVec3::NEG_Z * speed);
                    let (mut t, mut spin, mut level_at) = (0.0, 0.0f64, f64::NAN);
                    // The feet touch before the centre does.
                    while b.pos.length() > R + 2.0 && t < 120.0 {
                        s.set_power(power(t));
                        tick(&mut s, &mut b, &down(), &env);
                        t += DT;
                        spin = spin.max(b.ang_vel.length());
                        level_at = if tilt(&b) > 2.0 { f64::NAN } else if level_at.is_nan() { b.pos.length() - R } else { level_at };
                    }
                    let up = b.pos.normalize();
                    let sink = -b.lin_vel.dot(up);
                    let slide = (b.lin_vel + up * sink).length();
                    let line = format!("{what}, {height:.0} m, {name}, {speed:.0} m/s: down after {t:.1} s, tilt {:.1}, slide {slide:.1}, sink {sink:.1}, level at {level_at:.0} m, turned at most {:.0} deg/s", tilt(&b), spin.to_degrees());
                    println!("{line}");
                    // From 500 m the batteries lose the ship whatever it does (#394); it still comes
                    // down upright, but the sagging lift cannot end the slide too.
                    let lost = what == "batteries" && height > 100.0;
                    if tilt(&b) > if lost { 5.0 } else { 2.0 } || (!lost && slide > 1.0) || (what != "batteries" && sink > 5.0) || t >= 120.0 {
                        bad.push(line);
                    }
                }
            }
        }
    }
    assert!(bad.is_empty(), "{} of 168:\n{}", bad.len(), bad.join("\n"));
}

/// A flight from `height` with `input`, as bits: with the tuning's levelling, or with none.
fn flown(height: f64, input: &FlightInput, levels: bool) -> Vec<u64> {
    let env = Round(Field::default());
    let mut t = tuning();
    if !levels {
        t.angular.down_level_below = 0.0;
    }
    let (mut s, mut b) = (ScShip::new(t), body_at(DVec3::Y * (R + height)));
    b.rot = DQuat::from_rotation_x(0.2) * DQuat::from_rotation_z(0.15);
    let mut bits = Vec::new();
    for _ in 0..60 {
        tick(&mut s, &mut b, input, &env);
        bits.extend(b.rot.to_array().into_iter().chain(b.lin_vel.to_array()).map(f64::to_bits));
    }
    bits
}

#[test]
fn the_pilot_wins_at_once_and_high_up_nothing_changes() {
    let same = |height: f64, input: &FlightInput| flown(height, input, true) == flown(height, input, false);
    assert!(!same(150.0, &down()), "the down key alone levels");
    assert!(!same(150.0, &FlightInput { turn: DVec2::new(0.0, 0.5), ..down() }), "yaw only turns the nose along the ground");
    for (what, input) in [
        ("pitch stick", FlightInput { turn: DVec2::new(0.05, 0.0), ..down() }),
        ("pitch mouse", FlightInput { mouse: DVec2::new(0.0, 0.001), ..down() }),
        ("roll", FlightInput { roll: -1.0, ..down() }),
        ("sideways", FlightInput { thrust: DVec3::new(1.0, -1.0, 0.0), ..down() }),
        ("ahead", FlightInput { thrust: DVec3::new(0.0, -1.0, -1.0), ..down() }),
        ("no key", FlightInput { thrust: DVec3::ZERO, ..down() }),
        ("up", FlightInput { thrust: DVec3::Y, ..down() }),
        ("on its feet", FlightInput { grounded: true, ..down() }),
        ("nobody at the helm", FlightInput { piloted: false, ..down() }),
    ] {
        assert!(same(150.0, &input), "{what}: the attitude is not the computer's");
    }
    assert!(same(400.0, &down()), "high up");
}

/// A hover is never exact: a hair of tilt and drift is left. The levelling turn then carries a trace
/// of the drift into "up" every step, and the stop at zero held the ship in the air for good.
#[test]
fn a_hovering_ship_with_a_trace_of_tilt_and_drift_sinks() {
    let env = Round(Field::default());
    let mut stuck = Vec::new();
    for tilt in [-2.5e-4, 2.5e-4, -0.02, 0.02] {
        for drift in [-0.5, -0.01, 0.0, 0.01, 0.5] {
            for rise in [0.0, 0.002, 0.5] {
                let (mut s, mut b) = (ScShip::new(tuning()), body_at(DVec3::Y * (R + 80.0)));
                b.rot = DQuat::from_rotation_z(tilt);
                b.lin_vel = b.rot * DVec3::new(drift, rise, 0.0);
                for _ in 0..180 {
                    tick(&mut s, &mut b, &down(), &env);
                }
                let sink = -b.lin_vel.dot(b.pos.normalize());
                if sink < 2.0 {
                    stuck.push(format!("tilt {tilt}, drift {drift}, rise {rise}: sinks at {sink:.4} m/s after 3 s"));
                }
            }
        }
    }
    assert!(stuck.is_empty(), "{}", stuck.join("\n"));
}
