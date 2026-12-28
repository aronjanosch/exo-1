use crate::look::{tangent_frame, walk};
use crate::math::*;
use crate::planet::*;
use crate::recipe::*;

/// How far a hand-placed place that would stand in water is raised above its surface (m).
const WET_PLACE_CLEAR_M: f64 = 1.5;

pub(crate) enum EditRt {
    FlattenDisc { r: f64, roll: f64, dish: f64 },
    FlattenRect { hx: f64, hy: f64, roll: f64, dish: f64 },
    Smooth { r: f64, strength: f64 },
    Raise { r: f64, roll: f64, amount: f64, rim: f64, rim_w: f64 },
    Ways { spots: Vec<[f64; 5]>, ways: Vec<WayRt>, roll: f64 },
}

/// A way with the box it touches, so ground away from it costs four comparisons.
pub(crate) struct WayRt {
    lo: [f64; 2],
    hi: [f64; 2],
    way: GroundWay,
}

/// How far outside the nearest way `(x, y)` is (m, negative on it) and that way's level there.
fn nearest_way(ways: &[WayRt], roll: f64, x: f64, y: f64) -> Option<(f64, f64)> {
    let mut best: Option<(f64, f64)> = None;
    for w in ways.iter().filter(|w| x > w.lo[0] && x < w.hi[0] && y > w.lo[1] && y < w.hi[1]) {
        for s in w.way.pts.windows(2) {
            let ([ax, ay, az], [bx, by, bz]) = (s[0], s[1]);
            let (dx, dy) = (bx - ax, by - ay);
            let t = (((x - ax) * dx + (y - ay) * dy) / (dx * dx + dy * dy).max(1e-9)).clamp(0.0, 1.0);
            let out = (x - ax - dx * t).hypot(y - ay - dy * t) - w.way.half_width_m;
            if out < best.map_or(roll, |b| b.0) {
                best = Some((out, az + (bz - az) * t));
            }
        }
    }
    best
}

#[derive(Clone)]
pub struct Site {
    /// Index into `recipe.sites.kinds`; None for a hand-placed place.
    pub kind: Option<usize>,
    pub id: String,
    pub category: SiteCategory,
    pub dir: V3,
    /// Turn of the site's frame (rad, from local east).
    pub yaw: f64,
    pub footprint_m: f64,
    /// Height of the noise ground at the centre (m above the base radius): what flatten levels to.
    pub ground_m: f64,
    /// Reach of the edits (m) and its cosine on the unit sphere.
    pub reach_m: f64,
    pub(crate) cos_reach: f64,
    pub(crate) east: V3,
    pub(crate) north: V3,
    pub(crate) edits: std::sync::Arc<Vec<EditRt>>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Piece {
    pub prop: String,
    pub pos: V3,
    pub basis: [V3; 3],
    pub scale: f64,
    pub tint: [f32; 3],
    /// Ground height under the piece and how far it is sunk (tests: no floating, no burying).
    pub ground_m: f64,
    pub sink_m: f64,
}

#[derive(Clone)]
struct Rng(u64);
impl Rng {
    fn new(seed: u64) -> Rng {
        Rng(seed | 1)
    }
    fn next(&mut self) -> f64 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        (self.0 >> 11) as f64 / (1u64 << 53) as f64
    }
}

/// How many items a thread takes at a time: most candidates are turned down in no time.
const BITE: usize = 8;

