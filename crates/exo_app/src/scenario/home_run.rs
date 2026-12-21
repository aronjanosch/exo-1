//! `home_run` (#356): the whole trial through the game's own controls. Accept at the desk, carry the
//! two cases aboard, secure one, hand both in at the relay's receiver, read the receipt and the
//! wallet, then replay, a stray crate, a far trip, abandon and a second payout.
//!
//! TRAVEL SHORTCUT: the flight between Drip Rock and Ridge Relay (4 km) is not flown. The scenario
//! sets the parked ship (with its cabin cases) down at the landing pose, like a test teleport; the
//! cases in the cabin keep their ship-local poses. Everything else is controls: F with a look
//! direction, held movement keys, Y for abandon. The only other shortcut is in the last run, where the
//! cases are moved into the bay by setting their position (marked there). No job event is pushed by
//! the scenario.
use super::cargo::{crate_of, crate_world_pos, held, look_at, prompt};
use super::warp::teleport_ship;
use super::*;
use crate::cargo::{crate_bundle, Crate, Crates};
use crate::gameplay::{Gameplay, Goods};
use crate::home_run::anchors::{PlaceFrame, SitePose};
use crate::restraint::{Secured, ShipRestraint};
use crate::home_run::flow::{Flow, TrialCase};
use crate::home_run::port::PortWorld;
use crate::home_run::relay::RelayWorld;
use crate::home_run::{PORT_PLACE, RELAY_PLACE};
use bevy::math::{DQuat, DVec3};
use display_core::home_run::{CaseState, DispatchView, ReceiverView, RejectReason};
use gameplay_core::CrateId;
use grab_core::restraint::RestraintState;
use jobs_core::{CrateMark, JobId, JobState};
use std::path::PathBuf;

/// Window runs only: where the review shots go. Headless runs get no extra steps at all.
#[derive(Clone)]
struct Tour {
    dir: PathBuf,
    windowed: bool,
}

impl Tour {
    /// Hold `hold` s (a screen needs frames to draw), take the shot, give the frame time to be read back.
    fn snap(&self, tag: &'static str, hold: f64) -> Vec<Step> {
        if !self.windowed {
            return vec![];
        }
        let dir = self.dir.clone();
        vec![wait(hold), Box::new(move |w, c| {
            shot(w, c, &dir, true, tag);
            true
        }), wait(0.7)]
    }

    /// A one-off step that only exists in window runs.
    fn step(&self, f: impl FnMut(&mut World, &mut Ctx) -> bool + Send + Sync + 'static) -> Vec<Step> {
        if self.windowed { vec![Box::new(f)] } else { vec![] }
    }

    /// The sun at local `hour` over the player, clock frozen so a slow render cannot drift the light.
    fn hour(&self, hour: f64) -> Vec<Step> {
        self.step(move |w, _| {
            let pl = planet(w);
            let p = player_world(w);
            let dir = (p - pl.centre).normalize();
            if let Some(t) = crate::home_run::look::clock_for_hour(w, &pl, dir, hour) {
                println!("TOUR clock set to hour {hour} (t {t:.1})");
                w.resource_mut::<crate::daynight::Sun>().fixed = None;
                *w.resource_mut::<crate::daynight::DayClock>() = crate::daynight::DayClock { t, rate: 0.0 };
            }
            true
        })
    }

    /// Look at a world point the walker can see from where it stands (a screen).
    fn aim(&self, at: impl Fn(&World) -> DVec3 + Send + Sync + 'static) -> Vec<Step> {
        self.step(move |w, _| {
            let p = at(w);
            look_at(w, p);
            true
        })
    }
}

/// Quick re-shoots: with `HR_TOUR_CUT=1` the flow ends here (window runs only).
fn cut_here(t: &Tour, s: &mut Vec<Step>) {
    if t.windowed && std::env::var("HR_TOUR_CUT").is_ok() {
        s.push(Box::new(|w, c| {
            c.report.push("HR_TOUR_CUT: flow ends after shot 5".into());
            w.write_message(AppExit::Success);
            c.t > 5.0
        }));
    }
}

/// A free camera 2.3 m from the restraint, low enough to pass under the hull's cross plate (1.2 m
/// high, z 0 to 2), which hides the restraint from standing eyes.
fn restraint_cam(w: &mut World) {
    let f = ship_frame_of(w);
    let eye = f.to_world(DVec3::new(-0.9, 0.9, 2.7));
    let target = crate_world_pos(w, inst(w).0);
    let up = planet(w).up(eye);
    w.resource_mut::<crate::view::ViewState>().look = Some((eye, walker_core::look_rot((target - eye).normalize(), up)));
}

fn port_screen(w: &World) -> DVec3 {
    w.resource::<PortWorld>().desk_screen.pos
}

fn relay_screen(w: &World) -> DVec3 {
    w.resource::<RelayWorld>().screen.pos
}

/// Back to looking down into the bay, as the hand-in steps hold the walker.
fn aim_bay(t: &Tour) -> Vec<Step> {
    t.step(|w, _| {
        let c = w.resource::<RelayWorld>().receiver.pos;
        face_towards(w, c);
        with_player(w, |p| p.pitch = -0.6);
        true
    })
}

/// Pilot-seat view shots over the relay with the nav cue on (or hidden), through the look scenario's camera.
fn cockpit_views(t: &Tour, nav_hidden: bool, views: Vec<crate::home_run::look::View>, first_n: usize) -> Vec<Step> {
    if !t.windowed {
        return vec![];
    }
    let mut out: Vec<Step> = vec![Box::new(move |w, _| {
        w.resource_mut::<Gameplay>().nav_hidden = nav_hidden;
        true
    })];
    for (i, v) in views.into_iter().enumerate() {
        out.push(crate::home_run::look::shoot(t.dir.clone(), v, first_n + i, true));
    }
    out.push(Box::new(|w, _| {
        w.resource_mut::<Gameplay>().nav_hidden = false;
        w.resource_mut::<crate::view::ViewState>().look = None;
        with_player(w, |p| p.seated = false);
        true
    }));
    out
}

fn tour_view(id: &str, place: &str, toward: Option<(&str, f64, f64)>, at: [f64; 3], look_at: [f64; 3], hour: Option<f64>) -> crate::home_run::look::View {
    crate::home_run::look::View {
        id: id.into(),
        place: place.into(),
        at,
        look_at,
        toward: toward.map(|(p, d, u)| crate::home_run::look::Toward { place: p.into(), dist_m: d, up_m: u }),
        hud: true,
        hold_s: Some(2.0),
        fov_deg: None,
        time_of_day: hour,
        track: None,
        seat: true,
    }
}

/// What the steps share.
#[derive(Resource, Default)]
struct Hr {
    wallet0: i64,
    job: Option<JobId>,
    ids: Vec<CrateId>,
    instrument: Option<(Entity, CrateId)>,
    bolts: Option<(Entity, CrateId)>,
    cond: f64,
    paid: Vec<i64>,
    stray: Option<Entity>,
    start: DVec3,
}

fn hr(w: &mut World) -> Mut<'_, Hr> {
    w.resource_mut::<Hr>()
}

fn inst(w: &World) -> (Entity, CrateId) {
    w.resource::<Hr>().instrument.expect("instrument")
}

fn bolts(w: &World) -> (Entity, CrateId) {
    w.resource::<Hr>().bolts.expect("bolts")
}

