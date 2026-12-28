//! Co-op on the starter ship (#390): two processes on loopback. The guest boards over the ramp,
//! goes to the service space and up to the mess; the host walks aboard, meets them there, flies
//! (two half turns, rolls, back over the plot, landing) while the guest stands and once walks on
//! the deck; the guest walks out. Each process checks what it can see and writes the guest's
//! ship-local position per tick (`pose_host.csv`, `pose_guest.csv`, compared by
//! `scripts/crew_pose_error.py`). The two only coordinate through what each sees of the other.
//! Ramp and door are shared (#391): the guest lowers the ramp outside and works the service
//! door, the host raises the ramp inside before flying, the guest lowers it after landing.
//! The `_delivery` pair (#391, `--delivery`) is the whole order: the guest accepts and lowers
//! the ramp, both carry a case aboard at once and secure it, the host flies to the relay, both
//! release, carry and hand in, and both print what they see at the end.
//! Run by hand (two processes):
//!   cargo dev --headless --trial=starter_ship --net-host --scenario=starter_ship_crew_host --out=<dir>/host
//!   cargo dev --headless --trial=starter_ship --net-connect=127.0.0.1:17441 --slot=2 --scenario=starter_ship_crew_guest --out=<dir>/guest
//! The delivery pair takes the same two commands with its own scenario names (they imply
//! `--delivery`).
use crate::precision::Wide;
use super::starter_ship::{anchor, feet_local, go_to, tap_f};
use super::starter_ship_delivery as delivery;
use super::cargo::{held, look_at, prompt};
use crate::cargo::Crate;
use crate::crate_net::{CrateId, CrateNet};
use crate::gameplay::Gameplay;
use crate::home_run::flow::{DeskAction, Flow};
use crate::restraint::Secured;
use crate::starter_ship::cargo::TrialCase as ApronCase;
use display_core::home_run::{DispatchView, ReceiverView};
use super::starter_ship_mech::{close_from_inside, lower_from_inside, lower_from_outside, press, wait_leaf};
use super::*;
use crate::net_live::{Net, RemoteWalker};
use crate::origin::WorldPose;
use crate::starter_ship::mechanisms::{Mechanism, Mechanisms, Which, DOOR_TRAVEL_S};
use crate::starter_ship::StarterShip;
use crate::walker::EYE_HEIGHT;
use device_core::leaf::Motion;

pub(super) const HOST: u32 = 1;
pub(super) const GUEST: u32 = 2;
/// Where the pilot stands to meet the guest in the mess: 2.4 m from the `mess` anchor (ship frame).
const HOST_SPOT: DVec3 = DVec3::new(-2.6, 4.1, -5.5);
/// Where the guest walks to in flight: in view of the helm through the bridge portal.
const PORTAL_SPOT: DVec3 = DVec3::new(-0.3, 4.1, -7.0);
/// The ship counts as turning above this rate (rad/s).
const TURNING: f64 = 0.1;

/// Rows of the flight for the CSV file.
#[derive(Resource, Default)]
struct PoseLog {
    rows: Vec<String>,
    /// Guest: (turning, walking, ship-local position) per row, for its own drift.
    own: Vec<(bool, bool, DVec3)>,
    /// Host: distance between what it displays and the last raw snapshot (m), per row.
    lag: Vec<f64>,
}

/// Poll until this side's copy of the leaf is in `want`, and print where it is.
pub(super) fn sees(name: &'static str, limit: f64, which: Which, want: Motion) -> Step {
    until(name, limit, move |w, _| {
        let m = *w.resource::<Mechanisms>();
        let e = match which {
            Which::Ramp => m.ramp,
            Which::Door => m.door,
        };
        let m = w.get::<Mechanism>(e.expect("mechanism spawned")).unwrap();
        let there = m.leaf.motion() == want && m.ease == 0.0;
        if there {
            println!("{name}: {which:?} {want:?} at position {:.3}", m.leaf.pos());
        }
        there
    })
}

/// Wait until `done`, at most `limit` s of game time, and check that it happened.
pub(super) fn until(name: &'static str, limit: f64, mut done: impl FnMut(&mut World, &mut Ctx) -> bool + Send + Sync + 'static) -> Step {
    Box::new(move |w, c| {
        if c.t == 0.0 {
            begin(w, c, name);
        }
        let ok = done(w, c);
        if ok || c.t >= limit {
            check(c, ok, format!("{name} ({:.1} s)", c.t));
            end(w, c, String::new());
            return true;
        }
        false
    })
}

/// Where `owner`'s walker is drawn, in the frame the ship is drawn in (what a player sees).
pub(super) fn drawn_local(w: &mut World, owner: u32) -> Option<DVec3> {
    let e = ship_e(w);
    let walker = w.query::<(&RemoteWalker, &Transform)>().iter(w).find(|(r, _)| r.owner == owner).map(|(_, t)| *t)?;
    let ship = w.get::<Transform>(e)?;
    Some((ship.rotation.inverse() * (walker.translation - ship.translation)).as_dvec3())
}

pub(super) fn world_of(w: &mut World, owner: u32) -> Option<DVec3> {
    w.query::<(&RemoteWalker, &WorldPose)>().iter(w).find(|(r, _)| r.owner == owner).map(|(_, p)| p.pos)
}

pub(super) fn horizontal(a: DVec3, b: DVec3) -> f64 {
    DVec2::new(a.x - b.x, a.z - b.z).length()
}

pub(super) fn ship_agl(w: &mut World) -> f64 {
    let o = ship_frame_of(w).origin;
    planet(w).above_ground(o)
}

fn ship_rate(w: &mut World) -> f64 {
    let e = ship_e(w);
    w.get::<AngularVelocity>(e).unwrap().0.length().wide()
}

/// Turn the view onto a ship-frame point.
pub(super) fn look_at_local(w: &mut World, at: DVec3) {
    let f = ship_frame_of(w);
    let target = f.to_world(at);
    face_towards(w, target);
    with_player(w, |p| {
        let eye = p.world_pos(f) + p.world_up(f) * EYE_HEIGHT;
        p.pitch = (target - eye).normalize().dot(p.world_up(f)).clamp(-1.0, 1.0).asin();
    });
}

