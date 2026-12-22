//! "Five seconds" (#398): the host flies too hard while the guest stands in the hold with two
//! loose cases; they slide, hit and take damage, and the guest sees the same. The guest then
//! secures the small case on the deck rails, the host does it again, the secured case stays.
//! Two processes on loopback that coordinate only through what each sees of the other.
//!
//! Direct (test shortcuts): the host puts both apron cases loose on the hold's deck and itself
//! beside the seat; the guest puts itself into the hold.
//!
//!   cargo dev --headless --net-host --scenario=starter_ship_loose_cargo_host --out=<dir>/host
//!   cargo dev --headless --net-connect=127.0.0.1:17441 --slot=2 --scenario=starter_ship_loose_cargo_guest --out=<dir>/guest
use super::starter_ship::{anchor, go_to, tap_f};
use super::starter_ship_crew::{apron_case, drawn_local, guest_secure, look_at_local, secured, until};
use super::starter_ship_delivery as delivery;
use super::starter_ship_field::fresh_cases;
use super::starter_ship_rails::to_seat;
use super::*;
use crate::cargo::Crate;
use crate::cargo_motion::{CaseSlide, SlidePhase, SlidingCases};
use crate::home_run::cases::CaseScene;
use crate::net_live::Net;
use crate::restraint::CaseImpact;
use crate::starter_ship::StarterShip;
use bevy::ecs::message::{MessageCursor, Messages};
use std::path::Path;

const HOST: u32 = 1;
const GUEST: u32 = 2;
const NAMES: [&str; 2] = ["case_small", "case_medium"];
/// Start places (ship x, z, yaw deg) of the small and the medium case: across the hold, clear of
/// each other's way, the small one with the longer way to the port wall.
const CASES_AT: [(f64, f64, f64); 2] = [(0.0, 8.2, 0.0), (-1.4, 6.4, 0.0)];
/// Where the guest stands (ship x, z), aft of both cases' ways; `ASIDE` says "I am done".
const STAND: (f64, f64) = (0.0, 11.2);
const ASIDE: (f64, f64) = (-1.0, 11.2);
/// Where the host looks into the hold from at the end, then where it says "I have looked".
const VIEW: (f64, f64) = (2.0, 12.8);
const LOOKED: (f64, f64) = (1.0, 12.8);
/// The sideways burst (s): long enough that the small case still speeds up when it hits.
const BURST_S: f64 = 2.2;
/// Waits for the other side (s): a side in a software-rendered window runs far below real time.
const PATIENCE_S: f64 = 600.0;
const TAKEOFF_M: f64 = 40.0;

fn deck_point(w: &World, (x, z): (f64, f64)) -> DVec3 {
    DVec3::new(x, w.resource::<StarterShip>().geo.lower_deck, z)
}

fn flat(a: DVec3, b: DVec3) -> f64 {
    DVec2::new(a.x - b.x, a.z - b.z).length()
}

fn agl(w: &mut World) -> f64 {
    let o = ship_frame_of(w).origin;
    planet(w).above_ground(o)
}

/// Place (ship frame, NaN when not in the ship) and condition of the case `name`.
fn state(w: &mut World, name: &str) -> (DVec3, f64) {
    let ship = ship_e(w);
    apron_case(w, name).and_then(|(e, _)| w.get::<Crate>(e)).map_or((DVec3::NAN, f64::NAN), |c| (if c.ship == Some(ship) { c.body.pos } else { DVec3::NAN }, c.condition))
}

fn note(c: &mut Ctx, line: String) {
    println!("{line}");
    c.report.push(line);
}

/// Both cases are in this side's ship.
fn cases_aboard(w: &mut World) -> bool {
    NAMES.iter().all(|n| state(w, n).0.is_finite())
}

