use crate::env::{from_v3, to_v3, PlanetRes};
use crate::Layer;
use avian3d::prelude::*;
use bevy::math::{DMat3, DQuat, DVec3};
use bevy::prelude::*;
use bevy::tasks::{block_on, futures_lite::future, AsyncComputeTaskPool, Task};
use crate::stream::{self, Kind};
use planet_core::cube_to_sphere;
use std::collections::HashMap;

pub fn plugin(app: &mut App) {
    app.add_systems(Update, update_ring.in_set(crate::phases::Frame::Sync));
}

const PATCH_SAMPLES: usize = 32; // 1 m spacing, 31 m wide
/// Where the patch cells can be this wide instead (m at a face centre, the widest) each patch is
/// 39 m and there are a third as many: the narrowest overlap is still 3.6 m.
const WIDE_CELL_M: f64 = 32.0;
const WIDE_SAMPLES: usize = 40;
/// Patch jobs in flight per pool thread. They pass the gate (`stream.rs`) before every other
/// kind; more would only be patches the anchor has left behind by the time they start.
const JOBS_PER_THREAD: usize = 4;
const UPDATE_INTERVAL: f64 = 0.2;
/// Patches within this of an anchor's path over the next half second are the ones the ship can
/// get to (its own size and a turn): they go before everything, the rest of the ring leaves
/// terrain its turns (`stream.rs`).
const URGENT_M: f64 = 30.0;
const MAX_ADDS_PER_FRAME: usize = 16;

type Key = (u8, u32, u32);

/// Whether `p` lies within `reach` of the way from `from` to `to`.
fn by_the_way(p: DVec3, (from, to): (DVec3, DVec3), reach: f64) -> bool {
    let along = to - from;
    let t = ((p - from).dot(along) / along.length_squared().max(1e-9)).clamp(0.0, 1.0);
    p.distance(from + along * t) < reach
}

pub struct PatchOut {
    up: DVec3,
    rot: DQuat,
    /// Heightfield collider, built on the pool (the conversion of 1024 samples is not free).
    collider: Collider,
    build_ms: f64,
}

#[derive(Resource)]
pub struct Ring {
    pub patch_depth: u32,
    /// Heightfield samples along a patch's side.
    samples: usize,
    pub ring_radius: f64,
    /// World positions to keep covered, with velocity (written by walker/ship systems).
    pub anchors: Vec<(DVec3, DVec3)>,
    pub patches: HashMap<Key, (Entity, DVec3, DQuat)>,
    pending: HashMap<Key, Task<PatchOut>>,
    /// Wanted patches without a job yet, the nearest last.
    queue: Vec<(Key, (f64, f64, f64), Kind)>,
    timer: f64,
    /// Build times (ms, worker wall time) of the patches collected this frame; `--perf` takes them.
    pub built_ms: Vec<f64>,
}

impl Ring {
    pub fn new(radius: f64) -> Ring {
        let face_edge = radius * std::f64::consts::PI * 0.5;
        let mut patch_depth = (face_edge / 20.0).log2().ceil() as u32;
        let mut samples = PATCH_SAMPLES;
        if 2.0 * radius / (1u64 << (patch_depth - 1)) as f64 <= WIDE_CELL_M {
            patch_depth -= 1;
            samples = WIDE_SAMPLES;
        }
        Ring {
            patch_depth,
            samples,
            queue: Vec::new(),
            ring_radius: 100.0,
            anchors: Vec::new(),
            patches: HashMap::new(),
            pending: HashMap::new(),
            timer: 0.0,
            built_ms: Vec::new(),
        }
    }

    pub fn pending(&self) -> usize {
        self.pending.len() + self.queue.len()
    }

    pub fn has_patch_near(&self, world: DVec3) -> bool {
        let half = self.samples as f64 * 0.5 - 1.0;
        self.patches.values().any(|(_, c, r)| {
            let l = r.inverse() * (world - *c);
            l.x.abs() < half && l.z.abs() < half
        })
    }

    pub fn force_update(&mut self) {
        self.timer = 0.0;
    }

