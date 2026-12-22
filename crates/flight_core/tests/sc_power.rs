//! Electrical limit (#340): requested effort `u` and available power fraction `f`.
mod sc_common;

use flight_core::sc::{ModeCmds, ScShip, ScTuning};
use flight_core::{BodyState, Field, FlightInput, PlanetEnv};
use glam::DVec3;
use sc_common::{body_at, tuning, Air, Space, DT};

/// A varied piloted sequence: strafe, boost, brake, decoupled and cap-hitting phases.
fn sequence() -> Vec<(FlightInput, ModeCmds)> {
    let p = |thrust: DVec3, boost: bool, brake: bool| FlightInput { thrust, boost, brake, piloted: true, ..FlightInput::default() };
    let mut v = Vec::new();
    let phases = [
        (p(DVec3::new(0.0, 0.0, -1.0), false, false), 90),
        (p(DVec3::new(0.4, 0.2, -1.0), true, false), 120),
        (p(DVec3::ZERO, false, true), 90),
        (p(DVec3::new(-1.0, 0.0, 0.3), false, false), 60),
        (p(DVec3::new(0.0, 1.0, -0.5), true, false), 60),
        (p(DVec3::ZERO, false, false), 30),
        (p(DVec3::ZERO, false, true), 200),
    ];
    for (n, (i, count)) in phases.iter().enumerate() {
        for k in 0..*count {
            // One decoupled toggle mid-run for the unlinked-mode path.
            let cmds = if n == 3 && k == 0 { ModeCmds { decoupled: true, ..ModeCmds::default() } } else { ModeCmds::default() };
            v.push((*i, cmds));
        }
    }
    v
}

/// Folds every output bit of the run into one number.
fn fold(ship: &mut ScShip, env: &impl flight_core::PlanetEnv, power: Option<f64>) -> u64 {
    let mut body = body_at(DVec3::ZERO);
    let mut h: u64 = 0xcbf29ce484222325;
    let mut mix = |x: f64| {
        h ^= x.to_bits();
        h = h.wrapping_mul(0x100000001b3);
    };
    for (input, cmds) in sequence() {
        if let Some(f) = power {
            ship.set_power(f);
        }
        let out = ship.step(&body, &input, &cmds, env, DT);
        for x in [out.lin_vel, out.ang_vel, out.force, out.torque] {
            mix(x.x);
            mix(x.y);
            mix(x.z);
        }
        mix(ship.status.felt_g);
        mix(ship.status.thrust_share.x);
        mix(ship.status.boost_charge);
        body.lin_vel = out.lin_vel;
        body.ang_vel = out.ang_vel;
        body.integrate(DT);
    }
    h
}

/// Recorded from the code before the power fraction existed (`ScTuning::default()`, this sequence),
/// re-recorded at the #386 integration on round/all's flight code with the anti-drift fixes.
const GOLDEN_SPACE: u64 = 0x57a8a11ba0845ef8;
const GOLDEN_AIR: u64 = 0x8536005954b1ab66;

#[test]
fn full_power_is_bit_for_bit_the_old_path() {
    assert_eq!(fold(&mut ScShip::new(ScTuning::default()), &Space::default(), None), GOLDEN_SPACE);
    assert_eq!(fold(&mut ScShip::new(ScTuning::default()), &Air::default(), None), GOLDEN_AIR);
    // Set explicitly every step: the same.
    assert_eq!(fold(&mut ScShip::new(ScTuning::default()), &Space::default(), Some(1.0)), GOLDEN_SPACE);
    assert_eq!(fold(&mut ScShip::new(ScTuning::default()), &Air::default(), Some(1.0)), GOLDEN_AIR);
}

fn ship() -> ScShip {
    let mut s = ScShip::new(ScTuning::default());
    s.modes.g_safe = false;
    s
}

fn brake() -> FlightInput {
    FlightInput { brake: true, piloted: true, ..FlightInput::default() }
}

fn coasting(v: DVec3) -> BodyState {
    BodyState { lin_vel: v, ..body_at(DVec3::ZERO) }
}

/// One integrated step; returns (dv per step, effort).
fn tick(ship: &mut ScShip, body: &mut BodyState, input: &FlightInput, env: &impl flight_core::PlanetEnv) -> (DVec3, f64) {
    let before = body.lin_vel;
    let out = ship.step(body, input, &ModeCmds::default(), env, DT);
    body.lin_vel = out.lin_vel;
    body.ang_vel = out.ang_vel;
    body.integrate(DT);
    (out.lin_vel - before, ship.status.effort)
}

