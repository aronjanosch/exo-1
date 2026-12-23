//! #378: the cockpit view, the landing scope (K) and the exterior view (L) of the starter ship,
//! driven through `Controls`. `starter_ship_view` seats the pilot, switches the views and the
//! scope parked and hovering, looks around the hull with the right mouse button and checks that no
//! switch or look touches the flight controls; standing up ends the exterior view.
//! `starter_ship_approach` flies a scripted approach from the parked start to the nearest pad and
//! lands, with the same three views shot over the pad (comparison material, no pass/fail on the
//! numbers: a scripted pilot is not a human one).
use crate::precision::Wide;
use super::starter_ship::anchor;
use super::*;
use crate::origin::WorldPose;
use crate::starter_ship::helm::HelmView;
use crate::starter_ship::landing_aid::{nearest_pad, LandingScope};
use crate::starter_ship::StarterShip;
use crate::view::MainCamera;
use flight_core::sc::Modes;

fn shot_step(dir: std::path::PathBuf, windowed: bool, tag: &'static str) -> Step {
    Box::new(move |w, c| {
        shot(w, c, &dir, windowed, tag);
        true
    })
}

/// Shortcut onto the helm's stand spot, facing the seat (test setup, not a game path), then F.
fn sit_at_helm() -> Vec<Step> {
    vec![
        Box::new(|w, _| {
            let e = ship_e(w);
            let f = ship_frame_of(w);
            let v = ship_vel(w);
            let at = anchor(w, "seat_stand") + DVec3::Y * 0.05;
            with_player(w, |p| {
                if p.ship.is_none() {
                    p.w.change_frame(&Frame::IDENTITY, &f, -v);
                    p.ship = Some(e);
                }
                p.w.pos = at;
                p.w.halt();
            });
            let t = f.to_world(anchor(w, "seat") + DVec3::Y);
            face_towards(w, t);
            true
        }),
        wait(0.3),
        Box::new(|w, c| {
            tap(w, KeyCode::KeyF);
            c.v.insert("sat", 0.0);
            true
        }),
        wait(0.8),
        Box::new(|w, c| {
            let (seated, piloted) = (with_player(w, |p| p.seated), with_ship(w, |s| s.piloted));
            check(c, seated && piloted, format!("sit at the helm: seated {seated}, piloted {piloted}"));
            with_ship(w, |s| s.sc.modes.grav_comp = true);
            true
        }),
    ]
}

/// The flight controls a view switch must not touch: modes, stick, the held keys' resolved thrust.
#[derive(Clone, Copy, Debug, PartialEq)]
struct ControlState {
    modes: Modes,
    stick: DVec2,
    thrust: DVec3,
}

fn control_state(w: &mut World) -> ControlState {
    let (modes, stick) = with_ship(w, |s| (s.sc.modes, s.stick.offset));
    ControlState { modes, stick, thrust: w.resource::<crate::controls::Actions>().move_dir }
}

fn exterior_on(w: &World) -> bool {
    w.resource::<ViewState>().exterior.on
}

fn camera(w: &mut World) -> Option<(DVec3, DQuat)> {
    let mut q = w.query_filtered::<&WorldPose, With<MainCamera>>();
    q.single(w).ok().map(|p| (p.pos, p.rot))
}

/// Camera distance from the seated eye (m, world), and its height over the ground.
fn camera_from_eye(w: &mut World) -> Option<(f64, f64)> {
    let (p, _) = camera(w)?;
    let f = ship_frame_of(w);
    let e = ship_e(w);
    let eye = f.to_world(w.get::<HelmView>(e)?.eye);
    Some((p.distance(eye), planet(w).above_ground(p)))
}

