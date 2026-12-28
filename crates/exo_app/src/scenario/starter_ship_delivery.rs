//! The Kackfass delivery (#384), driven through `Controls`.
//!
//! `starter_ship_delivery_secured` and `starter_ship_delivery_loose`: from the spawn on foot to the
//! shed's counter, F takes the order; lower the ramp from the stern panel, carry both apron cases
//! up the ramp onto the rail spots (secured with F, or left loose), close the ramp, sit, fly to the
//! relay and land on the freighter apron (trip 1); stand, lower the ramp, release (if secured) and
//! carry each case down the ramp into the receiver bay, F hands it in; fly home, land; at the
//! counter F shows the next order and F takes it (the retry: the cases come back on the apron),
//! the same again to the relay's broad pad (trip 2), and home. A scripted pilot flies with keys
//! and the pad's right stick only; nothing sets a position or a velocity during a flight.
//!
//! `starter_ship_delivery_rules`: the broken-rule checks without the flight (shortcuts marked
//! "direct"): one order at a time, no second case, a wrong crate in the bay is refused and can be
//! picked up again, one payment for a duplicate hand-in, a clean retry after payment and after an
//! abandoned run, no standing lost, the map route only while the order runs.
use super::cargo::{held, look_at, prompt};
use super::starter_ship::anchor;
use super::starter_ship_mech::{close_from_inside, lower_from_inside, lower_from_outside};
use super::*;
use crate::cargo::Crate;
use crate::gameplay::{Gameplay, Goods};
use crate::home_run::anchors::PlaceFrame;
use crate::home_run::flow::{Flow, FlowRequest};
use crate::home_run::relay::RelayWorld;
use crate::home_run::{Relay, RELAY_PLACE};
use crate::restraint::{Secured, ShipRails};
use grab_core::rails::RailBay;
use crate::starter_ship::cargo::TrialCase as ApronCase;
use crate::starter_ship::delivery::Delivery;
use crate::starter_ship::delivery_site::{clearance, hull_boxes, relay_blocks};
use crate::starter_ship::StarterShip;
use jobs_core::{JobId, JobState};

/// Cruise height over the highest ground under and ahead of the ship (m).
const CRUISE_AGL: f64 = 80.0;
/// Forward speed held in cruise (m/s); SCM allows 150. Faster, the air turns the nose up
/// (weathervane) more than the stick brings it down.
const CRUISE_V: f64 = 60.0;
/// Deceleration the pilot plans with when it lets go of W (m/s²; the coupled stop measures ~36).
const PLAN_DECEL: f64 = 18.0;
/// Height over the landing spot before the final descent (m).
const FINAL_AGL: f64 = 12.0;
/// A flight that takes longer than this fails (s).
const FLIGHT_LIMIT: f64 = 400.0;

/// One trip's numbers for the report table.
#[derive(Clone, Debug, Default)]
struct Row {
    trip: usize,
    site: &'static str,
    secured: bool,
    /// From F at the counter to the pilot in the seat (loading), s.
    load_s: f64,
    flight_s: f64,
    /// Key presses (rising edges) of W/S/A/D/Space/Ctrl in the approach and the final descent.
    corrections: u32,
    centre_err_m: f64,
    heading_err_deg: f64,
    touchdown_mps: f64,
    clearance_m: f64,
    /// From the feet carrying to the first case in the hands, s.
    first_grab_s: f64,
    /// From the feet carrying to the receipt, s.
    unload_s: f64,
    /// Largest move of each case against the deck during the flight (mm).
    small_mm: f64,
    medium_mm: f64,
    small_cond: f64,
    total_s: f64,
    payout: i64,
    base: i64,
    bonus: i64,
}

#[derive(Resource, Default)]
pub(super) struct Dl {
    pub(super) secure: bool,
    job: Option<JobId>,
    wallet0: i64,
    /// Sim time at F on the order (s).
    t_accept: f64,
    t_seated: f64,
    t_landed: f64,
    first_grab: Option<f64>,
    row: Row,
    rows: Vec<Row>,
    cases_seen: Vec<Entity>,
}

/// Window shots, only in the shots run (`starter_ship_delivery_shots`); absent, every snap is a no-op.
#[derive(Resource, Clone)]
struct Shots {
    dir: std::path::PathBuf,
    approach_taken: bool,
}

/// Aim the view, give the renderer a moment, take the shot (window runs only).
fn snap(s: &mut Vec<Step>, tag: &'static str, aim: fn(&mut World)) {
    s.push(Box::new(move |w, c| {
        if w.get_resource::<Shots>().is_none() {
            return true;
        }
        if c.t == 0.0 {
            aim(w);
        }
        if c.t < 2.0 {
            return false;
        }
        let dir = w.resource::<Shots>().dir.clone();
        shot(w, c, &dir, true, tag);
        true
    }));
    s.push(Box::new(|w, c| w.get_resource::<Shots>().is_none() || c.t >= 0.7));
}

pub(super) fn dl(w: &mut World) -> Mut<'_, Dl> {
    w.resource_mut::<Dl>()
}

fn now(w: &World) -> f64 {
    w.resource::<Time<Fixed>>().elapsed_secs_f64()
}

fn gp(w: &World) -> &Gameplay {
    w.resource::<Gameplay>()
}

pub(super) fn wallet(w: &World) -> i64 {
    gp(w).progress.wallet()
}

fn active_job(w: &World) -> Option<JobId> {
    let g = gp(w);
    g.jobs.active().find(|j| g.is_trial_job(j.id)).map(|j| j.id)
}

/// The apron case named `name` (`case_small`, `case_medium`), if it exists.
pub(super) fn case(w: &mut World, name: &str) -> Option<Entity> {
    w.query::<(Entity, &ApronCase)>().iter(w).find(|(_, t)| t.0 == name).map(|(e, _)| e)
}

pub(super) fn cargo_count(w: &mut World) -> usize {
    w.query::<&Crate>().iter(w).filter(|c| !c.item).count()
}

fn park_frame(w: &World) -> Frame {
    let (origin, rot) = w.resource::<StarterShip>().park.expect("parked");
    Frame { origin, rot }
}

/// A point of the relay's place frame on the ground.
fn relay_pt(w: &World, east: f64, north: f64) -> DVec3 {
    let pl = w.resource::<PlanetRes>();
    PlaceFrame::of(pl, RELAY_PLACE).expect("relay").world_point(pl, DVec3::new(east, north, 0.0))
}

/// World pose of a crate (in the cabin: through the ship frame).
pub(super) fn crate_pos(w: &mut World, e: Entity) -> Option<DVec3> {
    let f = ship_frame_of(w);
    let c = w.get::<Crate>(e)?;
    Some(if c.ship.is_some() { f.to_world(c.body.pos) } else { c.body.pos })
}

pub(super) fn deck_pos(w: &World, e: Entity) -> Option<DVec3> {
    w.get::<Crate>(e).filter(|c| c.ship.is_some()).map(|c| c.body.pos)
}

/// Walk (W held, view on the target) until the feet are within `radius` (horizontal) of a world
/// point. No teleport on a time-out: the check fails and the run goes on from there.
pub(super) fn walk(name: &'static str, target: impl Fn(&mut World) -> DVec3 + Send + Sync + 'static, radius: f64, limit: f64) -> Step {
    let mut had: Option<Entity> = None;
    Box::new(move |w, c| {
        if c.t == 0.0 {
            begin(w, c, name);
            had = held(w);
        }
        // A grab lost on the way: where and how (the hold breaks when the case lags too far).
        if let Some(e) = had
            && held(w) != Some(e)
        {
            let me = player_world(w);
            let k = w.get::<Crate>(e).map(|k| (k.body.pos, k.body.vel, k.ship.is_some()));
            let msg = format!("TRACE {name}: grab lost at {:.2} s, walker {me:.2?}, case {k:.2?}", c.t);
            println!("{msg}");
            c.report.push(msg);
            had = None;
        }
        let t = target(w);
        let p = player_world(w);
        let up = planet(w).up(p);
        let d = (t - p) - up * (t - p).dot(up);
        if d.length() < radius || c.t > limit {
            keys(w, &[KeyCode::KeyW], false);
            end(w, c, format!("{:.1} s, {:.2} m from the target", c.t, d.length()));
            check(c, d.length() < radius, format!("{name}: reached on foot"));
            return true;
        }
        let f = ship_frame_of(w);
        let head = f.to_world(super::starter_ship::round_the_shaft(w, f.to_local(t)));
        face_towards(w, head + up * 1.0);
        // Outside, carry high so the case clears the ground's rises; in the cabin low.
        with_player(w, |p| p.pitch = if p.ship.is_some() { -0.3 } else { 0.1 });
        keys(w, &[KeyCode::KeyW], true);
        false
    })
}

