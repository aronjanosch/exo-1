//! `starter_ship_rails` (#382): the same flight twice with both delivery cases in the bay, first
//! loose, then secured on the deck rails, and the numbers side by side: displacement against the
//! deck, impacts, condition. The flight: take-off, a short nudge, a run and a hard brake, a roll
//! each way, a rough touchdown (hover assist off a few metres up, Ctrl held).
//!
//! Direct (test shortcuts, reported as such): the two cases are spawned on the rail spots; the
//! walker is put next to the seat and next to the cases between flights; between the runs the
//! cases go back to their start poses with full condition and, if the first landing ended off the
//! plot's flat, the ship goes back level over the take-off spot. Securing and releasing are F taps
//! through `Controls`; the flight is keys held through `Controls`. Hover assist on and off is set
//! on the ship's modes directly (the same switch as its key).
use super::cargo::{held, look_at, prompt};
use super::starter_ship::{anchor, feet_local};
use super::warp::teleport_ship;
use super::*;
use crate::cargo::{crate_bundle, Crate, Crates};
use crate::restraint::{CaseKind, CaseLook, Fragile, SecuredAt, ShipRails, Sturdy};
use grab_core::fragility::ImpactMeter;
use grab_core::rails::SpotState;

/// Start poses on the deck (ship frame, x and z; yaw in degrees): inside the two spots, the small
/// one a little crooked so securing squares it up.
pub(super) const SMALL_AT: (f64, f64, f64) = (-2.45, 7.1, 8.0);
pub(super) const MEDIUM_AT: (f64, f64, f64) = (-2.6, 9.85, 0.0);
/// Rough touchdown: hover assist goes off this high (m above the ground).
const DROP_FROM_M: f64 = 10.0;

#[derive(Clone, Copy, Debug, Default)]
struct Seg {
    /// Largest displacement against the deck from the segment's start (m).
    moved: f64,
    /// Largest impact speed the case's step reported (m/s); a secured case is not stepped.
    impact: f64,
    /// Impacts over 0.25 m/s (ticks).
    hits: u32,
}