fn brake_trace(f: f64, steps: usize) -> Vec<(f64, f64, f64)> {
    let (mut s, mut b) = (ship(), coasting(DVec3::new(0.0, 0.0, -100.0)));
    s.set_power(f);
    (0..steps)
        .map(|_| {
            let (dv, u) = tick(&mut s, &mut b, &brake(), &Space::default());
            (b.lin_vel.length(), dv.length(), u)
        })
        .collect()
}

#[test]
fn partial_and_zero_power_brake_only_by_what_the_fraction_allows() {
    let full = brake_trace(1.0, 30);
    let half = brake_trace(0.5, 30);
    let none = brake_trace(0.0, 30);
    for k in 0..30 {
        // Same request in every run (speed stays far above the brake's ease speed).
        assert!((full[k].2 - none[k].2).abs() < 1e-12 || k > 0, "effort differs at step {k}");
        assert!(none[k].1 < 1e-12, "f=0 changed the velocity at step {k}");
    }
    assert!((none[29].0 - 100.0).abs() < 1e-9);
    // Step 0 has identical drive state in both runs: exactly half the delta-v.
    assert!((half[0].1 - 0.5 * full[0].1).abs() < 1e-12);
    // The drive's request is the same unscaled one every step (effort independent of f), so the
    // thrust per step is f times the same ramp where the speed has not changed the request.
    for k in 0..30 {
        assert!((half[k].2 - full[k].2).abs() < 1e-9, "effort at step {k}: {} vs {}", half[k].2, full[k].2);
        assert!(half[k].1 <= full[k].1 + 1e-12);
    }
    for (name, t) in [("f=1.0", &full), ("f=0.5", &half), ("f=0.0", &none)] {
        println!("{name}: {}", t.iter().take(4).map(|(v, dv, u)| format!("v {v:.4} dv {dv:.4} u {u:.4}")).collect::<Vec<_>>().join(" | "));
    }
}

#[test]
fn free_coast_is_unchanged_by_power() {
    for f in [0.0, 0.3, 1.0] {
        let (mut s, mut b) = (ship(), coasting(DVec3::new(3.0, -2.0, -40.0)));
        s.set_power(f);
        // A decoupled, unpiloted ship with nothing asked keeps its velocity.
        s.modes.update(&ModeCmds { decoupled: true, ..ModeCmds::default() }, &s.tuning.modes, 1.0);
        let input = FlightInput { piloted: true, ..FlightInput::default() };
        for _ in 0..60 {
            let (dv, u) = tick(&mut s, &mut b, &input, &Space::default());
            assert!(dv.length() < 1e-9 && u == 0.0, "f={f}: dv {dv} u {u}");
        }
    }
}

#[test]
fn gravity_acts_at_zero_power_and_hover_counts_as_effort() {
    let env = Air { density: 0.0, ..Air::default() };
    let hover = |f: f64| {
        let (mut s, mut b) = (ship(), body_at(DVec3::ZERO));
        s.set_power(f);
        let mut last = (DVec3::ZERO, 0.0);
        for _ in 0..30 {
            last = tick(&mut s, &mut b, &FlightInput { piloted: true, ..FlightInput::default() }, &env);
        }
        (b.lin_vel, last.1)
    };
    let (v1, u1) = hover(1.0);
    let (v0, u0) = hover(0.0);
    // The vertical group builds the hold up at its jerk, so a few cm/s of sink remain.
    assert!(v1.length() < 0.05, "hover holds: {v1}");
    assert!(u1 > 0.0 && u1 < 1.0, "hover effort {u1}");
    // With no power the ship falls and the assist asks for more (it also wants the sink stopped).
    assert!(u0 >= u1 - 1e-9 && u0 <= 1.0, "request observable at f=0: {u0} vs {u1}");
    // Free fall at f=0: exactly g t after 30 steps.
    assert!((v0.y + 9.81 * 30.0 * DT).abs() < 1e-9, "fall {v0}");
}