/// Runs `body` with a function that maps `f` over a batch on all cores, in order. The threads
/// live as long as `body`: it asks for many small batches.
fn with_workers<I: Copy + Send + Sync, O: Send, R>(f: impl Fn(I) -> O + Sync, body: impl FnOnce(&mut dyn FnMut(&[I]) -> Vec<O>) -> R) -> R {
    use std::sync::atomic::{AtomicUsize, Ordering};
    use std::sync::{mpsc, Arc};
    type Batch<I> = Arc<(Vec<I>, AtomicUsize)>;
    let f = &f;
    // Judges bites of the batch until none is left, each handed to `out` with where it starts.
    let work = |batch: &Batch<I>, out: &mut dyn FnMut(usize, Vec<O>) -> bool| loop {
        let from = batch.1.fetch_add(BITE, Ordering::Relaxed);
        let Some(rest) = batch.0.get(from..).filter(|r| !r.is_empty()) else { break };
        if !out(from, rest.iter().take(BITE).map(|&x| f(x)).collect()) {
            break;
        }
    };
    let helpers = std::thread::available_parallelism().map_or(1, |t| t.get()) - 1;
    std::thread::scope(|s| {
        // Each batch comes with its own way back: it closes when a judge dies, and the wait ends.
        type Job<I, O> = (Batch<I>, mpsc::Sender<(usize, Vec<O>)>);
        let jobs: Vec<mpsc::Sender<Job<I, O>>> = (0..helpers)
            .map(|_| {
                let (send, receive) = mpsc::channel::<Job<I, O>>();
                s.spawn(move || {
                    for (batch, done) in receive {
                        work(&batch, &mut |from, judged| done.send((from, judged)).is_ok());
                    }
                });
                send
            })
            .collect();
        // (`jobs` goes with this closure, which ends the workers before the scope joins them.)
        let mut map = move |items: &[I]| {
            let batch: Batch<I> = Arc::new((items.to_vec(), AtomicUsize::new(0)));
            let woken = jobs.len().min(items.len().saturating_sub(1) / BITE);
            let (done, results) = mpsc::channel();
            for job in &jobs[..woken] {
                job.send((batch.clone(), done.clone())).expect("a site worker died");
            }
            drop(done);
            let mut out: Vec<Option<O>> = items.iter().map(|_| None).collect();
            let mut left = items.len();
            let mut put = |from: usize, judged: Vec<O>| {
                left -= judged.len();
                for (slot, x) in out[from..].iter_mut().zip(judged) {
                    *slot = Some(x);
                }
                true
            };
            work(&batch, &mut put);
            // Only the bites are waited for, not the workers: one that wakes late finds none.
            while left > 0 {
                let (from, judged) = results.recv().expect("a site worker died");
                left -= judged.len();
                for (slot, x) in out[from..].iter_mut().zip(judged) {
                    *slot = Some(x);
                }
            }
            out.into_iter().map(|x| x.expect("every item judged")).collect()
        };
        body(&mut map)
    })
}

pub(crate) fn edit_rt(e: &Edit) -> (EditRt, f64) {
    match *e {
        Edit::Flatten { radius_m: Some(r), rolloff_m, dish_m, .. } => (EditRt::FlattenDisc { r, roll: rolloff_m, dish: dish_m }, r + rolloff_m),
        Edit::Flatten { half_extent_m: Some([hx, hy]), rolloff_m, dish_m, .. } => (EditRt::FlattenRect { hx, hy, roll: rolloff_m, dish: dish_m }, hx.hypot(hy) + rolloff_m),
        Edit::Flatten { .. } => (EditRt::FlattenDisc { r: 0.0, roll: 0.0, dish: 0.0 }, 0.0),
        Edit::Smooth { radius_m, strength, .. } => (EditRt::Smooth { r: radius_m, strength }, radius_m * 1.5),
        Edit::Raise { radius_m, rolloff_m, amount_m, rim_m, rim_width_m, .. } => {
            (EditRt::Raise { r: radius_m, roll: rolloff_m, amount: amount_m, rim: rim_m, rim_w: rim_width_m }, radius_m + rolloff_m + rim_width_m * 3.0)
        }
        Edit::Ways { ref spots, ref ways, rolloff_m, .. } => {
            let spot = spots.iter().map(|s| s[0].hypot(s[1]) + s[2] + s[4]);
            let reach = ways.iter().flat_map(|w| w.pts.iter().map(|p| p[0].hypot(p[1]) + w.half_width_m + rolloff_m)).chain(spot).fold(0.0, f64::max);
            let ways = ways
                .iter()
                .map(|w| {
                    let edge = |k: usize, sign: f64| sign * w.pts.iter().map(|p| sign * p[k]).fold(f64::MIN, f64::max) + sign * (w.half_width_m + rolloff_m);
                    WayRt { lo: [edge(0, -1.0), edge(1, -1.0)], hi: [edge(0, 1.0), edge(1, 1.0)], way: w.clone() }
                })
                .collect();
            (EditRt::Ways { spots: spots.clone(), ways, roll: rolloff_m }, reach)
        }
    }
}

impl Planet {
    /// The height function's last step: the ground edits of every site in reach, in order.
    /// `base` is the noise height at `dir` (shape, stamps, bands).
    pub(crate) fn apply_edits(&self, dir: V3, base: f64) -> f64 {
        let mut h = base;
        for &i in self.site_grid.at(dir) {
            h = self.apply_edits_one(&self.sites[i as usize], dir, h);
        }
        h
    }