/// Walk to a point of the ship frame (it moves with the ship).
pub(super) fn walk_ship(name: &'static str, local: impl Fn(&mut World) -> DVec3 + Send + Sync + 'static, radius: f64, limit: f64) -> Step {
    walk(name, move |w| {
        let l = local(w);
        ship_frame_of(w).to_world(l)
    }, radius, limit)
}

pub(super) fn ramp_head(w: &mut World) -> DVec3 {
    let h = w.resource::<StarterShip>().geo.anchor("ramp_hinge");
    h.at - h.forward * 1.0
}

pub(super) fn ramp_foot(w: &mut World) -> DVec3 {
    let h = w.resource::<StarterShip>().geo.anchor("ramp_hinge");
    h.at + h.forward * (h.size.y + 0.8) - DVec3::Y * h.at.y
}

pub(super) fn ramp_out(w: &mut World) -> DVec3 {
    let h = w.resource::<StarterShip>().geo.anchor("ramp_hinge");
    h.at + h.forward * (h.size.y + 3.0) - DVec3::Y * h.at.y
}

pub(super) fn rails(w: &World) -> RailBay {
    let ship = w.resource::<StarterShip>().ship.expect("ship");
    w.entity(ship).get::<ShipRails>().expect("rails").bay.clone()
}

/// Where the walker stands to set a case down on spot `id` (inside its inboard edge).
pub(super) fn approach(w: &World, id: &str) -> DVec3 {
    let r = rails(w);
    let s = r.spots.iter().find(|s| s.id == id).expect("spot");
    s.floor() + DVec3::new(s.half[0] - 0.1, 0.0, -0.4)
}

/// Look at case `name`, tap F, poll until `done` (3 s).
pub(super) fn f_case(what: &'static str, name: &'static str, done: fn(&World, Entity) -> bool) -> Vec<Step> {
    vec![
        Box::new(move |w, _| {
            if let Some(e) = case(w, name)
                && let Some(p) = crate_pos(w, e)
            {
                look_at(w, p);
            }
            true
        }),
        wait(0.15),
        Box::new(move |w, c| {
            let p = prompt(w);
            c.report.push(format!("{what}: prompt before F \"{p}\""));
            tap(w, KeyCode::KeyF);
            true
        }),
        Box::new(move |w, c| {
            let e = case(w, name);
            let ok = e.is_some_and(|e| done(w, e));
            if ok || c.t > 3.0 {
                check(c, ok, format!("{what} ({:.2} s)", c.t));
                return true;
            }
            false
        }),
    ]
}

/// The carried case is still in the hands (a lost grab shows where it fell).
fn still_held(name: &'static str, at: &'static str) -> Step {
    Box::new(move |w, c| {
        let Some(e) = case(w, name) else {
            check(c, false, format!("carry: {name} gone {at}"));
            return true;
        };
        let ok = is_held(w, e);
        let k = w.get::<Crate>(e).unwrap();
        let (pos, ship, secured) = (k.body.pos, k.ship.is_some(), w.get::<Secured>(e).is_some());
        check(c, ok, format!("carry: {name} still held {at} (pos {:.2} {:.2} {:.2}, in ship {ship}, secured {secured})", pos.x, pos.y, pos.z));
        true
    })
}

pub(super) fn is_held(w: &World, e: Entity) -> bool {
    held(w) == Some(e)
}

/// Pick up an apron case where it stands (on the ground): walk to its aft side, F.
pub(super) fn pick_on_apron(s: &mut Vec<Step>, name: &'static str) {
    s.push(walk("apron: to the case", move |w| {
        let e = case(w, name).expect("case");
        let p = crate_pos(w, e).unwrap();
        // Stop short of it on the walker's side (walking at its far side runs into it).
        let me = player_world(w);
        let up = planet(w).up(p);
        let d = me - p;
        p + (d - up * d.dot(up)).normalize_or_zero() * 1.2
    }, 0.45, 40.0));
    s.extend(f_case("apron: F picks up the case", name, is_held));
    s.push(wait(0.4));
}

/// Carry the held case up the ramp onto rail spot `spot`, set it down; secure it if the run does.
pub(super) fn load(s: &mut Vec<Step>, name: &'static str, spot: &'static str) {
    s.push(walk_ship("carry: to the ramp foot", ramp_foot, 0.6, 25.0));
    s.push(walk_ship("carry: up the ramp into the bay", |w| anchor(w, "cargo_bay") + DVec3::Z * 3.0, 0.6, 25.0));
    s.push(walk_ship("carry: to the spot", move |w| approach(w, spot), 0.3, 20.0));
    s.push(Box::new(move |w, _| {
        let r = rails(w);
        let sp = r.spots.iter().find(|s| s.id == spot).unwrap();
        let at = sp.floor() + DVec3::new(0.0, 0.35, -0.45);
        let f = ship_frame_of(w);
        look_at(w, f.to_world(at));
        true
    }));
    s.push(wait(0.4));
    s.push(Box::new(|w, _| {
        tap(w, KeyCode::KeyF);
        true
    }));
    s.push(Box::new(move |w, c| {
        let e = case(w, name).unwrap();
        let rest = w.get::<Crate>(e).is_some_and(|c| c.body.asleep && c.ship.is_some());
        if rest && c.t > 0.5 || c.t > 5.0 {
            let p = deck_pos(w, e).unwrap_or(DVec3::NAN);
            let inside = rails(w).spots.iter().any(|s| s.id == spot && s.contains(p));
            check(c, rest && held(w).is_none() && inside, format!("load: {name} set down on spot {spot} ({:.2}, {:.2}, {:.2})", p.x, p.y, p.z));
            return true;
        }
        false
    }));
    s.push(Box::new(move |w, c| {
        if dl(w).secure {
            return true;
        }
        c.report.push(format!("load: {name} left loose on {spot}"));
        // Loose run: skip the secure step below by marking it done.
        true
    }));
    s.extend(f_case_if_secure("load: F secures it", name, |w, e| w.get::<Secured>(e).is_some()));
}

/// `f_case` only in the secured run.
fn f_case_if_secure(what: &'static str, name: &'static str, done: fn(&World, Entity) -> bool) -> Vec<Step> {
    f_case(what, name, done).into_iter().map(|mut st| -> Step { Box::new(move |w, c| if dl(w).secure { st(w, c) } else { true }) }).collect()
}

