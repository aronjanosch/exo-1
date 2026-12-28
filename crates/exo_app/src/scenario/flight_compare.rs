//! #381: the same manoeuvres, keys and start pose for whichever ship the run spawns, so the
//! original Rustbucket box hull (`--scenario=flight_compare`) and the starter-ship trial's freighter
//! (`--trial=starter_ship --scenario=flight_compare`) can be compared number by number.
//!
//! Every manoeuvre is driven through `Controls` (keys, the pad's right stick for turns, F for the
//! seat). Setup is a direct state change and says so in the report: the ship is put at the same
//! world pose (above the pole, level, at rest, flight state reset), the walker is put at the
//! helm's stand spot, the test cargo is spawned and locked. Measured values go to the report as
//! `METRIC <manoeuvre>.<value> <number>`; checks only guard broken rules (non-finite state, stale
//! input after standing up, authority after the reseat).
use crate::precision::Wide;
use super::*;
use crate::cargo::{crate_bundle, Crate, Crates};
use crate::ship::{basis_for_up, helm_of, Helm};
use crate::starter_ship::StarterShip;

/// m above the terrain at the pole where the air manoeuvres start. Both ships see the same air
/// density, gravity and wind there.
const AIR_ALT: f64 = 300.0;
/// m above the terrain the hop's ship is put before it lands on its own.
const HOP_DROP: f64 = 1.5;
/// rad/s: below this a turn counts as stopped.
const W_STOP: f64 = 0.005;
/// m/s: below this a translation counts as stopped.
const V_STOP: f64 = 0.05;

/// Marks the test cargo of the loaded runs.
#[derive(Component)]
struct TestCargo;

fn trial(w: &World) -> bool {
    w.contains_resource::<StarterShip>()
}

fn hull_name(w: &World) -> &'static str {
    if trial(w) { "starter-ship freighter (trial)" } else { "Rustbucket (old box hull)" }
}

fn metric(c: &mut Ctx, key: &str, v: f64) {
    let line = format!("METRIC {key} {v:.4}");
    println!("{line}");
    c.report.push(line);
}

fn note(c: &mut Ctx, s: String) {
    println!("NOTE {s}");
    c.report.push(format!("NOTE {s}"));
}

fn origin(w: &mut World) -> DVec3 {
    ship_frame_of(w).origin
}

fn rot(w: &mut World) -> DQuat {
    ship_frame_of(w).rot
}

fn local_vel(w: &mut World) -> DVec3 {
    let r = rot(w);
    r.inverse() * ship_vel(w)
}

fn local_ang(w: &mut World) -> DVec3 {
    let e = ship_e(w);
    let a = w.get::<AngularVelocity>(e).unwrap().0.wide();
    rot(w).inverse() * a
}

fn ang_speed(w: &mut World) -> f64 {
    let e = ship_e(w);
    w.get::<AngularVelocity>(e).unwrap().0.length().wide()
}

/// Position, rotation and both velocities are finite.
fn finite(w: &mut World) -> bool {
    let e = ship_e(w);
    let p = w.get::<Position>(e).unwrap().0;
    let r = w.get::<Rotation>(e).unwrap().0;
    let v = w.get::<LinearVelocity>(e).unwrap().0;
    let a = w.get::<AngularVelocity>(e).unwrap().0.wide();
    p.is_finite() && r.is_finite() && v.is_finite() && a.is_finite()
}

fn watch_finite(w: &mut World, c: &mut Ctx) {
    if !finite(w) {
        c.v.insert("nonfinite", c.v.get("nonfinite").copied().unwrap_or(0.0) + 1.0);
    }
}

fn release_all(w: &mut World) {
    let mut c = w.resource_mut::<Controls>();
    c.held.clear();
    c.pad_axes.clear();
    c.mouse = Vec2::ZERO;
}

/// Direct state change (setup): the ship `lift` m above the terrain at the pole, level, bow to the
/// same heading, at rest, flight state as a fresh ship, gravity compensation on, no input held.
fn put_ship(w: &mut World, lift: f64) {
    let pl = planet(w);
    let up = DVec3::Y;
    teleport_ship(w, pl.centre + up * (pl.surface(up) + lift), basis_for_up(up));
    release_all(w);
    with_ship(w, |s| {
        s.sc.reset_state();
        s.sc.modes.grav_comp = true;
        s.stick = flight_core::VirtualStick::default();
        s.ground.release();
    });
}

fn reset_air() -> Vec<Step> {
    vec![
        Box::new(|w, _| {
            put_ship(w, AIR_ALT);
            true
        }),
        wait(0.5),
    ]
}

/// The helm seat's point in the world (the pilot's place).
fn seat_world(w: &mut World) -> DVec3 {
    let h = helm(w);
    ship_frame_of(w).to_world(h.seat_point())
}

fn helm(w: &mut World) -> Helm {
    let e = ship_e(w);
    helm_of(w.get::<Helm>(e))
}

