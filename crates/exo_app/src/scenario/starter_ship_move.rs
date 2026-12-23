//! `starter_ship_move` (#380): movement diagnosis aboard the starter trial, first person, through
//! `Controls` (W held, the view turned at the next waypoint each tick, F taps). The same route
//! empty-handed, carrying the small case and carrying the medium case: short W taps towards a
//! control, the ramp seam up and down, stopping at the ramp edge, the stair up and down, the turn
//! through the bridge portal; then a flight and the first F after touchdown (stand up, then the
//! case in the bay).
//!
//! Every tick is traced (`move-trace.csv` in the out dir): input held, ship-space feet, speed asked
//! and made, the walker's contacts (sweep hits, wall hits, depenetration), frame, F target. Each
//! segment prints one `MOVE` line: onset (W to 90 % of the asked speed), the slowest tick while W
//! is held after onset and where, blocked ticks (made below 80 % of asked), contacts, stop time and
//! distance after release, the largest vertical eye step per tick. Numbers are observations, not
//! asserted (feel is the initiator's); the checks are the broken-game ones: finite pose, no wall
//! penetration, the walker in the right frame, F on a valid case takes it.
//!
//! Direct state changes (none on the route) would print `SHORTCUT`.
use super::cargo::{held, look_at};
use super::starter_ship::{anchor, feet_local};
use super::starter_ship_verify::{note, ramp_foot, ramp_head};
use super::*;
use crate::cargo::Crate;
use crate::starter_ship::cargo::TrialCase;
use std::sync::{Arc, Mutex};

type Aim = fn(&World) -> DVec3;
type Wp = Arc<dyn Fn(&World) -> DVec3 + Send + Sync>;

fn wp(f: Aim) -> Wp {
    Arc::new(f)
}
type Log = Arc<Mutex<Vec<String>>>;

/// One segment's measurements, ship space (the ship stands landed during the walks).
#[derive(Default)]
struct Seg {
    asked: f64,
    prev: Option<(DVec3, f64)>,
    in_ship: Option<bool>,
    pressed: bool,
    /// W is down for the coming walker step (set by the driver after `sample`).
    w_down: bool,
    released: Option<f64>,
    release_at: DVec3,
    onset: Option<f64>,
    peak: f64,
    min_held: Option<(f64, DVec3)>,
    held_ticks: u32,
    blocked_ticks: u32,
    hit_ticks: u32,
    wall_ticks: u32,
    depen_ticks: u32,
    depen_max: f64,
    stop: Option<(f64, f64)>,
    dy_max: f64,
    dvy: (f64, DVec3),
    frame_changes: u32,
    path: f64,
    nan: bool,
    start: DVec3,
    air_ticks: u32,
    /// Ticks whose frame disagrees with the place: feet well inside the cabin volume but in the
    /// planet frame, or well outside it in the cabin frame.
    wrong_frame: u32,
    /// Ticks the walker started more than 2 cm inside geometry (pushed out by depenetration).
    deep: u32,
}

/// Speed the legs aim for with what is in the hands (m/s, walking).
fn asked_speed(w: &World) -> f64 {
    let t = w.resource::<crate::tuning::Tuning>();
    let share = w.resource::<crate::grab::Grab>().carry(&t.grab).speed_share * w.resource::<crate::health::OwnMobility>().0.walk;
    t.walker.walk_speed * share
}

fn target_name(w: &World) -> String {
    match &w.resource::<crate::interact::Interaction>().target {
        None => "-".into(),
        Some(t) => format!("{t:?}").split('(').next().unwrap_or("?").to_string(),
    }
}