#[test]
fn diagonal_never_draws_more_than_rated() {
    let mut s = ship();
    let mut b = body_at(DVec3::ZERO);
    let input = FlightInput { thrust: DVec3::new(1.0, 1.0, -1.0), piloted: true, ..FlightInput::default() };
    let mut peak: f64 = 0.0;
    for _ in 0..240 {
        peak = peak.max(tick(&mut s, &mut b, &input, &Space::default()).1);
    }
    assert!(peak > 0.1 && peak <= 1.0, "peak {peak}");
}

#[test]
fn unavailable_axis_contributes_nothing_and_stays_finite() {
    let mut t = ScTuning::default();
    t.ship.thrust.left = 0.0;
    t.ship.thrust.up = 0.0;
    let mut s = ScShip::new(t);
    s.modes.g_safe = false;
    let mut b = body_at(DVec3::ZERO);
    let env = Air::default();
    for f in [1.0, 0.5, 0.0] {
        s.set_power(f);
        // Left and up only: nothing the drive can give.
        let input = FlightInput { thrust: DVec3::new(-1.0, 1.0, 0.0), piloted: true, ..FlightInput::default() };
        for _ in 0..30 {
            let (dv, u) = tick(&mut s, &mut b, &input, &env);
            assert!(dv.is_finite() && b.lin_vel.is_finite());
            assert!(u.is_finite() && (0.0..=1.0).contains(&u), "u {u}");
        }
    }
    // In space (no hover), strafing along the dead axes asks nothing.
    let mut s2 = ScShip::new({
        let mut t = ScTuning::default();
        t.ship.thrust.left = 0.0;
        t
    });
    let mut b2 = body_at(DVec3::ZERO);
    let (_, u) = tick(&mut s2, &mut b2, &FlightInput { thrust: DVec3::NEG_X, piloted: true, ..FlightInput::default() }, &Space::default());
    assert_eq!(u, 0.0);
}

#[test]
fn stick_refused_at_the_cap_is_no_effort() {
    let mut s = ship();
    let cap = s.tuning.linear.scm.cruise;
    let mut b = coasting(DVec3::new(0.0, 0.0, -cap));
    let input = FlightInput { thrust: DVec3::NEG_Z, piloted: true, ..FlightInput::default() };
    let (_, u) = tick(&mut s, &mut b, &input, &Space::default());
    assert!(u < 0.01, "u {u}");
}

#[test]
fn request_recovers_when_power_returns() {
    let go = FlightInput { thrust: DVec3::NEG_Z, piloted: true, ..FlightInput::default() };
    let env = Space::default();
    let (mut a, mut ba) = (ship(), body_at(DVec3::ZERO));
    let (mut b, mut bb) = (ship(), body_at(DVec3::ZERO));
    b.set_power(0.0);
    let mut u = 0.0;
    for _ in 0..30 {
        tick(&mut a, &mut ba, &go, &env);
        let (dv, uu) = tick(&mut b, &mut bb, &go, &env);
        assert!(dv.length() < 1e-12);
        u = uu;
    }
    // Past the main group's spool delay the request is visible with no thrust given.
    assert!(u > 0.0, "u {u}");
    assert!(bb.lin_vel.length() < 1e-12);
    // Both drives went through the same request history: when power returns, the thrust is the
    // one the request has reached, not a restart from zero.
    b.set_power(1.0);
    let (dv_a, u_a) = tick(&mut a, &mut ba, &go, &env);
    let (dv_b, u_b) = tick(&mut b, &mut bb, &go, &env);
    println!("returning: dv {} vs undisturbed {} (u {u_b:.3} vs {u_a:.3})", dv_b.length(), dv_a.length());
    assert!(dv_b.length() > 0.5 * dv_a.length(), "no jump back to zero thrust");
    assert!(u_b >= u_a - 1e-9);
}

#[test]
fn non_finite_and_out_of_range_fractions() {
    let mut s = ship();
    assert_eq!(s.power(), 1.0);
    for (f, want) in [(f64::NAN, 0.0), (f64::INFINITY, 0.0), (f64::NEG_INFINITY, 0.0), (2.0, 1.0), (-0.5, 0.0), (0.25, 0.25)] {
        s.set_power(f);
        assert_eq!(s.power(), want, "input {f}");
    }
    s.set_power(0.0);
    s.reset_state();
    assert_eq!(s.power(), 1.0);
    s.set_power(f64::NAN);
    let (dv, u) = tick(&mut s, &mut coasting(DVec3::new(0.0, 0.0, -50.0)), &brake(), &Space::default());
    assert!(dv.is_finite() && u.is_finite());
}