/// The guest stands at `at` in the hold, as the host hears it.
fn guest_at(name: &'static str, at: (f64, f64), and: fn(&mut World) -> bool) -> Step {
    until(name, PATIENCE_S, move |w, c| {
        let p = deck_point(w, at);
        let there = and(w) && w.resource::<Net>().cabin_pose_of(GUEST).is_some_and(|g| flat(g.pos, p) < 0.45 && (g.pos.y - p.y).abs() < 0.1);
        let since = *c.v.entry("there").or_insert(c.t);
        if !there {
            c.v.insert("there", c.t);
        }
        c.t > 0.5 && there && c.t - since > 0.5
    })
}

/// Keeps where the cases are and their condition, for `unmoved`.
fn keep_cases() -> Step {
    Box::new(|w, c| {
        for (name, key) in NAMES.into_iter().zip(["keep_small", "keep_medium"]) {
            let (p, cond) = state(w, name);
            c.p.insert(key, p);
            c.v.insert(key, cond);
        }
        true
    })
}

fn unmoved(side: &'static str) -> Step {
    Box::new(move |w, c| {
        for (name, key) in NAMES.into_iter().zip(["keep_small", "keep_medium"]) {
            let (p, cond) = state(w, name);
            let d = p.distance(c.p[key]);
            check(c, d < 0.05 && cond == c.v[key], format!("{side}: {name} stayed through the gentle take-off (moved {:.1} mm, condition {cond:.3})", d * 1e3));
        }
        true
    })
}

#[derive(Default)]
struct Seen {
    start: DVec3,
    cond0: f64,
    at: DVec3,
    moved: f64,
    slide: Option<f64>,
    impact: Option<f64>,
    loss: Option<f64>,
    peak: f64,
    hit: f64,
    starts: u32,
    ends: u32,
    outside: bool,
}

/// What this side sees of the two cases during one burst.
#[derive(Resource)]
struct Watch {
    t: f64,
    seen: [Seen; 2],
    slides: MessageCursor<CaseSlide>,
    impacts: MessageCursor<CaseImpact>,
    /// The ship was seen to fly, then ticks with everything still.
    flew: bool,
    still: u32,
    braked: bool,
}

fn watch_start(w: &mut World) {
    let seen = NAMES.map(|n| {
        let (p, cond) = state(w, n);
        Seen { start: p, at: p, cond0: cond, ..default() }
    });
    let mut slides = MessageCursor::default();
    let mut impacts = MessageCursor::default();
    // What is buffered now is from before.
    slides.clear(w.resource::<Messages<CaseSlide>>());
    impacts.clear(w.resource::<Messages<CaseImpact>>());
    w.insert_resource(Watch { t: 0.0, seen, slides, impacts, flew: false, still: 0, braked: false });
}

fn watch_tick(w: &mut World, watch: &mut Watch, dt: f64) {
    watch.t += dt;
    let t = watch.t;
    let slides: Vec<CaseSlide> = watch.slides.read(w.resource::<Messages<CaseSlide>>()).copied().collect();
    let impacts: Vec<CaseImpact> = watch.impacts.read(w.resource::<Messages<CaseImpact>>()).copied().collect();
    let mut still = ship_vel(w).length() < 0.5;
    watch.flew |= ship_vel(w).length() > 10.0;
    for (name, s) in NAMES.into_iter().zip(&mut watch.seen) {
        let Some((e, _)) = apron_case(w, name) else {
            s.outside = true;
            continue;
        };
        let (p, cond) = state(w, name);
        // Not finite counts as outside: no volume holds it.
        s.outside |= !w.resource::<StarterShip>().geo.volumes.iter().any(|v| p.cmpge(v.min).all() && p.cmple(v.max).all()) || !cond.is_finite();
        still &= p.distance(s.at) < 0.001;
        s.at = p;
        s.moved = s.moved.max(p.distance(s.start));
        for m in slides.iter().filter(|m| m.case == e) {
            match m.phase {
                SlidePhase::Start => {
                    s.starts += 1;
                    s.slide.get_or_insert(t);
                }
                SlidePhase::End => s.ends += 1,
            }
        }
        for m in impacts.iter().filter(|m| m.case == e) {
            s.impact.get_or_insert(t);
            s.hit = s.hit.max(m.speed);
        }
        if let Some(k) = w.resource::<SlidingCases>().0.iter().find(|k| k.case == e) {
            s.peak = s.peak.max(k.speed);
        }
        if cond < s.cond0 {
            s.loss.get_or_insert(t);
        }
    }
    watch.still = if still { watch.still + 1 } else { 0 };
}