impl Seg {
    /// One tick: the state after the previous walker step, which ran with `self.w_down`.
    fn sample(&mut self, w: &mut World, c: &Ctx, name: &str, log: &Log) {
        let holding = self.w_down;
        let feet = feet_local(w);
        let e = ship_e(w);
        let (inside, grounded, wpos) = with_player(w, |p| (p.ship == Some(e), p.w.grounded, p.w.pos));
        let info = w.resource::<WalkStats>().last;
        if !feet.is_finite() || !wpos.is_finite() {
            self.nan = true;
        }
        if self.prev.is_none() {
            self.start = feet;
            self.asked = asked_speed(w);
        }
        let (speed, vy) = match self.prev {
            Some((p, _)) if c.dt > 0.0 => {
                let d = feet - p;
                (DVec2::new(d.x, d.z).length() / c.dt, d.y / c.dt)
            }
            _ => (0.0, 0.0),
        };
        if let Some((p, vy0)) = self.prev {
            let d = feet - p;
            self.path += DVec2::new(d.x, d.z).length();
            self.dy_max = self.dy_max.max(d.y.abs());
            if (vy - vy0).abs() > self.dvy.0 {
                self.dvy = ((vy - vy0).abs(), feet);
            }
        }
        if self.in_ship.is_some_and(|i| i != inside) {
            self.frame_changes += 1;
        }
        self.in_ship = Some(inside);
        self.hit_ticks += (info.hits > 0) as u32;
        self.wall_ticks += (info.walls > 0) as u32;
        if info.depenetrated > 0.0 {
            self.depen_ticks += 1;
            self.depen_max = self.depen_max.max(info.depenetrated);
        }
        self.air_ticks += !grounded as u32;
        self.deep += (info.depenetrated > 0.02) as u32;
        let shape = w.get::<crate::ship::CabinShape>(e).cloned();
        let deep_in = crate::ship::in_cabin(shape.as_ref(), feet, -0.35);
        let clear_out = !crate::ship::in_cabin(shape.as_ref(), feet, 0.35);
        self.wrong_frame += (deep_in && !inside || clear_out && inside) as u32;
        self.peak = self.peak.max(speed);
        if holding {
            self.pressed = true;
            if self.onset.is_none() && speed >= 0.9 * self.asked {
                self.onset = Some(c.t);
            }
            if self.onset.is_some() {
                self.held_ticks += 1;
                if speed < 0.8 * self.asked {
                    self.blocked_ticks += 1;
                }
                if self.min_held.is_none_or(|(s, _)| speed < s) {
                    self.min_held = Some((speed, feet));
                }
            }
        } else if self.pressed && self.released.is_none() {
            // The step that made this sample was the first without W.
            self.released = Some(c.t - c.dt);
            self.release_at = self.prev.map_or(feet, |p| p.0);
        }
        if let Some(r) = self.released
            && self.stop.is_none()
            && speed < 0.01
        {
            let d = feet - self.release_at;
            self.stop = Some(((c.t - c.dt - r).max(0.0), DVec2::new(d.x, d.z).length()));
        }
        self.prev = Some((feet, vy));
        log.lock().unwrap().push(format!(
            "{},{:.4},{},{:.3},{:.3},{:.3},{speed:.3},{:.2},{},{},{:.4},{},{},{},{},{}",
            name.replace(',', ";"), c.t, holding as u8, feet.x, feet.y, feet.z, self.asked, info.hits, info.walls, info.depenetrated, inside as u8, grounded as u8, target_name(w), held(w).is_some() as u8, w.resource::<crate::grab::Grab>().breaks
        ));
    }

    fn done(&self) -> bool {
        self.stop.is_some()
    }

    fn line(&self, name: &str, extra: &str) -> String {
        let f = |o: Option<f64>| o.map_or("unknown".to_string(), |v| format!("{v:.3} s"));
        let (min, at) = self.min_held.map_or((f64::NAN, DVec3::NAN), |x| x);
        let (stop_t, stop_d) = self.stop.map_or((f64::NAN, f64::NAN), |x| x);
        format!(
            "MOVE {name}: asked {:.2} m/s, onset {}, peak {:.2} m/s | held: slowest {min:.2} m/s at ({:.2}, {:.2}, {:.2}), blocked {}/{} ticks | contacts: hit ticks {}, wall ticks {}, depenetrations {} (max {:.1} mm), airborne ticks {} | stop {stop_t:.3} s, {stop_d:.3} m | vertical: largest step {:.1} mm/tick, largest vy change {:.2} m/s at ({:.2}, {:.2}, {:.2}) | frame changes {} | path {:.2} m{extra}",
            self.asked, f(self.onset), self.peak, at.x, at.y, at.z, self.blocked_ticks, self.held_ticks, self.hit_ticks, self.wall_ticks, self.depen_ticks, self.depen_max * 1e3, self.air_ticks,
            self.dy_max * 1e3, self.dvy.0, self.dvy.1.x, self.dvy.1.y, self.dvy.1.z, self.frame_changes, self.path
        )
    }
}