/// Look at the other's head, hold the view, take a picture (window runs).
fn shot_of(owner: u32, tag: &'static str, dir: &std::path::Path, windowed: bool) -> Step {
    let dir = dir.to_path_buf();
    Box::new(move |w, c| {
        if let Some(at) = drawn_local(w, owner) {
            look_at_local(w, at + DVec3::Y * 1.4);
        }
        if c.t >= 1.0 && c.v.get(tag).is_none() {
            c.v.insert(tag, 1.0);
            shot(w, c, &dir, windowed, tag);
        }
        // A software-rendered frame lags several ticks behind the script.
        c.t >= 2.0
    })
}

/// Signed change of the ship's compass heading since the last call, summed in `c.v[key]` (rad).
fn track_heading(w: &mut World, c: &mut Ctx, key: &'static str) -> f64 {
    let f = ship_frame_of(w);
    let up = planet(w).up(f.origin);
    let nose = f.rot * DVec3::NEG_Z;
    let flat = (nose - up * nose.dot(up)).normalize_or_zero();
    let sum = c.v.get(key).copied().unwrap_or(0.0);
    // While the nose is near vertical the heading says nothing.
    if flat == DVec3::ZERO {
        return sum;
    }
    let sum = match c.p.get(key) {
        Some(prev) => sum + prev.cross(flat).dot(up).atan2(prev.dot(flat)),
        None => sum,
    };
    c.v.insert(key, sum);
    c.p.insert(key, flat);
    sum
}

/// Start of the flight interval: traffic counters and an empty log.
fn begin_flight() -> Step {
    Box::new(|w, c| {
        w.insert_resource(PoseLog::default());
        let net = w.resource::<Net>();
        c.v.insert("tx0", net.st.wire_tx as f64);
        c.v.insert("rx0", net.st.wire_rx as f64);
        c.v.insert("t0", net.server_now());
        c.v.insert("t_prev", net.server_now());
        c.v.insert("shown_prev", net.playout_time());
        true
    })
}

/// Runs `step` and logs this tick. `t` is the time of the state read here: the last tick's.
fn recorded(host: bool, mut step: Step) -> Step {
    Box::new(move |w, c| {
        let (now, playout) = {
            let n = w.resource::<Net>();
            (n.server_now(), n.playout_time())
        };
        let (t, shown_t) = (c.v["t_prev"], c.v["shown_prev"]);
        let turning = ship_rate(w) > TURNING;
        if host {
            let f = ship_frame_of(w);
            let roll = (f.rot * DVec3::X).dot(planet(w).up(f.origin)).asin().to_degrees();
            for (key, side) in [("roll_port", -roll), ("roll_stbd", roll)] {
                let top = c.v.get(key).copied().unwrap_or(0.0).max(side);
                c.v.insert(key, top);
            }
            let raw = w.resource::<Net>().cabin_pose_of(GUEST);
            *c.v.entry("ticks").or_insert(0.0) += 1.0;
            // In ticks, not in `age_s`: a stalled test machine makes the last pose old, not missing.
            let same = raw.is_some_and(|r| c.v.insert("raw_t", r.t) == Some(r.t));
            let stale = if same { c.v.get("stale").copied().unwrap_or(0.0) + 1.0 } else { 0.0 };
            c.v.insert("stale", stale);
            if raw.is_none() || stale > 30.0 {
                *c.v.entry("absent").or_insert(0.0) += 1.0;
            }
            if let (Some(r), Some(d)) = (raw, drawn_local(w, GUEST)) {
                let mut log = w.resource_mut::<PoseLog>();
                log.lag.push(d.distance(r.pos));
                log.rows.push(format!("{t:.4},{shown_t:.4},{:.4},{},{:.5},{:.5},{:.5},{:.5},{:.5},{:.5}", r.t, turning as u8, d.x, d.y, d.z, r.pos.x, r.pos.y, r.pos.z));
            }
        } else {
            if w.resource::<Controls>().held.contains(&KeyCode::KeyW) {
                c.v.insert("walk_until", now + 0.4);
            }
            let walking = c.v.get("walk_until").is_some_and(|u| now < *u);
            let e = ship_e(w);
            let (aboard, p) = with_player(w, |p| (p.ship == Some(e), p.w.pos));
            let deck = w.resource::<StarterShip>().geo.main_deck;
            let off = (p.y - deck).abs();
            let worst = c.v.get("off_deck").copied().unwrap_or(0.0).max(off);
            c.v.insert("off_deck", worst);
            if !aboard {
                *c.v.entry("outside").or_insert(0.0) += 1.0;
            }
            let mut log = w.resource_mut::<PoseLog>();
            log.own.push((turning, walking, p));
            log.rows.push(format!("{t:.4},{},{},{:.5},{:.5},{:.5}", turning as u8, walking as u8, p.x, p.y, p.z));
        }
        c.v.insert("t_prev", now);
        c.v.insert("shown_prev", playout);
        step(w, c)
    })
}

/// Wraps the steps pushed since `from` in the recorder.
fn record_from(s: &mut [Step], from: usize, host: bool) {
    for slot in &mut s[from..] {
        let step = std::mem::replace(slot, Box::new(|_, _| true));
        *slot = recorded(host, step);
    }
}

/// "mean, p95, max" of lengths in m, printed in mm.
fn mm(mut v: Vec<f64>) -> String {
    if v.is_empty() {
        return "no samples".into();
    }
    v.sort_by(f64::total_cmp);
    let mean = v.iter().sum::<f64>() / v.len() as f64;
    let p95 = v[((v.len() as f64 * 0.95).ceil() as usize).clamp(1, v.len()) - 1];
    format!("mean {:.1}, p95 {:.1}, max {:.1} mm ({} ticks)", mean * 1e3, p95 * 1e3, v[v.len() - 1] * 1e3, v.len())
}

