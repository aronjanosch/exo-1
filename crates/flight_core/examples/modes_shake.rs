//! What coupled and decoupled do with the same stick, and how hard the air shakes the pilot's view:
//! `cargo run --release -p flight_core --example modes_shake`.
#[path = "../tests/sc_common/mod.rs"]
mod sc_common;
use flight_core::camera::{CameraFx, CameraTuning, FxInput};
use flight_core::sc::{ModeCmds, ScShip};
use flight_core::{BodyState, FlightInput};
use glam::{DVec2, DVec3};
use sc_common::*;

/// Yaw 90 deg at speed, then hands off the stick; W held on or let go with it.
fn turn(decoupled: bool, w: bool, v: f64, density: f64) -> String {
    let mut s = ScShip::new(heavy());
    let mut b = BodyState { pos: DVec3::Y * 900.0, lin_vel: DVec3::NEG_Z * v, ..Default::default() };
    let env = Air { density, g: if density > 0.0 { 9.81 } else { 0.0 }, ..Default::default() };
    let (mut turned, mut out, mut after) = (false, String::new(), 0.0);
    for n in 0..1200 {
        let nose = b.rot * DVec3::NEG_Z;
        turned |= nose.angle_between(DVec3::NEG_Z).to_degrees() > 80.0;
        let input = FlightInput { turn: DVec2::new(0.0, if turned { 0.0 } else { 1.0 }), ..thrust(if w { DVec3::NEG_Z } else { DVec3::ZERO }) };
        fly(&mut s, &mut b, &input, &ModeCmds { decoupled: decoupled && n == 0, ..Default::default() }, &env, DT);
        if turned {
            for at in [0.0, 1.0, 2.0, 4.0, 6.0] {
                if (after - at as f64).abs() < DT / 2.0 {
                    out += &format!(" {:3.0}deg/{:3.0}", (b.rot * DVec3::NEG_Z).angle_between(b.lin_vel).to_degrees(), b.lin_vel.length());
                }
            }
            after += DT;
        }
    }
    out
}

/// Seconds of flight: mean and worst trauma, shake (cm), and the ship's own trembling (its acceleration's
/// change per step, m/s2, and the same for the turn, deg/s2).
fn shake(density: f64, v: DVec3, input: FlightInput) -> String {
    let mut s = ScShip::new(heavy());
    let mut b = BodyState { pos: DVec3::Y * 900.0, lin_vel: v, ..Default::default() };
    let env = Air { density, ..Default::default() };
    let t: CameraTuning = CameraTuning::from_json(include_str!("../../../content/tuning/camera.json")).unwrap();
    let mut fx = CameraFx::default();
    let (mut worst, mut sum, mut cm, mut jump, mut twitch) = (0.0f64, 0.0, 0.0f64, 0.0f64, 0.0f64);
    let (mut a0, mut w0) = (DVec3::ZERO, DVec3::ZERO);
    for n in 0..600 {
        let (v, w) = (b.lin_vel, b.ang_vel);
        fly(&mut s, &mut b, &input, &ModeCmds::default(), &env, DT);
        let (a, dw) = ((b.lin_vel - v) / DT, (b.ang_vel - w) / DT);
        if n > 60 { jump = jump.max((a - a0).length()); twitch = twitch.max((dw - w0).length().to_degrees()); }
        (a0, w0) = (a, dw);
        fx.step_with(&t, &FxInput { speed: v.length(), turbulence: s.status.turbulence, boost: s.status.boost_active, cockpit: true, shake_scale: 1.0, dt: DT, ..Default::default() });
        worst = worst.max(fx.trauma);
        sum += s.status.turbulence / 600.0;
        cm = cm.max(fx.shake_offset.length() * 100.0);
    }
    format!("air shakes {sum:.2}, trauma up to {worst:.2}, view {cm:.1} cm; ship: accel jumps {jump:.2} m/s2, turn {twitch:.1} deg/s2; {:.0} m/s", b.lin_vel.length())
}

fn main() {
    println!("yaw 90 deg, then slip/speed 0, 1, 2, 4, 6 s after letting go of the stick");
    for (d, v) in [(0.0, 145.0), (0.1, 140.0), (1.0, 85.0)] {
        for w in [true, false] {
            for dec in [false, true] {
                println!("density {d} W {w:5} {}:{}", if dec { "decoupled" } else { "coupled  " }, turn(dec, w, v, d));
            }
        }
    }
    let up = DVec3::Y;
    for d in [0.02, 0.05, 0.1, 0.2, 0.5, 1.0] {
        println!("density {d}");
        println!("  straight        {}", shake(d, DVec3::NEG_Z * 140.0, thrust(DVec3::NEG_Z)));
        println!("  straight, boost {}", shake(d, DVec3::NEG_Z * 140.0, FlightInput { boost: true, ..thrust(DVec3::NEG_Z) }));
        println!("  climb (Space)   {}", shake(d, up * 80.0, thrust(up)));
        println!("  W and Space     {}", shake(d, DVec3::new(0.0, 60.0, -60.0), thrust(DVec3::new(0.0, 0.7, -0.7))));
        println!("  pull            {}", shake(d, DVec3::NEG_Z * 140.0, FlightInput { turn: DVec2::new(0.6, 0.0), ..thrust(DVec3::NEG_Z) }));
    }
}
