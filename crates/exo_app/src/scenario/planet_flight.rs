//! `planet-flight`: a repeatable flight for frame spikes on a big planet.
use super::flight_path::{HeightPath, STEP};
use super::*;
use crate::frame_cost::{summary, FrameRec, FrameSpikes};
use planet_core::layout::Code;
use std::sync::{Arc, Mutex};

/// Set by `--flight-regions`: legs through the badlands, the needles and a massif follow.
#[derive(Resource)]
pub struct FlightRegions;

/// Metres the leg through a region covers, and its height over the ground.
const REGION_SPEED: f64 = 150.0;
const REGION_SECS: f64 = 20.0;

/// A leg across the middle of the largest region of this kind, if the planet has one.
fn region_leg(planet: &PlanetRes, name: &'static str, code: Code) -> Option<Leg> {
    let (_, centre, _) = planet.pgen.regions.spots(code).max_by(|a, b| a.2.total_cmp(&b.2))?;
    let centre = crate::env::from_v3(centre);
    let east = DVec3::Y.cross(centre).normalize();
    let back = -0.5 * REGION_SPEED * REGION_SECS / planet.radius;
    let start = centre * back.cos() + east * back.sin();
    let heading = east * back.cos() - centre * back.sin();
    Some(Leg { name, hold: 8.0, secs: REGION_SECS, start, heading, speed: REGION_SPEED, agl: |_, _| 120.0, level: None })
}

/// A level run into the steepest wall any region has: the point that stands highest over the
/// ground 60 to 300 m before it, approached from as far above that ground as its top allows.
fn face_leg(planet: &PlanetRes, name: &'static str, speed: f64, back: f64) -> Option<Leg> {
    let at = |d: DVec3, side: DVec3, m: f64| (d * (m / planet.radius).cos() + side * (m / planet.radius).sin()).normalize();
    let mut tops: Vec<(f64, DVec3)> = Vec::new();
    for code in [Code::Needles, Code::Badlands, Code::Mountains, Code::Basalt] {
        let Some((_, centre, _)) = planet.pgen.regions.spots(code).max_by(|a, b| a.2.total_cmp(&b.2)) else { continue };
        let centre = crate::env::from_v3(centre);
        let east = DVec3::Y.cross(centre).normalize();
        let north = centre.cross(east);
        let mut here: Vec<(f64, DVec3)> = (-75..=75)
            .flat_map(|i| (-75..=75).map(move |j| (i, j)))
            .map(|(i, j)| {
                let d = (centre + (east * f64::from(i) + north * f64::from(j)) * (8.0 / planet.radius)).normalize();
                (planet.surface(d), d)
            })
            .collect();
        here.sort_by(|a, b| b.0.total_cmp(&a.0));
        tops.extend(here.into_iter().step_by(20).take(300));
    }
    // (rise over the approach, the approach's highest ground, top, side the run comes from)
    let mut best = (f64::MIN, 0.0, DVec3::Y, DVec3::X);
    for &(h, top) in &tops {
        let e = DVec3::Y.cross(top).normalize();
        let n = top.cross(e);
        for k in 0..16 {
            let a = f64::from(k) * std::f64::consts::PI / 8.0;
            let side = e * a.cos() + n * a.sin();
            let highest = (3..=15).map(|i| planet.surface(at(top, side, f64::from(i) * 20.0))).fold(f64::MIN, f64::max);
            if h - highest > best.0 {
                best = (h - highest, highest, top, side);
            }
        }
    }
    let (rise, ground, top, side) = best;
    let level = ground + (rise - 10.0).min(130.0);
    let start = at(top, side, back);
    let heading = (top - start * start.dot(top)).normalize();
    println!("face: top {rise:.0} m over the highest ground 60 to 300 m before it, run {:.0} m over that ground", level - ground);
    Some(Leg { name, hold: 4.0, secs: 2.0 * back / speed, start, heading, speed, agl: |_, _| 0.0, level: Some(level) })
}

