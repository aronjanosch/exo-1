//! `home_run_flight` (#356): perf of the home-run route. Idle at Drip Rock, fly to Ridge Relay at
//! ~60 m above the ground and ~100 m/s, hold at the relay, fly back, idle again. The ship is moved
//! kinematically like `planet-flight`; nothing here needs the trial, so the same route runs with
//! `--trial=home_run` and with a plain `--start=drip_rock`. Asserts only finiteness and no rescues;
//! timings are reported, never judged (the NAS is not a perf machine).
use crate::precision::Wide;
use super::flight_path::{HeightPath, STEP};
use super::planet_flight::{leg_report, write_csv};
use super::*;
use crate::frame_cost::{summary, FrameRec, FrameSpikes};
use crate::home_run::anchors::PlaceFrame;
use crate::home_run::{PORT_PLACE, RELAY_PLACE};
use std::sync::{Arc, Mutex};

const SPEED: f64 = 100.0;
const CRUISE_AGL: f64 = 60.0;
const HOVER_AGL: f64 = 10.0;
/// Seconds to climb out of / sink into a place.
const RAMP: f64 = 6.0;
const IDLE: f64 = 10.0;
const HOVER: f64 = 10.0;

/// One count sample (taken once per simulated second).
#[derive(Clone, Copy, Default)]
struct Sample {
    entities: usize,
    meshes: usize,
    visible_meshes: usize,
    lights: usize,
    chunks: usize,
    patches: usize,
    scatter_inst: usize,
    scatter_cells: usize,
    rss: f64,
}

fn sample(w: &mut World) -> Sample {
    let (mut meshes, mut visible) = (0, 0);
    for v in w.query_filtered::<Option<&ViewVisibility>, With<Mesh3d>>().iter(w) {
        meshes += 1;
        visible += v.is_some_and(|v| v.get()) as usize;
    }
    let lights = w.query::<&bevy::light::PointLight>().iter(w).count() + w.query::<&bevy::light::SpotLight>().iter(w).count();
    let t = w.get_resource::<crate::terrain::Terrain>();
    Sample {
        entities: w.entities().count_spawned() as usize,
        meshes,
        visible_meshes: visible,
        lights,
        chunks: t.map_or(0, |t| t.visible),
        patches: w.resource::<Ring>().patches.len(),
        scatter_inst: w.get_resource::<crate::scatter::ScatterView>().map_or(0, |s| s.instances),
        scatter_cells: w.get_resource::<crate::scatter::ScatterView>().map_or(0, |s| s.shown_cells),
        rss: crate::perf::rss_mb().unwrap_or(0.0),
    }
}

/// There, the hover and back as one flight: `t` runs from leaving the port, so the height joins up
/// from leg to leg.
#[derive(Clone)]
struct Route {
    from: DVec3,
    to: DVec3,
    /// Arc length (m) and duration (s) of one way.
    len: f64,
    secs: f64,
    /// The height flown (radius from the planet centre), planned before the legs.
    height: Arc<HeightPath>,
}

impl Route {
    fn new(pl: &PlanetRes, from: DVec3, to: DVec3) -> Route {
        let len = from.angle_between(to) * pl.radius;
        let mut r = Route { from, to, len, secs: len / SPEED, height: Arc::default() };
        let height = HeightPath::plan(2.0 * r.secs + HOVER, 0.0, |t| pl.surface(r.dir(t)) + r.agl(t));
        r.height = Arc::new(height);
        r
    }

    /// Seconds of flight from the port: up on the way there, down on the way back.
    fn out(&self, t: f64) -> f64 {
        t.min(2.0 * self.secs + HOVER - t).clamp(0.0, self.secs)
    }

    fn dir(&self, t: f64) -> DVec3 {
        // Great circle: rotate `from` towards `to` about their common normal.
        let axis = self.from.cross(self.to).try_normalize().unwrap_or(DVec3::Y);
        let ang = self.from.angle_between(self.to) * self.out(t) / self.secs.max(1e-9);
        (DQuat::from_axis_angle(axis, ang) * self.from).normalize()
    }