/// Direct state change (setup): the walker at the helm's stand spot inside the cabin, facing the seat.
fn walker_to_stand(w: &mut World) {
    let e = ship_e(w);
    let f = ship_frame_of(w);
    let v = ship_vel(w);
    let h = helm(w);
    with_player(w, |p| {
        if p.ship.is_none() {
            p.w.change_frame(&Frame::IDENTITY, &f, -v);
            p.ship = Some(e);
        }
        p.w.pos = h.stand + DVec3::Y * 0.05;
        p.w.halt();
    });
    face_towards(w, f.to_world(h.seat + DVec3::Y * 0.8));
}

/// Sit with F (the walker put at the stand spot first); checks the seat took.
fn sit_with_f(name: &'static str) -> Vec<Step> {
    vec![
        Box::new(|w, _| {
            walker_to_stand(w);
            true
        }),
        wait(0.3),
        Box::new(|w, _| {
            tap(w, KeyCode::KeyF);
            true
        }),
        wait(0.6),
        Box::new(move |w, c| {
            let seated = with_player(w, |p| p.seated);
            let (piloted, stick) = with_ship(w, |s| (s.piloted, s.stick.offset.length()));
            check(c, seated && piloted && stick < 1e-9, format!("{name}: seated {seated}, piloted {piloted}, stick {stick:.4}"));
            with_ship(w, |s| s.sc.modes.grav_comp = true);
            true
        }),
    ]
}

/// The hull's numbers as the physics sees them.
fn info() -> Step {
    Box::new(|w, c| {
        let e = ship_e(w);
        let name = hull_name(w);
        let (mass, inertia, thrust, torque, cargo_point) = with_ship(w, |s| (s.sc.mass(), s.sc.inertia(), s.sc.tuning.ship.thrust, s.sc.tuning.ship.torque, s.sc.tuning.ship.cargo_point));
        let (tb, rb) = with_ship(w, |s| (s.sc.thrust_box(1.0, 0.0), s.sc.torque_box()));
        let avian_mass = w.get::<Mass>(e).map(|m| m.0 as f64).unwrap_or(f64::NAN);
        let com = w.get::<CenterOfMass>(e).map(|m| m.0.as_dvec3()).unwrap_or(DVec3::NAN);
        let h = helm(w);
        let eye_lever = (h.seat - com).length();
        let length = if trial(w) {
            let g = &w.resource::<StarterShip>().geo;
            let (lo, hi) = g.boxes.iter().fold((f64::MAX, f64::MIN), |(lo, hi), b| (lo.min(b.centre.z - b.size.z * 0.5), hi.max(b.centre.z + b.size.z * 0.5)));
            hi - lo
        } else {
            8.3
        };
        note(c, format!("hull {name}: mass {mass:.0} kg (Avian {avian_mass:.0}), inertia pitch {:.0} yaw {:.0} roll {:.0} kg m², thrust fwd {:.0} back {:.0} lat {:.0} up {:.0} N, torque pitch {:.0} yaw {:.0} roll {:.0} N m, cargo point {cargo_point:?}", inertia.pitch, inertia.yaw, inertia.roll, thrust.forward, thrust.backward, thrust.right, thrust.up, torque.pitch, torque.yaw, torque.roll));
        note(c, format!("hull {name}: accel box fwd {:.1} lat {:.1} up {:.1} m/s², torque box pitch {:.2} yaw {:.2} roll {:.2} rad/s², centre of mass {com:.2}, seat {:.2}, seat to centre of mass {eye_lever:.2} m, collider length {length:.1} m", tb.forward, tb.right, tb.up, rb.pitch, rb.yaw, rb.roll, h.seat));
        metric(c, "hull.mass_kg", mass);
        metric(c, "hull.length_m", length);
        metric(c, "hull.seat_lever_m", eye_lever);
        true
    })
}

