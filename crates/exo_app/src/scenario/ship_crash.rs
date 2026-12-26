//! The ship hits the ground: glancing belly slide, nose first, and a drop. Every case starts from a set
//! pose and speed (direct state change) with the keys a pilot would hold; the trace is `CRASH` lines.
//! Checks only guard broken rules: finite state, no fall through the ground, no speed out of nothing.
use super::*;
use crate::precision::Wide;
use crate::ship::basis_for_up;

struct Case {
    name: &'static str,
    /// Along the nose and down (m/s).
    ahead: f64,
    down: f64,
    pitch_deg: f64,
    height: f64,
    keys: &'static [KeyCode],
}

const CASES: [Case; 4] = [
    Case { name: "belly, W held", ahead: 70.0, down: 12.0, pitch_deg: 0.0, height: 12.0, keys: &[KeyCode::KeyW] },
    Case { name: "belly, hands off", ahead: 70.0, down: 12.0, pitch_deg: 0.0, height: 12.0, keys: &[] },
    Case { name: "nose first", ahead: 60.0, down: 0.0, pitch_deg: -50.0, height: 40.0, keys: &[KeyCode::KeyW] },
    Case { name: "hard drop", ahead: 0.0, down: 25.0, pitch_deg: 0.0, height: 15.0, keys: &[] },
];

fn crash(case: &'static Case) -> Step {
    let (mut energy, mut next, mut hit) = (0.0f64, 0.0, None::<f64>);
    let mut before = (DVec3::ZERO, 0.0f64);
    let mut spin_max = 0.0f64;
    Box::new(move |w, c| {
        let up = DVec3::Y;
        let e = ship_e(w);
        if c.t == 0.0 {
            let pl = planet(w);
            let rot = basis_for_up(up) * DQuat::from_rotation_x(case.pitch_deg.to_radians());
            teleport_ship(w, pl.centre + up * (pl.surface(up) + case.height), rot);
            {
                let mut ctl = w.resource_mut::<Controls>();
                ctl.held.clear();
                ctl.pad_axes.clear();
            }
            with_ship(w, |s| {
                s.sc.reset_state();
                s.ground.release();
            });
            let v = rot * DVec3::NEG_Z * case.ahead - up * case.down;
            w.get_mut::<LinearVelocity>(e).unwrap().0 = v.as_vec3();
            keys(w, case.keys, true);
            (energy, next, hit, spin_max) = (v.length(), 0.0, None, 0.0);
            before = (v, 0.0);
            println!("CRASH == {}", case.name);
        }
        let v = ship_vel(w);
        let spin = w.get::<AngularVelocity>(e).unwrap().0.wide().length();
        let rot = ship_frame_of(w).rot;
        let tilt = (rot * DVec3::Y).angle_between(up).to_degrees();
        let height = above_ground(w);
        let grounded = with_ship(w, |s| s.grounded);
        if grounded && hit.is_none() {
            hit = Some(c.t);
            next = c.t;
            println!("CRASH hit at {:.2} s: {:.1} m/s to {:.1} m/s in one step", c.t, before.0.length(), v.length());
        }
        if hit.is_some() { spin_max = spin_max.max(spin); }
        if c.t >= next {
            let fx = w.resource::<crate::ship::CameraEffects>().0;
            println!("CRASH {:5.2} s  {:5.1} m/s (up {:5.1})  spin {:5.1} deg/s  tilt {:5.1}  {:5.1} m high  trauma {:.2}{}", c.t, v.length(), v.dot(up), spin.to_degrees(), tilt, height, fx.trauma, if grounded { "  touching" } else { "" });
            next = c.t + if hit.is_some_and(|h| c.t - h < 1.0) { 0.1 } else { 0.5 };
        }
        before = (v, spin);
        if c.t < 8.0 {
            return false;
        }
        keys(w, case.keys, false);
        check(c, v.is_finite() && rot.is_finite() && height > -3.0, format!("{}: finite and above the ground ({height:.1} m)", case.name));
        check(c, hit.is_some(), format!("{}: the ship touched the ground", case.name));
        check(c, v.length() < energy.max(95.0), format!("{}: no speed out of nothing ({:.1} m/s)", case.name, v.length()));
        check(c, spin_max < 6.0, format!("{}: spins at most {:.0} deg/s", case.name, spin_max.to_degrees()));
        true
    })
}

pub(super) fn steps(s: &mut Vec<Step>) {
    s.push(settle());
    s.extend(super::flight_compare::sit_with_f("sit"));
    s.push(hold_until("lift off", &[KeyCode::Space], 20.0, |w| above_ground(w) > 20.0));
    for case in &CASES {
        s.push(crash(case));
    }
}