/// End of the flight interval: write the CSV, print traffic and what this side knows.
fn end_flight(host: bool, dir: &std::path::Path) -> Step {
    let dir = dir.to_path_buf();
    Box::new(move |w, c| {
        let (tx, rx, now, rate) = {
            let n = w.resource::<Net>();
            (n.st.wire_tx as f64, n.st.wire_rx as f64, n.server_now(), n.cfg.rate)
        };
        let secs = now - c.v["t0"];
        let note = |c: &mut Ctx, line: String| {
            println!("{line}");
            c.report.push(line);
        };
        note(c, format!("TRAFFIC over the flight ({secs:.1} s, IP+UDP headers in): sent {:.0} B/s, received {:.0} B/s; snapshots {rate} Hz of {} B each", (tx - c.v["tx0"]) / secs, (rx - c.v["rx0"]) / secs, net_core::snapshot::SIZE + 2 + net_core::wire::UDP_IP_OVERHEAD));
        let log = w.remove_resource::<PoseLog>().expect("flight log");
        let header = if host { "t,shown_t,raw_t,turning,x,y,z,raw_x,raw_y,raw_z" } else { "t,turning,walking,x,y,z" };
        let path = dir.join(if host { "pose_host.csv" } else { "pose_guest.csv" });
        let _ = std::fs::create_dir_all(&dir);
        let written = std::fs::write(&path, format!("{header}\n{}\n", log.rows.join("\n")));
        check(c, written.is_ok() && log.rows.len() > 600, format!("{}: {} rows written", path.display(), log.rows.len()));
        if host {
            note(c, format!("guest as displayed against its last raw snapshot: {}", mm(log.lag)));
            let (n, a) = (c.v["ticks"], c.v.get("absent").copied().unwrap_or(0.0));
            check(c, a == 0.0, format!("host: the guest is aboard the whole flight ({a} of {n} ticks without a fresh pose in the cabin)"));
            let (l, r) = (c.v["roll_port"], c.v["roll_stbd"]);
            check(c, l > 20.0 && r > 20.0, format!("host: rolled each way ({l:.0} and {r:.0} deg)"));
        } else {
            // Drift against the deck while standing in a turn, from where each standing spell began.
            let mut from = None;
            let mut drift = Vec::new();
            for (turning, walking, p) in &log.own {
                if *walking {
                    from = None;
                } else {
                    let at = *from.get_or_insert(*p);
                    if *turning {
                        drift.push(p.distance(at));
                    }
                }
            }
            let worst = drift.iter().copied().fold(0.0, f64::max);
            note(c, format!("guest's own drift against the deck, standing while the ship turns: {}", mm(drift.clone())));
            check(c, !drift.is_empty() && worst < 0.05, format!("guest: stays on its deck spot in the turns (largest {:.1} mm)", worst * 1e3));
            let (off, out) = (c.v["off_deck"], c.v.get("outside").copied().unwrap_or(0.0));
            check(c, off < 0.05 && out == 0.0, format!("guest: never left the deck (largest foot height off it {:.1} mm, {out} ticks outside)", off * 1e3));
        }
        true
    })
}

/// The ship at rest here against the pose in the other's latest snapshot.
fn ships_agree(other: u32) -> Step {
    Box::new(move |w, c| {
        let f = ship_frame_of(w);
        let theirs = w.resource::<Net>().last_ship_pose(other);
        let (d, a) = theirs.map_or((f64::NAN, f64::NAN), |(p, q)| (p.distance(f.origin), q.angle_between(f.rot).to_degrees()));
        check(c, d < 0.05 && a < 0.5, format!("ship at rest: {:.1} mm and {a:.3} deg from the other side's", d * 1e3));
        true
    })
}

/// Push the mouse sideways until the heading has changed by `deg`.
fn yaw_by(name: &'static str, deg: f64) -> Step {
    Box::new(move |w, c| {
        if c.t == 0.0 {
            begin(w, c, name);
            c.p.remove("yaw");
            c.v.remove("yaw");
        }
        let turned = track_heading(w, c, "yaw").to_degrees();
        // A positive heading change is to port: the mouse moves left.
        let done = turned * deg.signum() >= deg.abs() || c.t > 20.0;
        if !done {
            w.resource_mut::<Controls>().mouse.x += (-12.0 * deg.signum()) as f32;
            return false;
        }
        check(c, turned.abs() >= 90.0, format!("{name}: heading changed {turned:.0} deg in {:.1} s", c.t));
        end(w, c, String::new());
        true
    })
}

fn roll(name: &'static str, key: &'static [KeyCode], secs: f64) -> Step {
    hold_until(name, key, secs, |_| false)
}

/// Back over the parking spot on the thrust keys, at the parked heading.
fn fly_home() -> Step {
    Box::new(|w, c| {
        if c.t == 0.0 {
            begin(w, c, "host: fly back over the plot");
        }
        let (park, park_rot) = w.resource::<StarterShip>().park.expect("parked");
        let f = ship_frame_of(w);
        let up = planet(w).up(f.origin);
        let to = park - f.origin;
        let err = f.rot.inverse() * (to - up * to.dot(up));
        let vel = f.rot.inverse() * ship_vel(w);
        for (e, v, neg, pos) in [(err.x, vel.x, KeyCode::KeyA, KeyCode::KeyD), (err.z, vel.z, KeyCode::KeyW, KeyCode::KeyS)] {
            let want = (e * 0.7).clamp(-10.0, 10.0);
            keys(w, &[neg], want - v < -0.3);
            keys(w, &[pos], want - v > 0.3);
        }
        let nose = f.rot.inverse() * (park_rot * DVec3::NEG_Z);
        let yaw_err = (-nose.x).atan2(-nose.z);
        w.resource_mut::<Controls>().mouse.x += (-(yaw_err * 1.5).clamp(-1.0, 1.0) * c.dt / 0.002) as f32;
        let (d, v) = (err.length(), ship_vel(w).length());
        if d < 1.5 && v < 0.3 && yaw_err.abs() < 0.03 || c.t > 90.0 {
            keys(w, &[KeyCode::KeyA, KeyCode::KeyD, KeyCode::KeyW, KeyCode::KeyS], false);
            check(c, d < 3.0, format!("host: back over the plot ({d:.1} m off, {v:.2} m/s, heading off {:.1} deg)", yaw_err.to_degrees()));
            end(w, c, String::new());
            return true;
        }
        false
    })
}