/// The numbers, the checks and the `REST<round>` line both sides must print alike.
fn report(w: &mut World, c: &mut Ctx, side: &str, round: u32, watch: &Watch) {
    let mut rest = format!("REST{round}");
    for (name, s) in NAMES.into_iter().zip(&watch.seen) {
        let (p, cond) = state(w, name);
        let after = |x: Option<f64>| x.zip(s.slide).map_or("-".to_string(), |(x, from)| format!("{:.2} s", x - from));
        note(c, format!(
            "CASE {side} round {round} {name}: first slide to first impact {}, to first loss {}, peak slide {:.2} m/s, impact {:.2} m/s, condition {:.3} -> {cond:.3}, largest move {:.3} m, slides {} started {} ended, rests at {:.3} {:.3} {:.3} (ship)",
            after(s.impact), after(s.loss), s.peak, s.hit, s.cond0, s.moved, s.starts, s.ends, p.x, p.y, p.z
        ));
        rest += &format!(" {:.4} {:.4} {:.4} {cond}", p.x, p.y, p.z);
    }
    note(c, rest);
    let [small, medium] = &watch.seen;
    check(c, !small.outside && !medium.outside, format!("{side} round {round}: both cases stayed inside the hull, all numbers finite"));
    check(c, medium.starts > 0 && medium.ends == medium.starts, format!("{side} round {round}: the loose medium case slid and stopped ({} starts, {} ends)", medium.starts, medium.ends));
    if round == 1 {
        check(c, small.starts > 0 && small.ends == small.starts, format!("{side} round {round}: the loose small case slid and stopped ({} starts, {} ends)", small.starts, small.ends));
        check(c, small.impact.is_some() && small.loss.is_some(), format!("{side} round {round}: the small case hit and lost condition"));
        check(c, small.loss >= small.impact, format!("{side} round {round}: the damage shows with the hit, not before it (hit {:.2?} s, loss {:.2?} s)", small.impact, small.loss));
    } else {
        let cond = state(w, NAMES[0]).1;
        check(c, small.moved < 0.001 && cond == small.cond0 && small.starts == 0, format!("{side} round {round}: the secured case stayed ({:.3} mm, condition {:.3} -> {cond:.3})", small.moved * 1e3, small.cond0));
    }
}

/// The host flies the burst and brakes; both sides watch until the ship and the cases rest.
fn burst(side: &'static str, round: u32, host: bool) -> Step {
    Box::new(move |w, c| {
        if c.t == 0.0 {
            begin(w, c, if round == 1 { "the burst" } else { "the same burst again" });
            watch_start(w);
        }
        let mut watch = w.remove_resource::<Watch>().unwrap();
        watch_tick(w, &mut watch, c.dt);
        if host {
            keys(w, &[KeyCode::KeyD], c.t < BURST_S);
            watch.braked |= c.t >= BURST_S && ship_vel(w).length() < 0.5;
            keys(w, &[KeyCode::KeyX], c.t >= BURST_S && !watch.braked);
        }
        let done = watch.flew && watch.still >= 60 && (!host || watch.braked);
        if done || c.t > PATIENCE_S {
            keys(w, &[KeyCode::KeyD, KeyCode::KeyX], false);
            check(c, done, format!("{side} round {round}: flown, ship and cases at rest after {:.1} s", c.t));
            report(w, c, side, round, &watch);
            end(w, c, String::new());
            return true;
        }
        w.insert_resource(watch);
        false
    })
}