/// W until the nose speed reaches `speed`, then release (and hold `brake`, if any) until rest.
fn brake_from(label: String, speed: f64, brake: Option<KeyCode>) -> Step {
    let (mut phase, mut t0, mut p0, mut dir, mut v0) = (0, 0.0, DVec3::ZERO, DVec3::ZERO, 0.0);
    let (mut max_along, mut min_va, mut t_half, mut t_stop) = (0.0f64, 0.0f64, None::<f64>, None::<f64>);
    Box::new(move |w, c| {
        if c.t == 0.0 {
            begin(w, c, &label);
            keys(w, &[KeyCode::KeyW], true);
            phase = 0;
            (max_along, min_va, t_half, t_stop) = (0.0, 0.0, None, None);
        }
        watch_finite(w, c);
        let v = ship_vel(w);
        if phase == 0 {
            let ns = local_vel(w).dot(DVec3::NEG_Z);
            if ns >= speed || c.t > 20.0 {
                keys(w, &[KeyCode::KeyW], false);
                if let Some(k) = brake {
                    keys(w, &[k], true);
                }
                (t0, p0, dir, v0) = (c.t, origin(w), v.normalize_or_zero(), v.length());
                phase = 1;
            }
            return false;
        }
        let along = (origin(w) - p0).dot(dir);
        max_along = max_along.max(along);
        min_va = min_va.min(v.dot(dir));
        let s = v.length();
        if t_half.is_none() && s < v0 * 0.5 {
            t_half = Some(c.t - t0);
        }
        if t_stop.is_none() && s < V_STOP {
            t_stop = Some(c.t - t0);
        }
        if t_stop.is_some_and(|t| c.t - t0 - t > 2.0) || c.t - t0 > 30.0 {
            if let Some(k) = brake {
                keys(w, &[k], false);
            }
            let back = max_along - along;
            let stop = t_stop.unwrap_or(f64::NAN);
            end(w, c, format!("from {v0:.2} m/s: stopped after {max_along:.2} m in {stop:.2} s (half speed at {:.2} s), back-travel {back:.3} m, reverse speed {:.3} m/s", t_half.unwrap_or(f64::NAN), -min_va));
            metric(c, &format!("{label}.v0"), v0);
            metric(c, &format!("{label}.distance_m"), max_along);
            metric(c, &format!("{label}.t_half_s"), t_half.unwrap_or(f64::NAN));
            metric(c, &format!("{label}.t_stop_s"), stop);
            metric(c, &format!("{label}.overshoot_back_m"), back);
            metric(c, &format!("{label}.reverse_speed"), -min_va);
            return true;
        }
        false
    })
}

/// Full stick on one turn axis for `hold` s (a step, or a pulse when short), then centred until
/// the turn stops. `axis` 0 pitch (local x), 1 yaw (local y).
fn turn(label: String, pad: GamepadAxis, axis: usize, hold: f64) -> Step {
    let mut trace: Vec<(f64, f64)> = Vec::new();
    let (mut angle, mut angle_at_release, mut w_at_release, mut t_stop) = (0.0f64, 0.0f64, 0.0f64, None::<f64>);
    let (mut seat0, mut seat_max) = (DVec3::ZERO, 0.0f64);
    Box::new(move |w, c| {
        if c.t == 0.0 {
            begin(w, c, &label);
            w.resource_mut::<Controls>().pad_axes.insert(pad, 1.0);
            trace.clear();
            (angle, angle_at_release, w_at_release, t_stop) = (0.0, 0.0, 0.0, None);
            seat0 = seat_world(w);
            seat_max = 0.0;
        }
        watch_finite(w, c);
        // Where the pilot sits: the ship turns about its centre of mass, so the seat swings.
        let seat = seat_world(w);
        seat_max = seat_max.max(seat.distance(seat0));
        let wl = local_ang(w).to_array()[axis];
        angle += wl * c.dt;
        trace.push((c.t, wl));
        if c.t >= hold && trace.len() > 1 && w.resource::<Controls>().pad_axes.contains_key(&pad) {
            w.resource_mut::<Controls>().pad_axes.remove(&pad);
            (angle_at_release, w_at_release) = (angle, wl);
        }
        if c.t > hold && t_stop.is_none() && ang_speed(w) < W_STOP {
            t_stop = Some(c.t - hold);
        }
        if t_stop.is_some_and(|t| c.t - hold - t > 0.5) || c.t > hold + 8.0 {
            let sign = if angle_at_release >= 0.0 { 1.0 } else { -1.0 };
            let held: Vec<(f64, f64)> = trace.iter().filter(|(t, _)| *t <= hold).map(|(t, x)| (*t, x * sign)).collect();
            let peak = held.iter().map(|x| x.1).fold(0.0, f64::max);
            let t_at = |share: f64| held.iter().find(|x| x.1 >= peak * share).map_or(f64::NAN, |x| x.0);
            let accel = held.windows(2).map(|p| (p[1].1 - p[0].1) / (p[1].0 - p[0].0).max(1e-9)).fold(0.0, f64::max);
            let reverse = trace.iter().filter(|(t, _)| *t > hold).map(|(_, x)| -x * sign).fold(0.0, f64::max);
            let after = (angle - angle_at_release) * sign;
            let settle = w_at_release * sign;
            let stop = t_stop.unwrap_or(f64::NAN);
            let seat_end = seat.distance(seat0);
            end(w, c, format!("peak {:.1} deg/s ({:.1} at release), 90 % at {:.3} s, peak accel {:.1} deg/s², turned {:.2} deg held + {:.2} deg after release, stop {stop:.2} s, reverse {:.2} deg/s, seat moved {seat_end:.2} m (max {seat_max:.2})", peak.to_degrees(), settle.to_degrees(), t_at(0.9), accel.to_degrees(), (angle_at_release * sign).to_degrees(), after.to_degrees(), reverse.to_degrees()));
            metric(c, &format!("{label}.seat_travel_m"), seat_end);
            metric(c, &format!("{label}.peak_rate_dps"), peak.to_degrees());
            metric(c, &format!("{label}.rate_at_release_dps"), settle.to_degrees());
            metric(c, &format!("{label}.t50_s"), t_at(0.5));
            metric(c, &format!("{label}.t90_s"), t_at(0.9));
            metric(c, &format!("{label}.peak_accel_dps2"), accel.to_degrees());
            metric(c, &format!("{label}.angle_held_deg"), (angle_at_release * sign).to_degrees());
            metric(c, &format!("{label}.angle_after_release_deg"), after.to_degrees());
            metric(c, &format!("{label}.t_stop_s"), stop);
            metric(c, &format!("{label}.reverse_rate_dps"), reverse.to_degrees());
            return true;
        }
        false
    })
}