/// A level run along the cliffs at the `coast_cliff` spot, offshore, if the planet has coasts.
fn cliff_leg(planet: &PlanetRes) -> Option<Leg> {
    const SPEED: f64 = 350.0;
    const SECS: f64 = 6.0;
    let spot = planet.pgen.recipe.pieces.coasts.then(|| planet.pgen.spot("coast_cliff")).flatten()?;
    let (cliff, inland) = (crate::env::from_v3(spot.dir), crate::env::from_v3(spot.facing));
    let at = |d: DVec3, side: DVec3, m: f64| (d * (m / planet.radius).cos() + side * (m / planet.radius).sin()).normalize();
    // Out to sea, then back along the shore by half the run.
    let off = at(cliff, -inland, 200.0);
    let along = off.cross(inland).normalize();
    let start = at(off, -along, 0.5 * SPEED * SECS);
    let heading = (off - start * start.dot(off)).normalize();
    let highest = (0..=200).map(|i| planet.surface(at(start, heading, f64::from(i) * SPEED * SECS / 200.0))).fold(f64::MIN, f64::max);
    let level = (planet.radius + planet.pgen.sea_m() + 120.0).max(highest + 15.0);
    Some(Leg { name: "cliff coast 350 m/s", hold: 8.0, secs: SECS, start, heading, speed: SPEED, agl: |_, _| 0.0, level: Some(level) })
}

/// One line of the closing table: the leg's frames and the chunks built during it.
fn row(name: &str, frames: &[FrameRec], builds: &[(f32, u32)]) -> String {
    let dt: Vec<f64> = frames.iter().map(|f| f.dt_ms).collect();
    let (p50, p99, worst, _) = summary(&dt, TARGET_MAX);
    let debt = frames.iter().filter(|f| f.cost.lod_debt).count() as f64 / frames.len().max(1) as f64 * 100.0;
    let ms: Vec<f64> = builds.iter().map(|b| f64::from(b.0)).collect();
    let (b50, b99, _, _) = summary(&ms, TARGET_MAX);
    let latticed: Vec<u32> = builds.iter().map(|b| b.1).filter(|&n| n > 0).collect();
    // Nodes worked out against the vertices they served.
    let share = latticed.iter().map(|&n| f64::from(n)).sum::<f64>() / (latticed.len().max(1) * planet_core::chunk::M * planet_core::chunk::M) as f64;
    format!(
        "table: {name:<32} | {p50:>6.1} | {p99:>6.1} | {worst:>6.1} | {debt:>5.1} | {:>6} | {b50:>6.1} | {b99:>6.1} | {:>4} | {:>4.0}",
        builds.len(), latticed.len(), share * 100.0
    )
}

/// Heights over the ground (m) from which a point needs collision ground: close, and the ring's
/// own reach.
const NEAR_M: [f64; 2] = [60.0, 100.0];

/// Frames of a leg without collision ground where one is needed: under the ship, a quarter and
/// half a second ahead of it. One count per threshold.
#[derive(Default)]
struct Missing {
    near: [u32; 2],
    under: [u32; 2],
    ahead: [[u32; 2]; 2],
}

impl Missing {
    fn look(&mut self, w: &World, pl: &PlanetRes, pos: DVec3, vel: DVec3) {
        let ring = w.resource::<Ring>();
        for (k, m) in NEAR_M.into_iter().enumerate() {
            let near = |p: DVec3| pl.above_ground(pl.centre + p) < m;
            let gap = |p: DVec3| u32::from(near(p) && !ring.has_patch_near(pl.centre + p));
            self.near[k] += u32::from(near(pos));
            self.under[k] += gap(pos);
            self.ahead[k][0] += gap(pos + vel * 0.25);
            self.ahead[k][1] += gap(pos + vel * 0.5);
        }
    }
}