/// Holds W through the waypoints (aimed each tick, like a player keeping the mouse on the next
/// spot), releases at the last and traces until the walker stands. A waypoint not reached in time
/// is noted `NOT REACHED` and the walk goes on from where the walker is.
fn walk(name: &'static str, wps: Vec<(&'static str, Wp, f64)>, log: &Log) -> Step {
    let log = log.clone();
    let mut seg = Seg::default();
    let mut i = 0usize;
    let mut limit = 0.0;
    let mut missed = 0;
    let mut released = 0.0;
    Box::new(move |w, c| {
        if c.t == 0.0 {
            begin(w, c, name);
            seg = Seg::default();
            i = 0;
            limit = 0.0;
            missed = 0;
        }
        seg.sample(w, c, name, &log);
        if i < wps.len() {
            let (label, radius) = (wps[i].0, wps[i].2);
            let t = (wps[i].1)(w);
            let p = feet_local(w);
            let d = DVec2::new(p.x - t.x, p.z - t.z).length();
            if limit == 0.0 {
                limit = c.t + 6.0 + d / 1.0;
            }
            let reached = d < radius && (p.y - t.y).abs() < 0.6;
            if reached || c.t >= limit {
                if !reached {
                    missed += 1;
                    note(c, format!("NOT REACHED {name}: '{label}' still {d:.2} m away, feet {:.2} {:.2} {:.2} (ship)", p.x, p.y, p.z));
                }
                i += 1;
                limit = 0.0;
            }
            if i < wps.len() {
                let f = ship_frame_of(w);
                let t = (wps[i].1)(w);
                let head = super::starter_ship::round_the_shaft(w, t);
                face_towards(w, f.to_world(head + DVec3::Y * 1.0));
            } else {
                released = c.t;
            }
            seg.w_down = i < wps.len();
            keys(w, &[KeyCode::KeyW], seg.w_down);
            return false;
        }
        if seg.done() || c.t > released + 3.0 {
            let line = seg.line(name, &format!(" | {} of {} waypoints, carrying {}", wps.len() - missed, wps.len(), held(w).is_some()));
            note(c, line);
            finish_checks(w, c, name, &seg);
            end(w, c, format!("{:.1} s", c.t));
            return true;
        }
        false
    })
}

/// A short W tap towards `aim` for `hold` s, then traced until the walker stands.
fn tap_w(name: &'static str, aim: Aim, hold: f64, log: &Log) -> Step {
    let log = log.clone();
    let mut seg = Seg::default();
    Box::new(move |w, c| {
        if c.t == 0.0 {
            begin(w, c, name);
            seg = Seg::default();
            let f = ship_frame_of(w);
            let t = aim(w);
            face_towards(w, f.to_world(t + DVec3::Y * 1.0));
        }
        seg.sample(w, c, name, &log);
        // W is down for the steps that start before `hold`.
        seg.w_down = c.t < hold - 1e-9;
        keys(w, &[KeyCode::KeyW], seg.w_down);
        if seg.done() || c.t > hold + 3.0 {
            let moved = {
                let p = feet_local(w);
                DVec2::new(p.x - seg.start.x, p.z - seg.start.z).length()
            };
            note(c, seg.line(name, &format!(" | tap {:.0} ms ({} ticks), moved {moved:.3} m in all", hold * 1e3, (hold / c.dt).round())));
            finish_checks(w, c, name, &seg);
            end(w, c, format!("{:.1} s", c.t));
            return true;
        }
        false
    })
}