/// Hold `key` for `hold` s, then let the coupled assist stop the ship; along `local` (ship axis).
fn pulse(label: String, key: KeyCode, local: DVec3, hold: f64) -> Step {
    let (mut p0, mut dir, mut peak, mut max_d, mut rev, mut t_stop, mut released) = (DVec3::ZERO, DVec3::ZERO, 0.0f64, 0.0f64, 0.0f64, None::<f64>, false);
    Box::new(move |w, c| {
        if c.t == 0.0 {
            begin(w, c, &label);
            keys(w, &[key], true);
            (p0, dir) = (origin(w), rot(w) * local);
            (peak, max_d, rev, t_stop, released) = (0.0, 0.0, 0.0, None, false);
        }
        watch_finite(w, c);
        if !released && c.t >= hold {
            keys(w, &[key], false);
            released = true;
        }
        let v = ship_vel(w).dot(dir);
        let d = (origin(w) - p0).dot(dir);
        peak = peak.max(v);
        max_d = max_d.max(d);
        if released {
            rev = rev.max(-v);
            if t_stop.is_none() && ship_vel(w).length() < V_STOP / 2.5 {
                t_stop = Some(c.t - hold);
            }
        }
        if t_stop.is_some_and(|t| c.t - hold - t > 1.0) || c.t > hold + 15.0 {
            let stop = t_stop.unwrap_or(f64::NAN);
            end(w, c, format!("{hold:.2} s pulse: peak {peak:.3} m/s, moved {max_d:.3} m, settled at {d:.3} m, stop {stop:.2} s after release, reverse {rev:.3} m/s"));
            metric(c, &format!("{label}.peak_speed"), peak);
            metric(c, &format!("{label}.max_offset_m"), max_d);
            metric(c, &format!("{label}.final_offset_m"), d);
            metric(c, &format!("{label}.t_stop_s"), stop);
            metric(c, &format!("{label}.reverse_speed"), rev);
            return true;
        }
        false
    })
}

/// From rest on the ground: Space for `climb` s, hands off for `hover` s, then Ctrl until the ship
/// rests. Lateral drift is the origin's distance from the lift-off spot across the planet's up,
/// sampled at the end of each phase, at the first ground contact and at rest.
fn hop(label: String, climb: f64, hover: f64) -> Step {
    let (mut phase, mut p0, mut up, mut t1, mut t2) = (0, DVec3::ZERO, DVec3::Y, 0.0, 0.0);
    let (mut height, mut drift_climb, mut drift_hover, mut drift_touch, mut sink, mut tilt, mut lat_speed) = (0.0f64, 0.0f64, 0.0f64, f64::NAN, 0.0f64, 0.0f64, 0.0f64);
    let lateral = |d: DVec3, up: DVec3| (d - up * d.dot(up)).length();
    Box::new(move |w, c| {
        if c.t == 0.0 {
            begin(w, c, &label);
            p0 = origin(w);
            up = planet(w).up(p0);
            keys(w, &[KeyCode::Space], true);
            phase = 0;
            (height, drift_climb, drift_hover, drift_touch, sink, tilt, lat_speed) = (0.0, 0.0, 0.0, f64::NAN, 0.0, 0.0, 0.0);
        }
        watch_finite(w, c);
        let p = origin(w);
        let v = ship_vel(w);
        height = height.max((p - p0).dot(up));
        lat_speed = lat_speed.max(lateral(v, up));
        let ship_up = rot(w) * DVec3::Y;
        tilt = tilt.max(ship_up.angle_between(up).to_degrees());
        match phase {
            0 if c.t >= climb => {
                keys(w, &[KeyCode::Space], false);
                (phase, t1) = (1, c.t);
            }
            1 => {
                drift_climb = drift_climb.max(lateral(p - p0, up));
                if c.t - t1 >= hover {
                    drift_hover = lateral(p - p0, up);
                    keys(w, &[KeyCode::ControlLeft], true);
                    (phase, t2) = (2, c.t);
                }
            }
            2 => {
                sink = sink.max(-v.dot(up));
                let grounded = with_ship(w, |s| s.grounded);
                if grounded && drift_touch.is_nan() {
                    drift_touch = lateral(p - p0, up);
                }
                let rest = grounded && v.length() < 0.02;
                if (c.t - t2 > 2.0 && rest) || c.t - t2 > 90.0 {
                    keys(w, &[KeyCode::ControlLeft], false);
                    let touch = lateral(p - p0, up);
                    end(w, c, format!("climbed {height:.2} m; drift from lift-off: {drift_climb:.3} m max while up, {drift_hover:.3} m after the hover, {drift_touch:.3} m at first contact, {touch:.3} m at rest; descent {:.1} s, sink max {sink:.2} m/s, lateral speed max {lat_speed:.3} m/s, tilt max {tilt:.2} deg", c.t - t2));
                    metric(c, &format!("{label}.climb_m"), height);
                    metric(c, &format!("{label}.drift_up_max_m"), drift_climb);
                    metric(c, &format!("{label}.drift_after_hover_m"), drift_hover);
                    metric(c, &format!("{label}.drift_first_contact_m"), drift_touch);
                    metric(c, &format!("{label}.drift_at_rest_m"), touch);
                    metric(c, &format!("{label}.descent_s"), c.t - t2);
                    metric(c, &format!("{label}.sink_max"), sink);
                    metric(c, &format!("{label}.lateral_speed_max"), lat_speed);
                    metric(c, &format!("{label}.tilt_max_deg"), tilt);
                    return true;
                }
            }
            _ => {}
        }
        false
    })
}