pub(super) fn ramp_foot_at(w: &World, out: f64) -> DVec3 {
    let h = w.resource::<StarterShip>().geo.anchor("ramp_hinge");
    h.at + h.forward * (h.size.y + out) - DVec3::Y * h.at.y
}

fn expect_aboard(name: &'static str, main: bool) -> Step {
    Box::new(move |w, c| {
        let p = feet_local(w);
        let e = ship_e(w);
        let aboard = with_player(w, |p| p.ship == Some(e));
        let geo = &w.resource::<StarterShip>().geo;
        let y = if main { geo.main_deck } else { geo.lower_deck };
        check(c, aboard && (p.y - y).abs() < 0.05, format!("{name}: aboard {aboard}, feet y {:.3} (deck {y:.2})", p.y));
        true
    })
}

pub(super) fn host_steps(s: &mut Vec<Step>, out_dir: &std::path::Path, windowed: bool) {
    s.push(until("host: a guest joins", 240.0, |w, _| world_of(w, GUEST).is_some()));
    s.push(sees("host: the guest lowers the ramp", 240.0, Which::Ramp, Motion::Open));
    s.push(sees("host: the guest opens the service door", 240.0, Which::Door, Motion::Open));
    s.push(sees("host: the guest closes the service door", 240.0, Which::Door, Motion::Closed));
    s.push(until("host: sees the guest standing in the mess", 240.0, |w, c| {
        let mess = anchor(w, "mess");
        let there = w.resource::<Net>().cabin_pose_of(GUEST).is_some_and(|p| horizontal(p.pos, mess) < 0.8 && (p.pos.y - mess.y).abs() < 0.1);
        // Arrived, not passing through.
        let since = *c.v.entry("there").or_insert(c.t);
        if !there {
            c.v.insert("there", c.t);
        }
        there && c.t - since > 0.5
    }));
    s.push(go_to("host: apron to ramp foot", |w| ramp_foot_at(w, 0.8), 0.6));
    s.push(go_to("host: up the ramp", |w| anchor(w, "cargo_bay") + DVec3::Z * 3.0, 0.6));
    s.push(go_to("host: to the stair", |w| anchor(w, "stair_foot"), 0.5));
    s.push(go_to("host: up the stair", |w| anchor(w, "stair_top"), 0.5));
    s.push(go_to("host: to the guest in the mess", |_| HOST_SPOT, 0.3));
    s.push(shot_of(GUEST, "host-sees-guest-mess", out_dir, windowed));
    s.push(wait(1.5));
    s.push(go_to("host: back to the gallery", |w| anchor(w, "stair_top") - DVec3::Z * 1.0, 0.5));
    s.push(go_to("host: down the stair", |w| anchor(w, "stair_foot") + DVec3::Z * 0.6, 0.5));
    close_from_inside(s, "host: to the stern panel");
    s.push(sees("host: the ramp is closed", 5.0, Which::Ramp, Motion::Closed));
    s.push(go_to("host: back to the stair", |w| anchor(w, "stair_foot"), 0.5));
    s.push(go_to("host: up the stair again", |w| anchor(w, "stair_top"), 0.5));
    s.push(go_to("host: to the helm", |w| anchor(w, "seat_stand"), 0.4));
    s.extend(tap_f("host: sit", true));
    s.push(begin_flight());
    let from = s.len();
    s.push(hold_until("host: take off (Space)", &[KeyCode::Space], 10.0, |w| ship_agl(w) > 35.0));
    s.push(wait(2.0));
    s.push(hold_until("host: forward (W)", &[KeyCode::KeyW], 2.0, |_| false));
    s.push(yaw_by("host: half turn to port", 180.0));
    s.push(roll("host: roll left (Q)", &[KeyCode::KeyQ], 0.8));
    s.push(roll("host: roll right (E)", &[KeyCode::KeyE], 1.6));
    s.push(roll("host: roll left again (Q)", &[KeyCode::KeyQ], 0.8));
    s.push(aim("host: level", 0.0, 4.0));
    s.push(wait(1.0));
    s.push(yaw_by("host: half turn back to starboard", -180.0));
    s.push(aim("host: level again", 0.0, 4.0));
    s.push(hold_until("host: brake (X)", &[KeyCode::KeyX], 20.0, |w| ship_vel(w).length() < 0.5));
    // Time for the guest to finish its walk on the deck.
    s.push(wait(3.0));
    s.push(fly_home());
    s.push(land("host: land (Ctrl)"));
    s.push(wait(2.0));
    record_from(s, from, true);
    s.push(Box::new(|w, c| {
        let (agl, v) = (ship_agl(w), ship_vel(w).length());
        check(c, agl < 0.5 && v < 0.1, format!("host: landed ({agl:.2} m above ground, {v:.3} m/s)"));
        true
    }));
    s.push(end_flight(true, out_dir));
    s.extend(tap_f("host: stand up", false));
    s.push(sees("host: the guest lowers the ramp after landing", 120.0, Which::Ramp, Motion::Open));
    s.push(wait(0.5));
    s.push(ships_agree(GUEST));
    s.push(until("host: sees the guest leave the cabin and stand on the ground", 120.0, |w, c| {
        let inside = w.resource::<Net>().cabin_pose_of(GUEST).is_some();
        let Some(p) = world_of(w, GUEST) else { return false };
        let local = ship_frame_of(w).to_local(p);
        // Past the foot of the ramp.
        let foot = ramp_foot_at(w, 1.0).z;
        let down = !inside && planet(w).above_ground(p) < 0.3 && local.z > foot;
        let since = *c.v.entry("down").or_insert(c.t);
        if !down {
            c.v.insert("down", c.t);
        }
        down && c.t - since > 0.5
    }));
    // The guest waits for this: the pilot walking off says it was seen.
    s.push(go_to("host: helm to the gallery", |w| anchor(w, "stair_top"), 0.5));
    s.push(wait(5.0));
}