fn job_of(w: &World) -> JobId {
    w.resource::<Hr>().job.expect("job")
}

fn gp(w: &World) -> &Gameplay {
    w.resource::<Gameplay>()
}

fn wallet(w: &World) -> i64 {
    gp(w).progress.wallet()
}

fn trial_cases(w: &mut World) -> Vec<(Entity, CrateId, String)> {
    w.query::<(Entity, &Goods, &TrialCase)>().iter(w).map(|(e, g, _)| (e, g.id, g.commodity.to_string())).collect()
}

fn case_named(w: &mut World, what: &str) -> Option<(Entity, CrateId)> {
    trial_cases(w).into_iter().find(|(_, _, c)| c == what).map(|(e, i, _)| (e, i))
}

fn active_trial(w: &World) -> Option<JobId> {
    gp(w).jobs.active().find(|j| gp(w).is_trial_job(j.id)).map(|j| j.id)
}

fn delivered(w: &World) -> u32 {
    active_trial(w).and_then(|j| gp(w).jobs.get(j)).map_or(0, |j| j.delivered())
}

/// Prints the instrument's condition at a named moment (for the report).
fn cond_trace(w: &mut World, c: &mut Ctx, at: &str) {
    let Some((e, _)) = w.resource::<Hr>().instrument else { return };
    let cond = w.get::<Crate>(e).map_or(f64::NAN, |k| k.condition);
    let line = format!("TRACE instrument condition {cond:.3} {at}");
    println!("{line}");
    c.report.push(line);
}

fn restraint_state(w: &mut World) -> RestraintState {
    w.query::<&ShipRestraint>().iter(w).next().map(|r| r.state).unwrap()
}

/// The ship's rest pose at a site: ground-fitted like the port's start, hull turned so the ramp (+z)
/// points to `toward` when given, else behind the pose's heading.
fn ship_pose(w: &World, place: &str, pose: SitePose, toward: Option<DVec3>) -> (DVec3, DQuat) {
    let pl = w.resource::<PlanetRes>();
    let frame = PlaceFrame::of(pl, place).expect("place");
    let turned = |extra: f64| frame.world_rot(pl, SitePose { at: pose.at, heading_deg: pose.heading_deg + extra });
    let mut rot = turned(180.0);
    if let Some(t) = toward
        && (rot * DVec3::Z).dot(t - frame.world_pos(pl, pose)) < 0.0
    {
        rot = turned(0.0);
    }
    let dir = (frame.world_pos(pl, pose) - pl.centre).normalize();
    let ground = [DVec3::ZERO, DVec3::new(2., 0., 4.), DVec3::new(-2., 0., 4.), DVec3::new(2., 0., -4.), DVec3::new(-2., 0., -4.)].into_iter().map(|c| pl.surface((dir * pl.radius + rot * c).normalize())).fold(f64::MIN, f64::max);
    (pl.centre + dir * (ground + 0.05), rot)
}

fn to_relay(w: &mut World) {
    let rw = w.resource::<RelayWorld>().clone();
    let i = rw.anchors.landings.iter().position(|l| l.id == "clearing").expect("clearing pad");
    let (pos, rot) = ship_pose(w, RELAY_PLACE, rw.anchors.landings[i].pose, Some(rw.receiver_use.pos));
    teleport_ship(w, pos, rot);
}

fn to_port(w: &mut World) {
    let a = w.resource::<PortWorld>().anchors.clone();
    let (pos, rot) = ship_pose(w, PORT_PLACE, a.ship_park, None);
    teleport_ship(w, pos, rot);
}

/// Feet stand in the cabin at ship-local `at`, on foot otherwise unchanged (test placement).
fn aboard(w: &mut World, at: DVec3) {
    super::cargo::walker_in_cabin(w, at);
}

/// A point of the relay's place frame on the ground (east, north).
fn relay_pt(w: &World, east: f64, north: f64) -> DVec3 {
    let pl = w.resource::<PlanetRes>();
    PlaceFrame::of(pl, RELAY_PLACE).expect("relay").world_point(pl, DVec3::new(east, north, 0.0))
}

fn stand_at(w: &mut World, p: DVec3) {
    place_walker(w, p);
}

/// Steer to a world point with W held until within `radius` (horizontal); looks a little down so a
/// carried case rides low. Polls; gives up after `limit` s.
fn walk_to(name: &'static str, target: impl Fn(&mut World) -> DVec3 + Send + Sync + 'static, radius: f64, limit: f64) -> Step {
    Box::new(move |w, c| {
        let t = target(w);
        let p = player_world(w);
        let up = planet(w).up(p);
        let d = (t - p) - up * (t - p).dot(up);
        if d.length() < radius || c.t > limit {
            keys(w, &[KeyCode::KeyW], false);
            let f = ship_frame_of(w);
            let me = f.to_local(p);
            let hc = held(w).map(|e| f.to_local(crate_world_pos(w, e)));
            check(c, d.length() < radius, format!("{name}: arrived ({:.1} m off, {:.1} s) [walker in ship frame {me:.1?}, held case {hc:.1?}, ship in {}]", d.length(), c.t, with_player(w, |p| p.ship.is_some())));
            return true;
        }
        let had = c.v.get("had_hold").copied().unwrap_or(0.0) > 0.0;
        if let Some(e) = held(w) {
            c.p.insert("hc", crate_world_pos(w, e));
            c.v.insert("had_hold", 1.0);
        } else if had {
            c.v.insert("had_hold", 0.0);
            let f = ship_frame_of(w);
            let pl = planet(w);
            let hc = c.p["hc"];
            println!("TRACE {name}: hold lost at t {:.1}, walker in ship frame {:.1?}, case {:.1?} ({:.2} m over ground, {:.1} m from the walker, {:.2} m below the walker's feet), breaks {}", c.t, f.to_local(p), f.to_local(hc), pl.above_ground(hc), hc.distance(p), (p - hc).dot(up), w.resource::<crate::grab::Grab>().breaks);
        }
        face_towards(w, t);
        // Outside, carry high so the case clears the ground's rises; in the cabin low.
        with_player(w, |p| p.pitch = if p.ship.is_some() { -0.3 } else { 0.1 });
        keys(w, &[KeyCode::KeyW], true);
        false
    })
}

/// Walker 1.2 m from a case (test placement), looks at it, F, polls for the hold.
fn grab(name: &'static str, which: &'static str) -> Vec<Step> {
    vec![
        Box::new(move |w, _| {
            let (e, _) = case_named(w, which).expect("case");
            let at = crate_world_pos(w, e);
            let up = planet(w).up(at);
            let side = up.any_orthonormal_vector();
            stand_at(w, at + side * 1.2);
            true
        }),
        wait(0.8),
        Box::new(move |w, _| {
            let (e, _) = case_named(w, which).expect("case");
            let at = crate_world_pos(w, e);
            look_at(w, at);
            true
        }),
        wait(0.2),
        Box::new(|w, _| {
            tap(w, KeyCode::KeyF);
            true
        }),
        Box::new(move |w, c| {
            let (e, _) = case_named(w, which).expect("case");
            if held(w) == Some(e) {
                return true;
            }
            if c.t > 3.0 {
                let p = prompt(w);
                check(c, false, format!("{name}: could not pick it up (prompt \"{p}\")"));
                return true;
            }
            false
        }),
    ]
}