/// The ground under the ship has its collider patches (back from the air manoeuvres the ring
/// rebuilds them in wall time; landing before that fell into the terrain once).
fn ground_ready() -> Step {
    Box::new(|w, c| {
        let p = origin(w);
        let ring = w.resource::<Ring>();
        let ready = ring.pending() == 0 && ring.has_patch_near(p) && w.get_resource::<crate::terrain::Terrain>().is_none_or(|t| t.pending == 0);
        if ready && c.t > 0.5 || c.t > 30.0 {
            check(c, ready, format!("ground patches ready under the hop spot after {:.1} s", c.t));
            return true;
        }
        false
    })
}

fn hop_steps(s: &mut Vec<Step>, label: &str) {
    s.push(Box::new(|w, _| {
        put_ship(w, HOP_DROP);
        true
    }));
    s.push(ground_ready());
    s.push(land("hop: settle on the ground (Ctrl)"));
    s.push(wait(1.0));
    s.push(hop(format!("{label}.hop"), 0.8, 5.0));
}

/// W to `speed`, a turn held on the stick, then F with both still held: the pilot stands up. The
/// walker keeps W for 0.8 s, then every input is released; the ship is followed until it rests.
fn exit_in_flight(speed: f64) -> Step {
    let (mut phase, mut t_f, mut p_f, mut dir, mut nose_f, mut v_f, mut w_f) = (0, 0.0, DVec3::ZERO, DVec3::ZERO, 0.0, 0.0, 0.0);
    let (mut dv, mut stick_after, mut thrust_after, mut max_along, mut t_stop, mut t_wstop) = (f64::NAN, f64::NAN, DVec3::ZERO, 0.0f64, None::<f64>, None::<f64>);
    Box::new(move |w, c| {
        if c.t == 0.0 {
            begin(w, c, "exit: stand up in flight with W and a turn held");
            keys(w, &[KeyCode::KeyW], true);
            phase = 0;
            (max_along, t_stop, t_wstop) = (0.0, None, None);
        }
        watch_finite(w, c);
        let nose = local_vel(w).dot(DVec3::NEG_Z);
        match phase {
            0 if nose >= speed || c.t > 20.0 => {
                w.resource_mut::<Controls>().pad_axes.insert(GamepadAxis::RightStickX, 0.6);
                phase = 1;
                t_f = c.t;
            }
            // A turn builds for 0.3 s, then F (W and the stick still held).
            1 if c.t - t_f >= 0.3 => {
                tap(w, KeyCode::KeyF);
                (t_f, p_f, nose_f, v_f, w_f) = (c.t, origin(w), nose, ship_vel(w).length(), ang_speed(w));
                dir = ship_vel(w).normalize_or_zero();
                phase = 2;
            }
            2 => {
                max_along = max_along.max((origin(w) - p_f).dot(dir));
                if c.t - t_f >= 0.8 {
                    dv = nose - nose_f;
                    stick_after = with_ship(w, |s| s.stick.offset.length());
                    thrust_after = with_ship(w, |s| s.thrust_signal());
                    release_all(w);
                    phase = 3;
                }
            }
            3 => {
                max_along = max_along.max((origin(w) - p_f).dot(dir));
                if t_stop.is_none() && ship_vel(w).length() < V_STOP {
                    t_stop = Some(c.t - t_f);
                }
                if t_wstop.is_none() && ang_speed(w) < W_STOP {
                    t_wstop = Some(c.t - t_f);
                }
                if (t_stop.is_some() && t_wstop.is_some()) || c.t - t_f > 30.0 {
                    let seated = with_player(w, |p| p.seated);
                    let piloted = with_ship(w, |s| s.piloted);
                    let (stop, wstop) = (t_stop.unwrap_or(f64::NAN), t_wstop.unwrap_or(f64::NAN));
                    end(w, c, format!("F at {v_f:.2} m/s, turning {:.1} deg/s: nose speed {dv:+.3} m/s over 0.8 s with W held, stopped {max_along:.2} m past the F spot in {stop:.2} s, turn stopped in {wstop:.2} s, stick {stick_after:.4}, assist thrust share {:.2} {:.2} {:.2}", w_f.to_degrees(), thrust_after.x, thrust_after.y, thrust_after.z));
                    metric(c, "exit.v_at_f", v_f);
                    metric(c, "exit.rate_at_f_dps", w_f.to_degrees());
                    metric(c, "exit.nose_dv_08s", dv);
                    metric(c, "exit.distance_m", max_along);
                    metric(c, "exit.t_stop_s", stop);
                    metric(c, "exit.t_turn_stop_s", wstop);
                    check(c, !seated && !piloted, format!("exit: the pilot stood up (seated {seated}, piloted {piloted})"));
                    check(c, dv < 0.5, format!("exit: no stale W on the empty helm (nose speed {dv:+.3} m/s in 0.8 s)"));
                    check(c, stick_after < 1e-9, format!("exit: stick centred on the empty helm ({stick_after:.4})"));
                    check(c, t_stop.is_some() && t_wstop.is_some(), format!("exit: the unpiloted ship comes to rest (stop {stop:.2} s, turn {wstop:.2} s)"));
                    return true;
                }
            }
            _ => {}
        }
        false
    })
}