    /// Hands queued patches to the pool, nearest first; the number started.
    fn start_jobs(&mut self, planet: &PlanetRes) -> u32 {
        let pool = AsyncComputeTaskPool::get();
        let cap = pool.thread_num() * JOBS_PER_THREAD;
        let mut started = 0;
        while self.pending.len() < cap {
            let Some((key, spec, kind)) = self.queue.pop() else { break };
            let pgen = planet.pgen.clone();
            let n = self.samples;
            self.pending.insert(key, stream::spawn(kind, async move { build_patch(&pgen, key.0 as usize, spec, n) }));
            started += 1;
        }
        started
    }

    fn collect(&self, planet: &PlanetRes, face: usize, a0: f64, b0: f64, size: f64, depth: u32, points: &[DVec3], out: &mut HashMap<Key, (f64, f64, f64, f64)>) {
        let r = planet.radius;
        let centre = from_v3(cube_to_sphere(face, a0 + size * 0.5, b0 + size * 0.5)) * r;
        let mut bound: f64 = 0.0;
        for (a, b) in [(a0, b0), (a0 + size, b0), (a0, b0 + size), (a0 + size, b0 + size)] {
            bound = bound.max(centre.distance(from_v3(cube_to_sphere(face, a, b)) * r));
        }
        let best = points.iter().map(|p| p.distance(centre) - bound).fold(f64::INFINITY, f64::min);
        if best > self.ring_radius * 1.3 {
            return;
        }
        if depth == self.patch_depth {
            let key = (face as u8, ((a0 + 1.0) / size).round() as u32, ((b0 + 1.0) / size).round() as u32);
            out.insert(key, (a0, b0, size, best));
            return;
        }
        let half = size * 0.5;
        for j in 0..2 {
            for i in 0..2 {
                self.collect(planet, face, a0 + i as f64 * half, b0 + j as f64 * half, half, depth + 1, points, out);
            }
        }
    }
}

/// Up, x and z axis of the patch over a cell.
fn patch_frame(face: usize, a0: f64, b0: f64, size: f64) -> (DVec3, DVec3, DVec3) {
    let mid = size * 0.5;
    let up = from_v3(cube_to_sphere(face, a0 + mid, b0 + mid));
    let east = from_v3(cube_to_sphere(face, a0 + size, b0 + mid)) - from_v3(cube_to_sphere(face, a0, b0 + mid));
    let t = (east - up * east.dot(up)).normalize();
    (up, t, t.cross(up))
}

fn build_patch(pgen: &planet_core::Planet, face: usize, (a0, b0, size): (f64, f64, f64), n: usize) -> PatchOut {
    let t0 = std::time::Instant::now();
    let (up, t, b) = patch_frame(face, a0, b0, size);
    let flat = pgen.patch_heights(to_v3(up), to_v3(t), to_v3(b), n);
    // Avian heightfield: rows along X, columns along Z; planet_core: row-major, z outer.
    let heights: Vec<Vec<f64>> = (0..n).map(|i| (0..n).map(|j| flat[j * n + i] as f64).collect()).collect();
    let span = (n - 1) as f64;
    let collider = Collider::heightfield(heights, Vec3::new(span as f32, 1.0, span as f32));
    PatchOut { up, rot: DQuat::from_mat3(&DMat3::from_cols(t, up, b)), collider, build_ms: t0.elapsed().as_secs_f64() * 1000.0 }
}

