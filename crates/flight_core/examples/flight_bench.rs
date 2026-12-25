//! The same manoeuvres for each flight profile, without a window:
//! `cargo run --release -p flight_core --example flight_bench`.
#[path = "../tests/sc_common/mod.rs"]
mod sc_common;
use flight_core::sc::{ModeCmds, ScShip, ScTuning};
use flight_core::{BodyState, FlightInput, PlanetEnv};
use glam::{DQuat, DVec2, DVec3};
use sc_common::*;

const LIMIT_S: f64 = 90.0;

fn at_speed(v: f64, height: f64) -> BodyState {
    BodyState { pos: DVec3::Y * height, lin_vel: DVec3::NEG_Z * v, ..Default::default() }
}

fn hands_off() -> FlightInput {
    FlightInput { piloted: true, ..Default::default() }
}

/// Flies until `done`; the seconds it took, NaN when it never came.
fn until(s: &mut ScShip, b: &mut BodyState, i: &FlightInput, e: &impl PlanetEnv, mut done: impl FnMut(&ScShip, &BodyState) -> bool) -> f64 {
    for n in 0..(LIMIT_S / DT) as usize {
        fly(s, b, i, &ModeCmds::default(), e, DT);
        if done(s, b) {
            return (n + 1) as f64 * DT;
        }
    }
    f64::NAN
}

fn speed_up(t: &ScTuning, kg: f64, dir: DVec3, v: f64, e: &impl PlanetEnv) -> f64 {
    let mut s = ScShip::new(t.clone());
    s.set_cargo_mass(kg);
    until(&mut s, &mut at_speed(0.0, 900.0), &thrust(dir), e, |_, b| b.lin_vel.dot(dir) >= v)
}

/// Seconds, metres and the height change until the ship stands.
fn stop(t: &ScTuning, kg: f64, v: f64, brake: bool, e: &impl PlanetEnv) -> String {
    let mut s = ScShip::new(t.clone());
    s.set_cargo_mass(kg);
    let mut b = at_speed(v, 900.0);
    let secs = until(&mut s, &mut b, &FlightInput { brake, ..hands_off() }, e, |_, b| b.lin_vel.length() < 0.5);
    format!("{secs:.1} s, {:.0} m, height {:+.0} m", -b.pos.z, b.pos.y - 900.0)
}

/// The flight path turned by 90 deg: flat with the yaw, or banked and pulled. W held.
fn course(t: &ScTuning, kg: f64, v: f64, bank_deg: f64, e: &impl PlanetEnv) -> String {
    let mut s = ScShip::new(t.clone());
    s.set_cargo_mass(kg);
    let mut b = at_speed(v, 900.0);
    b.rot = DQuat::from_rotation_z(bank_deg.to_radians());
    let i = FlightInput { turn: if bank_deg == 0.0 { DVec2::new(0.0, 1.0) } else { DVec2::new(1.0, 0.0) }, ..thrust(DVec3::NEG_Z) };
    let (mut slow, mut slip, mut g) = (v, 0.0f64, 0.0f64);
    let secs = until(&mut s, &mut b, &i, e, |s, b| {
        slow = slow.min(b.lin_vel.length());
        slip = slip.max((b.rot * DVec3::NEG_Z).angle_between(b.lin_vel).to_degrees());
        g = g.max(s.status.felt_g);
        b.lin_vel.z >= 0.0
    });
    format!("{secs:.1} s, slowest {slow:.0} m/s, slip {slip:.0} deg, thrust {g:.1} g, height {:+.0} m", b.pos.y - 900.0)
}

/// Dead engines from `from` m, the nose held `aoa` deg above the path: metres forward per metre lost.
fn glide(t: &ScTuning, aoa: f64, from: f64, e: &impl PlanetEnv) -> String {
    let mut s = ScShip::new(t.clone());
    s.set_power(0.0);
    let mut b = at_speed(90.0, from);
    let mut secs = 0.0;
    while b.pos.y > 0.0 && secs < 1800.0 {
        // The nose follows the path here: this measures the hull, not a pilot.
        let path = b.lin_vel.normalize();
        b.rot = DQuat::from_rotation_x(path.y.atan2(-path.z) + aoa.to_radians());
        b.ang_vel = DVec3::ZERO;
        let out = s.step(&b, &hands_off(), &ModeCmds::default(), e, DT);
        b.lin_vel = out.lin_vel;
        b.ang_vel = DVec3::ZERO;
        b.integrate(DT);
        secs += DT;
    }
    format!("{:.1}:1, {secs:.0} s, {:.0} m/s at the ground, sinking {:.0}", -b.pos.z / (from - b.pos.y), b.lin_vel.length(), -b.lin_vel.y)
}

/// Air up to a height (m), thinner on the way up.
struct TallAir(Air, f64);

impl PlanetEnv for TallAir {
    fn to_planet(&self, world: DVec3) -> DVec3 {
        self.0.to_planet(world)
    }
    fn radius(&self) -> f64 {
        self.0.radius()
    }
    fn height_at(&self, dir: DVec3) -> f64 {
        self.0.height_at(dir)
    }
    fn field(&self) -> &flight_core::Field {
        self.0.field()
    }
    fn gravity_at(&self, world: DVec3) -> DVec3 {
        self.0.gravity_at(world)
    }
    fn density_at(&self, world: DVec3) -> f64 {
        1.0 - flight_core::smoothstep(0.0, self.1, world.y)
    }
}

