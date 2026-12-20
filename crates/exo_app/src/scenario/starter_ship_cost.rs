//! `cabin_cost` (#372): the same short script on whatever ship the run has, so the original
//! Kackfass-1 cabin (`--scenario=cabin_cost`, normal start) and the starter hull
//! (`--scenario=cabin_cost --trial=starter_ship`) are measured alike: warm-up, then 20 s seated at
//! rest, 20 s of forward flight on the controls, the return, 20 s at rest after it. Per leg it
//! reports the fixed step and Avian's share of it (p50/p95, sample count) and the counts that a
//! hull can raise (entities, colliders, meshes, materials). Nothing is asserted but finiteness:
//! the NAS is shared and timings there are noise; a headless run says nothing about GPU cost.
use super::starter_ship_verify::{note, shortcut};
use super::*;
use crate::frame_cost::{percentile, FrameRec, FrameSpikes};
use crate::ship::Helm;

const LEG_S: f64 = 20.0;
const WARM_S: f64 = 8.0;

fn pct(v: &mut [f64]) -> (usize, f64, f64) {
    v.sort_by(f64::total_cmp);
    (v.len(), percentile(v, 0.5), percentile(v, 0.95))
}

fn counts(w: &mut World) -> String {
    let e = ship_e(w);
    let ents = w.entities().count_spawned();
    let colliders = w.query::<&Collider>().iter(w).count();
    let ship_colliders = w.query::<&ColliderOf>().iter(w).filter(|o| o.body == e).count();
    let crates = w.query::<&crate::cargo::Crate>().iter(w).count();
    let mesh_ents = w.query_filtered::<(), With<Mesh3d>>().iter(w).count();
    let meshes = w.get_resource::<Assets<Mesh>>().map(|a| a.len().to_string()).unwrap_or("n/a".into());
    let mats = w.get_resource::<Assets<StandardMaterial>>().map(|a| a.len().to_string()).unwrap_or("n/a".into());
    // The ship's own share: mesh entities under the ship and the distinct materials they use.
    let (mut ship_meshes, mut ship_mats) = (0usize, std::collections::HashSet::new());
    let mut stack = vec![e];
    while let Some(x) = stack.pop() {
        if w.get::<Mesh3d>(x).is_some() {
            ship_meshes += 1;
        }
        if let Some(m) = w.get::<MeshMaterial3d<StandardMaterial>>(x) {
            ship_mats.insert(m.0.id());
        }
        if let Some(ch) = w.get::<Children>(x) {
            stack.extend(ch.iter());
        }
    }
    let n_mats = ship_mats.len();
    let (parked, grounded) = w.get::<Ship>(e).map(|s| (s.parked, s.grounded)).unwrap_or_default();
    let body = w.get::<RigidBody>(e).map(|b| format!("{b:?}")).unwrap_or("none".into());
    let agl = above_ground(w);
    let rss = crate::perf::rss_mb().map(|m| format!("{m:.0}")).unwrap_or("n/a".into());
    format!("entities {ents}, colliders {colliders} (ship {ship_colliders}), cases {crates}, mesh entities {mesh_ents}, mesh assets {meshes}, material assets {mats}, ship mesh entities {ship_meshes} with {n_mats} materials, rss {rss} MB | ship {body}, parked {parked}, grounded {grounded}, {agl:.2} m above ground")
}

/// One measured leg: `input` runs every tick (`c.t`), frames are collected for `secs`.
fn leg(name: &'static str, secs: f64, input: fn(&mut World, f64)) -> Step {
    Box::new(move |w, c| {
        if c.t == 0.0 {
            begin(w, c, name);
            w.resource_mut::<FrameSpikes>().reset();
            c.p.insert("from", ship_frame_of(w).origin);
        }
        input(w, c.t);
        if c.t < secs {
            return false;
        }
        let frames: Vec<FrameRec> = std::mem::take(&mut w.resource_mut::<FrameSpikes>().all);
        let mut fixed: Vec<f64> = frames.iter().filter(|f| f.cost.fixed.n > 0).map(|f| f.cost.fixed.ms / f.cost.fixed.n as f64).collect();
        let mut phys: Vec<f64> = frames.iter().filter(|f| f.cost.fixed.n > 0).map(|f| (f.cost.phys.iter().sum::<f64>() + f.cost.prep_ms + f.cost.wb_ms) / f.cost.fixed.n as f64).collect();
        let mut main: Vec<f64> = frames.iter().map(|f| f.main_ms).collect();
        let finite = frames.iter().all(|f| f.main_ms.is_finite() && f.cost.fixed.ms.is_finite());
        let (n, f50, f95) = pct(&mut fixed);
        let (_, p50, p95) = pct(&mut phys);
        let (m, m50, m95) = pct(&mut main);
        let moved = ship_frame_of(w).origin.distance(c.p["from"]);
        let line = format!("COST {name}: fixed step p50 {f50:.3} p95 {f95:.3} ms (n {n}), avian p50 {p50:.3} p95 {p95:.3} ms, main frame p50 {m50:.3} p95 {m95:.3} ms (n {m}), ship moved {moved:.0} m | {}", counts(w));
        end(w, c, line);
        check(c, finite && ship_frame_of(w).origin.is_finite(), format!("{name}: timings and ship pose finite"));
        true
    })
}