/// Remember the control state, tap `key`, wait, and check the control state is unchanged (but
/// for landing mode when the key is K) and the exterior view is `want_exterior`; the camera sits at
/// the eye in first person and out around the hull in the exterior view (where the headless camera
/// runs).
fn switch(name: &'static str, key: KeyCode, want_exterior: bool) -> Step {
    Box::new(move |w, c| {
        if c.t == 0.0 {
            let mut s = control_state(w);
            if key == KeyCode::KeyK {
                s.modes.landing = !s.modes.landing;
            }
            w.insert_resource(Remembered(s));
            tap(w, key);
            return false;
        }
        if c.t < 0.4 {
            return false;
        }
        let before = w.resource::<Remembered>().0;
        let now = control_state(w);
        let ext = exterior_on(w);
        let cam = camera_from_eye(w);
        let cam_ok = match cam {
            None => true,
            Some((d, agl)) if want_exterior => d > 15.0 && agl > flight_core::exterior::GROUND_CLEAR - 0.05,
            Some((d, _)) => d < 0.1,
        };
        let cam_note = cam.map_or("no camera".into(), |(d, agl)| format!("camera {d:.2} m from the eye, {agl:.1} m over the ground"));
        check(c, ext == want_exterior && now == before && cam_ok, format!("{name}: exterior {ext} (want {want_exterior}), controls unchanged {}, {cam_note}", now == before));
        true
    })
}

#[derive(Resource)]
struct Remembered(ControlState);

/// Hold the right mouse button and move the mouse for `secs` in the exterior view: the camera
/// turns, the ship does not (direct mouse mode here: a leak would turn it at once).
fn free_look(name: &'static str, secs: f64, per_tick: Vec2) -> Step {
    Box::new(move |w, c| {
        if c.t == 0.0 {
            begin(w, c, name);
            let s = control_state(w);
            w.insert_resource(Remembered(s));
            let v = w.resource::<ViewState>().exterior;
            c.v.insert("yaw0", v.yaw);
            c.v.insert("pitch0", v.pitch);
            c.v.insert("turn_max", 0.0);
        }
        {
            // The last tick moves no mouse: the button lets go with the mouse at rest (a release
            // while the mouse still moves hands that motion to the stick, as it should).
            let mut ctl = w.resource_mut::<Controls>();
            ctl.secondary_held = true;
            if c.t < secs {
                ctl.mouse += per_tick;
            }
        }
        let e = ship_e(w);
        let wv = w.get::<AngularVelocity>(e).map_or(0.0, |a| a.0.length());
        let m = c.v["turn_max"].max(wv.wide());
        c.v.insert("turn_max", m);
        if let Some((p, r)) = camera(w) {
            if !(p.is_finite() && r.is_finite()) {
                c.v.insert("nan", 1.0);
            }
        }
        if c.t < secs {
            return false;
        }
        w.resource_mut::<Controls>().secondary_held = false;
        let v = w.resource::<ViewState>().exterior;
        let moved = (v.yaw - c.v["yaw0"]).abs() + (v.pitch - c.v["pitch0"]).abs();
        let before = w.resource::<Remembered>().0;
        let now = control_state(w);
        let nan = c.v.get("nan").is_some();
        let turn = c.v["turn_max"];
        end(w, c, format!("view moved {moved:.2} rad (yaw {:.2}, pitch {:.2}), ship turn rate at most {turn:.4} rad/s", v.yaw, v.pitch));
        check(c, moved > 0.1 && now == before && turn < 0.02 && !nan, format!("{name}: the view turns ({moved:.2} rad), the ship does not ({turn:.4} rad/s), controls unchanged {}, camera finite {}", now == before, !nan));
        true
    })
}

fn scope(w: &mut World) -> LandingScope {
    let e = ship_e(w);
    w.get::<LandingScope>(e).cloned().unwrap_or_default()
}

/// Wait until the scope is up (or down), then check its readout.
fn scope_until(name: &'static str, up: bool, limit: f64) -> Step {
    Box::new(move |w, c| {
        let s = scope(w);
        let done = if up { s.deploy >= 1.0 } else { s.deploy <= 0.0 };
        if !done && c.t < limit {
            return false;
        }
        let r = s.readout.as_ref();
        let note = match r {
            Some(r) => format!(
                "height {}, descent {:.2} m/s, drift {:.2} m/s, slope {}, heading {}, feet {:?}, pad {}, landed lamp {}",
                r.height.map_or("unknown".into(), |h| format!("{h:.2} m")),
                r.descent,
                r.drift.length(),
                r.slope_deg.map_or("unknown".into(), |s| format!("{s:.1} deg")),
                r.heading_deg.map_or("unknown".into(), |h| format!("{h:.0} deg")),
                r.feet.iter().map(|f| f.state).collect::<Vec<_>>(),
                r.pad.map_or("none in range".into(), |p| format!("{:.1} m away (r {:.0} m), feet on it {}", p.at.length(), p.radius, p.feet_on_pad)),
                s.landed
            ),
            None => "no readout".into(),
        };
        let finite = r.is_none_or(|r| r.descent.is_finite() && r.drift.is_finite() && r.feet.iter().all(|f| f.at.is_finite()) && r.height.is_none_or(f64::is_finite));
        let ok = done && finite && if up { r.is_some_and(|r| r.feet.len() == 4) } else { r.is_none() };
        check(c, ok, format!("{name}: scope {} after {:.2} s; {note}", if up { "up" } else { "down" }, c.t));
        true
    })
}