/// From the ground to where the warp may start (1.5 times the air's height): straight up on the lift, or
/// the nose 60 deg up on the main engines. Seconds to the edge of the air and to the warp height.
fn leave(t: &ScTuning, kg: f64, top: f64, nose_deg: f64, boost: bool, nav: bool) -> String {
    let e = TallAir(Air::default(), top);
    let mut s = ScShip::new(t.clone());
    s.set_cargo_mass(kg);
    let mut b = at_speed(0.0, 5.0);
    b.rot = DQuat::from_rotation_x(nose_deg.to_radians());
    let i = FlightInput { boost, ..thrust(if nose_deg > 0.0 { DVec3::NEG_Z } else { DVec3::Y }) };
    let (mut edge, mut secs, mut fast) = (f64::NAN, 0.0, 0.0f64);
    while b.pos.y < 1.5 * top && secs < 900.0 {
        fly(&mut s, &mut b, &i, &ModeCmds { master: nav && secs == 0.0, ..Default::default() }, &e, DT);
        secs += DT;
        fast = fast.max(b.lin_vel.length());
        if edge.is_nan() && b.pos.y >= top {
            edge = secs;
        }
    }
    format!("{edge:.0} s / {secs:.0} s, up to {fast:.0} m/s")
}

/// Down from the warp height: a dive at 45 deg in NAV, X held from `brake_at` m. Where and how fast it ends.
fn dive(t: &ScTuning, kg: f64, top: f64) -> String {
    let e = TallAir(Air::default(), top);
    let mut last = String::from("never stops");
    for brake_at in (1..60).map(|n| n as f64 * 100.0) {
        let mut s = ScShip::new(t.clone());
        s.set_cargo_mass(kg);
        let mut b = at_speed(0.0, 1.5 * top);
        b.rot = DQuat::from_rotation_x(-45f64.to_radians());
        let (mut secs, mut braking, mut fast) = (0.0, false, 0.0f64);
        while b.pos.y > 0.0 && secs < 900.0 {
            braking |= b.pos.y < brake_at;
            let i = if braking { FlightInput { brake: true, ..hands_off() } } else { thrust(DVec3::NEG_Z) };
            fly(&mut s, &mut b, &i, &ModeCmds { master: secs == 0.0, ..Default::default() }, &e, DT);
            secs += DT;
            fast = fast.max(b.lin_vel.length());
            if braking && b.lin_vel.length() < 1.0 {
                last = format!("{secs:.0} s, up to {fast:.0} m/s, brake at {brake_at:.0} m at the latest");
                return last;
            }
        }
    }
    last
}

fn main() {
    for top in [3500.0, 6000.0, 10_000.0] {
        println!("== leaving and coming back, {:.1} km of air", top / 1000.0);
        for (name, t, kg) in [("stock", tuning(), 0.0), ("heavy", heavy(), 0.0), ("heavy + 30 t", heavy(), 30_000.0)] {
            println!("{name}: lift {}", leave(&t, kg, top, 0.0, false, false));
            println!("{name}: nose up, SCM {}", leave(&t, kg, top, 60.0, false, false));
            println!("{name}: nose up, SCM and boost {}", leave(&t, kg, top, 60.0, true, false));
            println!("{name}: nose up, NAV {}", leave(&t, kg, top, 60.0, false, true));
            println!("{name}: dive in NAV {}", dive(&t, kg, top));
            println!("{name}: glide from the edge {}", glide(&t, 14.0, 0.95 * top, &TallAir(Air::default(), top)));
        }
    }
    let (air, space) = (Air::default(), Space::default());
    for (name, t, loads) in [("stock", tuning(), vec![0.0]), ("heavy", heavy(), vec![0.0, 30_000.0])] {
        for kg in loads {
            println!("== {name}, {:.0} t cargo", kg / 1000.0);
            println!("air   0-85 forward {:.1} s, 0-30 up {:.1} s, 0-30 sideways {:.1} s", speed_up(&t, kg, DVec3::NEG_Z, 85.0, &air), speed_up(&t, kg, DVec3::Y, 30.0, &air), speed_up(&t, kg, DVec3::X, 30.0, &air));
            println!("space 0-145 forward {:.1} s", speed_up(&t, kg, DVec3::NEG_Z, 145.0, &space));
            println!("air   release at 85: {}", stop(&t, kg, 85.0, false, &air));
            println!("air   brake at 85:   {}", stop(&t, kg, 85.0, true, &air));
            println!("space brake at 145:  {}", stop(&t, kg, 145.0, true, &space));
            println!("air   90 deg flat:   {}", course(&t, kg, 85.0, 0.0, &air));
            println!("air   90 deg banked: {}", course(&t, kg, 85.0, 70.0, &air));
            println!("space 90 deg flat:   {}", course(&t, kg, 145.0, 0.0, &space));
            println!("space 90 deg banked: {}", course(&t, kg, 145.0, 90.0, &space));
        }
        for aoa in [0.0, 4.0, 8.0, 12.0, 16.0, 30.0] {
            println!("glide, nose {aoa} deg above the path: {}", glide(&t, aoa, 1000.0, &air));
        }
        for from in [9000.0, 5000.0] {
            println!("glide from {from} m in 10 km of air, nose 14 deg above the path: {}", glide(&t, 14.0, from, &TallAir(Air::default(), 10_000.0)));
        }
        let mut s = ScShip::new(t.clone());
        let mut b = at_speed(90.0, 900.0);
        fly(&mut s, &mut b, &hands_off(), &ModeCmds { decoupled: true, ..Default::default() }, &air, 20.0);
        println!("decoupled 20 s from 90 m/s: {:.0} m/s, height {:+.0} m\n", b.lin_vel.length(), b.pos.y - 900.0);
    }
}