/// Per run, per segment, per case.
#[derive(Resource, Default)]
struct Probe {
    rows: Vec<(String, &'static str, &'static str, Seg, f64)>,
    cur: Option<(&'static str, [DVec3; 2], [Seg; 2], [f64; 2], f64, f64)>,
}

fn eb(c: &Ctx, k: &'static str) -> Entity {
    Entity::from_bits(c.v[k] as u64)
}

pub(super) fn floor_y(w: &World) -> f64 {
    w.resource::<crate::starter_ship::StarterShip>().geo.lower_deck
}

pub(super) fn deck_pose(w: &World, size: &str, (x, z, yaw): (f64, f64, f64)) -> (DVec3, DVec3) {
    let h = w.resource::<Crates>().0.get(size).unwrap().extents[1] * 0.5;
    let y = yaw.to_radians();
    (DVec3::new(x, floor_y(w) + h + 0.006, z), DVec3::new(y.sin(), 0.0, -y.cos()))
}

pub(super) fn spawn(w: &mut World, size: &str, kind: CaseKind, at: (f64, f64, f64)) -> Entity {
    let ship = ship_e(w);
    let t = w.resource::<Crates>().0.clone();
    let cfg = w.resource::<crate::tuning::Tuning>().grab;
    let (pos, fwd) = deck_pose(w, size, at);
    let mut e = w.spawn((crate_bundle(&t, size, Some(ship), pos, fwd), CaseLook { kind }));
    match kind {
        CaseKind::Instrument => e.insert(Fragile(ImpactMeter::new(cfg.fragile))),
        CaseKind::Hardware => e.insert(Sturdy),
    };
    e.id()
}

/// Direct: back to the start pose, at rest, full condition.
pub(super) fn reset(w: &mut World, e: Entity, size: &str, at: (f64, f64, f64)) {
    let (pos, fwd) = deck_pose(w, size, at);
    let mut c = w.get_mut::<Crate>(e).unwrap();
    c.condition = 1.0;
    c.locked = false;
    c.body.pos = pos;
    c.body.forward = fwd;
    c.body.up = DVec3::Y;
    c.body.vel = DVec3::ZERO;
    c.body.wake();
}

pub(super) fn cases(c: &Ctx) -> [Entity; 2] {
    [eb(c, "small"), eb(c, "medium")]
}

fn deck_pos(w: &World, e: Entity) -> DVec3 {
    w.get::<Crate>(e).filter(|c| c.ship.is_some()).map_or(DVec3::NAN, |c| c.body.pos)
}

fn cond(w: &World, e: Entity) -> f64 {
    w.get::<Crate>(e).map_or(f64::NAN, |c| c.condition)
}

fn ship_agl(w: &mut World) -> f64 {
    let o = ship_frame_of(w).origin;
    planet(w).above_ground(o)
}

/// Follows both cases every tick of a flight segment, then writes its row.
fn segment(run: &'static str, name: &'static str, ks: &'static [KeyCode], secs: f64, settle: f64, done: fn(&mut World) -> bool) -> Step {
    Box::new(move |w, c| {
        let es = cases(c);
        if c.t == 0.0 {
            begin(w, c, &format!("{run}: {name}"));
            keys(w, ks, true);
            let start = es.map(|e| deck_pos(w, e));
            let c0 = es.map(|e| cond(w, e));
            w.resource_mut::<Probe>().cur = Some((name, start, [Seg::default(); 2], c0, 0.0, 0.0));
            c.p.insert("seg_v", ship_vel(w));
            c.v.insert("seg_release", f64::INFINITY);
        }
        let v = ship_vel(w);
        let acc = if c.t > 0.0 { (v - c.p["seg_v"]).length() / c.dt } else { 0.0 };
        c.p.insert("seg_v", v);
        let now: Vec<(DVec3, f64)> = es.iter().map(|e| (deck_pos(w, *e), w.get::<Crate>(*e).map_or(0.0, |c| c.body.impact))).collect();
        let touch_v = if name.contains("touchdown") && with_ship(w, |s| s.grounded) && c.v.get("touch_v").is_none() { Some(v.length()) } else { None };
        {
            let mut p = w.resource_mut::<Probe>();
            let cur = p.cur.as_mut().unwrap();
            for (k, (pos, imp)) in now.iter().enumerate() {
                let d = pos.distance(cur.1[k]);
                let s = &mut cur.2[k];
                s.moved = s.moved.max(if d.is_finite() { d } else { f64::INFINITY });
                s.impact = s.impact.max(*imp);
                s.hits += (*imp > 0.25) as u32;
            }
            cur.4 = cur.4.max(acc);
            if let Some(tv) = touch_v {
                cur.5 = tv;
            }
        }
        if let Some(tv) = touch_v {
            c.v.insert("touch_v", tv);
        }
        if c.v["seg_release"].is_infinite() && (done(w) || c.t >= secs) {
            keys(w, ks, false);
            c.v.insert("seg_release", c.t);
        }
        if c.t >= c.v["seg_release"] + settle {
            let c1 = es.map(|e| cond(w, e));
            let mut p = w.resource_mut::<Probe>();
            let (n, _, segs, c0, acc, tv) = p.cur.take().unwrap();
            for (k, case) in ["small", "medium"].into_iter().enumerate() {
                p.rows.push((run.to_string(), n, case, segs[k], c0[k] - c1[k]));
            }
            let line = format!(
                "TRACE {run:<8} {n:<22} peak ship accel {acc:6.1} m/s2{} | small moved {:7.1} mm, impact {:4.2} m/s, -{:.3} cond | medium moved {:7.1} mm, impact {:4.2} m/s, -{:.3} cond",
                if tv > 0.0 { format!(", touchdown {tv:.2} m/s") } else { String::new() },
                segs[0].moved * 1e3,
                segs[0].impact,
                c0[0] - c1[0],
                segs[1].moved * 1e3,
                segs[1].impact,
                c0[1] - c1[1]
            );
            println!("{line}");
            c.report.push(line);
            end(w, c, format!("{:.1} s", c.t));
            return true;
        }
        false
    })
}

fn speed_below(w: &mut World) -> bool {
    ship_vel(w).length() < 0.5
}

fn never(_: &mut World) -> bool {
    false
}

fn grounded(w: &mut World) -> bool {
    with_ship(w, |s| s.grounded)
}

/// Direct: the walker beside the seat, then F (Controls).
pub(super) fn to_seat(s: &mut Vec<Step>, run: &'static str) {
    s.push(Box::new(|w, _| {
        let at = anchor(w, "seat_stand");
        super::cargo::walker_in_cabin(w, at + DVec3::Y * 0.02);
        let f = ship_frame_of(w);
        let seat = anchor(w, "seat");
        look_at(w, f.to_world(seat + DVec3::Y * 0.6));
        true
    }));
    s.push(wait(0.3));
    s.push(Box::new(|w, _| {
        tap(w, KeyCode::KeyF);
        true
    }));
    s.push(wait(0.5));
    s.push(Box::new(move |w, c| {
        let seated = with_player(w, |p| p.seated);
        check(c, seated, format!("{run}: seated at the helm"));
        with_ship(w, |s| s.sc.modes.grav_comp = true);
        let f = ship_frame_of(w);
        c.p.insert("takeoff_at", f.origin);
        true
    }));
}

/// The flight, the same for both runs.
fn flight(s: &mut Vec<Step>, run: &'static str) {
    to_seat(s, run);
    s.push(segment(run, "take-off (Space)", &[KeyCode::Space], 8.0, 2.0, |w| ship_agl(w) > 20.0));
    // The gentlest keyboard input that moves the ship (a 0.15 s tap gave no measurable thrust).
    s.push(segment(run, "short nudge (W 0.4 s)", &[KeyCode::KeyW], 0.4, 3.0, never));
    s.push(segment(run, "brake after nudge (X)", &[KeyCode::KeyX], 6.0, 1.0, speed_below));
    s.push(segment(run, "run (W 1.5 s)", &[KeyCode::KeyW], 1.5, 0.0, never));
    s.push(segment(run, "hard brake (X)", &[KeyCode::KeyX], 8.0, 2.0, speed_below));
    s.push(segment(run, "back (S 1.5 s)", &[KeyCode::KeyS], 1.5, 0.0, never));
    s.push(segment(run, "hard brake back (X)", &[KeyCode::KeyX], 8.0, 2.0, speed_below));
    s.push(segment(run, "roll left (Q 1.5 s)", &[KeyCode::KeyQ], 1.5, 1.5, never));
    s.push(segment(run, "roll right (E 1.5 s)", &[KeyCode::KeyE], 1.5, 1.5, never));
    // Level the wings (short taps), as in `starter_ship_cargo`.
    s.push(Box::new(|w, c| {
        let f = ship_frame_of(w);
        let up = planet(w).up(f.origin);
        let r = (f.rot * DVec3::X).dot(up);
        let level = r.abs() < 0.01;
        let on = !level && c.ticks % 12 < 4;
        keys(w, &[KeyCode::KeyE], on && r > 0.0);
        keys(w, &[KeyCode::KeyQ], on && r < 0.0);
        if level && c.t > 1.0 || c.t > 15.0 {
            keys(w, &[KeyCode::KeyE, KeyCode::KeyQ], false);
            return true;
        }
        false
    }));
    s.push(wait(1.0));
    // Down to the drop height with Ctrl (hover assist on), then the rough touchdown.
    s.push(hold_until("descend to the drop height (Ctrl)", &[KeyCode::ControlLeft], 30.0, |w| ship_agl(w) < DROP_FROM_M + 2.0));
    s.push(segment(run, "settle at drop height", &[], 2.0, 0.0, never));
    s.push(Box::new(move |w, c| {
        // Direct: hover assist off (its key's switch), then the drop with Ctrl held.
        with_ship(w, |s| s.sc.modes.grav_comp = false);
        c.v.remove("touch_v");
        let line = format!("{run}: hover assist off {:.1} m above the ground, Ctrl held", ship_agl(w));
        c.report.push(line);
        true
    }));
    s.push(segment(run, "rough touchdown", &[KeyCode::ControlLeft], 15.0, 3.0, grounded));
    s.push(Box::new(move |w, c| {
        with_ship(w, |s| s.sc.modes.grav_comp = true);
        tap(w, KeyCode::KeyF);
        let f = ship_frame_of(w);
        let tilt = (f.rot * DVec3::Y).angle_between(planet(w).up(f.origin)).to_degrees();
        let agl = ship_agl(w);
        check(c, agl < 0.8 && tilt < 8.0, format!("{run}: landed ({agl:.2} m above ground, tilt {tilt:.1} deg)"));
        true
    }));
    s.push(wait(0.5));
}

/// Direct: the walker 1.2 m inboard of a case; then it looks at the case.
fn beside(w: &mut World, e: Entity) {
    let p = deck_pos(w, e);
    let at = DVec3::new(p.x + 1.2 + w.get::<Crate>(e).unwrap().body.half.x, floor_y(w) + 0.02, p.z);
    super::cargo::walker_in_cabin(w, at);
    let f = ship_frame_of(w);
    look_at(w, f.to_world(p));
}

/// F at case `k` (Controls), polled until `done` or 3 s.
pub(super) fn f_at(s: &mut Vec<Step>, k: &'static str, what: &'static str, done: fn(&World, Entity) -> bool) {
    s.push(Box::new(move |w, c| {
        let e = eb(c, k);
        beside(w, e);
        true
    }));
    s.push(wait(0.3));
    s.push(Box::new(move |w, c| {
        let line = format!("{what}: prompt before F \"{}\"", prompt(w));
        println!("{line}");
        c.report.push(line);
        tap(w, KeyCode::KeyF);
        true
    }));
    s.push(Box::new(move |w, c| {
        let e = eb(c, k);
        let ok = done(w, e);
        if ok || c.t > 3.0 {
            check(c, ok, format!("{what} (after {:.2} s)", c.t));
            return true;
        }
        false
    }));
}

pub(super) fn spot_of(w: &World, e: Entity) -> Option<String> {
    w.get::<SecuredAt>(e).map(|s| s.id.clone())
}

fn rails_state(w: &mut World) -> Vec<SpotState> {
    w.query::<&ShipRails>().iter(w).next().map(|r| r.bay.state.clone()).unwrap_or_default()
}

/// Direct: the walker in the bay's middle at eye height, looking at both spots.
fn view_spots(w: &mut World) {
    let y = floor_y(w);
    super::cargo::walker_in_cabin(w, DVec3::new(0.3, y + 0.02, 8.45));
    let f = ship_frame_of(w);
    look_at(w, f.to_world(DVec3::new(-2.6, y + 0.3, 8.45)));
}

/// Window run: the shot after the renderer had a moment, then 2 s held still.
fn snap(s: &mut Vec<Step>, dir: &std::path::Path, windowed: bool, tag: &'static str) {
    s.push(Box::new(|w, _| {
        view_spots(w);
        true
    }));
    s.push(wait(if windowed { 2.0 } else { 0.0 }));
    let dir = dir.to_path_buf();
    s.push(Box::new(move |w, c| {
        if c.t == 0.0 {
            shot(w, c, &dir, windowed, tag);
        }
        !windowed || c.t >= 2.0
    }));
}

/// `starter_ship_rails_shots`: the latches from walking height, open (both cases loose on their
/// spots), one spot holding (fore secured, aft open), both holding.
pub fn shot_steps(s: &mut Vec<Step>, dir: &std::path::Path, windowed: bool) {
    setup(s);
    s.push(wait(if windowed { 6.0 } else { 0.5 }));
    snap(s, dir, windowed, "rails-both-open-cases-loose");
    f_at(s, "small", "secure: F at the small case locks it on the fore spot", |w, e| spot_of(w, e).as_deref() == Some("fore"));
    s.push(wait(1.0));
    snap(s, dir, windowed, "rails-fore-secured-aft-open");
    f_at(s, "medium", "secure: F at the medium case locks it on the aft spot", |w, e| spot_of(w, e).as_deref() == Some("aft"));
    s.push(wait(1.0));
    snap(s, dir, windowed, "rails-both-secured");
}

fn setup(s: &mut Vec<Step>) {
    s.push(Box::new(|w, c| {
        w.init_resource::<Probe>();
        let has = w.query::<&ShipRails>().iter(w).next().map(|r| r.bay.spots.len());
        check(c, has == Some(2), format!("setup: the trial ship has deck rails ({has:?} spots)"));
        // Direct: both cases spawned on their spots in the bay.
        let sm = spawn(w, "small", CaseKind::Instrument, SMALL_AT);
        let md = spawn(w, "medium", CaseKind::Hardware, MEDIUM_AT);
        c.v.insert("small", sm.to_bits() as f64);
        c.v.insert("medium", md.to_bits() as f64);
        c.report.push("setup (direct): small instrument case and medium bolts case spawned on the fore and aft rail spots".into());
        true
    }));
    s.push(Box::new(|w, c| {
        let ok = cases(c).iter().all(|e| w.get::<Crate>(*e).is_some_and(|k| k.body.asleep));
        if ok || c.t > 5.0 {
            check(c, ok, format!("setup: both cases at rest on the deck after {:.1} s", c.t));
            return true;
        }
        false
    }));
}

pub fn steps(s: &mut Vec<Step>) {
    setup(s);
    // --- Run 1: loose.
    flight(s, "loose");
    s.push(Box::new(|w, c| {
        let [sm, md] = cases(c);
        let line = format!("loose: after landing small at {:?}, medium at {:?}; spots {:?}", deck_pos(w, sm), deck_pos(w, md), rails_state(w));
        println!("{line}");
        c.report.push(line);
        true
    }));
    // --- Between the runs (direct): cases back to their start poses, ship back if it landed off the flat.
    s.push(Box::new(|w, c| {
        let f = ship_frame_of(w);
        let pl = planet(w);
        let up = pl.up(f.origin);
        let tilt = (f.rot * DVec3::Y).angle_between(up).to_degrees();
        let d = f.origin - c.p["takeoff_at"];
        let off = (d - up * d.dot(up)).length();
        if tilt > 2.0 || off > 15.0 {
            let at = c.p["takeoff_at"];
            let rot = crate::ship::basis_for_up(pl.up(at));
            teleport_ship(w, at + pl.up(at) * 0.5, rot);
            c.report.push(format!("between runs (direct): ship put back over the take-off spot (tilt {tilt:.1} deg, {off:.1} m off)"));
        }
        // Stand up first (F), so the walker can be placed.
        if with_player(w, |p| p.seated) {
            tap(w, KeyCode::KeyF);
        }
        true
    }));
    s.push(wait(2.0));
    s.push(Box::new(|w, c| {
        let [sm, md] = cases(c);
        reset(w, sm, "small", SMALL_AT);
        reset(w, md, "medium", MEDIUM_AT);
        c.report.push("between runs (direct): both cases back to their start poses, condition 1.0".into());
        true
    }));
    s.push(Box::new(|w, c| {
        let ok = cases(c).iter().all(|e| w.get::<Crate>(*e).is_some_and(|k| k.body.asleep));
        ok && c.t > 0.5 || c.t > 5.0
    }));
    // --- Secure both (F, Controls).
    f_at(s, "small", "secure: F at the small case locks it on the fore spot", |w, e| spot_of(w, e).as_deref() == Some("fore"));
    s.push(Box::new(|w, c| {
        let sm = eb(c, "small");
        let (p0, _) = deck_pose(w, "small", SMALL_AT);
        let p = deck_pos(w, sm);
        let fwd = w.get::<Crate>(sm).unwrap().body.forward;
        let d = DVec2::new(p.x - p0.x, p.z - p0.z).length();
        check(c, d < 0.16 && (fwd - DVec3::NEG_Z).length() < 1e-6, format!("secure: the small case stays where it rested ({:.0} mm shift) and is squared to the rail", d * 1e3));
        true
    }));
    f_at(s, "medium", "secure: F at the medium case locks it on the aft spot", |w, e| spot_of(w, e).as_deref() == Some("aft"));
    s.push(Box::new(|w, c| {
        let [sm, md] = cases(c);
        let st = rails_state(w);
        check(c, st == vec![SpotState::Secured(sm.to_bits()), SpotState::Secured(md.to_bits())], format!("both secured at the same time in separate spots ({st:?})"));
        // Direct: a second secure request for the small case changes nothing.
        w.resource_mut::<Messages<crate::restraint::SecureRequest>>().write(crate::restraint::SecureRequest::Secure(sm));
        true
    }));
    s.push(wait(0.2));
    s.push(Box::new(|w, c| {
        let [sm, md] = cases(c);
        let st = rails_state(w);
        let n = w.query::<&Crate>().iter(w).filter(|k| !k.item).count();
        check(c, st == vec![SpotState::Secured(sm.to_bits()), SpotState::Secured(md.to_bits())], format!("a duplicate secure request (direct) changes nothing ({n} crates)"));
        c.v.insert("n_crates", n as f64);
        true
    }));
    // --- Run 2: secured.
    flight(s, "secured");
    // --- Release both (F), check they leave at rest where they are.
    s.push(Box::new(|w, _| {
        if with_player(w, |p| p.seated) {
            tap(w, KeyCode::KeyF);
        }
        true
    }));
    s.push(wait(0.5));
    s.push(Box::new(|w, c| {
        for (k, e) in ["small_locked_at", "medium_locked_at"].into_iter().zip(cases(c)) {
            c.p.insert(k, deck_pos(w, e));
        }
        true
    }));
    f_at(s, "small", "release: F at the small case unlocks it", |w, e| spot_of(w, e).is_none() && w.get::<crate::restraint::Secured>(e).is_none());
    s.push(Box::new(|w, c| {
        let [sm, md] = cases(c);
        let k = w.get::<Crate>(sm).unwrap();
        let (v, moved) = (k.body.vel.length(), k.body.pos.distance(c.p["small_locked_at"]));
        check(c, v < 1e-9 && moved < 1e-9 && !k.locked, format!("release: the small case is loose where it was locked, at rest against the deck ({v:.3} m/s, moved {:.1} mm)", moved * 1e3));
        check(c, spot_of(w, md).as_deref() == Some("aft"), "release: the medium case stays secured".into());
        true
    }));
    // F again right away: the just-released case is picked up, not locked again.
    s.push(Box::new(|w, _| {
        tap(w, KeyCode::KeyF);
        true
    }));
    s.push(wait(0.5));
    s.push(Box::new(|w, c| {
        let sm = eb(c, "small");
        check(c, held(w) == Some(sm) && spot_of(w, sm).is_none(), format!("retry: F after the release picks the small case up (prompt now \"{}\")", prompt(w)));
        tap(w, KeyCode::KeyF);
        true
    }));
    s.push(wait(1.5));
    s.push(Box::new(|w, c| {
        let sm = eb(c, "small");
        let p = deck_pos(w, sm);
        let st = rails_state(w);
        c.report.push(format!("retry: set down again at ({:.2}, {:.2}, {:.2}), spots {st:?}", p.x, p.y, p.z));
        true
    }));
    // Totals and the comparison table.
    s.push(Box::new(|w, c| {
        let [sm, md] = cases(c);
        let n = w.query::<&Crate>().iter(w).filter(|k| !k.item).count();
        check(c, n as f64 == c.v["n_crates"] && w.get::<CaseLook>(sm).is_some() && w.get::<CaseLook>(md).is_some(), format!("identity: same two case entities, no duplicates ({n} crates)"));
        let fin = [sm, md].map(|e| cond(w, e));
        check(c, fin.iter().all(|x| x.is_finite()), format!("condition finite at the end ({fin:?})"));
        let p = w.resource::<Probe>();
        let mut lines = vec!["TABLE run | segment | case | moved against deck mm | peak impact m/s | hits>0.25 | condition lost".to_string()];
        for (run, seg, case, sg, lost) in &p.rows {
            lines.push(format!("TABLE {run} | {seg} | {case} | {:.1} | {:.2} | {} | {:.3}", sg.moved * 1e3, sg.impact, sg.hits, lost));
        }
        let secured_max = p.rows.iter().filter(|r| r.0 == "secured").map(|r| r.3.moved).fold(0.0, f64::max);
        let loose_max = p.rows.iter().filter(|r| r.0 == "loose").map(|r| r.3.moved).fold(0.0, f64::max);
        for l in lines {
            println!("{l}");
            c.report.push(l);
        }
        check(c, secured_max < 0.002, format!("secured run: both cases stay put against the deck (largest {:.2} mm)", secured_max * 1e3));
        let line = format!("loose run: largest displacement against the deck {:.1} mm ({})", loose_max * 1e3, if loose_max > 0.01 { "the loose control moved" } else { "MISSING FORCE: the loose control did not move" });
        println!("{line}");
        c.report.push(line);
        let _ = feet_local(w);
        true
    }));
}