/// The closing table's lines about the streaming jobs of one leg.
fn job_rows(name: &str, secs: f64, log: &crate::stream::Log, miss: &Missing) -> Vec<String> {
    let q = |v: Vec<f32>| {
        let v: Vec<f64> = v.into_iter().map(f64::from).collect();
        let (p50, p99, _, _) = summary(&v, TARGET_MAX);
        format!("{p50:>7.1} {p99:>7.1}")
    };
    let threads = bevy::tasks::AsyncComputeTaskPool::get().thread_num();
    let mut out = Vec::new();
    let mut busy = 0.0;
    for (kind, label) in crate::stream::KINDS {
        let jobs = &log.jobs[kind as usize];
        let work: f64 = jobs.iter().map(|j| f64::from(j.1)).sum();
        busy += work;
        out.push(format!(
            "jobs: {name:<32} | {label:<9} | {:>5} | {:>6.1} /s | pool wait {} | work {} | {:>5.2} threads",
            jobs.len(), jobs.len() as f64 / secs, q(jobs.iter().map(|j| j.0).collect()), q(jobs.iter().map(|j| j.1).collect()), work / 1e3 / secs
        ));
    }
    out.push(format!(
        "jobs: {name:<32} | pool {:>3.0} % of {threads} threads | terrain held {} | upload wait {} | {} dropped",
        busy / 1e3 / secs / threads as f64 * 100.0, q(log.held.clone()), q(log.upload.clone()), log.dropped
    ));
    for (k, m) in NEAR_M.into_iter().enumerate() {
        out.push(format!("jobs: {name:<32} | within {m:>3} m | ground missing under {} ahead {} / {} of {} frames", miss.under[k], miss.ahead[k][0], miss.ahead[k][1], miss.near[k]));
    }
    out
}

/// One leg: name, hold before it (s), duration (s), and the path: time -> (direction from the
/// planet centre, height above the ground or the base radius, speed along the ground).
struct Leg {
    name: &'static str,
    hold: f64,
    secs: f64,
    /// Start direction (planet space, normalised) and heading (tangent).
    start: DVec3,
    heading: DVec3,
    speed: f64,
    /// Height above the ground at time t (s into the leg); `None` = follow nothing, height above
    /// the base radius from `orbit_height`.
    agl: fn(f64, f64) -> f64,
    /// Fly level at this radius from the planet centre instead, whatever the ground does.
    level: Option<f64>,
}

/// Direction from the planet centre at `t` s into a leg.
fn leg_dir(planet: &PlanetRes, leg: &Leg, t: f64) -> DVec3 {
    let ang = leg.speed * t / planet.radius;
    leg.start * ang.cos() + leg.heading * ang.sin()
}

/// The ground a leg flies over, as a path the ship can follow (radius from the planet centre).
fn leg_ground(planet: &PlanetRes, leg: &Leg) -> HeightPath {
    let t0 = std::time::Instant::now();
    // Peaks may come up to half the leg's lowest height above ground (its end; no leg climbs).
    let path = HeightPath::plan(leg.secs, 0.5 * (leg.agl)(leg.secs, 0.0), |t| planet.surface(leg_dir(planet, leg, t)));
    println!("path: {}: at most {:.1} m/s² up or down, planned in {:.0} ms", leg.name, path.peak_accel(), t0.elapsed().as_secs_f64() * 1e3);
    path
}

/// Pose at `t` s into a leg: position (planet space) and the velocity that leads to the next
/// tick's position, where the physics step takes the ship.
fn leg_pose(planet: &PlanetRes, leg: &Leg, ground: &HeightPath, atmosphere: f64, t: f64) -> (DVec3, DVec3) {
    let at = |t: f64| leg_dir(planet, leg, t) * leg.level.unwrap_or_else(|| ground.at(t) + (leg.agl)(t, atmosphere));
    let p = at(t);
    (p, (at(t + STEP) - p) / STEP)
}

fn pose_ship(w: &mut World, pos: DVec3, vel: DVec3) {
    let pl = planet(w);
    let up = (pos).normalize();
    let fwd = (vel - up * vel.dot(up)).try_normalize().unwrap_or_else(|| up.any_orthonormal_vector());
    let rot = DQuat::from_mat3(&bevy::math::DMat3::from_cols(fwd.cross(up), up, -fwd));
    teleport_ship(w, pl.centre + pos, rot);
    let e = ship_e(w);
    w.get_mut::<LinearVelocity>(e).unwrap().0 = vel.as_vec3();
}