/// After the reseat: nothing moves on its own, then W and the stick answer.
fn authority_after_reseat() -> Step {
    let (mut v0, mut nose0, mut w_idle, mut dv) = (0.0, 0.0, 0.0f64, 0.0);
    Box::new(move |w, c| {
        if c.t == 0.0 {
            begin(w, c, "reseat: authority");
            v0 = ship_vel(w).length();
            w_idle = ang_speed(w);
        }
        watch_finite(w, c);
        let nose = local_vel(w).dot(DVec3::NEG_Z);
        if c.t < 0.5 {
            // Hands off: no input left from before the exit.
            w_idle = w_idle.max(ang_speed(w));
            nose0 = nose;
            return false;
        }
        if c.t < 1.5 {
            keys(w, &[KeyCode::KeyW], true);
            dv = nose - nose0;
            return false;
        }
        if c.t < 2.0 {
            keys(w, &[KeyCode::KeyW], false);
            w.resource_mut::<Controls>().pad_axes.insert(GamepadAxis::RightStickX, 1.0);
            return false;
        }
        let rate = local_ang(w).y.abs();
        w.resource_mut::<Controls>().pad_axes.clear();
        end(w, c, format!("at rest {v0:.3} m/s, idle turn {:.3} deg/s, W 1 s: {dv:+.2} m/s, stick 0.5 s: {:.1} deg/s", w_idle.to_degrees(), rate.to_degrees()));
        check(c, v0 < 0.1 && w_idle < 0.01, format!("reseat: no motion from old input ({v0:.3} m/s, {:.3} deg/s)", w_idle.to_degrees()));
        // Any clear answer counts, also a heavy ship's slow one.
        check(c, dv > 1.0 && rate > 0.1, format!("reseat: the ship answers W ({dv:+.2} m/s) and the stick ({:.1} deg/s)", rate.to_degrees()));
        true
    })
}

/// Where the cargo is: the test cases (ship, locked) and any case outside a ship within 40 m.
fn cargo_where(what: &'static str) -> Step {
    Box::new(move |w, c| {
        let e = ship_e(w);
        let f = ship_frame_of(w);
        let mut q = w.query::<(&Crate, Option<&TestCargo>)>();
        let mut parts = Vec::new();
        for (cr, test) in q.iter(w) {
            let at = if cr.ship.is_some() { f.to_local(f.to_world(cr.body.pos)) } else { f.to_local(cr.body.pos) };
            if test.is_some() || at.length() < 40.0 {
                parts.push(format!("{}{} {} at {:.2} {:.2} {:.2} (ship frame){}", if test.is_some() { "test " } else { "" }, if cr.ship == Some(e) { "aboard" } else { "outside" }, if cr.locked { "locked" } else { "loose" }, at.x, at.y, at.z, if cr.body.asleep { "" } else { " awake" }));
            }
        }
        note(c, format!("{what}: {}", parts.join("; ")));
        true
    })
}