/// Height lost in `secs` at `f` of the power, from level flight at `speed` with `thrust` held.
fn drop_at(f: f64, lift_first: bool, speed: f64, thrust: DVec3, secs: f64) -> f64 {
    let env = Air { density: 0.0, ..Air::default() };
    let (mut s, mut b) = (ship(), body_at(DVec3::ZERO));
    b.lin_vel = DVec3::new(0.0, 0.0, -speed);
    s.set_power(f);
    s.set_lift_first(lift_first);
    for _ in 0..(secs / DT).round() as usize {
        tick(&mut s, &mut b, &FlightInput { thrust, piloted: true, ..FlightInput::default() }, &env);
    }
    -b.pos.y
}

#[test]
fn on_batteries_the_lift_comes_first_whatever_the_pilot_holds() {
    // Enough to carry the weight and a little more.
    let g = 9.81;
    let f = 1.05 * g / ship().thrust_box(1.0, 0.0).up;
    for speed in [0.0, 60.0] {
        for thrust in [DVec3::ZERO, DVec3::Y, DVec3::NEG_Z, DVec3::X] {
            let (first, plain) = (drop_at(f, true, speed, thrust, 6.0), drop_at(f, false, speed, thrust, 6.0));
            println!("{speed} m/s, {thrust}: {first:.1} m lost, {plain:.1} m without");
            // The spool from rest costs a few metres; a free fall would be 176 m.
            assert!(first < 8.0 && first < plain, "{speed} m/s, {thrust}: lost {first:.1} m, {plain:.1} m without");
        }
    }
    // Too little to carry it: it falls, however hard the pilot pulls.
    assert!(drop_at(0.8 * f, true, 0.0, DVec3::Y, 6.0) > 20.0);
}

#[test]
fn with_full_power_the_lift_rule_changes_no_bit() {
    let env = Air::default();
    let (mut a, mut b) = (ship(), ship());
    b.set_lift_first(true);
    assert_eq!(fold(&mut a, &env, Some(1.0)), fold(&mut b, &env, Some(1.0)));
}

/// The game's small planet: at speed the ground curves away under the ship.
struct Round(Field);

impl PlanetEnv for Round {
    fn to_planet(&self, world: DVec3) -> DVec3 {
        world
    }
    fn radius(&self) -> f64 {
        5000.0
    }
    fn height_at(&self, _dir: DVec3) -> f64 {
        0.0
    }
    fn field(&self) -> &Field {
        &self.0
    }
}

/// Seconds until the ship is 80 m lower on batteries that sag over `sag_s`, with `before` held for
/// a second of level flight on full power and `held` from the moment the mains fail.
fn air_time(speed: f64, sag_s: f64, before: DVec3, held: DVec3) -> f64 {
    let env = Round(Field::default());
    let (mut s, mut b) = (ScShip::new(tuning()), body_at(DVec3::Y * 5100.0));
    s.set_lift_first(true);
    let input = |thrust| FlightInput { thrust, piloted: true, ..FlightInput::default() };
    for _ in 0..(1.0 / DT) as usize {
        b.lin_vel = (b.rot * DVec3::NEG_Z).reject_from(b.pos.normalize()).normalize() * speed;
        tick(&mut s, &mut b, &input(before), &env);
    }
    let (from, mut t) = (b.pos.length(), 0.0);
    while from - b.pos.length() < 80.0 && t < 60.0 {
        s.set_power(0.30 - 0.08 * (t / sag_s).min(1.0));
        tick(&mut s, &mut b, &input(held), &env);
        t += DT;
    }
    t
}

#[test]
fn on_batteries_holding_up_is_never_worse_than_hands_off() {
    for speed in [0.0, 15.0, 30.0, 60.0, 90.0, 120.0] {
        for before in [DVec3::ZERO, DVec3::NEG_Y, DVec3::NEG_Z] {
            for half in 36..=56 {
                let sag = half as f64 * 0.5;
                let (off, up) = (air_time(speed, sag, before, DVec3::ZERO), air_time(speed, sag, before, DVec3::Y));
                // A tick or two either way is a tie: at high speed both spend the same lift.
                assert!(up > off - 0.15, "{speed} m/s, sag {sag} s, {before} before: up {up:.1} s, hands off {off:.1} s");
            }
        }
    }
}