/// The frame goal: p99 and worst frame (ms), LOD debt (%).
const TARGET_P99: f64 = 8.3;
const TARGET_MAX: f64 = 25.0;
const TARGET_DEBT: f64 = 2.0;

fn spikes(w: &mut World) -> Mut<'_, FrameSpikes> {
    w.resource_mut::<FrameSpikes>()
}

pub(super) fn leg_report(c: &mut Ctx, name: &str, frames: &[FrameRec], threshold: f64) {
    let dt: Vec<f64> = frames.iter().map(|f| f.dt_ms).collect();
    let main: Vec<f64> = frames.iter().map(|f| f.main_ms).collect();
    let (p50, p99, max, over) = summary(&dt, threshold);
    let (m50, m99, mmax, _) = summary(&main, threshold);
    let sum = |f: fn(&FrameRec) -> (u32, f64)| frames.iter().map(f).fold((0, 0.0), |a, b| (a.0 + b.0, a.1 + b.1));
    let terrain = sum(|f| (f.cost.terrain_up.n, f.cost.terrain_up.ms));
    let ring = sum(|f| (f.cost.ring_up.n, f.cost.ring_up.ms));
    let scatter = sum(|f| (f.cost.scatter_up.n, f.cost.scatter_up.ms));
    let shift = sum(|f| (f.cost.shift.n.min(1), f.cost.shift.ms));
    let (s_ents, s_inst) = frames.iter().fold((0, 0), |a, f| (a.0 + f.cost.scatter_ents, a.1 + f.cost.scatter_inst));
    let line = format!(
        "{name}: {} frames, frame p50 {p50:.1} p99 {p99:.1} max {max:.1} ms, {over} over {threshold:.0} ms | main p50 {m50:.1} p99 {m99:.1} max {mmax:.1} ms | terrain {} uploads {:.0} ms, ring {} patches {:.0} ms, scatter {} cells ({s_ents} entities, {s_inst} instances) {:.0} ms, origin shifts {} {:.0} ms",
        frames.len(), terrain.0, terrain.1, ring.0, ring.1, scatter.0, scatter.1, shift.0, shift.1
    );
    println!("{line}");
    c.report.push(line);
    let gpu: Vec<f64> = frames.iter().map(|f| f.cost.gpu_ms).filter(|&g| g > 0.0).collect();
    if !gpu.is_empty() {
        let (g50, g99, gmax, _) = summary(&gpu, threshold);
        let line = format!("gpu: {name}: p50 {g50:.1} p99 {g99:.1} max {gmax:.1} ms (frame p50 {p50:.1}, main thread p50 {m50:.1})");
        println!("{line}");
        c.report.push(line);
    }
    let debt = frames.iter().filter(|f| f.cost.lod_debt).count() as f64 / frames.len().max(1) as f64 * 100.0;
    let queue = frames.iter().map(|f| f.cost.terrain_pending).max().unwrap_or(0);
    let ok = p99 <= TARGET_P99 && max <= TARGET_MAX && debt <= TARGET_DEBT;
    let line = format!(
        "target: {name}: {} (p99 {p99:.1}/{TARGET_P99} ms, max {max:.1}/{TARGET_MAX} ms, LOD debt {debt:.1}/{TARGET_DEBT} %, chunk queue max {queue})",
        if ok { "MET" } else { "MISSED" }
    );
    println!("{line}");
    c.report.push(line);
    let mut worst: Vec<&FrameRec> = frames.iter().collect();
    worst.sort_by(|a, b| b.dt_ms.total_cmp(&a.dt_ms));
    for f in worst.iter().take(5) {
        let l = format!("  worst: {}", f.line());
        println!("{l}");
        c.report.push(l);
    }
}