pub(super) fn cost_steps(s: &mut Vec<Step>, windowed: bool) {
    // A window run here is for the counts (lavapipe timings mean nothing): short legs.
    let leg_s = if windowed { 4.0 } else { LEG_S };
    s.push(Box::new(move |w, c| {
        w.resource_mut::<FrameSpikes>().keep_all = true;
        let f = ship_frame_of(w);
        c.p.insert("park", f.origin);
        c.p.insert("park_fwd", f.rot * DVec3::NEG_Z);
        let trial = w.get_resource::<crate::starter_ship::StarterShip>().is_some();
        note(c, format!("COST ship: {} | build: debug, dynamic, {} | {}", if trial { "starter hull (--trial=starter_ship)" } else { "original Kackfass-1 cabin (normal start)" }, if windowed { "windowed, lavapipe software Vulkan (render cost not representative)" } else { "headless (no rendering)" }, counts(w)));
        true
    }));
    s.push(leg("cost: warm-up", if windowed { 20.0 } else { WARM_S }, |_, _| {}));
    // Same shortcut on both ships: the walker set at the helm's stand spot, then F.
    s.push(Box::new(|w, c| {
        let e = ship_e(w);
        let fr = ship_frame_of(w);
        let v = ship_vel(w);
        let stand = w.get::<Helm>(e).map(|h| h.stand).unwrap_or(Helm::KACKFASS_1.stand);
        with_player(w, |p| {
            if p.ship.is_none() {
                p.w.change_frame(&Frame::IDENTITY, &fr, -v);
                p.ship = Some(e);
            }
            p.w.pos = stand + DVec3::Y * 0.02;
            p.w.halt();
        });
        shortcut(c, "walker set at the helm's stand spot (both ships alike)");
        true
    }));
    s.push(wait(0.5));
    s.extend(sit());
    s.push(Box::new(|w, c| {
        let seated = with_player(w, |p| p.seated);
        check(c, seated, format!("cost: seated {seated}"));
        true
    }));
    s.push(leg("cost: seated at rest", leg_s, |_, _| {}));
    s.push(hold_until("cost: climb to 150 m (Space + Shift)", &[KeyCode::Space, KeyCode::ShiftLeft], 60.0, |w| above_ground(w) > 150.0));
    s.push(leg("cost: forward flight (W)", LEG_S, |w, t| keys(w, &[KeyCode::KeyW], t < LEG_S - 0.1)));
    s.push(hold_until("cost: brake (X)", &[KeyCode::KeyX], 40.0, |w| ship_vel(w).length() < 0.5));
    s.push(Box::new(|w, c| {
        let park = c.p["park"];
        let up = planet(w).up(park);
        teleport_ship(w, park + up * 30.0, super::starter_ship_verify::level_rot(up, c.p["park_fwd"]));
        shortcut(c, "returned by teleport 30 m above the start spot (both ships alike)");
        true
    }));
    s.push(hold_until("cost: descend (Ctrl)", &[KeyCode::ControlLeft], 40.0, |w| {
        let e = ship_e(w);
        w.get::<Ship>(e).unwrap().grounded || above_ground(w) < 0.3
    }));
    s.push(wait(3.0));
    s.push(leg("cost: at rest after the return", leg_s, |_, _| {}));
    s.push(Box::new(|_, c| {
        note(c, "COST caveat: debug build on a shared NAS (load 5-8 on 8 cores): compare only runs from the same session, repeat for spread; GPU time UNKNOWN (no GPU here)".into());
        true
    }));
}