pub(super) fn view_steps(s: &mut Vec<Step>, out_dir: &std::path::Path, windowed: bool) {
    let dir = out_dir.to_path_buf();
    let shot = |tag: &'static str| shot_step(dir.clone(), windowed, tag);
    s.push(settle());
    s.extend(sit_at_helm());
    s.push(Box::new(|w, c| {
        let e = ship_e(w);
        let hv = *w.get::<HelmView>(e).unwrap();
        let seat = anchor(w, "seat");
        check(c, (hv.eye.y - seat.y - 1.35).abs() < 0.02, format!("seated eye {:.2} m over the deck (pilot_eye anchor)", hv.eye.y - seat.y));
        true
    }));
    s.push(shot("fp-parked"));
    s.push(wait(0.5));

    // Parked: L in and out, then L and stand up.
    s.push(switch("L: exterior view (parked)", KeyCode::KeyL, true));
    s.push(shot("ext-parked"));
    s.push(wait(0.5));
    s.push(switch("L: back to the cockpit (parked)", KeyCode::KeyL, false));
    s.push(switch("L: exterior again", KeyCode::KeyL, true));
    s.push(Box::new(|w, _| {
        tap(w, KeyCode::KeyF);
        true
    }));
    s.push(wait(0.8));
    s.push(Box::new(|w, c| {
        let (seated, ext) = (with_player(w, |p| p.seated), exterior_on(w));
        check(c, !seated && !ext, format!("F in the exterior view: standing {}, exterior {ext} (first person again)", !seated));
        // On foot L does nothing.
        tap(w, KeyCode::KeyL);
        true
    }));
    s.push(wait(0.3));
    s.push(Box::new(|w, c| {
        let ext = exterior_on(w);
        check(c, !ext, format!("L on foot: exterior {ext}"));
        true
    }));
    s.extend(sit_at_helm());

    // Lift off to a hover, landing mode on: the scope rises with a readout.
    s.push(hold_until("lift off (Space)", &[KeyCode::Space], 10.0, |w| above_ground(w) > 15.0));
    s.push(hold_until("settle the hover (X)", &[KeyCode::KeyX], 3.0, |w| ship_vel(w).length() < 0.3));
    s.push(switch("K: landing mode on", KeyCode::KeyK, false));
    s.push(scope_until("landing scope (hover)", true, 2.0));
    s.push(shot("fp-hover-scope"));
    s.push(wait(0.5));
    s.push(switch("L: exterior view (hovering, landing mode)", KeyCode::KeyL, true));
    s.push(shot("ext-hover"));
    s.push(wait(0.5));
    s.push(free_look("free-look around the hull (right mouse)", 1.0, Vec2::new(12.0, 3.0)));
    s.push(free_look("free-look to the extreme (right mouse)", 0.5, Vec2::new(5000.0, 9000.0)));
    s.push(free_look("free-look back (right mouse)", 0.5, Vec2::new(-3000.0, -9000.0)));
    s.push(shot("ext-hover-freelook"));
    s.push(wait(0.5));
    s.push(switch("L: back to the cockpit (hovering)", KeyCode::KeyL, false));
    s.push(switch("K: landing mode off", KeyCode::KeyK, false));
    s.push(scope_until("landing scope stows", false, 2.0));
    // Standing up in flight from the exterior view also returns to first person.
    s.push(switch("L: exterior (hovering)", KeyCode::KeyL, true));
    s.push(Box::new(|w, _| {
        tap(w, KeyCode::KeyF);
        true
    }));
    s.push(wait(0.8));
    s.push(Box::new(|w, c| {
        let (seated, ext) = (with_player(w, |p| p.seated), exterior_on(w));
        check(c, !seated && !ext, format!("F in flight in the exterior view: standing {}, exterior {ext}", !seated));
        true
    }));
}