/// Decoupled: W to `speed`, C and release; coast, turn the nose, recouple and let it stop.
fn decoupled(speed: f64, coast: f64) -> Step {
    let (mut phase, mut t0, mut v0, mut vel0, mut alt0, mut tc) = (0, 0.0, 0.0, DVec3::ZERO, 0.0, 0.0);
    let (mut v_coast, mut turn_dir, mut turn_nose, mut t_stop) = (0.0, 0.0, 0.0, None::<f64>);
    Box::new(move |w, c| {
        if c.t == 0.0 {
            begin(w, c, "decoupled coast");
            keys(w, &[KeyCode::KeyW], true);
            (phase, t_stop) = (0, None);
        }
        watch_finite(w, c);
        let v = ship_vel(w);
        match phase {
            0 if local_vel(w).dot(DVec3::NEG_Z) >= speed || c.t > 20.0 => {
                keys(w, &[KeyCode::KeyW], false);
                tap(w, KeyCode::KeyC);
                (t0, v0, vel0, alt0, phase) = (c.t, v.length(), v, altitude(w), 1);
            }
            1 if c.t - t0 >= coast => {
                v_coast = v.length();
                c.v.insert("dc_alt", altitude(w) - alt0);
                c.v.insert("dc_dir", v.angle_between(vel0).to_degrees());
                c.p.insert("dc_nose", rot(w) * DVec3::NEG_Z);
                c.p.insert("dc_vel", v);
                w.resource_mut::<Controls>().pad_axes.insert(GamepadAxis::RightStickX, 1.0);
                (tc, phase) = (c.t, 2);
            }
            2 if c.t - tc >= 1.0 => {
                w.resource_mut::<Controls>().pad_axes.clear();
                turn_nose = (rot(w) * DVec3::NEG_Z).angle_between(c.p["dc_nose"]).to_degrees();
                turn_dir = v.angle_between(c.p["dc_vel"]).to_degrees();
                tap(w, KeyCode::KeyC);
                (tc, phase) = (c.t, 3);
            }
            3 => {
                if t_stop.is_none() && v.length() < V_STOP {
                    t_stop = Some(c.t - tc);
                }
                if t_stop.is_some() || c.t - tc > 40.0 {
                    let coupled = with_ship(w, |s| s.sc.status.coupled);
                    let stop = t_stop.unwrap_or(f64::NAN);
                    end(w, c, format!("from {v0:.2} m/s: {v_coast:.2} m/s after {coast:.0} s, height {:+.2} m, path turned {:.3} deg; nose turned {turn_nose:.1} deg in 1 s, velocity turned {turn_dir:.3} deg; recoupled: rest after {stop:.2} s", c.v["dc_alt"], c.v["dc_dir"]));
                    metric(c, "decoupled.v0", v0);
                    metric(c, "decoupled.v_after_coast", v_coast);
                    metric(c, "decoupled.height_change_m", c.v["dc_alt"]);
                    metric(c, "decoupled.path_turn_deg", c.v["dc_dir"]);
                    metric(c, "decoupled.nose_turn_deg", turn_nose);
                    metric(c, "decoupled.velocity_turn_deg", turn_dir);
                    metric(c, "decoupled.recouple_stop_s", stop);
                    check(c, coupled, "decoupled: coupled again after the second C".into());
                    return true;
                }
            }
            _ => {}
        }
        false
    })
}

/// Direct state change (setup): one medium (60 kg) and one small (15 kg) case on the cabin floor,
/// loose for 1 s (is their mass in the ship?), then mag-locked like a secured case.
fn load_cargo() -> Vec<Step> {
    vec![
        Box::new(|w, c| {
            let e = ship_e(w);
            let table = w.resource::<Crates>().0.clone();
            let spots: Vec<(&str, DVec3)> = if trial(w) {
                let bay = w.resource::<StarterShip>().geo.anchor("cargo_bay").at;
                ["medium", "small"].iter().zip([-1.2, 1.2]).map(|(n, x)| (*n, bay + DVec3::new(x, table.get(n).unwrap().extents[1] * 0.5 + 0.01, 0.0))).collect()
            } else {
                ["medium", "small"].iter().zip([-1.0, 1.0]).map(|(n, x)| (*n, crate::cargo::cabin_floor_pos(&table, n, x, 1.5))).collect()
            };
            for (n, at) in spots {
                let id = w.spawn(crate_bundle(&table, n, Some(e), at, DVec3::NEG_Z)).id();
                w.entity_mut(id).insert(TestCargo);
            }
            c.v.insert("mass_empty", with_ship(w, |s| s.sc.mass()));
            true
        }),
        wait(1.0),
        Box::new(|w, c| {
            let e = ship_e(w);
            let loose = with_ship(w, |s| s.sc.mass());
            let mut q = w.query_filtered::<&Crate, With<TestCargo>>();
            let locked_alone = q.iter(w).filter(|cr| cr.locked).count();
            let aboard = q.iter(w).filter(|cr| cr.ship == Some(e)).count();
            note(c, format!("cargo: 75 kg loose aboard ({aboard} of 2 in the cabin, {locked_alone} locked by the plates on their own): ship mass {loose:.1} kg (empty {:.1})", c.v["mass_empty"]));
            metric(c, "cargo.mass_loose_kg", loose);
            let mut q = w.query_filtered::<&mut Crate, With<TestCargo>>();
            for mut cr in q.iter_mut(w) {
                cr.locked = true;
                cr.body.asleep = true;
                cr.body.vel = DVec3::ZERO;
            }
            true
        }),
        wait(0.2),
        Box::new(|w, c| {
            let e = ship_e(w);
            let (m, i) = with_ship(w, |s| (s.sc.mass(), s.sc.inertia()));
            let avian = w.get::<Mass>(e).map(|m| m.0 as f64).unwrap_or(f64::NAN);
            note(c, format!("cargo: 75 kg locked: ship mass {m:.1} kg (Avian {avian:.1}), inertia pitch {:.0} yaw {:.0} roll {:.0}", i.pitch, i.yaw, i.roll));
            metric(c, "cargo.mass_locked_kg", m);
            check(c, (m - c.v["mass_empty"] - 75.0).abs() < 1e-6 && (avian - m).abs() < 0.5, format!("cargo: locked cargo reaches the flight model and the body ({m:.1} / {avian:.1} kg)"));
            true
        }),
    ]
}