/// The checks that break the game: a finite pose, the walker inside the hull where its feet are
/// over a cabin deck (no wall penetration), and its frame matching where it is.
fn finish_checks(w: &mut World, c: &mut Ctx, name: &str, seg: &Seg) {
    check(c, !seg.nan, format!("{name}: walker pose finite"));
    check(c, seg.wrong_frame == 0, format!("{name}: frame matches the place every tick ({} ticks wrong)", seg.wrong_frame));
    check(c, seg.deep == 0, format!("{name}: never more than 2 cm inside geometry ({} ticks, deepest {:.1} mm)", seg.deep, seg.depen_max * 1e3));
    let e = ship_e(w);
    let p = feet_local(w);
    let shape = w.get::<crate::ship::CabinShape>(e).cloned();
    let (in_frame, grounded) = with_player(w, |pl| (pl.ship == Some(e), pl.w.grounded));
    let in_volume = crate::ship::in_cabin(shape.as_ref(), p, 0.0);
    // The cabin test has hysteresis (-0.2 in, +0.3 out): only a clear mismatch is a wrong frame.
    let deep_in = crate::ship::in_cabin(shape.as_ref(), p, -0.35);
    let clear_out = !crate::ship::in_cabin(shape.as_ref(), p, 0.35);
    check(c, !(deep_in && !in_frame) && !(clear_out && in_frame), format!("{name}: frame matches the place (in cabin frame {in_frame}, feet in cabin volume {in_volume})"));
    check(c, grounded, format!("{name}: standing on something at the end (grounded {grounded})"));
}

fn case_e(w: &mut World, name: &str) -> Option<Entity> {
    w.query::<(Entity, &TrialCase)>().iter(w).find(|(_, t)| t.0 == name).map(|(e, _)| e)
}

fn case_pos(w: &mut World, k: &str) -> Option<DVec3> {
    let e = case_e(w, k)?;
    let f = ship_frame_of(w);
    let c = w.get::<Crate>(e)?;
    Some(crate::cargo::crate_world(c, &f).0)
}

/// A walk to a stand spot `gap` m short of the case (horizontal, ship space), from where the
/// walker is now.
fn walk_to_case(name: &'static str, k: &'static str, gap: f64, log: &Log) -> Step {
    let log = log.clone();
    let mut inner: Option<Step> = None;
    Box::new(move |w, c| {
        if c.t == 0.0 {
            let Some(at) = case_pos(w, k) else {
                note(c, format!("SKIP {name}: no {k}"));
                return true;
            };
            let f = ship_frame_of(w);
            let at = f.to_local(at);
            let p = feet_local(w);
            let mut d = DVec3::new(at.x - p.x, 0.0, at.z - p.z);
            d = d.normalize_or(DVec3::NEG_Z);
            let spot = DVec3::new(at.x, p.y, at.z) - d * gap;
            inner = Some(walk(name, vec![("case", Arc::new(move |_: &World| spot), 0.3)], &log));
        }
        inner.as_mut().is_none_or(|s| s(w, c))
    })
}

/// F on the case as soon as it is in view: one tick to turn the view at it (the prompt updates),
/// then F; poll up to 1 s for the pickup. If refused, trace why and press again (up to 4 more F).
fn first_f(name: &'static str, k: &'static str) -> Step {
    let mut presses = 0u32;
    let mut pressed_at = 0.0;
    Box::new(move |w, c| {
        let Some(e) = case_e(w, k) else {
            note(c, format!("SKIP {name}: no {k}"));
            return true;
        };
        if let Some(at) = case_pos(w, k) {
            look_at(w, at);
        }
        if c.t == 0.0 {
            presses = 0;
            return false;
        }
        if held(w) == Some(e) {
            let ticks = ((c.t - pressed_at) / c.dt).round();
            note(c, format!("FIRST-F {name}: held after {presses} F press(es), {ticks} ticks after the last"));
            check(c, presses == 1, format!("{name}: the first F on an unobstructed case takes it ({presses} presses)"));
            return true;
        }
        if presses == 0 || c.t - pressed_at > 1.0 {
            let f = ship_frame_of(w);
            let g = w.resource::<crate::tuning::Tuning>().grab;
            let (eye, look) = with_player(w, |p| (p.world_pos(f) + p.world_up(f) * crate::walker::EYE_HEIGHT, p.world_look(f)));
            let at = case_pos(w, k).unwrap_or(DVec3::NAN);
            let half = w.get::<Crate>(e).map_or(0.0, |c| c.body.half.max_element());
            let dist = eye.distance(at);
            let angle = (at - eye).angle_between(look).to_degrees();
            let blocker = sight_blocker(w, eye, at, dist - half);
            let in_ship = w.get::<Crate>(e).is_some_and(|c| c.ship.is_some());
            let inter = w.resource::<crate::interact::Interaction>();
            let line = format!(
                "FIRST-F {name} press {}: target {:?}, prompt \"{}\", eye to case {dist:.2} m (hands reach {:.2} m), {angle:.1} deg off the view (cone {:.0}), case in the cabin {in_ship}, centre ({:.2}, {:.2}, {:.2}) ship, sight line {blocker}",
                presses + 1, inter.target, inter.prompt, g.hand_range + half, g.cone_half_angle_deg, f.to_local(at).x, f.to_local(at).y, f.to_local(at).z
            );
            note(c, line);
            if presses >= 5 {
                check(c, false, format!("{name}: F never took the case"));
                return true;
            }
            tap(w, KeyCode::KeyF);
            presses += 1;
            pressed_at = c.t;
        }
        false
    })
}