/// A trial case, carried from where it stands into the cabin, to just inside the ramp.
fn carry_aboard(name: &'static str, x: f64, ramp_shot: Option<(&Tour, &'static str)>) -> Vec<Step> {
    let mut v = vec![walk_to("carry to the ramp", |w| ship_frame_of(w).to_world(DVec3::new(0.0, 0.0, 12.0)), 1.5, 25.0)];
    if let Some((t, tag)) = ramp_shot {
        // Aim up the ramp with the case in hand, where the walker stands.
        v.extend(t.step(|w, _| {
            let f = ship_frame_of(w);
            look_at(w, f.to_world(DVec3::new(0.0, 0.0, 6.0)));
            // The carried case rides low: only a look down brings it into the frame.
            with_player(w, |p| p.pitch = -0.55);
            true
        }));
        v.extend(t.snap(tag, 0.6));
    }
    v.push(walk_to(name, move |w| ship_frame_of(w).to_world(DVec3::new(x, 0.3, 0.8)), 0.4, 15.0));
    v.push(wait(0.4));
    v
}

fn accept_at_desk(t: &Tour) -> Vec<Step> {
    let mut v: Vec<Step> = vec![
        Box::new(|w, c| {
            let d = w.resource::<PortWorld>().desk_world;
            stand_at(w, d);
            hr(w).wallet0 = wallet(w);
            c.v.insert("w_start", wallet(w) as f64);
            c.t > 0.0
        }),
        wait(0.8),
    ];
    v.extend(t.aim(port_screen));
    v.extend(t.snap("02_offer_day", 6.0));
    v.extend(t.hour(18.0));
    v.extend(t.snap("02_offer_dusk", 2.0));
    v.extend(t.hour(12.0));
    v.extend::<Vec<Step>>(vec![
        Box::new(|w, c| {
            let p = prompt(w);
            check(c, p.contains("Accept") && p.contains("RIDGE RELAY"), format!("desk: the prompt offers the job: \"{p}\""));
            let d = w.resource::<Flow>().dispatch().cloned();
            check(c, matches!(d, Some(DispatchView::Offer { .. })), "desk: the screen shows the offer".into());
            tap(w, KeyCode::KeyF);
            true
        }),
        Box::new(|w, c| {
            if active_trial(w).is_some() && trial_cases(w).len() == 2 {
                return true;
            }
            c.t > 3.0
        }),
        wait(0.2),
        Box::new(|w, c| {
            let job = active_trial(w);
            check(c, job.is_some(), "accept: F at the desk accepted the job".into());
            let cases = trial_cases(w);
            let mut ids: Vec<CrateId> = cases.iter().map(|(_, i, _)| *i).collect();
            ids.sort();
            ids.dedup();
            check(c, cases.len() == 2 && ids.len() == 2, format!("accept: two cases with distinct crate ids {ids:?}"));
            let pw = w.resource::<PortWorld>().pickups_world;
            let near = |w: &mut World, what: &str, p: DVec3| case_named(w, what).is_some_and(|(e, _)| crate_world_pos(w, e).distance(p) < 1.5);
            let (ni, nb) = (near(w, "instrument", pw[0]), near(w, "bolts", pw[1]));
            check(c, ni && nb, "accept: the instrument stands at pickup 1, the bolts at pickup 2".into());
            let m = job.and_then(|j| gp(w).jobs.manifest(&gp(w).jobs_content, j));
            let on_manifest = m.as_ref().is_some_and(|m| m.rows.len() == 2 && m.rows.iter().all(|r| ids.contains(&r.crate_id)));
            check(c, on_manifest, "accept: both cases are on the job's manifest".into());
            let d = w.resource::<Flow>().dispatch().cloned();
            check(c, matches!(d, Some(DispatchView::Active { .. })), "accept: the screen shows the running job".into());
            let (i, b) = (case_named(w, "instrument"), case_named(w, "bolts"));
            let mut h = hr(w);
            h.job = job;
            h.ids = ids;
            h.instrument = i;
            h.bolts = b;
            true
        }),
    ]);
    v.extend(t.aim(port_screen));
    v.extend(t.snap("03_dispatch_active", 6.0));
    // Review shot: the two cases at their pickups, from a free camera 6 m to the desk's side and 12 m up
    // (the yard has sheds on every side at walking height).
    v.extend(t.step(|w, _| {
        let pw = w.resource::<PortWorld>().clone();
        let [a, b] = pw.pickups_world;
        let mid = (a + b) * 0.5;
        let up = planet(w).up(mid);
        let side = up.cross(b - a).normalize();
        let side = if side.dot(pw.desk_world - mid) < 0.0 { -side } else { side };
        let eye = mid + side * 6.0 + up * 12.0;
        let rot = walker_core::look_rot(((mid + up * 0.3) - eye).normalize(), planet(w).up(eye));
        w.resource_mut::<crate::view::ViewState>().look = Some((eye, rot));
        true
    }));
    v.extend(t.snap("03b_cases_at_pickups", 2.5));
    v.extend(t.step(|w, _| {
        w.resource_mut::<crate::view::ViewState>().look = None;
        true
    }));
    v
}

/// The wallet and receipt after a finished job: wallet delta equals the receipt's total.
fn check_paid(w: &mut World, c: &mut Ctx, name: &str, expect: Option<i64>) {
    let (job, w0) = {
        let h = w.resource::<Hr>();
        (h.job.expect("job"), h.wallet0)
    };
    let r = gp(w).jobs.receipt(job).cloned();
    let now = wallet(w);
    let state = gp(w).jobs.get(job).map(|j| j.state);
    check(c, state == Some(JobState::Completed), format!("{name}: the job is completed ({state:?})"));
    let total = r.as_ref().map_or(-1, |r| r.total);
    check(c, r.is_some() && now - w0 == total, format!("{name}: wallet {w0} -> {now} (delta {}) equals the receipt total {total}", now - w0));
    if let Some(e) = expect {
        check(c, total == e, format!("{name}: total {total} == 800 + round(200 x condition) = {e}"));
    }
    if let Some(r) = &r {
        let line = format!("TRACE {name}: base {} bonus {} total {} fragile condition {:.3}, delivered {}/{}", r.base, r.bonus, r.total, r.fragile_condition, r.delivered, r.asked);
        println!("{line}");
        c.report.push(line);
    }
    hr(w).paid.push(total);
}