    /// One site's edits on the height `h` at `dir`: none beyond its reach.
    pub(crate) fn apply_edits_one(&self, s: &Site, dir: V3, mut h: f64) -> f64 {
        let dc = dir.dot(s.dir);
        if dc <= s.cos_reach {
            return h;
        }
        let x = self.radius * dir.dot(s.east).clamp(-1.0, 1.0).asin();
        let y = self.radius * dir.dot(s.north).clamp(-1.0, 1.0).asin();
        let d = x.hypot(y);
        for e in s.edits.iter() {
            match *e {
                EditRt::FlattenDisc { r, roll, dish } => {
                    let w = 1.0 - smoothstep(r, r + roll.max(1e-6), d);
                    let t = (d / r.max(1e-6)).min(1.0);
                    h += (s.ground_m - dish * (1.0 - t * t) - h) * w;
                }
                EditRt::FlattenRect { hx, hy, roll, dish } => {
                    let out = (x.abs() - hx).max(0.0).hypot((y.abs() - hy).max(0.0));
                    let w = 1.0 - smoothstep(0.0, roll.max(1e-6), out);
                    let t = (x.abs() / hx.max(1e-6)).max(y.abs() / hy.max(1e-6)).min(1.0);
                    h += (s.ground_m - dish * (1.0 - t * t) - h) * w;
                }
                EditRt::Smooth { r, strength } => {
                    let w = 1.0 - smoothstep(r * 0.5, r * 1.5, d);
                    if w > 0.0 {
                        let mut sum = 0.0;
                        for k in 0..6 {
                            let a = k as f64 / 6.0 * std::f64::consts::TAU;
                            sum += self.base_height_at(walk(dir, s.east * a.cos() + s.north * a.sin(), r * 0.5, self.radius));
                        }
                        h += (sum / 6.0 - h) * w * strength.clamp(0.0, 1.0);
                    }
                }
                EditRt::Raise { r, roll, amount, rim, rim_w } => {
                    let w = 1.0 - smoothstep(r, r + roll.max(1e-6), d);
                    h += amount * w + rim * (-((d - r) / rim_w.max(1e-6)).powi(2)).exp();
                }
                EditRt::Ways { ref spots, ref ways, roll } => {
                    let mut kept = false;
                    for &[sx, sy, r, level, spot_roll] in spots {
                        let out = (x - sx).hypot(y - sy) - r;
                        h += (level - h) * (1.0 - smoothstep(0.0, spot_roll.max(1e-6), out));
                        kept |= out < 0.0;
                    }
                    if !kept && let Some((out, level)) = nearest_way(ways, roll, x, y) {
                        h += (level - h) * (1.0 - smoothstep(0.0, roll.max(1e-6), out));
                    }
                }
            }
        }
        h
    }

    /// The largest rise of the noise ground (before edits) across the span of `2 * radius_m`
    /// through `dir`, in its two tangent directions (m). A plain is a small value.
    pub fn plain_rise_m(&self, dir: V3, radius_m: f64) -> f64 {
        let d = dir.normalized();
        let (e, n) = tangent_frame(d);
        [e, n]
            .into_iter()
            .map(|t| (self.base_height_at(walk(d, t, radius_m, self.radius)) - self.base_height_at(walk(d, -t, radius_m, self.radius))).abs())
            .fold(0.0, f64::max)
    }

    fn kind_allowed_in(&self, k: &SiteKind, biome: u8) -> bool {
        k.biomes.as_ref().is_none_or(|b| b.contains(&biome))
            && self.recipe.biomes.iter().find(|r| r.id == biome).is_none_or(|r| r.sites.as_ref().is_none_or(|l| l.contains(&k.id)))
    }

    /// What the ground at `d` says to kind `ki`, whatever stands there already: its height above
    /// the sea and height, or `None` where the kind cannot stand. The dear checks come last.
    fn site_ground(&self, ki: usize, reach_k: f64, d: V3) -> Option<(f64, f64)> {
        let k = &self.recipe.sites.kinds[ki];
        // No lake or river within the edits' reach, so they do not dam one; no site on a canyon's
        // floor or wall: its edits would fill it.
        if self.water_within(d, reach_k) || self.canyons.touches(d, reach_k) {
            return None;
        }
        let d1 = d.normalized();
        let face = face_of(d1);
        let (a, b) = sphere_to_face_ab(face, d1);
        let (h, f) = self.height_ab(face, a, b, d1);
        let ha = h - self.sea;
        if ha < k.height_above_sea_m[0] || ha > k.height_above_sea_m[1] || self.water_depth_ab(face, a, b, h) > 0.0 {
            return None;
        }
        if !self.kind_allowed_in(k, self.biome_for(ha, &f, self.stamp_height(d1).1)) {
            return None;
        }
        let slope = self.slope_deg(d1);
        if slope < k.slope_deg[0] || slope > k.slope_deg[1] || k.plain.as_ref().is_some_and(|pl| self.plain_rise_m(d, pl.radius_m) > pl.max_rise_m) {
            return None;
        }
        Some((ha, h))
    }