/// What the interaction's line-of-sight test (`interact::hidden_behind_hull`) would hit between
/// the eye and the case, as text.
fn sight_blocker(w: &mut World, eye: DVec3, centre: DVec3, clear: f64) -> String {
    use bevy::ecs::system::RunSystemOnce;
    let r = w.run_system_once(move |spatial: SpatialQuery, names: Query<&Name>, ships: Query<(), With<Ship>>, parents: Query<&ChildOf>| {
        let Ok(dir) = Dir3::new((centre - eye).as_vec3()) else { return "no direction".to_string() };
        let filter = SpatialQueryFilter::from_mask([crate::Layer::World, crate::Layer::Ship]);
        let top = centre + DVec3::Y * 0.4;
        let top_clear = Dir3::new((top - eye).as_vec3()).ok().is_some_and(|d| spatial.cast_ray(eye, d, (eye.distance(top) - 0.05) as f32, false, &filter).is_none());
        match spatial.cast_ray(eye, dir, clear.max(0.0) as f32, false, &filter) {
            None => format!("centre clear over {clear:.2} m"),
            Some(h) if top_clear => format!("centre line HIT '{}' at {:.2} m, a point 0.4 m above the centre is in clear view", names.get(h.entity).map_or("?".to_string(), |n| n.to_string()), h.distance),
            Some(h) => {
                let name = names.get(h.entity).map_or("?".to_string(), |n| n.to_string());
                let of_ship = parents.get(h.entity).is_ok_and(|p| ships.contains(p.parent()));
                format!("HIT '{name}' (ship part {of_ship}) at {:.2} m of {clear:.2} m, normal ({:.2}, {:.2}, {:.2})", h.distance, h.normal.x, h.normal.y, h.normal.z)
            }
        }
    });
    r.unwrap_or_else(|e| format!("query failed: {e}"))
}

/// F with the case in hand: set it down; poll until the hands are empty.
fn set_down(name: &'static str) -> Step {
    Box::new(move |w, c| {
        if c.t == 0.0 {
            if held(w).is_none() {
                note(c, format!("SKIP {name}: nothing in the hands"));
                return true;
            }
            with_player(w, |p| p.pitch = -0.6);
            return false;
        }
        if c.v.get("sd_pressed").copied().unwrap_or(0.0) == 0.0 {
            tap(w, KeyCode::KeyF);
            c.v.insert("sd_pressed", 1.0);
        }
        if held(w).is_none() || c.t > 2.0 {
            c.v.insert("sd_pressed", 0.0);
            check(c, held(w).is_none(), format!("{name}: set down"));
            with_player(w, |p| p.pitch = 0.0);
            return c.t > 1.0;
        }
        false
    })
}

fn bay_drop(w: &World) -> DVec3 {
    anchor(w, "cargo_bay") + DVec3::new(1.0, 0.0, 1.5)
}
fn bay_drop_medium(w: &World) -> DVec3 {
    anchor(w, "cargo_bay") + DVec3::new(-1.2, 0.0, 1.5)
}
fn post_aim(w: &World) -> DVec3 {
    ramp_foot(w, 0.8)
}
fn panel_aim(w: &World) -> DVec3 {
    anchor(w, "ramp_control_inside") - DVec3::Y * 1.2
}
fn panel_tap_start(w: &World) -> DVec3 {
    anchor(w, "ramp_control_inside") + DVec3::new(-0.2, -1.2, -2.5)
}