/// Looks at a ship-frame point and takes a picture (window runs).
fn picture(tag: &'static str, at: impl Fn(&mut World) -> DVec3 + Send + Sync + 'static, dir: &Path, windowed: bool) -> Step {
    let dir = dir.to_path_buf();
    Box::new(move |w, c| {
        if !windowed {
            return true;
        }
        if c.t == 0.0 {
            c.v.remove("taken");
        }
        let p = at(w);
        look_at_local(w, p);
        if c.t >= 1.0 && !c.v.contains_key("taken") {
            c.v.insert("taken", 1.0);
            let models: Vec<String> = NAMES
                .into_iter()
                .map(|n| {
                    let cond = state(w, n).1;
                    let e = apron_case(w, n).map(|x| x.0);
                    let shown = w.query::<(&ChildOf, &CaseScene)>().iter(w).find(|(p, _)| Some(p.parent()) == e).map(|(_, s)| s.state);
                    format!("{n} condition {cond:.3} model {shown:?}")
                })
                .collect();
            note(c, format!("PICTURE {tag}: {}", models.join(", ")));
            shot(w, c, &dir, true, tag);
        }
        // A software-rendered frame lags several ticks behind the script.
        c.t >= 2.0
    })
}

/// A point `ahead` m aft of the small case on the deck.
fn aft_of_small(w: &mut World, ahead: f64) -> DVec3 {
    let p = state(w, NAMES[0]).0;
    let y = w.resource::<StarterShip>().geo.lower_deck;
    DVec3::new(p.x, y, p.z + ahead)
}

/// Both cases in one view.
fn between(w: &mut World) -> DVec3 {
    (state(w, NAMES[0]).0 + state(w, NAMES[1]).0) * 0.5
}

pub(super) fn host_steps(s: &mut Vec<Step>, dir: &Path, windowed: bool) {
    s.push(until("host: a guest joins", PATIENCE_S, |w, _| w.resource::<Net>().walker_pose_of(GUEST).is_some()));
    s.push(Box::new(|w, c| {
        for (name, key) in NAMES.into_iter().zip(["small", "medium"]) {
            let e = apron_case(w, name).expect("apron case").0;
            c.v.insert(key, e.to_bits() as f64);
        }
        fresh_cases(w, c, Some(CASES_AT));
        note(c, "setup (direct): both apron cases loose on the hold's deck, ramp closed".into());
        true
    }));
    s.push(wait(1.0));
    to_seat(s, "host");
    s.push(guest_at("host: the guest stands in the hold", STAND, |_| true));
    s.push(keep_cases());
    s.push(hold_until("host: take off gently (Space)", &[KeyCode::Space], 20.0, |w| agl(w) > TAKEOFF_M));
    s.push(hold_until("host: hover (X)", &[KeyCode::KeyX], 20.0, |w| ship_vel(w).length() < 0.3));
    s.push(wait(2.0));
    s.push(unmoved("host"));
    s.push(guest_at("host: the guest steps aside", ASIDE, |_| true));
    // A guest in a slow window must be watching before the ship moves.
    s.push(wait(3.0));
    s.push(burst("host", 1, true));
    s.push(guest_at("host: the guest has secured the small case and stands again", STAND, |w| secured(w, NAMES[0])));
    s.push(wait(3.0));
    s.push(burst("host", 2, true));
    s.push(aim("host: level", 0.0, 3.0));
    s.push(hold_until("host: brake (X)", &[KeyCode::KeyX], 20.0, |w| ship_vel(w).length() < 0.3));
    s.push(wait(1.0));
    s.extend(tap_f("host: stand up in flight", false));
    s.push(go_to("host: helm to the gallery", |w| anchor(w, "stair_top"), 0.5));
    s.push(go_to("host: down the stair", |w| anchor(w, "stair_foot") + DVec3::Z * 0.4, 0.5));
    s.push(go_to("host: into the hold", |w| deck_point(w, VIEW), 0.35));
    s.push(until("host: sees the guest in the hold", 10.0, |w, _| drawn_local(w, GUEST).is_some()));
    s.push(picture("host-sees-the-hold", |w| drawn_local(w, GUEST).map_or(deck_point(w, STAND), |p| (p + between(w)) * 0.5) + DVec3::Y * 0.5, dir, windowed));
    s.push(go_to("host: steps aside", |w| deck_point(w, LOOKED), 0.3));
    s.push(guest_at("host: the guest has seen it", ASIDE, |_| true));
    s.push(wait(1.0));
}