    /// The global pass: landmarks first (highest candidate), then the site kinds in turns,
    /// each new site the candidate farthest from all sites so far. Returns the sites and the kinds
    /// that missed their minimum count.
    pub(crate) fn place_sites_v2(&self) -> (Vec<Site>, Vec<String>, Vec<(u32, V3, f64, f64)>) {
        let rule = &self.recipe.sites;
        let mut rng = Rng::new(0x9E3779B97F4A7C15 ^ (self.recipe.seed as u64).wrapping_mul(0xBF58476D1CE4E5B9));
        let kinds = &rule.kinds;
        let want: Vec<u32> = kinds.iter().map(|k| self.count_pick(k.count, k.per_100_km2, rng.next())).collect();
        // Hand-placed places first: fixed, and the generated sites keep away from them.
        let mut placed: Vec<Site> = Vec::new();
        let mut generated: Vec<(u32, V3, f64, f64)> = Vec::new();
        let mut place_misses = Vec::new();
        for pl in &self.places {
            let (level, wet) = self.place_level(pl);
            if wet > 0.0 {
                place_misses.push(format!("place {}: stands in water ({wet:.1} m deep), raised above it", pl.id));
            }
            placed.push(pl.site(level, self.radius));
        }
        // Sites by place. A kind's separation, a budget radius or a hand-placed place's clearance
        // never exceeds the widest of them, which is the grid's cell.
        let max_reach_k = kinds.iter().map(|k| k.edits.iter().map(|e| edit_rt(e).1).fold(k.footprint_m, f64::max)).fold(0.0, f64::max);
        let widest = kinds
            .iter()
            .map(|k| k.min_separation_m.max(k.min_separation_all_m))
            .chain(placed.iter().map(|s| s.reach_m + max_reach_k))
            .chain(rule.budgets.iter().map(|b| b.radius_m))
            .fold(100.0, f64::max);
        let mut near = crate::grid::Grid::new(widest, self.radius);
        for (i, s) in placed.iter().enumerate() {
            near.insert_point(i as u32, s.dir);
        }
        // Read by all the judges, written between their batches.
        let standing = std::sync::RwLock::new((placed, near));
        let mut tries = vec![0u32; kinds.len()];
        let mut got = vec![0u32; kinds.len()];
        let dist = |a: V3, b: V3| self.radius * a.dot(b).clamp(-1.0, 1.0).acos();
        let mut order: Vec<usize> = (0..kinds.len()).filter(|&i| kinds[i].prefer_high).collect();
        order.extend((0..kinds.len()).filter(|&i| !kinds[i].prefer_high));
        let scaled_candidates = ((rule.candidates as f64) * (want.iter().sum::<u32>() as f64 / 30.0).max(1.0)) as u32;
        // Share of each kind's candidates the ground takes, as seen so far: how far to look ahead.
        let mut takes = vec![(1.0, 2.0); kinds.len()];
        let reach: Vec<f64> = kinds.iter().map(|k| k.edits.iter().map(|e| edit_rt(e).1).fold(k.footprint_m, f64::max)).collect();
        let draw = |rng: &mut Rng| {
            let z = rng.next() * 2.0 - 1.0;
            let phi = rng.next() * std::f64::consts::TAU;
            let rr = (1.0 - z * z).sqrt();
            v3(rr * phi.cos(), z, rr * phi.sin())
        };
        // What a candidate is worth where it can stand: (score, ground height).
        let judge = |(ki, d): (usize, V3)| {
            let k = &kinds[ki];
            let reach_k = reach[ki];
            let (placed, near) = &*standing.read().expect("no judge died");
            let room = !near.any_near(d, widest, |i| {
                let s = &placed[i as usize];
                let sep = match s.kind {
                    Some(sk) if sk == ki => k.min_separation_m.max(k.min_separation_all_m),
                    Some(sk) => k.min_separation_all_m.max(kinds[sk].min_separation_all_m),
                    // A hand-placed place: clear of its reach plus this kind's footprint.
                    None => k.min_separation_all_m.max(s.reach_m + reach_k),
                };
                dist(s.dir, d) < sep
            })
            // Never under a stamp (the stamps' grid holds their reach plus the widest footprint).
            && !self.stamp_grid.at(d).iter().any(|&i| {
                let s = &self.stamps[i as usize];
                dist(s.c, d) < s.reach_m + k.footprint_m
            })
            && !rule.budgets.iter().any(|b| {
                let mut n = 0u32;
                b.category == k.category
                    && near.any_near(d, b.radius_m, |i| {
                        let s = &placed[i as usize];
                        n += (s.category == b.category && dist(s.dir, d) < b.radius_m) as u32;
                        n >= b.max
                    })
            });
            if !room {
                return None;
            }
            let (ha, height) = self.site_ground(ki, reach_k, d)?;
            let score = if k.prefer_high {
                ha
            } else {
                // Distance to the nearest site: exact up to three cells, beyond that "far".
                let mut nearest = f64::MAX;
                for within in [widest, 3.0 * widest] {
                    near.any_near(d, within, |i| {
                        nearest = nearest.min(dist(placed[i as usize].dir, d));
                        false
                    });
                    if nearest <= within {
                        break;
                    }
                }
                nearest
            };
            Some((score, height))
        };
        with_workers(judge, |eval| loop {
            let mut any = false;
            for &ki in &order {
                if got[ki] >= want[ki] || tries[ki] >= scaled_candidates {
                    continue;
                }
                any = true;
                let best_of = rule.best_of.max(1);
                let mut best: Option<(f64, V3, f64)> = None;
                let mut found = 0;
                while found < best_of && tries[ki] < scaled_candidates {
                    // The next candidates of the sequence, judged on all cores ahead of their
                    // turn and then taken in order. What was drawn and not reached is drawn again.
                    let ahead = ((best_of - found) as f64 * takes[ki].1 / takes[ki].0).ceil() as usize;
                    let ahead = ahead.clamp(1, (scaled_candidates - tries[ki]).min(1 << 14) as usize);
                    let mut peek = rng.clone();
                    let window: Vec<(usize, V3)> = (0..ahead).map(|_| (ki, draw(&mut peek))).collect();
                    for (&(_, d), judged) in window.iter().zip(eval(&window)) {
                        tries[ki] += 1;
                        takes[ki].1 += 1.0;
                        draw(&mut rng);
                        let Some((score, height)) = judged else { continue };
                        takes[ki].0 += 1.0;
                        found += 1;
                        if best.is_none_or(|b| score > b.0) {
                            best = Some((score, d, height));
                        }
                        if found == best_of {
                            break;
                        }
                    }
                }
                if let Some((_, d, ground)) = best {
                    let yaw = rng.next() * std::f64::consts::TAU;
                    let (placed, near) = &mut *standing.write().expect("no judge died");
                    near.insert_point(placed.len() as u32, d);
                    placed.push(self.make_site(ki, d, yaw, ground));
                    generated.push((ki as u32, d, yaw, ground));
                    got[ki] += 1;
                }
            }
            if !any {
                break;
            }
        });
        let (placed, _) = standing.into_inner().expect("no judge died");
        let mut misses: Vec<String> = kinds
            .iter()
            .enumerate()
            .filter_map(|(i, k)| {
                let min_count = self.count_range(k.count, k.per_100_km2).0;
                (got[i] < min_count).then(|| format!("site kind {}: placed {} of at least {} ({} candidates)", k.id, got[i], min_count, tries[i]))
            })
            .collect();
        misses.extend(place_misses);
        (placed, misses, generated)
    }