/// Through the bay to the helm and into the seat; hover assist on with H if it is off.
pub(super) fn to_seat(s: &mut Vec<Step>) {
    s.push(walk_ship("to the stair foot", |w| anchor(w, "stair_foot"), 0.5, 25.0));
    s.push(walk_ship("up the stair", |w| anchor(w, "stair_top"), 0.5, 20.0));
    s.push(walk_ship("to the helm", |w| anchor(w, "seat_stand"), 0.4, 25.0));
    s.push(Box::new(|w, _| {
        let at = ship_frame_of(w).to_world(anchor(w, "seat") + DVec3::Y * 0.6);
        look_at(w, at);
        true
    }));
    s.push(wait(0.2));
    s.push(Box::new(|w, _| {
        tap(w, KeyCode::KeyF);
        true
    }));
    s.push(wait(0.5));
    s.push(Box::new(|w, c| {
        let seated = with_player(w, |p| p.seated);
        check(c, seated, format!("helm: seated (prompt \"{}\")", prompt(w)));
        // Hover assist through its key (H), as a pilot would.
        if !with_ship(w, |s| s.sc.modes.grav_comp) {
            tap(w, KeyCode::KeyH);
        }
        let t = now(w);
        let mut d = dl(w);
        d.t_seated = t;
        d.row.load_s = t - d.t_accept;
        true
    }));
    s.push(wait(0.3));
    s.push(Box::new(|w, c| {
        let on = with_ship(w, |s| s.sc.modes.grav_comp);
        check(c, on, "helm: hover assist on".into());
        true
    }));
}

/// From the seat down to the bay.
pub(super) fn seat_to_bay(s: &mut Vec<Step>) {
    s.push(Box::new(|w, _| {
        tap(w, KeyCode::KeyF);
        true
    }));
    s.push(wait(0.6));
    s.push(walk_ship("landed: to the gallery", |w| anchor(w, "stair_top") - DVec3::Z * 1.0, 0.5, 25.0));
    s.push(walk_ship("landed: down the stair", |w| anchor(w, "stair_foot") + DVec3::Z * 0.6, 0.5, 20.0));
    s.push(walk_ship("landed: into the bay", |w| anchor(w, "cargo_bay") + DVec3::Z * 3.0, 0.6, 15.0));
}