    fn agl(&self, t: f64) -> f64 {
        let out = self.out(t);
        HOVER_AGL + (CRUISE_AGL - HOVER_AGL) * (out / RAMP).min((self.secs - out) / RAMP).clamp(0.0, 1.0)
    }

    /// Position (planet space, from the centre) at `t`.
    fn at(&self, t: f64) -> DVec3 {
        self.dir(t) * self.height.at(t)
    }
}

fn pose(w: &mut World, pos: DVec3, vel: DVec3, fwd_hint: DVec3) {
    let pl = planet(w);
    let up = pos.normalize();
    // Straight up or down there is no heading in the velocity, only rounding.
    let fwd = (vel - up * vel.dot(up)).try_normalize().filter(|_| vel.cross(up).length() > 0.1).unwrap_or_else(|| (fwd_hint - up * fwd_hint.dot(up)).try_normalize().unwrap_or_else(|| up.any_orthonormal_vector()));
    let rot = DQuat::from_mat3(&bevy::math::DMat3::from_cols(fwd.cross(up), up, -fwd));
    teleport_ship(w, pl.centre + pos, rot);
    let e = ship_e(w);
    w.get_mut::<LinearVelocity>(e).unwrap().0 = vel.as_vec3();
}

fn place_dir(w: &World, place: &str) -> DVec3 {
    let pl = w.resource::<PlanetRes>();
    let f = PlaceFrame::of(pl, place).unwrap_or_else(|| panic!("place '{place}' is not on this planet"));
    (f.world_point(pl, DVec3::ZERO) - pl.centre).normalize()
}

struct Row {
    name: &'static str,
    frames: Vec<FrameRec>,
    samples: Vec<Sample>,
}

fn table(rows: &[Row], c: &mut Ctx) {
    let head = "leg | main ms p50/p99/max | fixed ms p50/p99/max | entities | meshes (visible) | lights | chunks | patches | scatter inst (cells) | LOD debt % | rss MB";
    println!("{head}");
    c.report.push(head.into());
    for r in rows {
        let m: Vec<f64> = r.frames.iter().map(|f| f.main_ms).collect();
        let f: Vec<f64> = r.frames.iter().map(|f| f.cost.fixed.ms).collect();
        let (m50, m99, mmax, _) = summary(&m, 1e9);
        let (f50, f99, fmax, _) = summary(&f, 1e9);
        let mx = |g: fn(&Sample) -> usize| r.samples.iter().map(g).max().unwrap_or(0);
        let debt = r.frames.iter().filter(|f| f.cost.lod_debt).count() as f64 / r.frames.len().max(1) as f64 * 100.0;
        let rss = r.samples.iter().map(|s| s.rss).fold(0.0, f64::max);
        let line = format!(
            "{} | {m50:.2}/{m99:.2}/{mmax:.2} | {f50:.2}/{f99:.2}/{fmax:.2} | {} | {} ({}) | {} | {} | {} | {} ({}) | {debt:.1} | {rss:.0}",
            r.name, mx(|s| s.entities), mx(|s| s.meshes), mx(|s| s.visible_meshes), mx(|s| s.lights), mx(|s| s.chunks), mx(|s| s.patches), mx(|s| s.scatter_inst), mx(|s| s.scatter_cells)
        );
        println!("{line}");
        c.report.push(line);
    }
}