/// One case from the cabin floor to the bay: walk, look at the bay, set it down, wait until it rests there.
fn hand_in(which: &'static str, wait_for_bay: usize, dusk_shot: Option<(&Tour, &'static str, &'static str)>) -> Vec<Step> {
    let mut v: Vec<Step> = vec![
        walk_to("along the wall", |w| relay_pt(w, -4.0, -1.6), 1.2, 20.0),
        walk_to("carry down to the receiver", |w| w.resource::<RelayWorld>().receiver_use.pos, 0.7, 40.0),
        Box::new(|w, _| {
            keys(w, &[KeyCode::KeyW], false);
            let c = w.resource::<RelayWorld>().receiver.pos;
            face_towards(w, c);
            // Looking down at the bay lowers the case in the hands.
            with_player(w, |p| p.pitch = -0.6);
            true
        }),
        wait(0.6),
    ];
    if let Some((t, tag, yard_tag)) = dusk_shot {
        v.extend(t.hour(18.0));
        // Eyes up a little so the dusk sky shows beside the intake's light.
        v.extend(t.step(|w, _| {
            with_player(w, |p| p.pitch = -0.2);
            true
        }));
        v.extend(t.snap(tag, 1.5));
        // The same dusk from the hand-in spot, out over the plateau toward the clearing pad.
        v.extend(t.step(|w, _| {
            let p = relay_pt(w, -30.0, -6.0);
            face_towards(w, p);
            with_player(w, |p| p.pitch = 0.08);
            true
        }));
        v.extend(t.snap(yard_tag, 1.5));
        v.extend(t.step(|w, _| {
            let c = w.resource::<RelayWorld>().receiver.pos;
            face_towards(w, c);
            with_player(w, |p| p.pitch = -0.6);
            true
        }));
        v.extend(t.hour(12.0));
    }
    v.extend::<Vec<Step>>(vec![
        Box::new(|w, _| {
            tap(w, KeyCode::KeyF);
            true
        }),
        Box::new(move |w, c| {
            let ok = w.resource::<Flow>().bay.valid >= wait_for_bay;
            if !ok && c.t < 6.0 {
                return false;
            }
            let dbg = case_named(w, which).map(|(e, _)| {
                let rw = w.resource::<RelayWorld>().clone();
                let k = crate_of(w, e).unwrap();
                let l = rw.receiver.rot.inverse() * (k.body.pos - rw.receiver.pos);
                format!("local {:.2} {:.2} {:.2}, ship {}, asleep {}, grounded {}, cond {:.2}, held {}", l.x, l.y, l.z, k.ship.is_some(), k.body.asleep, k.body.grounded, k.condition, held(w) == Some(e))
            });
            check(c, ok, format!("receiver: the {which} case rests in the bay ({} valid) {dbg:?}", w.resource::<Flow>().bay.valid));
            true
        }),
        wait(0.5),
    ]);
    v
}