pub(super) fn write_csv(dir: &std::path::Path, frames: &[FrameRec], file: &str) {
    let mut s = String::from("frame,t,phase,dt_ms,main_ms,fixed_n,fixed_ms,update_ms,propagate_ms,terrain_up,terrain_up_ms,terrain_sys_ms,terrain_started,ring_up,ring_up_ms,ring_sys_ms,scatter_cells,scatter_inst,scatter_up_ms,scatter_sys_ms,shift_n,shift_ms,render_n,render_ms,r_assets,r_views,r_queue,r_prepare,r_graph,r_cleanup,lod_debt,terrain_pending,gpu_ms\n");
    for f in frames {
        let c = &f.cost;
        s.push_str(&format!(
            "{},{:.4},{},{:.3},{:.3},{},{:.3},{:.3},{:.3},{},{:.3},{:.3},{},{},{:.3},{:.3},{},{},{:.3},{:.3},{},{:.3},{},{:.3},{:.3},{:.3},{:.3},{:.3},{:.3},{:.3},{},{},{:.3}\n",
            f.frame, f.t, f.phase.replace(",", ";"), f.dt_ms, f.main_ms, c.fixed.n, c.fixed.ms, c.update.ms, c.propagate.ms, c.terrain_up.n, c.terrain_up.ms, c.terrain_sys.ms, c.terrain_sys.n,
            c.ring_up.n, c.ring_up.ms, c.ring_sys.ms, c.scatter_up.n, c.scatter_inst, c.scatter_up.ms, c.scatter_sys.ms, c.shift.n, c.shift.ms,
            f.render.frames, f.render.total_ms, f.render.assets_ms, f.render.views_ms, f.render.queue_ms, f.render.prepare_ms, f.render.graph_ms, f.render.cleanup_ms, c.lod_debt as u8, c.terrain_pending, c.gpu_ms
        ));
    }
    let _ = std::fs::create_dir_all(dir);
    let path = dir.join(file);
    let _ = std::fs::write(&path, s);
    println!("frames: {}", path.display());
}

/// Which leg to fly, asked when the planet is there; `None` = leave it out.
type LegOf = Box<dyn Fn(&mut World) -> Option<Leg> + Send + Sync>;

fn leg_of(leg: Leg) -> LegOf {
    let leg = Mutex::new(Some(leg));
    Box::new(move |_| leg.lock().unwrap().take())
}

/// Holds at the leg's start, flies it and reports it.
fn fly(s: &mut Vec<Step>, of: LegOf, table: Arc<Mutex<Vec<String>>>) {
    let chosen: Arc<Mutex<Option<Option<Arc<(Leg, HeightPath)>>>>> = Arc::default();
    let pick = chosen.clone();
    let caught_up: Mutex<Option<f64>> = Mutex::new(None);
    s.push(Box::new(move |w, c| {
        // The path is planned here, in the hold: the measured frames only read it.
        let l = pick.lock().unwrap().get_or_insert_with(|| of(w).map(|l| {
            let ground = leg_ground(&planet(w), &l);
            Arc::new((l, ground))
        })).clone();
        let Some(l) = l else { return true };
        let (l, ground) = &*l;
        if c.t == 0.0 {
            begin(w, c, &format!("hold before {}", l.name));
        }
        let atm = w.resource::<SystemRes>().0.planet(w.resource::<PlanetRes>().id).atmosphere_height;
        let pl = planet(w);
        // Held at the start but already with the leg's velocity: what first shows in flight
        // (engine effects, their pipelines) warms up here, not in the measured frames.
        let (p, v) = leg_pose(&pl, l, ground, atm, 0.0);
        pose_ship(w, p, v);
        // The jump to the start is the worst case of catching up: every chunk there is missing.
        let mut caught_up = caught_up.lock().unwrap();
        if caught_up.is_none() && c.t > 0.1 && w.get_resource::<crate::terrain::Terrain>().is_some_and(|t| t.pending == 0) {
            *caught_up = Some(c.t);
        }
        if c.t >= l.hold {
            c.phase.clear();
            let (frames, uploads) = (spikes(w).all.len(), spikes(w).all.iter().map(|f| f.cost.terrain_up.n).sum::<u32>());
            spikes(w).reset();
            let after = caught_up.map_or_else(|| "not".to_string(), |t| format!("{t:.2} s"));
            let line = format!("catch-up: {}: full detail after {after}, {} chunks built, {uploads} uploaded in {frames} frames", l.name, builds(w).len());
            println!("{line}");
            c.report.push(line);
            return true;
        }
        false
    }));
    let missing: Mutex<Missing> = Mutex::default();
    s.push(Box::new(move |w, c| {
        let Some(l) = chosen.lock().unwrap().clone().flatten() else { return true };
        let (l, ground) = &*l;
        if c.t == 0.0 {
            begin(w, c, l.name);
            crate::stream::take();
        }
        let atm = w.resource::<SystemRes>().0.planet(w.resource::<PlanetRes>().id).atmosphere_height;
        let pl = planet(w);
        let (p, v) = leg_pose(&pl, l, ground, atm, c.t);
        pose_ship(w, p, v);
        missing.lock().unwrap().look(w, &pl, p, v);
        if c.t < l.secs {
            return false;
        }
        let frames = std::mem::take(&mut spikes(w).all);
        let threshold = spikes(w).threshold_ms;
        leg_report(c, l.name, &frames, threshold);
        let mut table = table.lock().unwrap();
        table.push(row(l.name, &frames, &builds(w)));
        table.extend(job_rows(l.name, l.secs, &crate::stream::take(), &std::mem::take(&mut *missing.lock().unwrap())));
        let mut all = std::mem::take(&mut c.frames);
        all.extend(frames);
        c.frames = all;
        c.phase.clear();
        true
    }));
}