/// Footprint centre (world) of the trial ship.
fn footprint_centre(w: &mut World) -> DVec3 {
    let feet = w.resource::<StarterShip>().geo.footprint();
    let c = feet.iter().copied().sum::<DVec3>() / feet.len() as f64;
    ship_frame_of(w).to_world(c)
}

/// Vector `d` at world point `at` on the horizon, along the ship's flattened starboard and nose (m).
fn split(w: &mut World, at: DVec3, d: DVec3) -> DVec2 {
    let f = ship_frame_of(w);
    let up = planet(w).up(at);
    let flat = |d: DVec3| (d - up * d.dot(up)).normalize_or_zero();
    let (nose, right) = (flat(f.rot * DVec3::NEG_Z), flat(f.rot * DVec3::X));
    DVec2::new(d.dot(right), d.dot(nose))
}

/// Horizontal offset `to - from` (m), as `split`.
fn horizontal(w: &mut World, from: DVec3, to: DVec3) -> DVec2 {
    split(w, from, to - from)
}

/// Wanted horizontal speed towards a point `err` away (m): 0.4 m/s per m up to `max`, and at
/// least 0.5 m/s while more than 0.2 m off (the keys are digital, a smaller want would hold none).
fn want_towards(err: DVec2, max: f64) -> DVec2 {
    let d = err.length();
    if d < 0.2 {
        return DVec2::ZERO;
    }
    err / d * (d * 0.4).clamp(0.5, max)
}

/// Digital keys towards a wanted velocity: positive key, negative key, error, wanted, actual.
fn drive_axis(w: &mut World, pos: KeyCode, neg: KeyCode, want: f64, have: f64) {
    let e = want - have;
    keys(w, &[pos], e > 0.4);
    keys(w, &[neg], e < -0.4);
}

const APPROACH_KEYS: [KeyCode; 6] = [KeyCode::KeyW, KeyCode::KeyS, KeyCode::KeyA, KeyCode::KeyD, KeyCode::Space, KeyCode::ControlLeft];

/// A scripted pilot: fly at `height` over the pad, then hold over it at `hover` m. Done when the
/// footprint centre is within 0.5 m of the pad centre and still. `shot_at`: one shot when the pad
/// is first this close (m), the pad still ahead of the bow.
fn approach(name: &'static str, height: f64, hover: f64, limit: f64, shot_at: Option<(f64, std::path::PathBuf, bool, &'static str)>) -> Step {
    Box::new(move |w, c| {
        let centre = footprint_centre(w);
        let Some((pad, _)) = nearest_pad(&planet(w), centre) else {
            check(c, false, format!("{name}: no pad in range"));
            return true;
        };
        if c.t == 0.0 {
            begin(w, c, name);
        }
        let err = horizontal(w, centre, pad);
        if let Some((d, dir, windowed, tag)) = &shot_at {
            if err.length() < *d && !c.v.contains_key("approach_shot") {
                c.v.insert("approach_shot", c.t);
                shot(w, c, dir, *windowed, tag);
            }
        }
        let v = ship_vel(w);
        let vh = split(w, centre, v);
        let want = want_towards(err, 6.0);
        drive_axis(w, KeyCode::KeyW, KeyCode::KeyS, want.y, vh.y);
        drive_axis(w, KeyCode::KeyD, KeyCode::KeyA, want.x, vh.x);
        let agl = above_ground(w);
        let target = if err.length() > 8.0 { height } else { hover };
        let up = planet(w).up(centre);
        let vv = v.dot(up);
        let want_v = ((target - agl) * 0.5).clamp(-2.5, 2.5);
        drive_axis(w, KeyCode::Space, KeyCode::ControlLeft, want_v, vv);
        let done = err.length() < 0.5 && vh.length() < 0.3 && (agl - hover).abs() < 1.0 && vv.abs() < 0.3;
        if done || c.t >= limit {
            keys(w, &APPROACH_KEYS, false);
            end(w, c, format!("{:.1} s, {:.2} m off the pad centre, {:.1} m over the ground", c.t, err.length(), agl));
            check(c, done, format!("{name}: over the pad ({:.2} m off) in {:.1} s", err.length(), c.t));
            return true;
        }
        false
    })
}