/// The route of one load (empty, small, medium): W taps on the apron, ramp up over the seam,
/// stop at the ramp edge from inside, stair up, through the portal to the helm and back, stair
/// down, taps at the stern panel. Starts on the apron near the ramp foot.
fn route(s: &mut Vec<Step>, tag: &'static str, log: &Log) {
    let n = |x: &str| -> &'static str { Box::leak(format!("{tag}: {x}").into_boxed_str()) };
    for ms in [0.05, 0.1, 0.15, 0.2, 0.3, 0.5] {
        s.push(tap_w(n(&format!("tap {:.0} ms on the apron", ms * 1e3)), post_aim, ms, log));
        s.push(wait(0.2));
    }
    s.push(walk(n("apron to the ramp foot"), vec![("ramp foot", wp(|w| ramp_foot(w, 0.8)), 0.5)], log));
    s.push(walk(n("up the ramp over the seam into the bay"), vec![("bay", wp(|w| anchor(w, "cargo_bay") + DVec3::Z * 1.0), 0.5)], log));
    s.push(walk(n("bay to the ramp edge, stop"), vec![("ramp head", wp(ramp_head), 0.4)], log));
    s.push(walk(n("back into the bay"), vec![("bay", wp(|w| anchor(w, "cargo_bay") + DVec3::Z * 1.0), 0.5)], log));
    s.push(walk(n("to the stern panel tap spot"), vec![("panel spot", wp(panel_tap_start), 0.3)], log));
    for ms in [0.1, 0.2, 0.3] {
        s.push(tap_w(n(&format!("tap {:.0} ms towards the stern panel", ms * 1e3)), panel_aim, ms, log));
        s.push(Box::new(|w, c| {
            let b = w.resource::<crate::grab::Grab>().breaks;
            note(c, format!("MOVE hold breaks so far {b}, holding {}", held(w).is_some()));
            true
        }));
        s.push(wait(0.2));
    }
    s.push(walk(n("bay to the stair foot"), vec![("stair foot", wp(|w| anchor(w, "stair_foot") + DVec3::Z * 0.6), 0.5)], log));
    s.push(walk(n("stair up"), vec![("stair top", wp(|w| anchor(w, "stair_top")), 0.5)], log));
    s.push(walk(
        n("gallery, mess, through the portal, turn to the helm"),
        vec![("mess", wp(|w| anchor(w, "mess")), 0.7), ("portal", wp(|w| anchor_or_portal(w)), 0.5), ("helm", wp(|w| anchor(w, "seat_stand")), 0.4)],
        log,
    ));
    s.push(walk(n("helm back through the portal to the gallery"), vec![("portal", wp(|w| anchor_or_portal(w)), 0.5), ("gallery", wp(|w| anchor(w, "stair_top") - DVec3::Z * 1.0), 0.5)], log));
    s.push(walk(n("stair down"), vec![("stair foot", wp(|w| anchor(w, "stair_foot") + DVec3::Z * 0.6), 0.5)], log));
}

fn anchor_or_portal(w: &World) -> DVec3 {
    super::starter_ship::anchor_or(w, "bridge_portal", "seat_stand")
}