pub fn home_run_steps(s: &mut Vec<Step>, out_dir: &std::path::Path, windowed: bool) {
    let t = Tour { dir: out_dir.to_path_buf(), windowed };
    s.push(Box::new(|w, _| {
        w.init_resource::<Hr>();
        w.init_resource::<crate::restraint::FragileLog>();
        true
    }));
    s.push(wait(1.0));
    s.extend(t.hour(12.0));

    // (1) accept at the desk.
    s.push(Box::new(|w, c| {
        begin(w, c, "home_run (1): accept at the desk");
        true
    }));
    s.extend(accept_at_desk(&t));
    // The desk says the job is running.
    s.push(Box::new(|w, c| {
        let p = prompt(w);
        check(c, p.to_lowercase().contains("job running"), format!("desk: with the job running the prompt says so: \"{p}\""));
        let note = w.resource::<crate::interact::Interaction>().view.note.clone();
        check(c, note.contains("0/2 received"), format!("desk: the note counts the cases: \"{note}\""));
        end(w, c, "done".into());
        begin(w, c, "home_run (2): carry the cases aboard");
        true
    }));

    // (2) instrument: pick up, carry up the ramp, secure at the restraint.
    s.extend(grab("instrument", "instrument"));
    // Review shot: the case in the hands, standing still, looking a little down.
    s.extend(t.step(|w, _| {
        with_player(w, |p| p.pitch = -0.4);
        true
    }));
    s.extend(t.snap("04b_held_in_hands", 1.0));
    s.push(Box::new(|w, c| {
        let (_, id) = inst(w);
        let job = job_of(w);
        let mark = gp(w).jobs.get(job).and_then(|j| j.legs.iter().find_map(|l| l.crates.get(&id).copied()));
        cond_trace(w, c, "after the first grab");
        check(c, mark == Some(CrateMark::Carried), format!("pickup: the first grab marks the instrument as picked up ({mark:?})"));
        let d = w.resource::<Flow>().dispatch().cloned();
        let carried = matches!(&d, Some(DispatchView::Active { rows, .. }) if rows.iter().any(|r| r.state == CaseState::Carried));
        check(c, carried, "screen: the held case reads as Carried, not received".into());
        true
    }));
    s.extend(carry_aboard("carry the instrument into the cabin", -0.7, Some((&t, "04_ramp_case_in_hand"))));
    s.push(Box::new(|w, c| {
        let (e, _) = inst(w);
        let p = prompt(w);
        check(c, held(w) == Some(e) && p.contains("secure"), format!("restraint: held next to the free restraint F offers to secure: \"{p}\""));
        tap(w, KeyCode::KeyF);
        true
    }));
    s.push(Box::new(|w, c| restraint_state(w) != RestraintState::Empty || c.t > 3.0));
    s.push(wait(0.4));
    s.push(Box::new(|w, c| {
        let (e, _) = inst(w);
        cond_trace(w, c, "after securing");
        for sm in &w.resource::<crate::restraint::FragileLog>().samples {
            println!("TRACE fragile sample t {:.2}: impact {:.2} m/s, loss {:.2}", sm.t, sm.speed, sm.loss);
        }
        check(c, restraint_state(w) == RestraintState::Secured(e.to_bits()) && w.get::<Secured>(e).is_some(), "restraint: the instrument is secured".into());
        let d = w.resource::<Flow>().dispatch().cloned();
        let sec = matches!(&d, Some(DispatchView::Active { rows, .. }) if rows.iter().any(|r| r.state == CaseState::Secured));
        check(c, sec, "screen: the clamped case reads as Secured, not received".into());
        true
    }));
    // Review shot: from the ramp end of the cabin, the clamped case with its latch.
    s.extend(t.step(|w, _| {
        // The walker stands out of the way and faces the hatch, so the prompt has nothing to say;
        // the camera is a free one low at the cabin entrance (see `restraint_cam`).
        aboard(w, DVec3::new(0.9, 0.32, 2.0));
        let f = ship_frame_of(w);
        look_at(w, f.to_world(DVec3::new(0.9, 1.0, 8.0)));
        restraint_cam(w);
        true
    }));
    s.extend(t.snap("05_restrained_from_ramp", 1.0));
    s.extend(t.step(|w, _| {
        w.resource_mut::<crate::view::ViewState>().look = None;
        true
    }));
    cut_here(&t, s);
    // Bolts: carried aboard and set down on the floor.
    s.extend(grab("bolts", "bolts"));
    s.extend(carry_aboard("carry the bolts into the cabin", 0.8, None));
    s.push(Box::new(|w, _| {
        with_player(w, |p| p.pitch = -0.5);
        true
    }));
    s.push(wait(0.4));
    // Review shot: the second case held at the occupied restraint, then the aim goes back.
    s.extend(t.step(|w, c| {
        let (fwd, pitch) = with_player(w, |p| (p.w.forward, p.pitch));
        c.p.insert("fwd6", fwd);
        c.v.insert("pitch6", pitch);
        let p = crate_world_pos(w, inst(w).0);
        look_at(w, p);
        restraint_cam(w);
        true
    }));
    s.extend(t.snap("06_restraint_blocked", 0.8));
    s.extend(t.step(|w, c| {
        w.resource_mut::<crate::view::ViewState>().look = None;
        let (fwd, pitch) = (c.p["fwd6"], c.v["pitch6"]);
        with_player(w, |p| {
            p.w.forward = fwd;
            p.pitch = pitch;
        });
        true
    }));
    s.push(Box::new(|w, c| {
        let (e, _) = bolts(w);
        check(c, held(w) == Some(e), "bolts: carried into the cabin".into());
        tap(w, KeyCode::KeyF);
        true
    }));
    s.push(Box::new(|w, c| {
        let (e, _) = bolts(w);
        (held(w).is_none() && crate_of(w, e).is_some_and(|k| k.ship.is_some() && (k.body.asleep || k.locked))) || c.t > 4.0
    }));
    s.push(wait(0.8));
    s.push(Box::new(|w, c| {
        let (e, _) = bolts(w);
        let ok = crate_of(w, e).is_some_and(|k| k.ship.is_some());
        check(c, ok && held(w).is_none(), "bolts: set down inside the cabin".into());
        let (i, _) = inst(w);
        check(c, crate_of(w, i).is_some_and(|k| k.ship.is_some() && k.locked) && w.get::<Secured>(i).is_some(), "restraint: the instrument stays secured".into());
        // Neither case counts as delivered while aboard.
        check(c, delivered(w) == 0, "aboard: nothing counts as delivered yet".into());
        end(w, c, "done".into());
        begin(w, c, "home_run (3): TRAVEL SHORTCUT, the parked ship is set down at the relay clearing");
        to_relay(w);
        true
    }));
    s.push(settle());
    s.push(wait(2.0));
    s.push(Box::new(|w, c| {
        let rw = w.resource::<RelayWorld>().clone();
        let f = ship_frame_of(w);
        let ramp = f.to_world(DVec3::new(0.0, 0.0, 8.0));
        let toward = (rw.receiver_use.pos - f.origin).normalize();
        cond_trace(w, c, "after the ship was set down at the relay");
        check(c, (ramp - f.origin).normalize().dot(toward) > 0.5, "relay: the ramp faces the receiver".into());
        let pl = planet(w);
        let prof: Vec<String> = [0.0, 4.0, 7.0, 9.0, 11.0, 14.0].iter().map(|z| format!("z{z}: {:.2}", pl.above_ground(f.to_world(DVec3::new(0.0, 0.0, *z))))).collect();
        println!("TRACE relay ship-frame height over ground along the ramp line: {}", prof.join(", "));
        let ok = hr(w).instrument.is_some_and(|(e, _)| crate_of(w, e).is_some_and(|k| k.ship.is_some()));
        check(c, ok, "relay: the cases came along in the cabin".into());
        end(w, c, "done".into());
        begin(w, c, "home_run (4): release, carry down, hand in");
        // Next to the restraint, looking at the secured case.
        aboard(w, DVec3::new(-0.5, 0.32, 0.5));
        let p = crate_world_pos(w, inst(w).0);
        look_at(w, p);
        true
    }));
    s.push(wait(0.4));
    s.push(Box::new(|w, c| {
        let p = prompt(w);
        check(c, p.contains("release"), format!("restraint: F offers the release: \"{p}\""));
        tap(w, KeyCode::KeyF);
        true
    }));
    s.push(Box::new(|w, c| restraint_state(w) == RestraintState::Empty || c.t > 3.0));
    s.push(wait(0.6));
    s.push(Box::new(|w, c| {
        let (e, _) = inst(w);
        cond_trace(w, c, "after the release");
        check(c, restraint_state(w) == RestraintState::Empty && w.get::<Secured>(e).is_none(), "restraint: released".into());
        let p = crate_world_pos(w, e);
        look_at(w, p);
        true
    }));
    s.push(wait(0.3));
    s.push(Box::new(|w, _| {
        tap(w, KeyCode::KeyF);
        true
    }));
    s.push(Box::new(|w, c| {
        let (e, _) = inst(w);
        held(w) == Some(e) || c.t > 3.0
    }));
    s.push(Box::new(|w, c| {
        let (e, _) = inst(w);
        check(c, held(w) == Some(e), "carry: the released instrument is in the hands again".into());
        // Down the ramp: straight out along the ship's centre line.
        let f = ship_frame_of(w);
        look_at(w, f.to_world(DVec3::new(0.0, 0.5, 14.0)));
        true
    }));
    s.push(walk_to("down the ramp", |w| ship_frame_of(w).to_world(DVec3::new(0.0, 0.0, 8.6)), 1.0, 15.0));
    s.extend(hand_in("instrument", 1, None));
    // F at the receiver with the one case.
    s.push(Box::new(|w, c| {
        let p = prompt(w);
        let (e, _) = inst(w);
        let cond = crate_of(w, e).map_or(f64::NAN, |k| k.condition);
        hr(w).cond = cond;
        check(c, p.contains("hand in") && delivered(w) == 0, format!("receiver: not counted before F, the prompt offers the hand-in: \"{p}\" (condition {cond:.3})"));
        tap(w, KeyCode::KeyF);
        true
    }));
    s.push(Box::new(|w, c| delivered(w) == 1 || c.t > 3.0));
    s.push(wait(0.4));
    s.extend(t.aim(relay_screen));
    s.extend(t.snap("11_receiver_partial", 6.0));
    s.extend(aim_bay(&t));
    s.push(Box::new(|w, c| {
        let (e, _) = inst(w);
        check(c, delivered(w) == 1 && active_trial(w).is_some(), format!("receiver: one case in, the job stays active ({}/2)", delivered(w)));
        check(c, w.get_entity(e).is_err(), "receiver: the counted case is consumed".into());
        check(c, wallet(w) == hr(w).wallet0, "receiver: nothing is paid before the job completes".into());
        let r = w.resource::<Flow>().receiver().cloned();
        check(c, matches!(&r, Some(ReceiverView::Preview { received_count: 1, needed: 2, .. })), format!("receiver: the screen counts 1 / 2 ({r:?})"));
        // (6) A stray crate in the bay: refused with a reason, still there.
        let rw = w.resource::<RelayWorld>().clone();
        let table = w.resource::<Crates>().0.clone();
        let up = planet(w).up(rw.receiver.pos);
        let pos = rw.receiver.pos - up * 0.45;
        let stray = w.spawn(crate_bundle(&table, "small", None, pos, DVec3::X)).id();
        hr(w).stray = Some(stray);
        true
    }));
    s.push(Box::new(|w, c| {
        let ok = w.resource::<Flow>().bay.rejected >= 1;
        ok || c.t > 6.0
    }));
    s.push(wait(0.3));
    s.extend(t.aim(relay_screen));
    s.extend(t.snap("10_receiver_rejected", 6.0));
    s.extend(aim_bay(&t));
    s.push(Box::new(|w, c| {
        let w0 = wallet(w);
        c.v.insert("w0", w0 as f64);
        let r = w.resource::<Flow>().receiver().cloned();
        let shown = matches!(&r, Some(ReceiverView::Preview { rejected, .. }) if rejected.iter().any(|(_, why)| *why == RejectReason::WrongJob));
        check(c, shown, "stray crate: the receiver screen shows it as WRONG JOB before any F".into());
        tap(w, KeyCode::KeyF);
        true
    }));
    s.push(wait(0.6));
    s.push(Box::new(|w, c| {
        let stray = hr(w).stray.unwrap();
        check(c, w.get_entity(stray).is_ok(), "stray crate: still there after F".into());
        check(c, delivered(w) == 1 && wallet(w) as f64 == c.v["w0"], "stray crate: nothing counted, no payout".into());
        w.despawn(stray);
        end(w, c, "done".into());
        // The bolts: from the cabin floor, down the ramp, into the bay.
        begin(w, c, "home_run (4b): the bolts");
        let f = ship_frame_of(w);
        let (e, _) = bolts(w);
        let _ = f;
        let at = crate_world_pos(w, e);
        let side = planet(w).up(at).any_orthonormal_vector();
        let _ = side;
        hr(w).start = at;
        // Back to the cabin to fetch it (placement), then the real pick-up and walk.
        aboard(w, DVec3::new(0.8, 0.32, 1.7));
        let p = crate_world_pos(w, e);
        look_at(w, p);
        true
    }));
    s.push(wait(0.4));
    s.push(Box::new(|w, _| {
        tap(w, KeyCode::KeyF);
        true
    }));
    s.push(Box::new(|w, c| {
        let (e, _) = bolts(w);
        held(w) == Some(e) || c.t > 3.0
    }));
    s.push(Box::new(|w, c| {
        let (e, _) = bolts(w);
        check(c, held(w) == Some(e), "carry: the bolts are in the hands".into());
        let f = ship_frame_of(w);
        look_at(w, f.to_world(DVec3::new(0.0, 0.5, 14.0)));
        true
    }));
    s.push(walk_to("down the ramp", |w| ship_frame_of(w).to_world(DVec3::new(0.0, 0.0, 8.6)), 1.0, 15.0));
    s.extend(hand_in("bolts", 1, Some((&t, "09_intake_dusk", "09b_relay_yard_dusk"))));
    s.push(Box::new(|w, c| {
        let (e, _) = inst(w);
        let _ = e;
        let (b, _) = bolts(w);
        let cond = hr(w).cond;
        check(c, crate_of(w, b).is_some() && w.resource::<Flow>().bay.valid == 1, "receiver: the bolts rest in the bay".into());
        let _ = cond;
        tap(w, KeyCode::KeyF);
        true
    }));
    s.push(Box::new(|w, c| gp(w).jobs.receipt(job_of(w)).is_some() || c.t > 4.0));
    s.push(wait(0.6));
    s.extend(t.aim(relay_screen));
    s.extend(t.snap("12_receiver_paid", 6.0));
    s.extend(aim_bay(&t));
    s.push(Box::new(|w, c| {
        let cond = hr(w).cond;
        // A careful pilot delivers both intact: carry, secure, flight, release, carry, hand in.
        check(c, cond >= 0.99, format!("run 1: the instrument arrives intact (condition {cond:.3})"));
        let fragile_hits: Vec<_> = w.resource::<crate::restraint::FragileLog>().samples.iter().filter(|s| s.loss > 0.0).map(|s| (s.t, s.speed, s.loss)).collect();
        check(c, fragile_hits.is_empty(), format!("run 1: no impact cost the instrument anything {fragile_hits:?}"));
        let expect = 1000;
        check_paid(w, c, "run 1", Some(expect));
        let r = w.resource::<Flow>().receiver().cloned();
        check(c, matches!(&r, Some(ReceiverView::Receipt(rv)) if rv.total == expect && rv.credited_balance == wallet(w) && rv.return_to == "DRIP ROCK"), format!("receipt: the receiver screen shows total, credited balance and DRIP ROCK ({r:?})"));
        let d = w.resource::<Flow>().dispatch().cloned();
        check(c, matches!(&d, Some(DispatchView::Paid { .. })), "receipt: the dispatch screen shows PAID".into());
        c.v.insert("w1", wallet(w) as f64);
        // (5) replay: F again at the receiver.
        tap(w, KeyCode::KeyF);
        true
    }));
    s.push(wait(1.0));
    s.push(Box::new(|w, c| {
        check(c, wallet(w) as f64 == c.v["w1"], format!("replay: F again changes nothing (wallet {})", wallet(w)));
        let n = gp(w).jobs.get(job_of(w)).map(|j| j.delivered());
        check(c, n == Some(2), "replay: the job still counts 2 delivered".into());
        end(w, c, "done".into());
        begin(w, c, "home_run (8): next job at the desk");
        true
    }));
    // Review shots: the port from 400 m out, coming home with the job paid (cue points home).
    s.extend(cockpit_views(&t, false, vec![
        tour_view("port_return", "drip_rock", Some(("ridge_relay", 400.0, 120.0)), [0.0; 3], [20.0, 0.0, 2.0], None),
        tour_view("port_return_dusk", "drip_rock", Some(("ridge_relay", 400.0, 120.0)), [0.0; 3], [20.0, 0.0, 2.0], Some(18.0)),
    ], 1));
    s.push(Box::new(|w, _| {
        // The ship goes home (TRAVEL SHORTCUT), the crew to the desk.
        to_port(w);
        true
    }));
    s.push(settle());
    s.push(Box::new(|w, _| {
        let d = w.resource::<PortWorld>().desk_world;
        stand_at(w, d);
        true
    }));
    s.push(wait(1.0));
    s.extend(t.hour(12.0));
    s.extend(t.aim(port_screen));
    s.extend(t.snap("12b_dispatch_paid", 6.0));
    s.push(Box::new(|w, c| {
        let p = prompt(w);
        check(c, p.contains("Next job"), format!("desk: after the payout F reads NEXT: \"{p}\""));
        tap(w, KeyCode::KeyF);
        true
    }));
    s.push(wait(0.6));
    s.push(Box::new(|w, c| {
        let d = w.resource::<Flow>().dispatch().cloned();
        check(c, matches!(&d, Some(DispatchView::Offer { .. })), "desk: NEXT shows a new offer".into());
        let old = hr(w).ids.clone();
        c.v.insert("old_max", old.iter().map(|i| i.0).max().unwrap() as f64);
        tap(w, KeyCode::KeyF);
        true
    }));
    s.push(Box::new(|w, c| trial_cases(w).len() == 2 || c.t > 3.0));
    s.push(wait(0.3));
    s.push(Box::new(|w, c| {
        let cases = trial_cases(w);
        let fresh = cases.len() == 2 && cases.iter().all(|(_, i, _)| i.0 as f64 > c.v["old_max"]);
        check(c, fresh, format!("accept again: two cases with new crate ids {:?}", cases.iter().map(|(_, i, _)| i.0).collect::<Vec<_>>()));
        let job = active_trial(w);
        check(c, job.is_some() && job != hr(w).job, "accept again: a new job".into());
        let (i, b) = (case_named(w, "instrument"), case_named(w, "bolts"));
        let w0 = wallet(w);
        let mut h = hr(w);
        h.job = job;
        h.instrument = i;
        h.bolts = b;
        h.wallet0 = w0;
        h.ids = h.ids.clone();
        end(w, c, "done".into());
        begin(w, c, "home_run (7, 8): cases aboard or left, a far trip, abandon");
        true
    }));
    // Review shots from the cockpit toward the relay with the job running: both pads, then the clearing
    // with the nav cue hidden (landmarks only).
    s.extend(cockpit_views(&t, false, vec![
        tour_view("relay_approach_both_pads", "ridge_relay", Some(("drip_rock", 250.0, 110.0)), [0.0; 3], [27.0, 0.0, 0.0], None),
        tour_view("relay_pads_overview", "ridge_relay", None, [-15.0, -70.0, 40.0], [27.0, 0.0, 0.0], None),
    ], 20));
    s.extend(cockpit_views(&t, true, vec![
        tour_view("relay_clearing_nav_hidden", "ridge_relay", Some(("drip_rock", 60.0, 25.0)), [0.0; 3], [-20.0, 0.0, 2.0], None),
    ], 30));
    // Instrument secured in the restraint, bolts left outside at the pickup.
    s.extend(grab("instrument", "instrument"));
    s.extend(carry_aboard("carry the instrument into the cabin (second job)", -0.7, None));
    s.push(Box::new(|w, _| {
        tap(w, KeyCode::KeyF);
        true
    }));
    s.push(Box::new(|w, c| restraint_state(w) != RestraintState::Empty || c.t > 3.0));
    s.push(wait(0.4));
    s.push(Box::new(|w, c| {
        let (e, id) = bolts(w);
        let at = crate_world_pos(w, e);
        hr(w).start = at;
        c.v.insert("bolts_id", id.0 as f64);
        let (i, _) = inst(w);
        check(c, restraint_state(w) == RestraintState::Secured(i.to_bits()), "second job: the instrument is secured, the bolts wait outside".into());
        // Far away: the ship goes to the relay for a while (TRAVEL SHORTCUT) and the crew with it.
        to_relay(w);
        true
    }));
    s.push(settle());
    s.push(wait(4.0));
    s.push(Box::new(|w, c| {
        let (e, _) = bolts(w);
        let far = crate_world_pos(w, e).distance(player_world(w));
        check(c, far > 1000.0, format!("far trip: the bolts case is {far:.0} m away"));
        to_port(w);
        true
    }));
    s.push(settle());
    s.push(wait(3.0));
    s.push(Box::new(|w, c| {
        let (e, id) = bolts(w);
        let same = w.get_entity(e).is_ok() && w.get::<Goods>(e).is_some_and(|g| g.id == id) && w.get::<TrialCase>(e).is_some();
        check(c, same && id.0 as f64 == c.v["bolts_id"], format!("far trip: the case left outside is still the same entity and crate id {}", id.0));
        let moved = crate_world_pos(w, e).distance(hr(w).start);
        check(c, moved < 3.0 && crate_of(w, e).is_some_and(|k| k.body.pos.is_finite() && k.condition.is_finite()), format!("far trip: it lies where it was ({moved:.2} m), finite"));
        check(c, active_trial(w).is_some() && delivered(w) == 0, "far trip: the job is still active, nothing lost".into());
        // Abandon: Y, then Y again.
        tap(w, KeyCode::KeyY);
        true
    }));
    s.push(wait(0.5));
    s.push(Box::new(|w, _| {
        tap(w, KeyCode::KeyY);
        true
    }));
    s.push(wait(0.8));
    s.push(Box::new(|w, c| {
        check(c, trial_cases(w).is_empty(), "abandon: the job's cases are gone".into());
        check(c, restraint_state(w) == RestraintState::Empty, "abandon: the restraint is free".into());
        check(c, active_trial(w).is_none(), "abandon: no trial job is active".into());
        let d = w.resource::<Flow>().dispatch().cloned();
        check(c, matches!(&d, Some(DispatchView::Offer { .. })), "abandon: the offer is back on the desk".into());
        let h = hr(w);
        let (i, _) = h.instrument.unwrap();
        drop(h);
        check(c, w.get_entity(i).is_err(), "abandon: the secured case is despawned".into());
        let w1 = c.v["w1"] as i64;
        check(c, wallet(w) == w1, format!("abandon: the wallet is unchanged ({})", wallet(w)));
        end(w, c, "done".into());
        begin(w, c, "home_run (9): second payout, cases moved into the bay (SHORTCUT)");
        let d = w.resource::<PortWorld>().desk_world;
        stand_at(w, d);
        true
    }));
    s.push(wait(1.0));
    s.push(Box::new(|w, c| {
        tap(w, KeyCode::KeyF);
        let _ = c;
        true
    }));
    s.push(Box::new(|w, c| trial_cases(w).len() == 2 || c.t > 3.0));
    s.push(wait(0.3));
    s.push(Box::new(|w, c| {
        let job = active_trial(w);
        check(c, job.is_some() && trial_cases(w).len() == 2, "run 3: accepted again, two cases".into());
        let (i, b) = (case_named(w, "instrument"), case_named(w, "bolts"));
        let w0 = wallet(w);
        let mut h = hr(w);
        h.job = job;
        h.instrument = i;
        h.bolts = b;
        h.wallet0 = w0;
        true
    }));
    // Each case is grabbed once with the real controls (the pickup), set down at once.
    for which in ["instrument", "bolts"] {
        s.extend(grab(which, which));
        s.push(Box::new(|w, _| {
            tap(w, KeyCode::KeyF);
            true
        }));
        s.push(wait(0.8));
    }
    s.push(Box::new(|w, c| {
        let (i, _) = inst(w);
        let cond = crate_of(w, i).map_or(f64::NAN, |k| k.condition);
        hr(w).cond = cond;
        to_relay(w);
        // SHORTCUT: both cases are put into the bay by position, at rest; the hand-in is F.
        let rw = w.resource::<RelayWorld>().clone();
        let up = planet(w).up(rw.receiver.pos);
        let right = rw.receiver.rot * DVec3::X;
        for (k, which) in ["instrument", "bolts"].into_iter().enumerate() {
            let (e, _) = case_named(w, which).unwrap();
            let pos = rw.receiver.pos - up * 0.5 + right * (k as f64 * 0.7 - 0.35);
            let mut cr = w.get_mut::<Crate>(e).unwrap();
            cr.ship = None;
            cr.body.pos = pos;
            cr.body.vel = DVec3::ZERO;
            cr.body.wake();
        }
        let _ = c;
        true
    }));
    s.push(settle());
    s.push(Box::new(|w, _| {
        let u = w.resource::<RelayWorld>().receiver_use.pos;
        stand_at(w, u);
        true
    }));
    s.push(Box::new(|w, c| w.resource::<Flow>().bay.valid >= 2 || c.t > 8.0));
    s.push(wait(0.5));
    s.push(Box::new(|w, c| {
        let (i, _) = inst(w);
        let cond = crate_of(w, i).map_or(f64::NAN, |k| k.condition);
        hr(w).cond = cond;
        check(c, w.resource::<Flow>().bay.valid == 2, format!("run 3: both cases rest in the bay ({} valid)", w.resource::<Flow>().bay.valid));
        tap(w, KeyCode::KeyF);
        true
    }));
    s.push(Box::new(|w, c| gp(w).jobs.receipt(job_of(w)).is_some() || c.t > 4.0));
    s.push(wait(0.6));
    s.push(Box::new(|w, c| {
        let cond = hr(w).cond;
        let expect = (800.0 + 200.0 * cond).round() as i64;
        check_paid(w, c, "run 3", Some(expect));
        let (p, w1, w0) = (hr(w).paid.clone(), c.v["w1"] as i64, w.resource::<Hr>().wallet0);
        let _ = w0;
        check(c, p.len() == 2 && wallet(w) == w1 + p[1] && wallet(w) == c.v["w_start"] as i64 + p[0] + p[1], format!("wallet: paid exactly twice, {} + {} (wallet {} from {})", p[0], p[1], wallet(w), c.v["w_start"]));
        let finite = w.query::<&Crate>().iter(w).all(|k| k.body.pos.is_finite() && k.condition.is_finite());
        check(c, finite, "no NaN in any case".into());
        end(w, c, "done".into());
        begin(w, c, "home_run (10): a deliberate drop costs condition");
        // Stand in the yard first so the ground collision patch is built before the case is let go.
        let a = w.resource::<PortWorld>().pickups_world[0];
        let up = planet(w).up(a);
        stand_at(w, a + up.any_orthonormal_vector() * 5.0);
        true
    }));
    s.push(Box::new(|w, c| {
        let a = w.resource::<PortWorld>().pickups_world[0];
        w.resource::<crate::ring::Ring>().has_patch_near(a) && c.t > 1.0 || c.t > 10.0
    }));
    s.push(Box::new(|w, _| {
        // A fresh instrument case is let go 1 m above the yard ground (about 4.4 m/s on landing, over
        // the 1.5 m/s safe speed): the meter must charge it.
        let a = w.resource::<PortWorld>().pickups_world[0];
        let pl = planet(w);
        let up = pl.up(a);
        let at = a + up.any_orthonormal_vector() * 3.0;
        let dir = pl.up(at);
        let pos = pl.centre + dir * (pl.surface(dir) + 0.25 + 1.0);
        let table = w.resource::<Crates>().0.clone();
        let profile = w.resource::<crate::tuning::Tuning>().grab.fragile;
        let e = w.spawn((crate_bundle(&table, "small", None, pos, DVec3::X), crate::restraint::Fragile(grab_core::fragility::ImpactMeter::new(profile)), crate::restraint::CaseLook { kind: crate::restraint::CaseKind::Instrument })).id();
        hr(w).stray = Some(e);
        true
    }));
    s.push(Box::new(|w, c| {
        let e = hr(w).stray.unwrap();
        c.t > 1.0 && crate_of(w, e).is_some_and(|k| k.body.asleep) || c.t > 8.0
    }));
    s.push(Box::new(|w, c| {
        let e = hr(w).stray.unwrap();
        let cond = crate_of(w, e).map_or(f64::NAN, |k| k.condition);
        let mine: Vec<_> = w.resource::<crate::restraint::FragileLog>().samples.iter().filter(|s| s.e == e).map(|s| (s.t, s.speed, s.loss)).collect();
        println!("TRACE drop samples {mine:?}, pos {:?}", crate_of(w, e).map(|k| (k.body.pos, k.body.asleep, k.ship.is_some())));
        check(c, cond < 0.9 && cond > 0.0, format!("drop: a 1 m drop onto the ground costs condition ({cond:.3})"));
        true
    }));
    // Review shot: the damaged case, from 1.6 m. The model switches below the damaged condition
    // (0.6), so the case is pushed under it here (window runs only).
    s.extend(t.step(|w, _| {
        let e = hr(w).stray.unwrap();
        w.get_mut::<Crate>(e).unwrap().condition = 0.4;
        let at = crate_world_pos(w, e);
        let side = planet(w).up(at).any_orthonormal_vector();
        stand_at(w, at + side * 1.6);
        true
    }));
    s.extend(t.aim(|w| {
        let e = w.resource::<Hr>().stray.unwrap();
        w.get::<Crate>(e).map_or(DVec3::ZERO, |k| k.body.pos)
    }));
    s.extend(t.snap("13_damaged_case", 5.0));
    // The swap itself is checked in every run: the instrument model changes when condition drops below the line.
    let windowed = t.windowed;
    s.push(Box::new(|w, c| {
        let e = hr(w).stray.unwrap();
        w.get_mut::<Crate>(e).unwrap().condition = 0.3;
        c.v.insert("swap_t", c.t);
        true
    }));
    s.push(Box::new(move |w, c| {
        let e = hr(w).stray.unwrap();
        let mut q = w.query::<(&bevy::prelude::ChildOf, &crate::home_run::cases::CaseScene)>();
        let (mut intact, mut damaged) = (0, 0);
        for (p, sc) in q.iter(w) {
            if p.parent() == e {
                if sc.damaged { damaged += 1 } else { intact += 1 }
            }
        }
        if c.t < c.v["swap_t"] + 1.0 {
            return false;
        }
        // Only the window app draws the cases (headless runs have no scene child).
        check(c, !windowed || (damaged == 1 && intact == 0), format!("damaged swap: one damaged model replaces the intact one ({damaged} damaged, {intact} intact)"));
        true
    }));
    s.push(Box::new(|w, c| {
        let e = hr(w).stray.unwrap();
        w.despawn(e);
        end(w, c, "done".into());
        true
    }));
    // (11) Flyover: a case resting on the relay's broad pad (outside the receiver volume) while
    // the ship lands there too must not count as delivered.
    s.push(Box::new(|w, c| {
        end(w, c, "done".into());
        begin(w, c, "home_run (11): a case on the broad pad, the ship lands beside it");
        to_port(w);
        true
    }));
    s.push(settle());
    s.push(Box::new(|w, _| {
        let d = w.resource::<PortWorld>().desk_world;
        stand_at(w, d);
        true
    }));
    s.push(wait(1.0));
    for _ in 0..2 {
        // NEXT, then ACCEPT.
        s.push(Box::new(|w, _| {
            tap(w, KeyCode::KeyF);
            true
        }));
        s.push(wait(0.6));
    }
    s.push(Box::new(|w, c| trial_cases(w).len() == 2 || c.t > 3.0));
    s.push(wait(0.3));
    s.push(Box::new(|w, c| {
        let job = active_trial(w);
        check(c, job.is_some() && trial_cases(w).len() == 2, "flyover: a fresh job with two cases".into());
        let (i, _) = case_named(w, "instrument").expect("instrument");
        let w0 = wallet(w);
        c.v.insert("fly_wallet", w0 as f64);
        {
            let mut h = hr(w);
            h.job = job;
            h.stray = Some(i);
        }
        // The case lies on the broad pad's ground, a few metres from where the ship will settle.
        let rw = w.resource::<RelayWorld>().clone();
        let pad = rw.anchors.landings.iter().find(|l| l.id == "broad").expect("broad pad").pose;
        let (ship_pos, rot) = ship_pose(w, RELAY_PLACE, pad, None);
        let pl = planet(w);
        let frame = PlaceFrame::of(&pl, RELAY_PLACE).expect("relay");
        let at = frame.world_pos(&pl, SitePose { at: pad.at + DVec3::new(0.0, 8.0, 0.0), heading_deg: pad.heading_deg });
        let dir = pl.up(at);
        let pos = pl.centre + dir * (pl.surface(dir) + 0.25);
        let mut cr = w.get_mut::<Crate>(i).unwrap();
        cr.ship = None;
        cr.body.pos = pos;
        cr.body.vel = DVec3::ZERO;
        cr.body.wake();
        teleport_ship(w, ship_pos, rot);
        true
    }));
    s.push(settle());
    s.push(wait(5.5));
    s.push(Box::new(|w, c| {
        let job = job_of(w);
        let j = gp(w).jobs.get(job);
        check(c, j.is_some_and(|j| j.delivered() == 0) && active_trial(w) == Some(job), "flyover: the job is still active with nothing delivered".into());
        check(c, wallet(w) as f64 == c.v["fly_wallet"], format!("flyover: the wallet is unchanged ({})", wallet(w)));
        let e = hr(w).stray.unwrap();
        check(c, w.get_entity(e).is_ok() && w.get::<TrialCase>(e).is_some(), "flyover: the case on the pad still exists".into());
        end(w, c, "done".into());
        true
    }));
}