pub(super) fn guest_steps(s: &mut Vec<Step>, dir: &Path, windowed: bool) {
    s.push(until("guest: joined, the cases lie in the host's hold", PATIENCE_S, |w, _| w.resource::<Net>().posed(HOST) && cases_aboard(w)));
    s.push(Box::new(|w, c| {
        let at = deck_point(w, STAND);
        super::cargo::walker_in_cabin(w, at + DVec3::Y * 0.02);
        look_at_local(w, DVec3::new(-0.7, at.y + 0.3, 7.3));
        note(c, "setup (direct): the guest stands in the hold".into());
        true
    }));
    s.push(wait(1.0));
    s.push(keep_cases());
    s.push(until("guest: the ship takes off and hovers", PATIENCE_S, |w, c| {
        let still = agl(w) > TAKEOFF_M * 0.8 && ship_vel(w).length() < 0.3;
        let since = *c.v.entry("still").or_insert(c.t);
        if !still {
            c.v.insert("still", c.t);
        }
        c.t > 1.0 && still && c.t - since > 1.0
    }));
    s.push(unmoved("guest"));
    s.push(picture("before", between, dir, windowed));
    s.push(go_to("guest: steps aside", |w| deck_point(w, ASIDE), 0.3));
    s.push(Box::new(|w, _| {
        let at = between(w);
        look_at_local(w, at);
        true
    }));
    s.push(burst("guest", 1, false));
    s.push(picture("after-across-the-hold", between, dir, windowed));
    s.push(delivery::walk_ship("guest: to the small case", |w| aft_of_small(w, 1.1), 0.3, 20.0));
    s.push(picture("after-small-case", |w| state(w, NAMES[0]).0, dir, windowed));
    // A host in a slow window judges reach by where it last heard the guest: stand a moment before
    // each F (the second one after `guest_secure`'s first step, the walk to the spot).
    s.push(wait(3.0));
    s.extend(delivery::f_case("guest: F picks up the small case", NAMES[0], delivery::is_held));
    s.push(wait(0.4));
    let walk = s.len();
    guest_secure(s, NAMES[0], "aft");
    s.insert(walk + 1, wait(3.0));
    s.push(picture("secured-on-the-rail", |w| state(w, NAMES[0]).0, dir, windowed));
    s.push(go_to("guest: stands clear again", |w| deck_point(w, STAND), 0.3));
    s.push(Box::new(|w, _| {
        let at = between(w);
        look_at_local(w, at);
        true
    }));
    s.push(burst("guest", 2, false));
    s.push(picture("after-second-burst", between, dir, windowed));
    // The host stands there until this guest steps aside, so a slow window cannot miss it.
    s.push(until("guest: the host has come down into the hold", PATIENCE_S, |w, _| {
        let at = deck_point(w, LOOKED);
        drawn_local(w, HOST).is_some_and(|p| flat(p, at) < 0.45)
    }));
    s.push(picture("guest-sees-the-host", |w| drawn_local(w, HOST).unwrap_or(DVec3::ZERO) + DVec3::Y * 1.2, dir, windowed));
    s.push(go_to("guest: steps aside again", |w| deck_point(w, ASIDE), 0.3));
    s.push(wait(3.0));
}