/// The chunk builds since the last call.
fn builds(w: &mut World) -> Vec<(f32, u32)> {
    w.get_resource::<crate::terrain::Terrain>().and_then(|t| t.builds.lock().ok().map(|mut l| std::mem::take(&mut *l))).unwrap_or_default()
}

pub(super) fn planet_flight_steps(s: &mut Vec<Step>, out_dir: &std::path::Path) {
    s.push(Box::new(|w, _| {
        put_at_seat(w);
        spikes(w).keep_all = true;
        true
    }));
    s.extend(sit());
    let a = DVec3::new(0.3, 1.0, 0.2).normalize();
    let east = |d: DVec3| DVec3::Y.cross(d).normalize();
    let legs = vec![
        Leg { name: "low NAV 800 m/s, 300 m", hold: 8.0, secs: 30.0, start: a, heading: east(a), speed: 800.0, agl: |_, _| 300.0, level: None },
        Leg {
            name: "approach from orbit at 800 m/s",
            hold: 6.0,
            secs: 35.0,
            start: DVec3::new(-0.6, 0.7, 0.4).normalize(),
            heading: east(DVec3::new(-0.6, 0.7, 0.4).normalize()),
            speed: 800.0,
            agl: |t, atm| {
                let k = (t / 30.0).clamp(0.0, 1.0);
                let ease = 1.0 - (1.0 - k) * (1.0 - k);
                2.0 * atm + (300.0 - 2.0 * atm) * ease
            },
            level: None,
        },
        Leg { name: "low SCM 350 m/s, 40 m", hold: 6.0, secs: 20.0, start: DVec3::new(0.5, 0.8, -0.3).normalize(), heading: east(DVec3::new(0.5, 0.8, -0.3).normalize()), speed: 350.0, agl: |_, _| 40.0, level: None },
    ];
    let table: Arc<Mutex<Vec<String>>> = Arc::default();
    s.push(Box::new(|w, c| {
        // Playable: the ground around the ship is built.
        if c.t == 0.0 {
            begin(w, c, "waiting for the ground");
        }
        if spikes(w).all.last().is_none_or(|f| f.cost.terrain_pending > 0) {
            return false;
        }
        if let Some(launch) = crate::frame_cost::LAUNCH.get() {
            let chunks = w.get_resource::<crate::terrain::Terrain>().and_then(|t| t.builds.lock().ok().map(|l| l.len())).unwrap_or(0);
            let line = format!("first playable frame: {:.1} s after launch, {chunks} chunks built", launch.elapsed().as_secs_f64());
            println!("{line}");
            c.report.push(line);
        }
        c.phase.clear();
        true
    }));
    if std::env::var("EXO_BASALT_FLIGHT").as_deref() == Ok("1") {
        let basalt: LegOf = Box::new(|w| {
            let leg = region_leg(&planet(w), "basalt 150 m/s, 120 m", Code::Basalt);
            Some(leg.expect("EXO_BASALT_FLIGHT needs a planet with a basalt region"))
        });
        fly(s, basalt, table.clone());
    } else {
        for leg in legs {
            fly(s, leg_of(leg), table.clone());
        }
        for (name, code) in [("badlands 150 m/s, 120 m", Code::Badlands), ("needles 150 m/s, 120 m", Code::Needles), ("massif 150 m/s, 120 m", Code::Mountains)] {
            fly(s, Box::new(move |w| w.contains_resource::<FlightRegions>().then(|| region_leg(&planet(w), name, code)).flatten()), table.clone());
        }
        fly(s, Box::new(|w| cliff_leg(&planet(w))), table.clone());
        for (name, speed, back) in [("wall 150 m/s", 150.0, 400.0), ("wall 350 m/s", 350.0, 700.0)] {
            fly(s, Box::new(move |w| w.contains_resource::<FlightRegions>().then(|| face_leg(&planet(w), name, speed, back)).flatten()), table.clone());
        }
    }
    s.push(Box::new(move |_, c| {
        let head = format!("table: {:<32} | {:>6} | {:>6} | {:>6} | {:>5} | {:>6} | {:>6} | {:>6} | {:>4} | {:>4}", "leg (frames ms, debt %, chunk ms)", "p50", "p99", "worst", "debt", "chunks", "median", "p99", "lat", "node%");
        for line in std::iter::once(&head).chain(table.lock().unwrap().iter()) {
            println!("{line}");
            c.report.push(line.clone());
        }
        true
    }));
    let dir = out_dir.to_path_buf();
    s.push(Box::new(move |w, c| {
        write_csv(&dir, &c.frames, "frames-planet-flight.csv");
        flight_probe::write(w, &dir);
        true
    }));
}