pub fn update_ring(mut commands: Commands, time: Res<Time>, planet: Res<PlanetRes>, mut ring: ResMut<Ring>, mut cost: ResMut<crate::frame_cost::FrameCost>) {
    let t_sys = std::time::Instant::now();
    let ring = ring.as_mut();
    let planet = planet.as_ref();
    // Nobody took last frame's times (no --perf): drop them.
    ring.built_ms.clear();
    let mut adds = 0;
    let keys: Vec<Key> = ring.pending.keys().copied().collect();
    for key in keys {
        if adds >= MAX_ADDS_PER_FRAME {
            break;
        }
        if !ring.pending[&key].is_finished() {
            continue;
        }
        let task = ring.pending.remove(&key).unwrap();
        let out = block_on(future::poll_once(task)).expect("finished");
        adds += 1;
        ring.built_ms.push(out.build_ms);
        let centre = planet.centre + out.up * planet.radius;
        let e = commands
            .spawn((
                RigidBody::Static,
                out.collider,
                Position(centre),
                Rotation(out.rot.as_quat()),
                CollisionLayers::new(Layer::World, LayerMask::ALL),
            ))
            .id();
        ring.patches.insert(key, (e, centre, out.rot));
    }

    cost.ring_up.add(adds as u32, t_sys);
    ring.timer -= time.delta_secs_f64();
    if ring.timer > 0.0 {
        let started = ring.start_jobs(planet);
        cost.ring_sys.add(started, t_sys);
        return;
    }
    ring.timer = UPDATE_INTERVAL;
    let mut points = Vec::new();
    let mut ways = Vec::new();
    for &(p, v) in &ring.anchors {
        let on_sphere = |q: DVec3| (q - planet.centre).normalize() * planet.radius;
        ways.push((on_sphere(p), on_sphere(p + v * 0.5)));
        for q in [p, p + v * 0.5] {
            // Compare on the base sphere so terrain height does not inflate the ring.
            let rel = q - planet.centre;
            if rel.length() - planet.surface(rel) < ring.ring_radius {
                points.push(rel.normalize() * planet.radius);
            }
        }
    }
    let mut want = HashMap::new();
    for face in 0..6 {
        ring.collect(planet, face, -1.0, -1.0, 2.0, 0, &points, &mut want);
    }
    let mut queue: Vec<(bool, f64, Key, (f64, f64, f64))> = want
        .iter()
        .filter(|(key, w)| w.3 < ring.ring_radius && !ring.patches.contains_key(*key) && !ring.pending.contains_key(*key))
        .map(|(&key, &(a0, b0, size, dist))| {
            let centre = from_v3(cube_to_sphere(key.0 as usize, a0 + size * 0.5, b0 + size * 0.5)) * planet.radius;
            // (Half a patch's diagonal on top: any of its ground counts.)
            let reach = URGENT_M + ring.samples as f64 * std::f64::consts::FRAC_1_SQRT_2;
            let wide = !ways.iter().any(|&way| by_the_way(centre, way, reach));
            (wide, dist, key, (a0, b0, size))
        })
        .collect();
    // (Popped from the back: the urgent ones first, each the nearest first. The key breaks ties,
    // so the order does not depend on the map's.)
    queue.sort_by(|a, b| b.0.cmp(&a.0).then(b.1.total_cmp(&a.1)).then(b.2.cmp(&a.2)));
    ring.queue = queue.into_iter().map(|(wide, _, key, spec)| (key, spec, if wide { Kind::CollisionWide } else { Kind::Collision })).collect();
    // Jobs out of the wanted set (the anchor moved on) are cancelled by dropping their task.
    ring.pending.retain(|k, _| want.get(k).is_some_and(|w| w.3 < ring.ring_radius));
    let stale: Vec<Key> = ring.patches.keys().filter(|k| !want.contains_key(k)).copied().collect();
    for k in stale {
        let (e, _, _) = ring.patches.remove(&k).unwrap();
        commands.entity(e).despawn();
    }
    let started = ring.start_jobs(planet);
    cost.ring_sys.add(started, t_sys);
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A cell that sticks out of its patch is a hole to fall through.
    #[test]
    fn every_patch_cell_lies_inside_its_patch() {
        for radius in [5_000.0, 30_000.0, 100_000.0] {
            let ring = Ring::new(radius);
            let cells = 1u32 << ring.patch_depth;
            let size = 2.0 / cells as f64;
            let reach = ring.samples as f64 * 0.5 - 1.0;
            // Centre, edge middles and corners of a face, where the cells are widest and most skewed.
            let at = [0, 1, cells / 4, cells / 2, cells - 2, cells - 1];
            for face in 0..6 {
                for (i, j) in at.iter().flat_map(|&i| at.iter().map(move |&j| (i, j))) {
                    let (a0, b0) = (-1.0 + i as f64 * size, -1.0 + j as f64 * size);
                    let (up, t, b) = patch_frame(face, a0, b0, size);
                    for (a, c) in [(a0, b0), (a0 + size, b0), (a0, b0 + size), (a0 + size, b0 + size)] {
                        let off = (from_v3(cube_to_sphere(face, a, c)) - up) * radius;
                        let out = off.dot(t).abs().max(off.dot(b).abs());
                        assert!(out < reach, "radius {radius}: cell {face}/{i}/{j} reaches {out:.1} m, patch {reach} m");
                    }
                }
            }
        }
    }
}