pub(super) fn guest_steps(s: &mut Vec<Step>, out_dir: &std::path::Path, windowed: bool) {
    s.push(until("guest: joined, the host's ship and walker are there", 240.0, |w, _| w.resource::<Net>().posed(HOST) && world_of(w, HOST).is_some()));
    s.push(wait(1.0));
    s.push(Box::new(|w, c| {
        let p = player_world(w);
        let agl = planet(w).above_ground(p);
        let (aboard, grounded) = with_player(w, |p| (p.ship.is_some(), p.w.grounded));
        check(c, !aboard && grounded && agl.abs() < 0.3, format!("guest: starts on the apron (aboard {aboard}, grounded {grounded}, {agl:.2} m above ground)"));
        true
    }));
    lower_from_outside(s, "guest: apron to the outside stern panel");
    s.push(sees("guest: the ramp is down", 5.0, Which::Ramp, Motion::Open));
    s.push(go_to("guest: apron to ramp foot", |w| ramp_foot_at(w, 0.8), 0.6));
    s.push(go_to("guest: over the ramp into the bay", |w| anchor(w, "cargo_bay") + DVec3::Z * 3.0, 0.6));
    s.push(expect_aboard("guest: in the bay", false));
    s.push(go_to("guest: to the service door", |w| anchor(w, "door_service") + DVec3::new(0.5, 0.0, 1.2), 0.3));
    s.push(press("guest: door panel (aft): open", |m| m.door_aft));
    s.push(wait_leaf("guest: service door open", Which::Door, Motion::Open, DOOR_TRAVEL_S + 2.0));
    s.push(go_to("guest: into the service space", |w| anchor(w, "reactor_service"), 0.4));
    s.push(expect_aboard("guest: in the service space", false));
    s.push(go_to("guest: back through the door", |w| anchor(w, "door_service") + DVec3::Z * 1.5, 0.3));
    s.push(go_to("guest: beside the door panel", |w| anchor(w, "door_service") + DVec3::new(0.5, 0.0, 1.2), 0.3));
    s.push(press("guest: door panel (aft): close", |m| m.door_aft));
    s.push(sees("guest: the service door is closed", DOOR_TRAVEL_S + 2.0, Which::Door, Motion::Closed));
    s.push(go_to("guest: aft in the bay", |w| anchor(w, "cargo_bay") + DVec3::Z * 3.0, 0.6));
    s.push(go_to("guest: to the stair", |w| anchor(w, "stair_foot"), 0.5));
    s.push(go_to("guest: up the stair", |w| anchor(w, "stair_top"), 0.5));
    s.push(go_to("guest: to the mess", |w| anchor(w, "mess"), 0.3));
    s.push(expect_aboard("guest: in the mess", true));
    s.push(until("guest: the host comes to the mess", 240.0, |w, _| drawn_local(w, HOST).is_some_and(|p| horizontal(p, HOST_SPOT) < 0.5)));
    s.push(shot_of(HOST, "guest-sees-host-mess", out_dir, windowed));
    s.push(sees("guest: the host raises the ramp", 120.0, Which::Ramp, Motion::Closed));
    s.push(until("guest: the ship takes off", 120.0, |w, _| ship_agl(w) > 3.0));
    s.push(begin_flight());
    let from = s.len();
    // Stand through the first half turn and the rolls; walk when the ship turns back.
    s.push(until("guest: the ship turns, then turns back", 90.0, |w, c| {
        let h = track_heading(w, c, "h").abs().to_degrees();
        let top = c.v.get("h_top").copied().unwrap_or(0.0).max(h);
        c.v.insert("h_top", top);
        top > 90.0 && h < top - 25.0
    }));
    s.push(go_to("guest: walks towards the bridge in the turn", |_| PORTAL_SPOT, 0.3));
    let dir = out_dir.to_path_buf();
    s.push(Box::new(move |w, c| {
        let seat = anchor(w, "seat");
        look_at_local(w, seat + DVec3::Y * 1.0);
        if c.t >= 1.0 && c.v.get("pilot_shot").is_none() {
            c.v.insert("pilot_shot", 1.0);
            shot(w, c, &dir, windowed, "guest-sees-pilot-in-flight");
        }
        c.t >= 1.5
    }));
    s.push(go_to("guest: back to the mess", |w| anchor(w, "mess"), 0.3));
    s.push(until("guest: landed and the pilot has stood up", 180.0, |w, c| {
        let seat = anchor(w, "seat");
        let still = ship_agl(w) < 0.5 && ship_vel(w).length() < 0.05 && drawn_local(w, HOST).is_some_and(|p| horizontal(p, seat) > 0.8);
        let since = *c.v.entry("still").or_insert(c.t);
        if !still {
            c.v.insert("still", c.t);
        }
        still && c.t - since > 1.0
    }));
    record_from(s, from, false);
    s.push(end_flight(false, out_dir));
    s.push(ships_agree(HOST));
    s.push(go_to("guest: to the gallery", |w| anchor(w, "stair_top") - DVec3::Z * 1.0, 0.5));
    s.push(go_to("guest: down the stair", |w| anchor(w, "stair_foot") + DVec3::Z * 0.6, 0.5));
    lower_from_inside(s, "guest: to the stern panel (landed)");
    s.push(sees("guest: the ramp is down again", 5.0, Which::Ramp, Motion::Open));
    s.push(go_to("guest: to the ramp head", |w| {
        let h = w.resource::<StarterShip>().geo.anchor("ramp_hinge");
        h.at - h.forward
    }, 0.5));
    s.push(go_to("guest: down the ramp onto the ground", |w| ramp_foot_at(w, 4.0), 0.6));
    s.push(wait(0.5));
    s.push(Box::new(|w, c| {
        let p = player_world(w);
        let agl = planet(w).above_ground(p);
        let (aboard, grounded) = with_player(w, |p| (p.ship.is_some(), p.w.grounded));
        check(c, !aboard && grounded && agl.abs() < 0.3, format!("guest: out on the ground (aboard {aboard}, grounded {grounded}, {agl:.2} m above ground)"));
        true
    }));
    s.push(until("guest: the host has seen it (walks off the helm)", 120.0, |w, _| {
        let top = anchor(w, "stair_top");
        drawn_local(w, HOST).is_some_and(|p| horizontal(p, top) < 1.0)
    }));
    s.push(wait(1.0));
}