/// Window runs (`--scenario=starter_ship_move` with a window) take only the stair-rail pose with
/// two pictures; the full trace runs headless.
pub(super) fn steps(s: &mut Vec<Step>, out_dir: &std::path::Path, windowed: bool) {
    if windowed {
        rail_sight(s, out_dir, true);
        return;
    }
    let log: Log = Arc::new(Mutex::new(vec!["segment,t,w_held,x,y,z,speed,asked,hits,walls,depen_m,in_cabin,grounded,f_target,holding,grab_breaks".into()]));
    s.push(Box::new(|w, c| {
        let ok = case_e(w, "case_small").is_some() && case_e(w, "case_medium").is_some();
        check(c, ok, "setup: the small and the medium case on the apron".into());
        let t = w.resource::<crate::tuning::Tuning>();
        note(c, format!("MOVE setup: walk {:.1} m/s, start ramp below {:.1} m/s over {:.2} s, two-hand share {:.2}, fixed dt {:.4} s", t.walker.walk_speed, t.walker.start_speed, t.walker.start_time, t.grab.two_hand_speed_share, c.dt));
        true
    }));
    super::starter_ship_mech::lower_from_outside(s, "move: to the ramp post");
    // --- Empty-handed.
    route(s, "empty", &log);
    s.push(walk("empty: bay down the ramp to the apron", vec![("ramp head", wp(ramp_head), 0.5), ("apron", wp(|w| ramp_foot(w, 3.0)), 0.6)], &log));
    // --- The small case: the first F on the apron, the same route.
    s.push(walk_to_case("small: to the case", "case_small", 1.2, &log));
    s.push(first_f("small: pick up on the apron", "case_small"));
    s.push(walk("small: back to the ramp", vec![("apron", wp(|w| ramp_foot(w, 3.0)), 0.6)], &log));
    route(s, "small", &log);
    s.push(walk("small: to the bay drop spot", vec![("drop", wp(bay_drop), 0.4)], &log));
    s.push(set_down("small: set down in the bay"));
    s.push(walk("small: step back in the bay", vec![("back", wp(|w| anchor(w, "cargo_bay") + DVec3::new(1.0, 0.0, 3.5)), 0.4)], &log));
    s.push(walk_to_case("small: back to the case (before flight)", "case_small", 1.2, &log));
    s.push(first_f("small: first F in the bay before flight", "case_small"));
    s.push(set_down("small: set down again before flight"));
    s.push(walk("small: bay down the ramp to the apron", vec![("ramp head", wp(ramp_head), 0.5), ("apron", wp(|w| ramp_foot(w, 3.0)), 0.6)], &log));
    // --- The medium case (both hands, no stair: it stays on the lower deck).
    s.push(walk_to_case("medium: to the case", "case_medium", 1.5, &log));
    s.push(first_f("medium: pick up on the apron", "case_medium"));
    s.push(walk("medium: back to the ramp", vec![("apron", wp(|w| ramp_foot(w, 3.0)), 0.6)], &log));
    route(s, "medium", &log);
    s.push(walk("medium: to the bay drop spot", vec![("drop", wp(bay_drop_medium), 0.4)], &log));
    s.push(set_down("medium: set down in the bay"));
    // --- Fly, land, the first F after touchdown.
    super::starter_ship_mech::close_from_inside(s, "move: to the stern panel");
    s.push(walk("flight: bay to the helm", vec![("stair foot", wp(|w| anchor(w, "stair_foot") + DVec3::Z * 0.6), 0.5), ("stair top", wp(|w| anchor(w, "stair_top")), 0.5), ("mess", wp(|w| anchor(w, "mess")), 0.7), ("helm", wp(|w| anchor(w, "seat_stand")), 0.4)], &log));
    s.extend(super::starter_ship::tap_f("move: sit", true));
    s.push(hold_until("move: lift off (Space)", &[KeyCode::Space], 8.0, |w| planet(w).above_ground(ship_frame_of(w).origin) > 6.0));
    s.push(wait(1.0));
    s.push(hold_until("move: descend (Ctrl) to touchdown", &[KeyCode::ControlLeft], 30.0, |w| with_ship(w, |s| s.grounded)));
    // A player presses F about 0.3 s after the touchdown.
    s.push(wait(0.3));
    s.push(Box::new(|w, c| {
        if c.t == 0.0 {
            let v = ship_vel(w).length();
            let inter = w.resource::<crate::interact::Interaction>();
            note(c, format!("FIRST-F stand after touchdown: target {:?}, prompt \"{}\", ship speed {v:.3} m/s", inter.target, inter.prompt));
            tap(w, KeyCode::KeyF);
            return false;
        }
        let seated = with_player(w, |p| p.seated);
        if !seated || c.t > 1.0 {
            let presses = if seated { "refused" } else { "stood" };
            note(c, format!("FIRST-F stand after touchdown: {presses} ({:.2} s)", c.t));
            if seated {
                tap(w, KeyCode::KeyF);
            }
            return true;
        }
        false
    }));
    s.push(wait(0.5));
    s.push(Box::new(|w, c| {
        let seated = with_player(w, |p| p.seated);
        check(c, !seated, format!("move: stood up after touchdown (seated {seated})"));
        true
    }));
    s.push(walk("landed: helm to the stair", vec![("portal", wp(anchor_or_portal), 0.5), ("gallery", wp(|w| anchor(w, "stair_top") - DVec3::Z * 1.0), 0.5), ("stair foot", wp(|w| anchor(w, "stair_foot") + DVec3::Z * 0.6), 0.5)], &log));
    s.push(walk_to_case("landed: to the small case", "case_small", 1.2, &log));
    s.push(first_f("landed: first F on the small case", "case_small"));
    s.push(set_down("landed: set down again"));
    s.push(walk_to_case("landed: to the medium case", "case_medium", 1.5, &log));
    s.push(first_f("landed: first F on the medium case", "case_medium"));
    s.push(set_down("landed: set the medium case down"));
    rail_sight(s, out_dir, false);
    let dir = out_dir.to_path_buf();
    s.push(Box::new(move |_, c| {
        let lines = log.lock().unwrap();
        let _ = std::fs::create_dir_all(&dir);
        let path = dir.join("move-trace.csv");
        let ok = std::fs::write(&path, lines.join("\n") + "\n").is_ok();
        note(c, format!("MOVE trace: {} ticks in {} (written {ok})", lines.len() - 1, path.display()));
        true
    }));
}