    pub(crate) fn make_site(&self, ki: usize, d: V3, yaw: f64, ground: f64) -> Site {
        let k = &self.recipe.sites.kinds[ki];
        let (e0, n0) = tangent_frame(d);
        let east = e0 * yaw.cos() + n0 * yaw.sin();
        let north = d.cross(east);
        let mut edits: Vec<&Edit> = k.edits.iter().collect();
        edits.sort_by_key(|e| e.order());
        let (rts, reaches): (Vec<EditRt>, Vec<f64>) = edits.into_iter().map(edit_rt).unzip();
        let reach = reaches.iter().copied().fold(0.0, f64::max);
        Site {
            kind: Some(ki),
            id: k.id.clone(),
            category: k.category,
            dir: d,
            yaw,
            footprint_m: k.footprint_m,
            ground_m: ground,
            reach_m: reach,
            cos_reach: (reach / self.radius).cos(),
            east,
            north,
            edits: std::sync::Arc::new(rts),
        }
    }

    /// The height a hand-placed place's ground is levelled to, and the water's depth over the
    /// spot: the fresh bake and the cached one must agree on it.
    fn place_level(&self, pl: &crate::place::Place) -> (f64, f64) {
        let smp = self.sample(pl.dir());
        // The place is fixed and the terrain is not: in water its levelled ground is an island.
        let raise = if smp.water_depth > 0.0 { smp.water_depth + WET_PLACE_CLEAR_M } else { 0.0 };
        let mut level = smp.height + raise;
        // With `borders` the whole levelled ground of a landing place stands clear of lakes and
        // rivers, not only its centre.
        if self.recipe.pieces.borders && crate::room::is_landing_place(pl) {
            for d in self.levelled_points(&pl.id) {
                let face = face_of(d);
                let (a, b) = sphere_to_face_ab(face, d);
                if let Some(water) = self.water_level_ab(face, a, b) {
                    level = level.max(water + WET_PLACE_CLEAR_M);
                }
            }
        }
        (level, smp.water_depth.max(0.0))
    }