/// The apron case `name` as this process has it, and its network id.
pub(super) fn apron_case(w: &mut World, name: &str) -> Option<(Entity, u32)> {
    w.query::<(Entity, &ApronCase, &CrateId)>().iter(w).find(|(_, t, _)| t.0 == name).map(|(e, _, id)| (e, id.0))
}

/// Who the book says holds case `name`.
fn holder(w: &mut World, name: &str) -> Option<u32> {
    let (_, id) = apron_case(w, name)?;
    w.query::<&CrateId>().iter(w).find(|i| i.0 == id).and_then(|i| w.resource::<CrateNet>().book.holder(i.0))
}

pub(super) fn secured(w: &mut World, name: &str) -> bool {
    apron_case(w, name).is_some_and(|(e, _)| w.get::<Secured>(e).is_some())
}

fn said(w: &World, text: &str) -> bool {
    w.resource::<Gameplay>().shown.iter().any(|l| l.text.contains(text))
}

fn delivery_setup(s: &mut Vec<Step>) {
    s.push(Box::new(|w, _| {
        let mut dl = delivery::Dl::default();
        dl.secure = true;
        w.insert_resource(dl);
        true
    }));
}

/// Keeps what this side sees of the two cases once both are in the ship after the flight.
fn note_conditions() -> Step {
    Box::new(|w, c| {
        for (key, name) in [("small", "case_small"), ("medium", "case_medium")] {
            let cond = apron_case(w, name).and_then(|(e, _)| w.get::<Crate>(e)).map_or(f64::NAN, |k| k.condition);
            c.v.insert(key, cond);
        }
        let n = delivery::cargo_count(w);
        check(c, n == 2 && c.v["small"].is_finite() && c.v["medium"].is_finite(), format!("after the landing: {n} cases, conditions {:.3} and {:.3}", c.v["small"], c.v["medium"]));
        true
    })
}

/// What this side has at the end, in one line both sides must print alike.
fn final_line() -> Step {
    Box::new(|w, c| {
        let flow = w.resource::<Flow>();
        let receipt = match flow.receiver() {
            Some(ReceiverView::Receipt(r)) => Some(r.clone()),
            _ => None,
        };
        let order = match (&flow.desk, flow.dispatch()) {
            (DeskAction::Next, Some(DispatchView::Paid { .. })) => "paid",
            _ => "not paid",
        };
        let cases = delivery::cargo_count(w);
        let line = format!(
            "FINAL cases_left={cases} small={:.3} medium={:.3} order={order} total={} base={} bonus={} fragile={:.3}",
            c.v["small"],
            c.v["medium"],
            receipt.as_ref().map_or(-1, |r| r.total),
            receipt.as_ref().map_or(-1, |r| r.base),
            receipt.as_ref().map_or(-1, |r| r.bonus),
            receipt.as_ref().and_then(|r| r.fragile_condition).unwrap_or(f64::NAN),
        );
        check(c, cases == 0 && order == "paid" && receipt.is_some_and(|r| r.total > 0), line.clone());
        println!("{line}");
        c.report.push(line);
        true
    })
}

pub(super) fn delivery_host_steps(s: &mut Vec<Step>) {
    delivery_setup(s);
    s.push(until("host: a guest joins", 240.0, |w, _| world_of(w, GUEST).is_some()));
    s.push(until("host: the guest accepts the order", 240.0, |w, c| {
        c.v.insert("wallet0", delivery::wallet(w) as f64);
        matches!(w.resource::<Flow>().desk, DeskAction::Running { .. })
    }));
    s.push(sees("host: the guest lowers the ramp", 240.0, Which::Ramp, Motion::Open));
    delivery::pick_on_apron(s, "case_medium");
    s.push(until("host: both carry a case", 120.0, |w, _| holder(w, "case_medium") == Some(HOST) && holder(w, "case_small") == Some(GUEST)));
    // The guest goes up first.
    s.push(until("host: the guest is in the bay with its case", 120.0, |w, _| {
        let bay = anchor(w, "cargo_bay");
        w.resource::<Net>().cabin_pose_of(GUEST).is_some_and(|p| p.pos.z < bay.z + 2.0)
    }));
    delivery::load(s, "case_medium", "aft");
    s.push(until("host: both cases are secured", 120.0, |w, _| secured(w, "case_small") && secured(w, "case_medium")));
    s.push(until("host: the guest is up in the mess", 120.0, |w, _| {
        let mess = anchor(w, "mess");
        w.resource::<Net>().cabin_pose_of(GUEST).is_some_and(|p| horizontal(p.pos, mess) < 1.0 && (p.pos.y - mess.y).abs() < 0.1)
    }));
    close_from_inside(s, "host: to the stern panel");
    s.push(sees("host: the ramp is closed", 5.0, Which::Ramp, Motion::Closed));
    delivery::to_seat(s);
    s.push(delivery::fly("host: fly to the relay", delivery::Dest::Site("apron")));
    delivery::seat_to_bay(s);
    s.push(sees("host: the guest lowers the ramp at the relay", 180.0, Which::Ramp, Motion::Open));
    s.push(note_conditions());
    delivery::release_one(s, "case_medium", "aft", 0.6);
    s.push(until("host: the guest has handed in its case", 240.0, |w, _| apron_case(w, "case_small").is_none()));
    delivery::carry_in(s, "case_medium", "aft");
    s.push(until("host: the receipt", 30.0, |w, _| matches!(w.resource::<Flow>().receiver(), Some(ReceiverView::Receipt(_)))));
    s.push(wait(1.0));
    s.push(final_line());
    s.push(Box::new(|w, c| {
        let delta = delivery::wallet(w) - c.v["wallet0"] as i64;
        let total = match w.resource::<Flow>().receiver() {
            Some(ReceiverView::Receipt(r)) => r.total,
            _ => -1,
        };
        check(c, delta == total, format!("host: the wallet changed once, by the receipt's total ({delta} == {total})"));
        true
    }));
    // The guest reads its own end state first.
    s.push(wait(5.0));
}