/// Where the flight goes: a relay landing option by id, or the home park spot.
#[derive(Clone, Copy)]
pub(super) enum Dest {
    Site(&'static str),
    Home,
}

impl Dest {
    /// Ship origin on the ground and the wanted nose direction there.
    fn resolve(&self, w: &World) -> (DVec3, DVec3) {
        match self {
            Dest::Site(id) => {
                let l = w.resource::<Delivery>().landings.iter().find(|l| l.site.id == *id).expect("site").clone();
                (l.centre, l.nose)
            }
            Dest::Home => {
                let f = park_frame(w);
                (f.origin, f.rot * DVec3::NEG_Z)
            }
        }
    }
}

const PILOT_KEYS: [KeyCode; 6] = [KeyCode::KeyW, KeyCode::KeyS, KeyCode::KeyA, KeyCode::KeyD, KeyCode::Space, KeyCode::ControlLeft];

#[derive(Default)]
struct Pilot {
    phase: u8,
    t0: f64,
    prev: [bool; 6],
    corrections: u32,
    presses: u32,
    touch_v: Option<f64>,
    v_up_prev: f64,
    case0: Vec<(Entity, DVec3)>,
    case_max: Vec<f64>,
    landed_for: f64,
    /// Forward (W+, S-), starboard (D+, A-), up (Space+, Ctrl-), roll (E+, Q-).
    axes: [Hold; 4],
}

/// A key pair held like a pilot does: pressed once the error is clear, held at least `min` s
/// (the thrusters' spool-up: 0.3 s main and retro, 0.2 s vertical, none lateral), let go when
/// the error is small or turns. Short duty cycles never reach thrust (the spool timer restarts).
#[derive(Clone, Copy, Default)]
struct Hold {
    dir: i8,
    since: f64,
}

impl Hold {
    fn step(&mut self, d: f64, on: f64, off: f64, min: f64, t: f64) -> i8 {
        if self.dir == 0 {
            if d.abs() > on {
                self.dir = d.signum() as i8;
                self.since = t;
            }
        } else if t - self.since >= min && (d.abs() < off || d.signum() as i8 != self.dir) {
            self.dir = 0;
        }
        self.dir
    }
}

/// The pad's right stick (x: -1 left .. 1 right, yaw; y: pitch, +1 nose up).
fn stick(w: &mut World, x: f64, y: f64) {
    let mut c = w.resource_mut::<Controls>();
    c.pad_axes.insert(GamepadAxis::RightStickX, x as f32);
    c.pad_axes.insert(GamepadAxis::RightStickY, y as f32);
}

/// Stick deflection for an error: outside the 0.1 deadzone once the error matters.
fn stick_for(err: f64, gain: f64, small: f64) -> f64 {
    if err.abs() < small {
        return 0.0;
    }
    err.signum() * (0.12 + gain * err.abs()).min(1.0)
}

/// The scripted pilot: climb, turn to the target, cruise over the terrain, let go of W in time,
/// close in with short key presses, turn the nose to the landing heading, descend with Ctrl, and
/// stop when the feet carry (`ShipSupport::landed`). Only keys and the stick.
pub(super) fn fly(name: &'static str, dest: Dest) -> Step {
    let mut p = Pilot::default();
    Box::new(move |w, c| {
        let pl = planet(w);
        let f = ship_frame_of(w);
        let pos = f.origin;
        let up = pl.up(pos);
        let (target, want_nose) = dest.resolve(w);
        if c.t == 0.0 {
            begin(w, c, name);
            p = Pilot { t0: now(w), ..Default::default() };
            let es: Vec<Entity> = ["case_small", "case_medium"].iter().filter_map(|n| case(w, n)).collect();
            p.case0 = es.iter().map(|e| (*e, deck_pos(w, *e).unwrap_or(DVec3::NAN))).collect();
            p.case_max = vec![0.0; p.case0.len()];
        }
        for (i, (e, p0)) in p.case0.clone().into_iter().enumerate() {
            let d = deck_pos(w, e).map_or(f64::NAN, |q| q.distance(p0));
            if d.is_finite() {
                p.case_max[i] = p.case_max[i].max(d);
            }
        }
        let vel = ship_vel(w);
        let flat = |v: DVec3| v - up * v.dot(up);
        let dvec = flat(target - pos);
        let dist = dvec.length();
        let v_h = flat(vel);
        let v_up = vel.dot(up);
        let nose = f.rot * DVec3::NEG_Z;
        let right = f.rot * DVec3::X;
        let nose_h = flat(nose).normalize_or_zero();
        let right_h = flat(right).normalize_or_zero();
        let agl = pl.above_ground(pos);
        let alt = (pos - pl.centre).length();
        let ground_at = |p: DVec3| pl.surface((p - pl.centre).normalize());
        let signed = |a: DVec3, b: DVec3| a.cross(b).dot(up).atan2(a.dot(b));

        // Phases: 0 climb, 1 cruise, 2 approach, 3 final descent, 4 landed.
        let stop_d = v_h.length().powi(2) / (2.0 * PLAN_DECEL);
        if p.phase == 0 && agl > 25.0 {
            p.phase = 1;
        }
        if p.phase == 1 && dist < stop_d + 60.0 {
            p.phase = 2;
            println!("PILOT {name}: approach at {dist:.0} m, {:.1} m/s, t {:.1} s", v_h.length(), c.t);
        }
        // Window shots: the relay ahead through the cockpit glass on the way in.
        if p.phase == 2 && dist < 140.0 && matches!(dest, Dest::Site(_)) && w.get_resource::<Shots>().is_some_and(|s| !s.approach_taken) {
            let dir = w.resource::<Shots>().dir.clone();
            w.resource_mut::<Shots>().approach_taken = true;
            shot(w, c, &dir, true, "03_relay_approach");
        }
        let heading_goal = if dist > 30.0 { dvec.normalize_or_zero() } else { flat(want_nose).normalize() };
        let yaw_err = signed(nose_h, heading_goal);
        if p.phase == 2 && dist < 1.5 && v_h.length() < 0.4 && yaw_err.abs() < 2f64.to_radians() && agl < FINAL_AGL + 10.0 {
            p.phase = 3;
            println!("PILOT {name}: final descent from {agl:.1} m, t {:.1} s", c.t);
        }

        // Attitude: nose and wings level with the local horizon (the planet turns under a long flight).
        let nose_el = nose.dot(up).clamp(-1.0, 1.0).asin();
        let right_el = right.dot(up).clamp(-1.0, 1.0).asin();
        let yaw_cmd = stick_for(yaw_err, 1.2, 0.3f64.to_radians());
        stick(w, -yaw_cmd, -stick_for(nose_el, 4.0, 0.2f64.to_radians()));
        let roll = right_el.to_degrees();
        let t = c.t;
        let r = p.axes[3].step(roll, 0.6, 0.2, 0.03, t);
        keys(w, &[KeyCode::KeyE], r > 0);
        keys(w, &[KeyCode::KeyQ], r < 0);

        // Translation.
        let mut on = [false; 6]; // W S A D Space Ctrl
        let v_fwd = v_h.dot(nose_h);
        let v_right = v_h.dot(right_h);
        // Height goal: over the highest ground under and ahead of the ship.
        let ahead = |m: f64| ground_at(pos + heading_goal * m.min(dist));
        let alt_goal = match p.phase {
            0 | 1 => (0..=8).map(|i| ahead(i as f64 * 100.0)).fold(f64::MIN, f64::max) + CRUISE_AGL,
            2 => ground_at(target) + if dist > 30.0 { 30.0 } else { FINAL_AGL },
            _ => f64::NAN,
        };
        match p.phase {
            0 => on[4] = true,
            1 => {
                on[0] = v_fwd < CRUISE_V && yaw_err.abs() < 15f64.to_radians();
            }
            2 | 3 => {
                // Close in: a wanted speed along and across the nose; a key is pressed while the
                // ship is slower than that, the coupled brake takes it back when let go.
                let e_f = dvec.dot(nose_h);
                let e_r = dvec.dot(right_h);
                let vmax = if p.phase == 3 { 0.6 } else { (dist * 0.3).clamp(0.8, 25.0) };
                // At least 0.5 m/s while more than 0.3 m off, so a small error still gets a press.
                let goal = |e: f64| if e.abs() < 0.3 { 0.0 } else { (e * 0.35).abs().max(0.5).min(vmax) * e.signum() };
                let (df, dr) = (goal(e_f) - v_fwd, goal(e_r) - v_right);
                let (on_t, off_t) = if dist < 8.0 { (0.3, 0.1) } else { (0.8, 0.3) };
                let f_dir = p.axes[0].step(df, on_t, off_t, 0.4, t);
                let r_dir = p.axes[1].step(dr, on_t, off_t, 0.1, t);
                // With a foot down the pilot leaves the place as it is: a key held against the feet
                // is past the spool delay, and full thrust slid the ship up to 10 m off the spot (#397).
                let (f_dir, r_dir) = if p.touch_v.is_some() { (0, 0) } else { (f_dir, r_dir) };
                on[0] = f_dir > 0;
                on[1] = f_dir < 0;
                on[3] = r_dir > 0;
                on[2] = r_dir < 0;
                if p.phase == 3 {
                    // Sink at most 1.5 m/s, 0.5 m/s in the last 3 m: Ctrl held while faster is wanted.
                    let goal = if agl > 3.0 { -1.5 } else { -0.5 };
                    let u = p.axes[2].step(goal - v_up, 0.25, 0.1, 0.3, t);
                    on[4] = u > 0;
                    on[5] = u < 0;
                }
            }
            _ => {}
        }
        if p.phase == 1 || p.phase == 2 {
            let e = alt_goal - alt;
            // Climbing may be quick (terrain ahead), sinking stays gentle.
            let v_goal = (e * 0.3).clamp(-6.0, 15.0);
            let u = p.axes[2].step(v_goal - v_up, 0.5, 0.2, 0.3, t);
            on[4] = u > 0;
            on[5] = u < 0;
        }
        // Touchdown: the first tick the ship reports ground contact; the sink rate the tick before.
        let grounded = with_ship(w, |s| s.grounded);
        if p.phase == 3 && grounded && p.touch_v.is_none() {
            p.touch_v = Some(-p.v_up_prev);
        }
        p.v_up_prev = v_up;
        let landed = w.resource::<crate::starter_ship::support::ShipSupport>().landed();
        if p.phase == 3 && landed {
            p.landed_for += c.dt;
        }
        if p.phase == 3 && p.landed_for > 0.5 {
            on = [false; 6];
            p.phase = 4;
        }
        for (i, k) in PILOT_KEYS.iter().enumerate() {
            keys(w, &[*k], on[i]);
            if on[i] && !p.prev[i] {
                p.presses += 1;
                if p.phase >= 2 {
                    p.corrections += 1;
                }
            }
        }
        p.prev = on;
        if c.ticks % 120 == 0 {
            println!("PILOT {name} t {:.0} ph {} dist {dist:.0} agl {agl:.1} v {:.1} vup {v_up:.1} yaw {:.1} nose {:.1} roll {roll:.1}", c.t, p.phase, v_h.length(), yaw_err.to_degrees(), nose_el.to_degrees());
        }
        if p.phase == 4 || c.t > FLIGHT_LIMIT || !pos.is_finite() {
            for k in PILOT_KEYS.iter().chain([KeyCode::KeyQ, KeyCode::KeyE].iter()) {
                keys(w, &[*k], false);
            }
            stick(w, 0.0, 0.0);
            let heading_err = signed(nose_h, flat(want_nose).normalize()).to_degrees();
            let flight_s = now(w) - p.t0;
            let tilt = (f.rot * DVec3::Y).angle_between(up).to_degrees();
            let cl = site_clearance(w, &dest);
            let line = format!(
                "TRACE flight {name}: {flight_s:.1} s, landed {} | centre {dist:.2} m off, heading {heading_err:+.1} deg, tilt {tilt:.1} deg, touchdown {:.2} m/s | corrections {} (all presses {}) | clearance {} | cases moved against the deck {:?} mm",
                p.phase == 4,
                p.touch_v.unwrap_or(f64::NAN),
                p.corrections,
                p.presses,
                cl.map_or("-".into(), |v| format!("{v:.2} m")),
                p.case_max.iter().map(|m| (m * 1e3).round()).collect::<Vec<_>>()
            );
            println!("{line}");
            c.report.push(line);
            end(w, c, format!("{flight_s:.1} s"));
            check(c, p.phase == 4, format!("{name}: landed with the feet carrying"));
            check(c, dist < 3.0 && heading_err.abs() < 10.0, format!("{name}: on the spot ({dist:.2} m, {heading_err:+.1} deg)"));
            if let Some(cl) = cl {
                check(c, cl > 0.5, format!("{name}: hull and ramp clear of the relay ({cl:.2} m)"));
            }
            let t = now(w);
            let small = p.case0.iter().position(|(e, _)| Some(*e) == case(w, "case_small")).map_or(f64::NAN, |i| p.case_max[i]);
            let medium = p.case0.iter().position(|(e, _)| Some(*e) == case(w, "case_medium")).map_or(f64::NAN, |i| p.case_max[i]);
            let mut d = dl(w);
            d.t_landed = t;
            d.first_grab = None;
            if matches!(dest, Dest::Site(_)) {
                d.row.flight_s = flight_s;
                d.row.corrections = p.corrections;
                d.row.centre_err_m = dist;
                d.row.heading_err_deg = heading_err;
                d.row.touchdown_mps = p.touch_v.unwrap_or(f64::NAN);
                d.row.clearance_m = cl.unwrap_or(f64::NAN);
                d.row.small_mm = small * 1e3;
                d.row.medium_mm = medium * 1e3;
            }
            return true;
        }
        false
    })
}

/// The hull's clearance to the relay at the ship's actual pose (place frame of the relay).
fn site_clearance(w: &mut World, dest: &Dest) -> Option<f64> {
    let Dest::Site(_) = dest else { return None };
    let pl = planet(w);
    let frame = PlaceFrame::of(&pl, RELAY_PLACE)?;
    let o = frame.world_point(&pl, DVec3::ZERO);
    let east = (frame.world_point(&pl, DVec3::X * 10.0) - o).normalize();
    let north = (frame.world_point(&pl, DVec3::Y * 10.0) - o).normalize();
    let f = ship_frame_of(w);
    let d = f.origin - o;
    let nose = f.rot * DVec3::NEG_Z;
    let h = nose.dot(east).atan2(-nose.dot(north)).to_degrees();
    let hull = hull_boxes(&w.resource::<StarterShip>().geo);
    let blocks = relay_blocks(&w.resource::<Relay>().0.colliders);
    Some(clearance(&hull, &blocks, DVec2::new(d.dot(east), d.dot(north)), h).0)
}

/// At the counter: face the screen, check the prompt, F; poll until `done`.
pub(super) fn desk_f(what: &'static str, want_prompt: &'static str, done: fn(&World) -> bool) -> Vec<Step> {
    vec![
        Box::new(|w, _| {
            let s = w.resource::<Delivery>().screen.pos;
            look_at(w, s);
            true
        }),
        wait(0.3),
        Box::new(move |w, c| {
            let p = prompt(w);
            check(c, p.contains(want_prompt), format!("{what}: prompt \"{p}\" offers {want_prompt}"));
            tap(w, KeyCode::KeyF);
            true
        }),
        Box::new(move |w, c| {
            let ok = done(w);
            if ok || c.t > 2.0 {
                check(c, ok, format!("{what} ({:.2} s)", c.t));
                return true;
            }
            false
        }),
    ]
}

/// To the counter from wherever on the apron; around its west side.
pub(super) fn to_counter(s: &mut Vec<Step>) {
    s.push(walk("to the counter's west side", |w| park_frame(w).to_world(DVec3::new(7.5, 0.0, 26.0)), 0.8, 60.0));
    s.push(walk("to the desk", |w| w.resource::<Delivery>().desk, 0.6, 20.0));
}

fn accept(s: &mut Vec<Step>, trip: usize) {
    s.extend(desk_f("counter: F takes the order", "Accept", |w| active_job(w).is_some()));
    s.push(Box::new(move |w, c| {
        let job = active_job(w);
        let route = w.resource::<crate::map::MapRoute>().destination.clone();
        let small = case(w, "case_small");
        let medium = case(w, "case_medium");
        let bound = [small, medium].iter().all(|e| e.is_some_and(|e| w.get::<Goods>(e).is_some_and(|g| Some(g.job) == job)));
        let n = cargo_count(w);
        check(c, bound && n == 2, format!("order: both apron cases bound to the order, {n} crates in the world"));
        check(c, route.as_ref().is_some_and(|r| r.landings.len() == 4), format!("order: the map shows the relay with its landing options ({:?})", route.as_ref().map(|r| r.landings.iter().map(|l| l.label.clone()).collect::<Vec<_>>())));
        if trip == 1 {
            let seen = dl(w).cases_seen.clone();
            check(c, [small, medium].iter().flatten().all(|e| seen.contains(e)), "order: the bound cases are the apron's own entities (no new ones)".into());
        }
        let t = now(w);
        let wl = wallet(w);
        let secure = dl(w).secure;
        let mut d = dl(w);
        d.job = job;
        d.t_accept = t;
        d.wallet0 = wl;
        d.row = Row { trip, secured: secure, ..Default::default() };
        true
    }));
}

/// Both cases from the apron onto the rail spots, ramp closed, pilot seated.
fn load_both(s: &mut Vec<Step>, lower_first: bool) {
    if lower_first {
        lower_from_outside(s, "apron: to the stern panel");
    }
    pick_on_apron(s, "case_small");
    load(s, "case_small", "fore");
    s.push(walk_ship("out: to the ramp head", ramp_head, 0.5, 20.0));
    s.push(walk_ship("out: down the ramp", ramp_out, 0.6, 20.0));
    pick_on_apron(s, "case_medium");
    load(s, "case_medium", "aft");
    close_from_inside(s, "flight prep: to the stern panel");
    to_seat(s);
}

/// One case from its rail spot to the receiver: released (if secured), carried down the ramp,
/// set down in the bay and handed in with F.
pub(super) fn deliver_one(s: &mut Vec<Step>, name: &'static str, spot: &'static str) {
    release_one(s, name, spot, 0.4);
    carry_in(s, name, spot);
}

/// F releases the case on `spot`, if the run secured it. `near`: how close the walk gets to the
/// spot's standing place (in co-op the cabin's cases are solid to walkers, so not as close).
pub(super) fn release_one(s: &mut Vec<Step>, name: &'static str, spot: &'static str, near: f64) {
    s.push(walk_ship("relay: to the rail spot", move |w| approach(w, spot), near, 25.0));
    s.extend(f_case_if_secure("relay: F releases the case", name, |w, e| w.get::<Secured>(e).is_none()));
}

/// The released case from `spot` to the receiver and handed in.
pub(super) fn carry_in(s: &mut Vec<Step>, name: &'static str, spot: &'static str) {
    // Beside the case wherever it rests (a loose one may have slid).
    s.push(walk_ship("relay: beside the case", move |w| {
        let p = case(w, name).and_then(|e| deck_pos(w, e)).unwrap_or_else(|| approach(w, spot));
        DVec3::new((p.x + 1.2).min(1.0), p.y, p.z)
    }, 0.4, 25.0));
    s.extend(f_case("relay: F picks up the case", name, is_held));
    s.push(Box::new(|w, _| {
        let t = now(w);
        let mut d = dl(w);
        if d.first_grab.is_none() {
            d.first_grab = Some(t);
            d.row.first_grab_s = t - d.t_landed;
        }
        true
    }));
    s.push(walk_ship("relay: to the ramp head", ramp_head, 0.5, 20.0));
    s.push(still_held(name, "at the ramp head"));
    s.push(walk_ship("relay: down the ramp", ramp_out, 0.7, 20.0));
    s.push(still_held(name, "at the ramp foot"));
    // South of the relay's east buttress (a carried case caught on its corner and was lost).
    s.push(walk("relay: south of the buttress", |w| relay_pt(w, 12.0, -2.5), 1.0, 60.0));
    s.push(walk("relay: across the plateau", |w| relay_pt(w, 4.5, 0.0), 1.0, 60.0));
    s.push(still_held(name, "on the plateau"));
    s.push(walk("relay: to the receiver", |w| w.resource::<RelayWorld>().receiver_use.pos, 0.6, 20.0));
    // Square in front of the bay (the case lands about half a metre ahead of the feet).
    s.push(walk("relay: in front of the bay", |w| w.resource::<RelayWorld>().receiver_use.pos, 0.2, 10.0));
    s.push(Box::new(|w, _| {
        let r = w.resource::<RelayWorld>().receiver.pos;
        face_towards(w, r);
        with_player(w, |p| p.pitch = -0.6);
        true
    }));
    s.push(wait(0.5));
    if name == "case_medium" {
        snap(s, "04_handover", |_| {});
    }
    s.push(Box::new(|w, _| {
        tap(w, KeyCode::KeyF);
        true
    }));
    s.push(Box::new(move |w, c| {
        let ok = w.resource::<Flow>().bay.valid >= 1;
        if ok || c.t > 6.0 {
            let dbg = case(w, name).map(|e| {
                let rw = w.resource::<RelayWorld>().clone();
                let k = w.get::<Crate>(e).unwrap();
                let l = rw.receiver.rot.inverse() * (k.body.pos - rw.receiver.pos);
                format!("local {:.2} {:.2} {:.2}, ship {}, held {}", l.x, l.y, l.z, k.ship.is_some(), is_held(w, e))
            });
            let me = player_world(w);
            let rw = w.resource::<RelayWorld>().clone();
            let ml = rw.receiver.rot.inverse() * (me - rw.receiver.pos);
            check(c, ok, format!("receiver: {name} rests in the bay, valid ({} valid, {} refused) {dbg:?}, walker local {:.2} {:.2} {:.2}", w.resource::<Flow>().bay.valid, w.resource::<Flow>().bay.rejected, ml.x, ml.y, ml.z));
            return true;
        }
        false
    }));
    s.push(Box::new(|w, _| {
        let sc = w.resource::<RelayWorld>().screen.pos;
        look_at(w, sc);
        true
    }));
    s.push(wait(0.3));
    s.push(Box::new(move |w, c| {
        let p = prompt(w);
        check(c, p.to_lowercase().contains("hand in"), format!("receiver: prompt \"{p}\""));
        tap(w, KeyCode::KeyF);
        true
    }));
    s.push(Box::new(move |w, c| {
        let gone = case(w, name).is_none();
        if gone || c.t > 3.0 {
            check(c, gone, format!("receiver: {name} handed in ({:.2} s)", c.t));
            return true;
        }
        false
    }));
}

/// After landing at the relay: down to the bay, ramp down, each case released (if secured),
/// carried to the receiver, set down in the bay and handed in with F.
fn unload_at_relay(s: &mut Vec<Step>) {
    seat_to_bay(s);
    lower_from_inside(s, "relay: to the stern panel");
    for (name, spot) in [("case_small", "fore"), ("case_medium", "aft")] {
        deliver_one(s, name, spot);
        if name == "case_small" {
            s.push(walk("relay: back to the ship", |w| relay_pt(w, 4.5, 0.0), 1.0, 40.0));
            s.push(walk("relay: south of the buttress", |w| relay_pt(w, 12.0, -2.5), 1.0, 40.0));
            s.push(walk_ship("relay: to the ramp foot", ramp_out, 0.8, 60.0));
            s.push(walk_ship("relay: up the ramp", |w| anchor(w, "cargo_bay") + DVec3::Z * 3.0, 0.6, 20.0));
        }
    }
    s.push(Box::new(|w, c| {
        let (job, w0) = {
            let d = w.resource::<Dl>();
            (d.job.expect("job"), d.wallet0)
        };
        let ok = gp(w).jobs.get(job).is_some_and(|j| j.state == JobState::Completed);
        if !ok && c.t < 3.0 {
            return false;
        }
        let r = gp(w).jobs.receipt(job).cloned();
        let delta = wallet(w) - w0;
        check(c, ok && r.as_ref().is_some_and(|r| r.total == delta), format!("receipt: completed, wallet +{delta} equals the receipt {:?}", r.as_ref().map(|r| (r.base, r.bonus, r.total, r.fragile_condition))));
        let t = now(w);
        let mut d = dl(w);
        if let Some(r) = r {
            d.row.payout = r.total;
            d.row.base = r.base;
            d.row.bonus = r.bonus;
            d.row.small_cond = r.fragile_condition;
        }
        d.row.unload_s = t - d.t_landed;
        true
    }));
    snap(s, "05_receipt", |w| {
        let sc = w.resource::<RelayWorld>().screen.pos;
        look_at(w, sc);
    });
    // A second F at the receiver after the receipt: nothing more is paid.
    s.push(Box::new(|w, _| {
        tap(w, KeyCode::KeyF);
        w.resource_mut::<Messages<FlowRequest>>().write(FlowRequest::Receiver);
        true
    }));
    s.push(wait(0.5));
    s.push(Box::new(|w, c| {
        let d = w.resource::<Dl>();
        let (w0, pay) = (d.wallet0, d.row.payout);
        let delta = wallet(w) - w0;
        check(c, delta == pay, format!("receipt: F again (and a direct duplicate hand-in request) pays nothing more ({delta} == {pay})"));
        true
    }));
}

/// Back into the ship from the receiver, ramp closed, seated.
fn board_and_sit(s: &mut Vec<Step>) {
    s.push(walk("back: across the plateau", |w| relay_pt(w, 4.5, 0.0), 1.0, 40.0));
    s.push(walk("back: south of the buttress", |w| relay_pt(w, 12.0, -2.5), 1.0, 40.0));
    s.push(walk_ship("back: to the ramp foot", ramp_out, 0.8, 60.0));
    s.push(walk_ship("back: up the ramp", |w| anchor(w, "cargo_bay") + DVec3::Z * 3.0, 0.6, 20.0));
    close_from_inside(s, "back: to the stern panel");
    to_seat(s);
}

fn end_trip(s: &mut Vec<Step>, site: &'static str) {
    s.push(Box::new(move |w, c| {
        let t = now(w);
        let mut d = dl(w);
        d.row.site = site;
        d.row.total_s = t - d.t_accept;
        let r = d.row.clone();
        d.rows.push(r);
        let line = format!("TRACE trip {} done at the {site}", d.rows.len());
        c.report.push(line);
        true
    }));
}

fn table(c: &mut Ctx, rows: &[Row]) {
    let head = "| trip | site | cases | load s | flight s | corrections | centre m | heading deg | touchdown m/s | clearance m | first grab s | unload s | total s | small mm | medium mm | instrument | payout |";
    println!("{head}");
    c.report.push(head.into());
    for r in rows {
        let line = format!(
            "| {} | {} | {} | {:.1} | {:.1} | {} | {:.2} | {:+.1} | {:.2} | {:.2} | {:.1} | {:.1} | {:.1} | {:.0} | {:.0} | {:.3} | {} ({} + {}) |",
            r.trip, r.site, if r.secured { "secured" } else { "loose" }, r.load_s, r.flight_s, r.corrections, r.centre_err_m, r.heading_err_deg, r.touchdown_mps, r.clearance_m, r.first_grab_s, r.unload_s, r.total_s, r.small_mm, r.medium_mm, r.small_cond, r.payout, r.base, r.bonus
        );
        println!("TABLE {line}");
        c.report.push(line);
    }
}

fn setup(s: &mut Vec<Step>, secure: bool) {
    s.push(Box::new(move |w, c| {
        w.insert_resource(Dl { secure, ..Default::default() });
        let (sm, md) = (case(w, "case_small"), case(w, "case_medium"));
        let ok = sm.is_some() && md.is_some() && w.get_resource::<Delivery>().is_some();
        check(c, ok, "setup: the delivery variant with both apron cases".into());
        dl(w).cases_seen = [sm, md].into_iter().flatten().collect();
        let g = gp(w);
        let offers: Vec<String> = g.jobs.all().filter(|j| j.state == JobState::Offered).map(|j| j.template.to_string()).collect();
        check(c, offers == vec!["kackfass_relay".to_string()], format!("setup: exactly the one delivery order is offered ({offers:?})"));
        check(c, w.resource::<crate::map::MapRoute>().destination.is_none(), "setup: no route on the map before the order".into());
        true
    }));
    s.push(settle());
}

/// Two trips, secured or loose: the first to one landing option, home, the retry at the counter,
/// the second to the other option (secured: apron then broad pad; loose: broad pad then apron).
/// The flight home after the second trip is left out (the first one shows it; wall time).
pub fn steps(s: &mut Vec<Step>, secure: bool) {
    let order: [(&'static str, &'static str); 2] = if secure { [("apron", "freighter apron"), ("pad", "broad pad")] } else { [("pad", "broad pad"), ("apron", "freighter apron")] };
    setup(s, secure);
    // --- Trip 1.
    to_counter(s);
    accept(s, 1);
    load_both(s, true);
    s.push(fly("trip 1: fly to the relay", Dest::Site(order[0].0)));
    unload_at_relay(s);
    end_trip(s, order[0].1);
    board_and_sit(s);
    s.push(fly("trip 1: fly home", Dest::Home));
    // --- Retry: next order at the counter, fresh cases on the apron.
    seat_to_bay(s);
    lower_from_inside(s, "home: to the stern panel");
    s.push(walk_ship("home: to the ramp head", ramp_head, 0.5, 20.0));
    s.push(walk_ship("home: down the ramp", ramp_out, 0.7, 20.0));
    to_counter(s);
    s.extend(desk_f("counter: F after the receipt shows the next order", "Next", |w| w.resource::<Flow>().paid.is_none()));
    accept(s, 2);
    s.push(Box::new(|w, c| {
        let n = cargo_count(w);
        let fresh = ["case_small", "case_medium"].iter().all(|n| case(w, n).is_some_and(|e| w.get::<Crate>(e).is_some_and(|k| k.condition == 1.0 && k.ship.is_none())));
        check(c, n == 2 && fresh, format!("retry: one fresh case of each on the apron ({n} crates)"));
        true
    }));
    load_both(s, false);
    s.push(fly("trip 2: fly to the relay", Dest::Site(order[1].0)));
    unload_at_relay(s);
    end_trip(s, order[1].1);
    s.push(Box::new(|w, c| {
        let rows = w.resource::<Dl>().rows.clone();
        table(c, &rows);
        let paid: i64 = rows.iter().map(|r| r.payout).sum();
        check(c, rows.len() == 2 && rows.iter().all(|r| r.payout > 0), format!("two paid trips ({paid} in all)"));
        true
    }));
}

/// Trip 1 in a window with five shots: the shed's offer, the cases secured in the bay, the
/// relay on approach, the hand-in at the receiver, the receipt.
pub fn shots_steps(s: &mut Vec<Step>, dir: &std::path::Path, windowed: bool) {
    let dir = dir.to_path_buf();
    s.push(Box::new(move |w, _| {
        if windowed {
            w.insert_resource(Shots { dir: dir.clone(), approach_taken: false });
        }
        true
    }));
    setup(s, true);
    to_counter(s);
    snap(s, "01_shed_offer", |w| {
        let at = w.resource::<Delivery>().screen.pos;
        look_at(w, at);
    });
    accept(s, 1);
    lower_from_outside(s, "apron: to the stern panel");
    pick_on_apron(s, "case_small");
    load(s, "case_small", "fore");
    s.push(walk_ship("out: to the ramp head", ramp_head, 0.5, 20.0));
    s.push(walk_ship("out: down the ramp", ramp_out, 0.6, 20.0));
    pick_on_apron(s, "case_medium");
    load(s, "case_medium", "aft");
    s.push(walk_ship("shot: bay overview", |w| approach(w, "aft") + DVec3::new(0.0, 0.0, 2.5), 0.4, 20.0));
    snap(s, "02_cases_secured", |w| {
        let a = (approach(w, "fore") + approach(w, "aft")) * 0.5;
        let at = ship_frame_of(w).to_world(DVec3::new(-1.5, 0.6, a.z));
        look_at(w, at);
    });
    close_from_inside(s, "flight prep: to the stern panel");
    to_seat(s);
    s.push(fly("trip 1: fly to the relay", Dest::Site("apron")));
    unload_at_relay(s);
    end_trip(s, "freighter apron");
}

/// Rules without the flight (shortcuts marked "direct").
pub fn rules_steps(s: &mut Vec<Step>) {
    setup(s, true);
    to_counter(s);
    accept(s, 1);
    // A second F at the desk while the order runs: no second order, no third case.
    s.extend(desk_f("counter: F again while the order runs", "Accept", |_| true));
    s.push(Box::new(|w, c| {
        let n = gp(w).jobs.active().count();
        let k = cargo_count(w);
        check(c, n == 1 && k == 2, format!("one order at a time: {n} active, {k} crates"));
        let standing = |w: &World| gp(w).progress.value(&gp(w).kernel, &gameplay_core::TrackId::new("standing_plot_shed"), None).unwrap_or(0);
        let st = standing(w);
        c.v.insert("standing0", st as f64);
        true
    }));
    // Each case picked up and set down again on the apron (the pickup counts at the first grab).
    for name in ["case_small", "case_medium"] {
        pick_on_apron(s, name);
        s.push(Box::new(|w, _| {
            with_player(w, |p| p.pitch = -0.5);
            true
        }));
        s.push(wait(0.3));
        s.push(Box::new(|w, _| {
            tap(w, KeyCode::KeyF);
            true
        }));
        s.push(wait(1.0));
    }
    // Direct: both cases, a foreign crate and the walker moved into the relay's bay (no flight here).
    s.push(Box::new(|w, c| {
        let rw = w.resource::<RelayWorld>().clone();
        let up = planet(w).up(rw.receiver.pos);
        let side = rw.receiver.rot * DVec3::X;
        let depth = rw.receiver.rot * DVec3::Z;
        let t = w.resource::<crate::cargo::Crates>().0.clone();
        for (i, name) in ["case_small", "case_medium"].iter().enumerate() {
            let e = case(w, name).unwrap();
            let at = rw.receiver.pos + side * (i as f64 * 1.0 - 0.5) - depth * 0.5 + up * 0.1;
            if let Some(mut p) = w.get_mut::<Position>(e) {
                p.0 = at;
            }
            if let Some(mut v) = w.get_mut::<LinearVelocity>(e) {
                v.0 = Vec3::ZERO;
            }
            let mut k = w.get_mut::<Crate>(e).unwrap();
            k.ship = None;
            k.body.pos = at;
            k.body.vel = DVec3::ZERO;
            k.body.wake();
        }
        let foreign = w.spawn(crate::cargo::crate_bundle(&t, "small", None, rw.receiver.pos + depth * 0.7 + up * 0.1, depth)).id();
        w.entity_mut(foreign).insert(crate::restraint::CaseLook { kind: crate::restraint::CaseKind::Hardware });
        c.v.insert("foreign", foreign.to_bits() as f64);
        place_walker(w, rw.receiver_use.pos);
        c.report.push("DIRECT: cases, a foreign crate and the walker moved to the relay's bay (rules run, no flight)".into());
        true
    }));
    s.push(settle());
    s.push(wait(2.5));
    s.push(Box::new(|w, _| {
        let sc = w.resource::<RelayWorld>().screen.pos;
        look_at(w, sc);
        true
    }));
    s.push(wait(0.3));
    s.push(Box::new(|w, c| {
        let b = w.resource::<Flow>().bay;
        check(c, b.valid == 2 && b.rejected == 1, format!("bay: 2 valid, the foreign crate refused ({b:?})"));
        c.v.insert("w0", wallet(w) as f64);
        tap(w, KeyCode::KeyF);
        // Direct: the same request twice in the same tick, as a double press or a second player.
        w.resource_mut::<Messages<FlowRequest>>().write(FlowRequest::Receiver);
        true
    }));
    s.push(wait(0.5));
    s.push(Box::new(|w, c| {
        let job = w.resource::<Dl>().job.unwrap();
        let r = gp(w).jobs.receipt(job).cloned();
        let delta = wallet(w) - c.v["w0"] as i64;
        check(c, r.as_ref().is_some_and(|r| r.total == delta && delta > 0), format!("pay once: wallet +{delta}, receipt {:?}", r.map(|r| r.total)));
        let foreign = Entity::from_bits(c.v["foreign"] as u64);
        check(c, w.get_entity(foreign).is_ok(), "wrong crate: the foreign crate is still there after the hand-in".into());
        let standing = gp(w).progress.value(&gp(w).kernel, &gameplay_core::TrackId::new("standing_plot_shed"), None).unwrap_or(0);
        c.report.push(format!("standing after a paid run: {standing}"));
        true
    }));
    // The wrong crate is recoverable: F picks it up.
    s.push(Box::new(|w, c| {
        let foreign = Entity::from_bits(c.v["foreign"] as u64);
        let p = w.get::<Crate>(foreign).unwrap().body.pos;
        look_at(w, p);
        true
    }));
    s.push(wait(0.2));
    s.push(Box::new(|w, _| {
        tap(w, KeyCode::KeyF);
        true
    }));
    s.push(wait(0.5));
    s.push(Box::new(|w, c| {
        let foreign = Entity::from_bits(c.v["foreign"] as u64);
        check(c, held(w) == Some(foreign), format!("wrong crate: picked up again (prompt \"{}\")", prompt(w)));
        // Put it away: drop it and remove it (direct), so it plays no part in the retry.
        tap(w, KeyCode::KeyG);
        true
    }));
    s.push(wait(0.5));
    s.push(Box::new(|w, c| {
        let foreign = Entity::from_bits(c.v["foreign"] as u64);
        w.despawn(foreign);
        // Direct: back to the counter.
        let desk = w.resource::<Delivery>().desk;
        place_walker(w, desk);
        c.report.push("DIRECT: the walker back at the counter".into());
        true
    }));
    s.push(wait(1.0));
    s.extend(desk_f("retry: F shows the next order", "Next", |w| w.resource::<Flow>().paid.is_none()));
    s.extend(desk_f("retry: F takes it", "Accept", |w| active_job(w).is_some()));
    s.push(Box::new(|w, c| {
        let n = cargo_count(w);
        let ids: Vec<u64> = w.query::<&Goods>().iter(w).map(|g| g.id.0).collect();
        let fresh = ["case_small", "case_medium"].iter().all(|n| case(w, n).is_some_and(|e| w.get::<Crate>(e).is_some_and(|k| k.condition == 1.0)));
        check(c, n == 2 && ids.len() == 2 && fresh, format!("retry after payment: one fresh case of each ({n} crates, ids {ids:?})"));
        c.v.insert("w_before_abandon", wallet(w) as f64);
        let job = active_job(w);
        dl(w).job = job;
        true
    }));
    // Abandon (the key twice, as a player confirms it): the run ends, nothing paid, no standing lost.
    s.push(Box::new(|w, _| {
        w.resource_mut::<Controls>().actions.push(crate::controls::Tap::AbandonJob);
        true
    }));
    s.push(wait(0.3));
    s.push(Box::new(|w, _| {
        w.resource_mut::<Controls>().actions.push(crate::controls::Tap::AbandonJob);
        true
    }));
    s.push(wait(0.5));
    s.push(Box::new(|w, c| {
        let job = w.resource::<Dl>().job.unwrap();
        let st = gp(w).jobs.get(job).map(|j| j.state);
        let n = cargo_count(w);
        let dw = wallet(w) - c.v["w_before_abandon"] as i64;
        let standing = gp(w).progress.value(&gp(w).kernel, &gameplay_core::TrackId::new("standing_plot_shed"), None).unwrap_or(0);
        check(c, st == Some(JobState::Abandoned) && n == 0 && dw == 0, format!("abandon: {st:?}, its cases gone ({n} crates), wallet +{dw}"));
        check(c, standing >= c.v["standing0"] as i64, format!("abandon: no standing lost ({standing})"));
        check(c, w.resource::<crate::map::MapRoute>().destination.is_none(), "abandon: the map route is cleared".into());
        true
    }));
    s.extend(desk_f("retry after abandon: F takes the order again", "Accept", |w| active_job(w).is_some()));
    s.push(Box::new(|w, c| {
        let n = cargo_count(w);
        let names: Vec<&str> = w.query::<&ApronCase>().iter(w).map(|t| t.0).collect();
        check(c, n == 2 && names.contains(&"case_small") && names.contains(&"case_medium"), format!("retry after abandon: the two cases back on the apron ({names:?})"));
        true
    }));
}

/// Direct site inspection and beacon pickup. The ship stays parked at home.
pub fn ridge_shots(s: &mut Vec<Step>, dir: &std::path::Path, windowed: bool) {
    use crate::starter_ship::wreck::{tower, wreck};
    let dir = dir.to_path_buf();
    s.push(Box::new(move |w, _| {
        if windowed {
            w.insert_resource(Shots { dir: dir.clone(), approach_taken: false });
        }
        true
    }));
    snap(s, "ridge_overview", |w| {
        let p = w.resource::<PlanetRes>();
        let a = tower(p).unwrap().pos;
        let b = wreck(p).unwrap().pos;
        let mid = (a + b) * 0.5;
        let up = p.up(mid);
        let eye = mid + up * 125. + (b - a).cross(up).normalize() * 175.;
        w.resource_mut::<ViewState>().look = Some((eye, walker_core::look_rot((mid - eye).normalize(), up)));
    });
    snap(s, "ridge_salvage", |w| {
        let spot = wreck(w.resource::<PlanetRes>()).unwrap();
        let eye = spot.pos + spot.rot * DVec3::new(6., 3., 9.);
        let aim = spot.pos + spot.rot * DVec3::new(0., 1., -5.);
        w.resource_mut::<ViewState>().look = Some((eye, walker_core::look_rot((aim - eye).normalize(), spot.rot * DVec3::Y)));
    });
    snap(s, "ridge_tower", |w| {
        let spot = tower(w.resource::<PlanetRes>()).unwrap();
        let eye = spot.pos + spot.rot * DVec3::new(12., 6., 22.);
        let aim = spot.pos + spot.rot * DVec3::Y * 8.;
        w.resource_mut::<ViewState>().look = Some((eye, walker_core::look_rot((aim - eye).normalize(), spot.rot * DVec3::Y)));
    });
    if !windowed { return }
    use crate::starter_ship::wreck::{SiteKind, sites, beacon};
    for (kind, name, range) in [
        (SiteKind::Radar, "radar", 55.),
        (SiteKind::Research, "research", 28.),
        (SiteKind::Anomaly, "anomaly", 25.),
        (SiteKind::Beacon, "beacon", 8.),
    ] {
        s.push(Box::new(move |w, c| {
            let Some(site) = sites(w.resource::<PlanetRes>()).into_iter().find(|site| site.kind == kind) else { return true };
            if c.t == 0. {
                let planet = w.resource::<PlanetRes>();
                let up = planet.up(site.position);
                let foot = site.position - up * planet.above_ground(site.position);
                let frame = crate::ship::basis_for_up(up);
                let eye = foot + frame * DVec3::new(range * 0.35, range * 0.32, range);
                let target = foot.midpoint(site.position);
                c.report.push(format!("DIRECT: {name} at {foot:.1?}, {:.1} m above sea", foot.distance(planet.centre) - planet.radius - planet.sea));
                place_walker(w, eye);
                look_at(w, target);
                w.resource_mut::<ViewState>().look = Some((eye, walker_core::look_rot((target - eye).normalize(), up)));
            }
            if c.t < 3. { return false }
            let dir = w.resource::<Shots>().dir.clone();
            shot(w, c, &dir, true, name);
            true
        }));
        s.push(wait(0.5));
    }
    s.push(Box::new(|w, c| {
        w.resource_mut::<ViewState>().look = None;
        let at = beacon(w.resource::<PlanetRes>()).unwrap();
        place_walker(w, at.pos + at.rot * DVec3::new(2.5, 0., 1.1));
        c.report.push("DIRECT: beside the beacon case".into());
        true
    }));
    s.push(wait(1.));
    s.push(Box::new(|w, c| {
        let (_, k, _) = w.query::<(Entity, &Crate, &crate::home_run::flow::Salvage)>().iter(w)
            .find(|(_, _, flag)| flag.0.as_str() == "salvage:ridge:beacon").expect("beacon case");
        let pos = k.body.pos;
        let gap = w.resource::<PlanetRes>().above_ground(pos) - k.body.half.y;
        c.report.push(format!("Beacon case floor gap {gap:.3} m"));
        look_at(w, pos);
        true
    }));
    s.push(wait(0.3));
    s.push(Box::new(|w, _| { tap(w, KeyCode::KeyF); true }));
    s.push(wait(0.8));
    s.push(Box::new(|w, c| {
        let grabbed = held(w).and_then(|e| w.get::<crate::home_run::flow::Salvage>(e)).is_some_and(|flag| flag.0.as_str() == "salvage:ridge:beacon");
        check(c, grabbed, "F picks up the beacon case".into());
        let dir = w.resource::<Shots>().dir.clone();
        shot(w, c, &dir, true, "beacon_pickup");
        true
    }));
    s.push(wait(0.7));
}