fn manoeuvres(s: &mut Vec<Step>, tag: &str) {
    let l = |x: &str| format!("{tag}.{x}");
    s.extend(reset_air());
    s.push(brake_from(l("release50"), 50.0, None));
    s.extend(reset_air());
    s.push(brake_from(l("brake50"), 50.0, Some(KeyCode::KeyX)));
    s.extend(reset_air());
    s.push(turn(l("yaw_step"), GamepadAxis::RightStickX, 1, 1.5));
    s.extend(reset_air());
    s.push(turn(l("yaw_tap"), GamepadAxis::RightStickX, 1, 0.1));
    s.extend(reset_air());
    s.push(turn(l("pitch_step"), GamepadAxis::RightStickY, 0, 1.5));
    s.extend(reset_air());
    s.push(turn(l("pitch_tap"), GamepadAxis::RightStickY, 0, 0.1));
    s.extend(reset_air());
    s.push(pulse(l("lateral_03"), KeyCode::KeyD, DVec3::X, 0.3));
    s.extend(reset_air());
    s.push(pulse(l("lateral_01"), KeyCode::KeyD, DVec3::X, 0.1));
    s.extend(reset_air());
    s.push(pulse(l("vertical_01"), KeyCode::Space, DVec3::Y, 0.1));
    s.extend(reset_air());
    s.push(pulse(l("vertical_03"), KeyCode::Space, DVec3::Y, 0.3));
}

pub(super) fn steps(s: &mut Vec<Step>) {
    s.push(settle());
    s.extend(sit_with_f("sit"));
    s.push(info());

    s.push(cargo_where("cargo at the start"));
    hop_steps(s, "empty");
    s.push(cargo_where("cargo after the empty hop"));
    manoeuvres(s, "empty");

    // Seated release against standing up with the inputs held.
    s.extend(reset_air());
    s.push(brake_from("release30".into(), 30.0, None));
    s.extend(reset_air());
    s.push(exit_in_flight(30.0));
    s.extend(sit_with_f("reseat"));
    s.push(authority_after_reseat());

    s.extend(reset_air());
    s.push(decoupled(50.0, 5.0));

    // Loaded: the same air manoeuvres and the hop with 75 kg of cases locked aboard.
    s.extend(load_cargo());
    manoeuvres(s, "loaded");
    s.push(cargo_where("cargo before the loaded hop"));
    hop_steps(s, "loaded");
    s.push(cargo_where("cargo after the loaded hop"));

    // The profile key on the ground and in the air: the other flight profile and back.
    for (lift, what) in [(None, "on the ground"), (Some(AIR_ALT), "in the air")] {
        s.push(Box::new(move |w, c| {
            if !trial(w) {
                return true;
            }
            if c.t == 0.0 {
                if let Some(lift) = lift {
                    put_ship(w, lift);
                }
                c.v.insert("mass_before", with_ship(w, |s| s.sc.mass()));
                tap(w, KeyCode::Comma);
                c.v.insert("mass_other", 0.0);
            }
            watch_finite(w, c);
            if c.t > 1.0 && c.v["mass_other"] == 0.0 {
                let m = with_ship(w, |s| s.sc.mass());
                c.v.insert("mass_other", m);
                tap(w, KeyCode::Comma);
            }
            if c.t < 2.0 {
                return false;
            }
            let (before, other, now) = (c.v["mass_before"], c.v["mass_other"], with_ship(w, |s| s.sc.mass()));
            let heavy = |m: f64| m > 30_000.0;
            let speed = ship_vel(w).length();
            check(c, heavy(before) != heavy(other) && heavy(other) != heavy(now) && speed < 1.0, format!("profile key {what}: {before:.0} kg, {other:.0} kg, {now:.0} kg, {speed:.2} m/s"));
            true
        }));
    }

    s.push(Box::new(|_, c| {
        let n = c.v.get("nonfinite").copied().unwrap_or(0.0);
        check(c, n == 0.0, format!("finite ship state in every manoeuvre tick ({n:.0} non-finite ticks)"));
        true
    }));
}