/// The pose of the #380 refusal, fixed: the medium case on the bay floor beyond the low end of the
/// stair rail, the walker at the stair foot (both direct, reported). F must take the case. Window
/// runs take a picture of the prompt and of the case in the hands.
fn rail_sight(s: &mut Vec<Step>, out_dir: &std::path::Path, windowed: bool) {
    s.push(Box::new(|w, c| {
        let Some(e) = case_e(w, "case_medium") else { return true };
        let deck = w.resource::<crate::starter_ship::StarterShip>().geo.lower_deck;
        let ship = ship_e(w);
        let (f, v) = (ship_frame_of(w), ship_vel(w));
        if let Some(mut cr) = w.get_mut::<Crate>(e) {
            let h = cr.body.half.y;
            cr.ship = Some(ship);
            cr.body.pos = DVec3::new(0.32, deck + h + 0.01, 9.41);
            cr.body.vel = DVec3::ZERO;
            cr.body.forward = DVec3::NEG_Z;
            cr.body.up = DVec3::Y;
        }
        with_player(w, |p| {
            if p.ship.is_none() {
                p.w.change_frame(&Frame::IDENTITY, &f, -v);
                p.ship = Some(ship);
            }
            p.w.pos = DVec3::new(1.70, deck + 0.02, 10.53);
            p.w.halt();
        });
        super::starter_ship_verify::shortcut(c, "rail sight: medium case put at (0.32, 9.41) on the bay floor, walker at the stair foot (1.70, 10.53)");
        true
    }));
    s.push(wait(1.0));
    let snap = |tag: &'static str, dir: std::path::PathBuf| -> Step {
        Box::new(move |w, c| {
            if let Some(at) = case_pos(w, "case_medium") {
                look_at(w, at);
            }
            if c.t == 0.0 {
                shot(w, c, &dir, windowed, tag);
            }
            // A slow software frame runs many ticks: hold the view while the picture is taken.
            !windowed || c.t >= 2.0
        })
    };
    s.push(snap("rail-sight-prompt", out_dir.to_path_buf()));
    s.push(first_f("rail sight: first F on the medium case beyond the stair rail", "case_medium"));
    s.push(Box::new(|w, c| {
        c.v.insert("rail_breaks", w.resource::<crate::grab::Grab>().breaks as f64);
        true
    }));
    s.push(wait(1.0));
    s.push(Box::new(|w, c| {
        let breaks = w.resource::<crate::grab::Grab>().breaks as f64 - c.v["rail_breaks"];
        note(c, format!("FIRST-F rail sight: after 1 s still held {}, hold breaks {breaks}", held(w).is_some()));
        true
    }));
    if windowed {
        s.push(snap("rail-sight-held", out_dir.to_path_buf()));
    }
}