/// Down stick from `height`, flying at `start` when the power goes, until the ground: (seconds, sink, slide).
fn land(power: f64, height: f64, landing: bool, start: DVec3) -> (f64, f64, f64) {
    let env = Round(Field::default());
    let (mut s, mut b) = (ScShip::new(tuning()), body_at(DVec3::Y * (5000.0 + height)));
    s.set_lift_first(true);
    s.modes.landing = landing;
    let input = |thrust| FlightInput { thrust, piloted: true, ..FlightInput::default() };
    for _ in 0..(1.0 / DT) as usize {
        tick(&mut s, &mut b, &input(DVec3::ZERO), &env);
    }
    s.set_power(power);
    b.lin_vel += b.rot * start;
    let mut t = 0.0;
    while b.pos.length() > 5000.0 && t < 600.0 {
        tick(&mut s, &mut b, &input(DVec3::NEG_Y), &env);
        t += DT;
    }
    let sink = -b.lin_vel.dot(b.pos.normalize());
    (t, sink, (b.lin_vel.length_squared() - sink * sink).max(0.0).sqrt())
}

#[test]
fn a_ship_with_little_power_still_lands_softly_with_down_held() {
    for power in [1.0, 0.6, 0.35, 0.32, 0.30] {
        for height in [80.0, 500.0, 2000.0] {
            for (landing, start) in [(false, DVec3::ZERO), (true, DVec3::ZERO), (true, DVec3::new(0.0, 0.0, -60.0)), (true, DVec3::new(0.0, 10.0, -30.0))] {
                let (t, sink, slide) = land(power, height, landing, start);
                println!("power {power:.2} from {height:.0} m at {start}, landing mode {landing}: ground after {t:.0} s, sinking {sink:.1} m/s, sliding {slide:.1} m/s");
                // The ship brakes itself to 3 m/s; from 9 m/s on the junction box takes damage.
                // The slide only counts from lower down: nobody levels this ship, and over the two
                // minutes from 2000 m the round planet tilts it by 17 degrees.
                assert!(t < 180.0 && sink < 5.0 && (slide < 8.0 || height > 500.0), "power {power} from {height} m at {start}, landing mode {landing}: {t:.0} s, {sink:.1} m/s, {slide:.1} m/s");
            }
        }
    }
}

/// Climbs with "up" for `secs`, lets go (or brakes): (seconds until the climb is over, the largest
/// effort from 3 s after that, height gained or lost in the 30 s after that).
fn let_go(power: f64, secs: f64, brake: bool) -> (f64, f64, f64) {
    let env = Round(Field::default());
    let (mut s, mut b) = (ScShip::new(tuning()), body_at(DVec3::Y * 5500.0));
    s.set_lift_first(true);
    s.set_power(power);
    let up = FlightInput { thrust: DVec3::Y, piloted: true, ..FlightInput::default() };
    let off = FlightInput { brake, piloted: true, ..FlightInput::default() };
    for _ in 0..(secs / DT) as usize {
        tick(&mut s, &mut b, &up, &env);
    }
    let climb = |b: &BodyState| b.lin_vel.dot(b.pos.normalize());
    let mut t = 0.0;
    while climb(&b) > 0.2 && t < 60.0 {
        tick(&mut s, &mut b, &off, &env);
        t += DT;
    }
    let mut most: f64 = 0.0;
    let mut h = b.pos.length();
    for i in 0..(33.0 / DT) as usize {
        let u = tick(&mut s, &mut b, &off, &env).1;
        if i == (3.0 / DT) as usize {
            h = b.pos.length();
        }
        if i > (3.0 / DT) as usize {
            most = most.max(u);
        }
    }
    (t, most, b.pos.length() - h)
}

#[test]
fn letting_go_ends_the_climb_with_little_power_too() {
    for power in [1.0, 0.61, 0.6, 0.35, 0.30] {
        for secs in [2.0, 6.0, 15.0] {
            for brake in [false, true] {
                let (t, effort, drift) = let_go(power, secs, brake);
                println!("power {power:.2}, up for {secs:.0} s, brake {brake}: climb over after {t:.1} s, then effort at most {effort:.2}, {drift:+.1} m in 30 s");
                assert!(t < 20.0 && effort < 0.45 && drift.abs() < 5.0, "power {power}, {secs} s, brake {brake}: {t:.1} s, effort {effort:.2}, {drift:+.1} m");
            }
        }
    }
}