/// The guest sets the held case on `spot` and presses F as soon as the prompt offers to secure.
fn guest_load(s: &mut Vec<Step>, name: &'static str, spot: &'static str) {
    s.push(delivery::walk_ship("carry: to the ramp foot", delivery::ramp_foot, 0.6, 25.0));
    s.push(delivery::walk_ship("carry: up the ramp into the bay", |w| anchor(w, "cargo_bay") + DVec3::Z * 3.0, 0.6, 25.0));
    guest_secure(s, name, spot);
}

/// The second half of `guest_load`: from in the bay, to the spot, set down and secure.
pub(super) fn guest_secure(s: &mut Vec<Step>, name: &'static str, spot: &'static str) {
    s.push(delivery::walk_ship("carry: to the spot", move |w| delivery::approach(w, spot), 0.3, 20.0));
    s.push(Box::new(move |w, _| {
        let r = delivery::rails(w);
        let at = r.spots.iter().find(|s| s.id == spot).unwrap().floor() + DVec3::new(0.0, 0.35, -0.45);
        let f = ship_frame_of(w);
        look_at(w, f.to_world(at));
        true
    }));
    s.push(wait(0.6));
    s.push(Box::new(|w, _| {
        tap(w, KeyCode::KeyF);
        true
    }));
    s.push(Box::new(move |w, c| {
        let Some((e, _)) = apron_case(w, name) else { return false };
        if held(w).is_none() {
            let at = delivery::crate_pos(w, e).unwrap();
            look_at(w, at);
        }
        let p = prompt(w);
        let offers = held(w).is_none() && p.to_lowercase().contains("secure");
        if offers || c.t > 3.0 {
            check(c, offers, format!("guest: F secures, {:.2} s after setting down (prompt \"{p}\")", c.t));
            tap(w, KeyCode::KeyF);
            return true;
        }
        false
    }));
    // Latched at once and never back.
    s.push(Box::new(move |w, c| {
        if c.t == 0.0 {
            c.v.remove("latched");
        }
        let on = secured(w, name);
        if on {
            c.v.entry("latched").or_insert(c.t);
        }
        let back = !on && c.v.contains_key("latched");
        if back || c.t > 2.0 {
            let refused = said(w, "Still moving");
            check(c, on && !back && !refused, format!("guest: {name} stays secured (rolled back {back}, refused {refused})"));
            return true;
        }
        false
    }));
}

pub(super) fn delivery_guest_steps(s: &mut Vec<Step>) {
    delivery_setup(s);
    s.push(until("guest: joined, the host's ship, walker and order are there", 240.0, |w, _| w.resource::<Net>().posed(HOST) && world_of(w, HOST).is_some() && matches!(w.resource::<Flow>().desk, DeskAction::Accept(_))));
    s.push(wait(1.0));
    delivery::to_counter(s);
    s.extend(delivery::desk_f("guest: F takes the order at the counter", "Accept", |w| matches!(w.resource::<Flow>().desk, DeskAction::Running { .. })));
    s.push(until("guest: the map shows the way", 5.0, |w, _| w.resource::<crate::map::MapRoute>().destination.is_some()));
    lower_from_outside(s, "guest: to the outside stern panel");
    s.push(sees("guest: the ramp is down", 5.0, Which::Ramp, Motion::Open));
    delivery::pick_on_apron(s, "case_small");
    s.push(until("guest: both carry a case", 120.0, |w, _| holder(w, "case_medium") == Some(HOST) && holder(w, "case_small") == Some(GUEST)));
    guest_load(s, "case_small", "fore");
    s.push(go_to("guest: to the stair", |w| anchor(w, "stair_foot"), 0.5));
    s.push(go_to("guest: up the stair", |w| anchor(w, "stair_top"), 0.5));
    s.push(go_to("guest: to the mess", |w| anchor(w, "mess"), 0.3));
    s.push(sees("guest: the host raises the ramp", 240.0, Which::Ramp, Motion::Closed));
    s.push(until("guest: the ship takes off", 180.0, |w, _| ship_agl(w) > 3.0));
    s.push(until("guest: landed and the pilot has stood up", 420.0, |w, c| {
        let seat = anchor(w, "seat");
        let still = ship_agl(w) < 1.0 && ship_vel(w).length() < 0.05 && drawn_local(w, HOST).is_some_and(|p| horizontal(p, seat) > 0.8);
        let since = *c.v.entry("still").or_insert(c.t);
        if !still {
            c.v.insert("still", c.t);
        }
        still && c.t - since > 1.0
    }));
    s.push(go_to("guest: to the gallery", |w| anchor(w, "stair_top") - DVec3::Z * 1.0, 0.5));
    s.push(go_to("guest: down the stair", |w| anchor(w, "stair_foot") + DVec3::Z * 0.6, 0.5));
    lower_from_inside(s, "guest: to the stern panel (landed)");
    s.push(sees("guest: the ramp is down again", 5.0, Which::Ramp, Motion::Open));
    s.push(note_conditions());
    delivery::release_one(s, "case_small", "fore", 0.6);
    delivery::carry_in(s, "case_small", "fore");
    s.push(until("guest: the host has handed in the other", 240.0, |w, _| matches!(w.resource::<Flow>().receiver(), Some(ReceiverView::Receipt(_)))));
    s.push(wait(1.0));
    s.push(final_line());
}