/// Straight down from the hover, scripted: hold the centre over the pad and sink at about
/// 1.5 m/s, 0.6 m/s below 3 m. Records the touchdown: centre error, vertical speed, foot margin.
fn touch_down(name: &'static str, limit: f64) -> Step {
    Box::new(move |w, c| {
        let centre = footprint_centre(w);
        let Some((pad, radius)) = nearest_pad(&planet(w), centre) else { return true };
        if c.t == 0.0 {
            begin(w, c, name);
            c.v.remove("touch_v");
        }
        let err = horizontal(w, centre, pad);
        let v = ship_vel(w);
        let vh = split(w, centre, v);
        let want = want_towards(err, 1.0);
        drive_axis(w, KeyCode::KeyW, KeyCode::KeyS, want.y, vh.y);
        drive_axis(w, KeyCode::KeyD, KeyCode::KeyA, want.x, vh.x);
        let up = planet(w).up(centre);
        let s = scope(w);
        let h = s.readout.as_ref().and_then(|r| r.height).unwrap_or(above_ground(w));
        let sink = if h > 3.0 { 1.5 } else { 0.6 };
        let vv = v.dot(up);
        let grounded = with_ship(w, |s| s.grounded);
        if !grounded {
            drive_axis(w, KeyCode::Space, KeyCode::ControlLeft, -sink, vv);
            c.v.insert("last_vv", vv);
            c.v.insert("last_err", err.length());
            c.v.insert("last_vh", vh.length());
        } else if !c.v.contains_key("touch_v") {
            keys(w, &APPROACH_KEYS, false);
            c.v.insert("touch_v", -c.v.get("last_vv").copied().unwrap_or(vv));
            c.v.insert("touch_err", c.v.get("last_err").copied().unwrap_or(err.length()));
            c.v.insert("touch_t", c.t);
        }
        let settled = c.v.get("touch_t").is_some_and(|t| c.t > t + 2.0);
        if settled || c.t >= limit {
            keys(w, &APPROACH_KEYS, false);
            // Foot margin: pad radius less the furthest foot's distance from the pad centre.
            let feet = w.resource::<StarterShip>().geo.footprint();
            let f = ship_frame_of(w);
            let worst = feet.iter().map(|&p| horizontal(w, pad, f.to_world(p)).length()).fold(0.0, f64::max);
            let tv = c.v.get("touch_v").copied().unwrap_or(f64::NAN);
            let te = c.v.get("touch_err").copied().unwrap_or(f64::NAN);
            let line = format!(
                "TOUCHDOWN: centre {te:.2} m off the pad centre at contact, {:.2} m after settling; vertical speed {tv:.2} m/s, sideways {:.2} m/s; furthest foot {worst:.2} m from the pad centre (pad radius {radius:.0} m, margin {:+.2} m); landed lamp {}",
                err.length(),
                c.v.get("last_vh").copied().unwrap_or(f64::NAN),
                radius - worst,
                s.landed
            );
            end(w, c, line.clone());
            c.report.push(line);
            check(c, settled && tv.is_finite(), format!("{name}: touched down and settled"));
            return true;
        }
        false
    })
}