/// `EXO_NO_MORPH=1` turns geomorphing off; `EXO_LOD_DENSE=1` shoots every 1/30 s instead of 0.25 s.
pub(super) fn lod_morph_steps(s: &mut Vec<Step>, out_dir: &std::path::Path, windowed: bool) {
    s.push(Box::new(|w, _| {
        put_at_seat(w);
        true
    }));
    s.extend(sit());
    let a = DVec3::new(0.3, 1.0, 0.2).normalize();
    let leg = std::sync::Arc::new(Leg { name: "slow descent 30 m/s, 700 to 80 m", hold: 8.0, secs: 21.0, start: a, heading: DVec3::Y.cross(a).normalize(), speed: 30.0, agl: |t, _| 700.0 - 620.0 * (t / 21.0).clamp(0.0, 1.0), level: None });
    let ground: Arc<std::sync::OnceLock<HeightPath>> = Arc::default();
    let (l, g) = (leg.clone(), ground.clone());
    s.push(Box::new(move |w, c| {
        let pl = planet(w);
        let (p, _) = leg_pose(&pl, &l, g.get_or_init(|| leg_ground(&pl, &l)), 0.0, 0.0);
        pose_ship(w, p, DVec3::ZERO);
        c.t >= l.hold
    }));
    let dir = out_dir.join("lod-morph");
    s.push(Box::new(move |w, c| {
        if c.t == 0.0 {
            begin(w, c, leg.name);
            c.v.insert("next", 0.0);
        }
        let pl = planet(w);
        let (p, v) = leg_pose(&pl, &leg, ground.get().expect("planned in the hold"), 0.0, c.t);
        pose_ship(w, p, v);
        if c.t >= c.v["next"] {
            shot(w, c, &dir, windowed, &format!("t{:04}", (c.t * 100.0).round() as u32));
            *c.v.get_mut("next").unwrap() += if std::env::var("EXO_LOD_DENSE").is_ok() { 1.0 / 30.0 } else { 0.25 };
        }
        if c.t < leg.secs {
            return false;
        }
        c.phase.clear();
        true
    }));
}