pub(super) fn home_run_flight_steps(s: &mut Vec<Step>, out_dir: &std::path::Path) {
    s.push(Box::new(|w, _| {
        put_at_seat(w);
        w.resource_mut::<FrameSpikes>().keep_all = true;
        true
    }));
    s.extend(sit());
    // Shared between the steps: where the ship started, the legs' results, the current samples.
    let rest: Arc<Mutex<Option<(DVec3, DQuat)>>> = Arc::default();
    let rows: Arc<Mutex<Vec<Row>>> = Arc::default();
    let samples: Arc<Mutex<Vec<Sample>>> = Arc::default();
    let route_out: Arc<Mutex<Option<Route>>> = Arc::default();

    // A leg is a name, a duration and a pose function; `Some(route, reversed)` flies, `None` rests.
    type Pose = Arc<dyn Fn(&mut World, f64) + Send + Sync>;
    let mut legs: Vec<(&'static str, f64, Pose)> = Vec::new();
    {
        let rest = rest.clone();
        legs.push(("idle at Drip Rock (start)", IDLE, Arc::new(move |w, _| {
            let mut r = rest.lock().unwrap();
            let e = ship_e(w);
            let cur = (w.get::<Position>(e).unwrap().0, w.get::<Rotation>(e).unwrap().0.wide());
            r.get_or_insert(cur);
        })));
    }
    // `from` is when on the route the leg starts, given the seconds of one way.
    let make_flight = |from: fn(f64) -> f64| -> Pose {
        let route = route_out.clone();
        Arc::new(move |w, t| {
            let r = route.lock().unwrap().clone().expect("route");
            let t = from(r.secs) + t;
            let p = r.at(t);
            // Hovering, the nose keeps the course flown there.
            pose(w, p, (r.at(t + STEP) - p) / STEP, r.at(r.secs) - r.at(r.secs - 0.05));
        })
    };
    // Route is built once the world exists (first leg step); the flight legs read its duration then.
    let rt = route_out.clone();
    s.push(Box::new(move |w, _| {
        let pl = planet(w);
        *rt.lock().unwrap() = Some(Route::new(&pl, place_dir(w, PORT_PLACE), place_dir(w, RELAY_PLACE)));
        let r = rt.lock().unwrap().clone().unwrap();
        println!("route: {:.0} m, {:.1} s at {SPEED} m/s", r.len, r.secs);
        true
    }));
    legs.push(("outbound Drip Rock -> Ridge Relay", -1.0, make_flight(|_| 0.0)));
    legs.push(("hover at Ridge Relay", HOVER, make_flight(|secs| secs)));
    legs.push(("return Ridge Relay -> Drip Rock", -1.0, make_flight(|secs| secs + HOVER)));
    {
        let rest = rest.clone();
        legs.push(("idle at Drip Rock (end)", IDLE, Arc::new(move |w, _| {
            let (p, r) = rest.lock().unwrap().expect("rest pose");
            teleport_ship(w, p, r);
        })));
    }

    for (name, secs, f) in legs {
        let (rows, samples, route) = (rows.clone(), samples.clone(), route_out.clone());
        s.push(Box::new(move |w, c| {
            let secs = if secs < 0.0 { route.lock().unwrap().as_ref().map_or(0.0, |r| r.secs) } else { secs };
            if c.t == 0.0 {
                begin(w, c, name);
                w.resource_mut::<FrameSpikes>().reset();
                samples.lock().unwrap().clear();
                c.v.insert("next", 0.0);
            }
            f(w, c.t);
            if c.t >= c.v["next"] {
                let smp = sample(w);
                samples.lock().unwrap().push(smp);
                *c.v.get_mut("next").unwrap() += 1.0;
            }
            let ship = ship_e(w);
            let p = w.get::<Position>(ship).unwrap().0;
            if !p.is_finite() {
                check(c, false, format!("{name}: ship position finite"));
            }
            if c.t < secs {
                return false;
            }
            let frames = std::mem::take(&mut w.resource_mut::<FrameSpikes>().all);
            let threshold = w.resource::<FrameSpikes>().threshold_ms;
            leg_report(c, name, &frames, threshold);
            let ok = frames.iter().all(|f| f.dt_ms.is_finite() && f.main_ms.is_finite());
            check(c, ok, format!("{name}: frame times finite"));
            rows.lock().unwrap().push(Row { name, frames: frames.clone(), samples: std::mem::take(&mut *samples.lock().unwrap()) });
            c.frames.extend(frames);
            c.phase.clear();
            true
        }));
    }
    let (dir, rows) = (out_dir.to_path_buf(), rows);
    s.push(Box::new(move |w, c| {
        write_csv(&dir, &c.frames, "frames-home-run-flight.csv");
        flight_probe::write(w, &dir);
        table(&rows.lock().unwrap(), c);
        let rescues = w.resource::<WalkStats>().rescues;
        check(c, rescues == 0, format!("no rescues ({rescues})"));
        true
    }));
}