/// The three views over the pad, one after the other while the ship holds its hover (X brake).
fn three_views(s: &mut Vec<Step>, shot: &dyn Fn(&'static str) -> Step) {
    s.push(hold_until("hold over the pad (X)", &[KeyCode::KeyX], 2.0, |w| ship_vel(w).length() < 0.1));
    s.push(shot("pad-fp-unaided"));
    s.push(wait(1.0));
    s.push(switch("K: landing mode on (over the pad)", KeyCode::KeyK, false));
    s.push(scope_until("landing scope (over the pad)", true, 2.0));
    s.push(shot("pad-fp-scope"));
    s.push(wait(1.0));
    s.push(switch("L: exterior (over the pad)", KeyCode::KeyL, true));
    s.push(shot("pad-exterior"));
    s.push(wait(1.0));
    s.push(switch("L: back to the cockpit (over the pad)", KeyCode::KeyL, false));
}

pub(super) fn approach_steps(s: &mut Vec<Step>, out_dir: &std::path::Path, windowed: bool) {
    let dir = out_dir.to_path_buf();
    let shot = |tag: &'static str| shot_step(dir.clone(), windowed, tag);
    s.push(settle());
    s.extend(sit_at_helm());
    s.push(wait(0.5));
    s.push(shot("parked-fp"));
    s.push(wait(0.3));
    // Fixed start: parked on the plot, heading 0; lift to 20 m, then the scripted approach.
    s.push(Box::new(|w, c| {
        let centre = footprint_centre(w);
        let pad = nearest_pad(&planet(w), centre);
        let note = pad.map_or("no pad in range".into(), |(p, r)| {
            let d = horizontal(w, centre, p);
            format!("pad {:.1} m away ({:.1} m starboard, {:.1} m ahead), radius {r:.0} m", d.length(), d.x, d.y)
        });
        check(c, pad.is_some(), format!("approach start: {note}"));
        true
    }));
    s.push(hold_until("lift off (Space)", &[KeyCode::Space], 10.0, |w| above_ground(w) > 20.0));
    s.push(approach("approach the pad at 20 m, hold at 12 m", 20.0, 12.0, 90.0, Some((66.0, dir.clone(), windowed, "approach-66m-fp"))));
    s.push(shot("approach-12m-fp"));
    three_views(s, &shot);
    s.push(touch_down("touch down on the pad (landing mode, scope)", 60.0));
    s.push(shot("landed-fp-scope"));
    s.push(wait(1.5));
}

fn table(w: &mut World) -> crate::starter_ship::terrain_table::TerrainTable {
    let e = ship_e(w);
    w.get::<crate::starter_ship::terrain_table::TerrainTable>(e).cloned().unwrap_or_default()
}

/// The same moment in both looks: the terrain table, then F12 and the old overlay, then back.
fn both_looks(s: &mut Vec<Step>, shot: &dyn Fn(&'static str) -> Step, model: &'static str, old: &'static str) {
    let f12 = || -> Step {
        Box::new(|w, _| {
            tap(w, KeyCode::F12);
            true
        })
    };
    s.push(shot(model));
    s.push(wait(0.3));
    s.push(f12());
    s.push(wait(0.3));
    s.push(shot(old));
    s.push(wait(0.3));
    s.push(f12());
    s.push(wait(0.3));
}

/// #399: a STOP seen from the helm in the air, by day and by night: running, the pins down, on batteries,
/// running again. Pictures only; the reactor is asked directly.
pub(super) fn helm_power_steps(s: &mut Vec<Step>, out_dir: &std::path::Path, windowed: bool) {
    use crate::starter_ship::machines::ShipMachines;
    use reactor_core::aboard::Want;
    let dir = out_dir.to_path_buf();
    let shot = |tag: &'static str| shot_step(dir.clone(), windowed, tag);
    let stop = || -> Step {
        Box::new(|w, _| {
            let mut m = w.resource_mut::<ShipMachines>();
            m.direct(Want::LiftCover).unwrap();
            m.direct(Want::Stop).unwrap();
            keys(w, &[KeyCode::Space], true);
            true
        })
    };
    let run = || -> Step {
        Box::new(|w, _| {
            w.resource_mut::<ShipMachines>().renew(false);
            keys(w, &[KeyCode::Space], false);
            true
        })
    };
    s.push(settle());
    s.extend(sit_at_helm());
    s.push(switch("K: landing mode on", KeyCode::KeyK, false));
    s.push(hold_until("lift off (Space)", &[KeyCode::Space], 30.0, |w| above_ground(w) > 60.0));
    s.push(wait(2.0));
    s.push(shot("day-running"));
    s.push(wait(0.6));
    s.push(stop());
    s.push(wait(0.6));
    s.push(shot("day-pins-down"));
    s.push(wait(0.6));
    s.push(wait(5.5));
    s.push(shot("day-batteries"));
    s.push(wait(0.6));
    s.push(run());
    s.push(wait(2.0));
    s.push(shot("day-back"));
    s.push(wait(0.6));
    s.push(Box::new(|w, _| {
        let up = planet(w).up(ship_frame_of(w).origin);
        if let Some(mut sun) = w.get_resource_mut::<crate::daynight::Sun>() {
            sun.fixed = Some(-up);
        }
        true
    }));
    s.push(stop());
    s.push(wait(5.5));
    s.push(shot("night-batteries"));
    s.push(wait(0.6));
    s.push(run());
    s.push(wait(1.0));
}

/// #399: the speed dial at the helm, fast and high, with the debug key, and slow near the ground.
pub(super) fn speed_dial_steps(s: &mut Vec<Step>, out_dir: &std::path::Path, windowed: bool) {
    let dir = out_dir.to_path_buf();
    let shot = |tag: &'static str| shot_step(dir.clone(), windowed, tag);
    s.push(settle());
    s.extend(sit_at_helm());
    let debug_key = || -> Step {
        Box::new(|w, _| {
            tap(w, KeyCode::F3);
            true
        })
    };
    s.push(hold_until("climb (Space)", &[KeyCode::Space], 40.0, |w| above_ground(w) > 260.0));
    s.push(hold_until("full ahead (W)", &[KeyCode::KeyW], 20.0, |w| table(w).speed > 100.0));
    s.push(shot("high-fast"));
    s.push(wait(0.6));
    s.push(debug_key());
    s.push(wait(0.5));
    s.push(shot("high-debug-key"));
    s.push(wait(0.6));
    s.push(debug_key());
    s.push(wait(8.0));
    s.push(switch("K: landing mode on", KeyCode::KeyK, false));
    s.push(hold_until("down (Ctrl)", &[KeyCode::ControlLeft], 120.0, |w| above_ground(w) < 45.0));
    s.push(shot("low-slow"));
    s.push(wait(0.6));
    s.push(Box::new(|w, c| {
        let t = table(w);
        check(c, t.cap.is_some_and(|c| c < 60.0) && t.speed < 30.0, format!("near the ground in landing mode: {:.1} m/s, full stick {:.0} m/s", t.speed, t.cap.unwrap_or(-1.0)));
        true
    }));
    s.push(wait(1.0));
}

/// #399, #395: the junction box's damage on the ship model, set directly: thin smoke, a fire, the engine
/// group switched off. Pictures only.
pub(super) fn model_smoke_steps(s: &mut Vec<Step>, out_dir: &std::path::Path, windowed: bool) {
    use crate::starter_ship::model_smoke::BoxSeen;
    let dir = out_dir.to_path_buf();
    s.push(settle());
    s.extend(sit_at_helm());
    s.push(switch("K: landing mode on", KeyCode::KeyK, false));
    s.push(hold_until("lift off (Space)", &[KeyCode::Space], 20.0, |w| above_ground(w) > 30.0));
    for (engines_on, passes, heat, burning, smoke, tag) in [(true, 0.6, 0.0, false, 0.0, "damaged"), (true, 0.6, 0.6, false, 0.0, "smoking"), (true, 0.4, 1.0, true, 0.5, "burning"), (false, 0.3, 0.3, false, 0.0, "switched-off")] {
        s.push(Box::new(move |w, _| {
            w.insert_resource(BoxSeen { engines_on, passes, heat, burning, smoke });
            true
        }));
        s.push(wait(2.5));
        s.push(shot_step(dir.clone(), windowed, tag));
        s.push(wait(0.8));
    }
    // One dent per corner, two hits at the bow's port side.
    s.push(Box::new(|w, _| {
        w.insert_resource(BoxSeen::default());
        w.resource_mut::<crate::starter_ship::helm_power::HelmPower>().dents = [2, 1, 1, 1];
        true
    }));
    s.push(wait(2.5));
    s.push(shot_step(dir.clone(), windowed, "dents"));
    s.push(wait(1.0));
}

/// #399: a gentle landing leaves the terrain table alone, a hard one jams a corner, and F at the frame frees
/// it. The landings are told, not flown.
pub(super) fn table_jam_steps(s: &mut Vec<Step>, out_dir: &std::path::Path, windowed: bool) {
    use crate::starter_ship::machines::ShipMachines;
    let dir = out_dir.to_path_buf();
    let shot = |tag: &'static str| shot_step(dir.clone(), windowed, tag);
    let landing = |sink: f64| -> Step {
        Box::new(move |w, _| {
            let ship = ship_e(w);
            w.write_message(crate::cargo_motion::ShipTouchdown { ship, sink });
            true
        })
    };
    let jam = |w: &World| w.resource::<ShipMachines>().table_jam;
    let thumps = |w: &World| w.resource::<crate::starter_ship::sound::CueLog>().count("table thump");
    s.push(settle());
    s.extend(sit_at_helm());
    s.push(wait(1.5));
    s.push(landing(1.0));
    s.push(wait(0.3));
    s.push(Box::new(move |w, c| {
        check(c, jam(&*w) == 0, "table jam: a gentle landing jams nothing".into());
        true
    }));
    s.push(landing(5.0));
    s.push(wait(1.0));
    s.push(Box::new(move |w, c| {
        let j = jam(&*w);
        check(c, (1..=4).contains(&j), format!("table jam: a hard landing jams a corner ({j})"));
        check(c, thumps(w) == 0, "table jam: no thump heard without one".into());
        true
    }));
    s.push(shot("jammed"));
    s.push(wait(0.3));
    s.push(Box::new(|w, _| {
        let e = ship_e(w);
        let seat = w.resource::<crate::starter_ship::StarterShip>().geo.anchor("seat").at;
        with_player(w, |pl| {
            pl.seated = false;
            pl.ship = Some(e);
            pl.w.pos = seat + DVec3::new(0.85, 0.05, -0.35);
            pl.w.halt();
        });
        starter_ship_crew::look_at_local(w, seat + DVec3::new(0.36, 0.62, -0.84));
        true
    }));
    s.push(wait(1.0));
    s.push(shot("beside-the-chair"));
    s.push(wait(0.3));
    s.push(Box::new(|w, _| {
        println!("table jam: prompt '{}'", w.resource::<crate::interact::Interaction>().prompt);
        tap(w, KeyCode::KeyF);
        true
    }));
    s.push(wait(0.5));
    s.push(Box::new(move |w, c| {
        check(c, jam(&*w) == 0, format!("table jam: F at the frame frees it ({})", jam(&*w)));
        check(c, thumps(w) == 1, format!("table jam: the thump is heard once ({})", thumps(w)));
        true
    }));
    s.push(shot("freed"));
    s.push(wait(1.0));
}

/// #399: one landing on the pad seen in both looks at 40, 10 and 3 m and on the ground, in landing
/// mode. The scripted pilot does not look at either, so the touchdown numbers are the same flight.
pub(super) fn table_steps(s: &mut Vec<Step>, out_dir: &std::path::Path, windowed: bool, night: bool) {
    let dir = out_dir.to_path_buf();
    let shot = |tag: &'static str| shot_step(dir.clone(), windowed, tag);
    if night {
        s.push(Box::new(|w, _| {
            let up = planet(w).up(ship_frame_of(w).origin);
            if let Some(mut sun) = w.get_resource_mut::<crate::daynight::Sun>() {
                sun.fixed = Some(-up);
            }
            true
        }));
    }
    s.push(settle());
    s.extend(sit_at_helm());
    s.push(wait(1.5));
    both_looks(s, &shot, "0-parked-table", "0-parked-old");
    s.push(switch("K: landing mode on", KeyCode::KeyK, false));
    s.push(hold_until("lift off (Space)", &[KeyCode::Space], 20.0, |w| above_ground(w) > 38.0));
    s.push(approach("approach the pad at 40 m", 40.0, 40.0, 90.0, Some((20.0, dir.clone(), windowed, "1-40m-20m-away-table"))));
    both_looks(s, &shot, "2-40m-table", "2-40m-old");
    s.push(approach("down to 10 m", 10.0, 10.0, 60.0, None));
    both_looks(s, &shot, "3-10m-table", "3-10m-old");
    s.push(approach("down to 3 m", 3.0, 3.0, 60.0, None));
    both_looks(s, &shot, "4-3m-table", "4-3m-old");
    s.push(touch_down("touch down on the pad", 60.0));
    s.push(Box::new(|w, c| {
        let (t, landed) = (table(w), scope(w).landed);
        let r = t.readout.as_ref();
        check(c, t.awake && landed && r.is_some_and(|r| r.pad.is_some()) && t.height.abs() < flight_core::landing_aid::CONTACT_M, format!("on the ground: table awake {}, height {:.3} m, landed {landed}", t.awake, t.height));
        true
    }));
    both_looks(s, &shot, "5-ground-table", "5-ground-old");
    s.push(wait(1.0));
}