    /// The sites of a cache: the hand-placed places (cheap, on the noise ground), then the generated
    /// ones as the placement found them.
    pub(crate) fn restore_sites(&self, c: &crate::coarse::SiteCache) -> Vec<Site> {
        let mut out: Vec<Site> = self.places.iter().map(|pl| pl.site(self.place_level(pl).0, self.radius)).collect();
        out.extend(c.sites.iter().map(|&(ki, d, yaw, g)| self.make_site(ki as usize, d, yaw, g)));
        out
    }

    /// The pieces of site `i`'s kit, standing on the edited ground.
    pub fn site_pieces(&self, i: usize) -> Vec<Piece> {
        let Some(s) = self.sites.get(i) else { return Vec::new() };
        let Some(kind) = s.kind.map(|k| &self.recipe.sites.kinds[k]) else { return Vec::new() };
        let Some(kit) = self.recipe.sites.kits.get(&kind.kit) else { return Vec::new() };
        let mut rng = Rng::new(0xD1B54A32D192ED03 ^ (self.recipe.seed as u64).wrapping_mul(0x94D049BB133111EB) ^ (i as u64 + 1).wrapping_mul(0x2545F4914F6CDD1D));
        let mut out = Vec::new();
        for p in kit {
            let spots: Vec<[f64; 2]> = match &p.scatter {
                None => vec![p.at],
                Some(sc) => {
                    let n = (sc.count[0] + ((sc.count[1] - sc.count[0] + 1) as f64 * rng.next()) as u32).min(sc.count[1]);
                    (0..n)
                        .map(|_| {
                            let a = rng.next() * std::f64::consts::TAU;
                            let r = sc.radius_m[0] + (sc.radius_m[1] - sc.radius_m[0]) * rng.next().sqrt();
                            [p.at[0] + r * a.cos(), p.at[1] + r * a.sin()]
                        })
                        .collect()
                }
            };
            for at in spots {
                let off = s.east * at[0] + s.north * at[1];
                let m = at[0].hypot(at[1]);
                let dir = if m > 1e-9 { walk(s.dir, off * (1.0 / m), m, self.radius) } else { s.dir };
                let ground = self.height_at(dir);
                let (e, n) = tangent_frame(dir);
                let hh = |v: V3| v.normalized() * (self.radius + self.height_at(v.normalized()));
                let eps = 0.5 / self.radius;
                let nrm = (hh(dir + e * eps) - hh(dir - e * eps)).cross(hh(dir + n * eps) - hh(dir - n * eps)).normalized();
                let nrm = if nrm.dot(dir) < 0.0 { -nrm } else { nrm };
                let up = (dir * (1.0 - p.align) + nrm * p.align).normalized();
                let yaw = s.yaw + p.yaw_deg.map(|d| d.to_radians()).unwrap_or_else(|| rng.next() * std::f64::consts::TAU);
                let (te, tn) = tangent_frame(up);
                let x = te * yaw.cos() + tn * yaw.sin();
                let z = x.cross(up);
                let scale = p.scale.pick(rng.next());
                out.push(Piece {
                    prop: p.prop.clone(),
                    pos: dir * (self.radius + ground - p.sink_m * scale),
                    basis: [x, up, z],
                    scale,
                    tint: p.tint,
                    ground_m: ground,
                    sink_m: p.sink_m * scale,
                });
            }
        }
        out
    }
}