/// Paired --offscreen --perf review. Direct cuts replace the flights. Each process draws
/// its own network state and the guest operates the receiver through the normal F action.
pub(super) fn free_views(s: &mut Vec<Step>, shot: &dyn Fn(&'static str) -> Step, host: bool) {
    use crate::home_run::{flow::Salvage, relay::RelayWorld};
    use crate::starter_ship::wreck::wreck;
    let record = |s: &mut Vec<Step>, name: &'static str| {
        s.push(wait(2.0));
        s.push(Box::new(move |w, c| {
            use crate::frame_cost::{FrameSpikes, percentile};
            if c.t == 0. {
                begin(w, c, name);
                let mut frames = w.resource_mut::<FrameSpikes>();
                frames.all.clear();
                frames.keep_all = true;
            }
            if c.t < 3. { return false }
            let mut frames = w.resource_mut::<FrameSpikes>();
            frames.keep_all = false;
            let mut waits: Vec<_> = frames.all.iter().map(|f| f.cost.gpu_ms).filter(|ms| *ms > 0.).collect();
            waits.sort_by(f64::total_cmp);
            if !waits.is_empty() {
                c.report.push(format!("{name}: GPU wait n {}, p50 {:.2}, p95 {:.2} ms", waits.len(), percentile(&waits, 0.5), percentile(&waits, 0.95)));
            }
            end(w, c, format!("wallet {}, prompt {:?}", delivery::wallet(w), prompt(w)));
            true
        }));
        s.push(shot(name));
        s.push(wait(0.7));
    };
    s.push(until("joined at apron", 90., move |w, _| {
        world_of(w, if host { GUEST } else { HOST }).is_some() && delivery::cargo_count(w) == 5
    }));
    s.push(Box::new(move |w, c| {
        let f = ship_frame_of(w);
        if let Some(mut sun) = w.get_resource_mut::<crate::daynight::Sun>() {
            sun.fixed = Some(f.rot * DVec3::new(-0.6, 0.7, 0.4).normalize());
        }
        if !host { place_walker(w, f.to_world(DVec3::new(-6., 0., 28.))); }
        look_at(w, f.to_world(DVec3::new(0., 3., 12.)));
        c.v.insert("start", delivery::wallet(w) as f64);
        check(c, !matches!(w.resource::<Flow>().desk, DeskAction::Running { .. }), "no accepted order".into());
        true
    }));
    record(s, "apron");
    s.push(Box::new(move |w, c| {
        let site = wreck(w.resource::<PlanetRes>()).expect("Ridge terrain");
        let eye = site.pos + site.rot * DVec3::new(if host { 28. } else { 25. }, 33., 140.);
        place_walker(w, eye);
        let aim = site.pos + site.rot * DVec3::new(0., 20., -12.);
        look_at(w, aim);
        w.resource_mut::<ViewState>().look = Some((eye, walker_core::look_rot((aim - eye).normalize(), site.rot * DVec3::Y)));
        c.report.push("DIRECT: approach camera, ship parked at home".into());
        true
    }));
    record(s, "sighting");
    s.push(Box::new(move |w, _| {
        w.resource_mut::<ViewState>().look = None;
        let f = ship_frame_of(w);
        place_walker(w, f.to_world(DVec3::new(if host { 7. } else { -6. }, 0., 31.)));
        true
    }));
    s.push(wait(1.));
    if host {
        lower_from_outside(s, "walk to stern control");
        s.push(Box::new(|w, c| {
            let f = ship_frame_of(w);
            let at = delivery::ramp_out(w);
            let (id, mut k, _) = w.query::<(&CrateId, &mut Crate, &Salvage)>().iter_mut(w)
                .find(|(_, _, flag)| flag.0.as_str() == "salvage:ridge:left").unwrap();
            c.v.insert("find", id.0 as f64);
            k.body.pos = f.to_world(at + DVec3::Y * 0.5);
            k.body.wake();
            place_walker(w, f.to_world(at + DVec3::Z * 1.2));
            c.report.push("DIRECT: one wreck case and carrier placed at ramp foot".into());
            true
        }));
        s.push(wait(1.5));
        s.push(Box::new(|w, c| {
            let (_, k) = w.query::<(&CrateId, &Crate)>().iter(w).find(|(id, _)| id.0 as f64 == c.v["find"]).unwrap();
            look_at(w, k.body.pos);
            true
        }));
        s.push(wait(0.3));
        s.push(Box::new(|w, _| { tap(w, KeyCode::KeyF); true }));
        s.push(until("host carries the find", 3., |w, c| {
            held(w).and_then(|e| w.get::<CrateId>(e)).is_some_and(|id| id.0 as f64 == c.v["find"])
        }));
        s.push(delivery::walk_ship("carry to ramp", delivery::ramp_foot, 0.5, 10.));
        s.push(delivery::walk_ship("carry up ramp", delivery::ramp_head, 0.4, 10.));
        s.push(Box::new(|w, _| { with_player(w, |p| p.pitch = -0.4); true }));
    } else {
        s.push(sees("watch ramp open", 60., Which::Ramp, Motion::Open));
        s.push(Box::new(|w, _| {
            let f = ship_frame_of(w);
            super::cargo::walker_in_cabin(w, DVec3::new(2.2, 1.25, 10.4));
            look_at(w, f.to_world(DVec3::new(0., 2.3, 12.9)));
            true
        }));
        s.push(until("guest sees carrier board", 40., |w, _| {
            world_of(w, HOST).is_some_and(|at| ship_frame_of(w).to_local(at).z < 14.)
        }));
    }
    record(s, "loading");
    if host {
        s.push(wait(1.));
        s.push(Box::new(|w, _| { tap(w, KeyCode::KeyF); true }));
        s.push(until("released", 3., |w, _| held(w).is_none()));
    }
    s.push(Box::new(move |w, c| {
        let relay = w.resource::<RelayWorld>();
        let (intake, screen, desk) = (relay.receiver.pos, relay.screen.pos, relay.receiver_use);
        if host {
            let (_, mut k) = w.query::<(&CrateId, &mut Crate)>().iter_mut(w).find(|(id, _)| id.0 as f64 == c.v["find"]).unwrap();
            k.ship = None;
            k.body.pos = intake;
            k.body.vel = DVec3::ZERO;
            k.body.wake();
        }
        place_walker(w, desk.pos + desk.rot * if host { DVec3::new(2., 0., -2.6) } else { DVec3::ZERO });
        look_at(w, if host { (intake + screen) * 0.5 } else { screen });
        c.report.push("DIRECT: cut to relay, released find placed in receiver".into());
        true
    }));
    s.push(until("offer visible", 40., |w, _| w.resource::<Flow>().salvage_offer() > 0));
    record(s, "offer");
    if !host {
        s.push(wait(1.));
        s.push(Box::new(|w, _| { tap(w, KeyCode::KeyF); true }));
    }
    s.push(until("guest sold find", 10., |w, c| delivery::wallet(w) > c.v["start"] as i64 && delivery::cargo_count(w) == 4));
    record(s, "sale");
}
