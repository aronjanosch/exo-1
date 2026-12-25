//! Spike 15, piece `badlands`: one region made by hand, to see how good the ground can look
//! before anything goes planet-wide. A high dry plateau with one great canyon through it: a
//! course of its own with side canyons ending in cirques, a floor that widens from narrows to
//! bowls, a V-shaped inner gorge under broad upper walls, and rock strata at fixed heights that
//! turn the walls into cliffs and talus slopes. Buttes stand in the bowls. A heightfield, worked
//! in flat coordinates around the region's middle. No water: the floor stays above the sea, so
//! nothing needs to know where the ocean is connected.
use crate::look::{tangent_frame, walk};
use crate::math::*;
use crate::recipe::BadlandsSpec;
use crate::rivers::vnoise;
use std::collections::BTreeMap;

/// Sample spacing along the courses (m) and the size of the lookup cells.
/// Half width of the side narrows (m).
const NARROW_HALF_M: f64 = 22.5;
const STEP_M: f64 = 80.0;
const CELL_M: f64 = 250.0;
/// How far from a floor's edge a wall can still be under the plateau (m).
const WALL_REACH_M: f64 = 1300.0;
/// The plateau's edge: from its outline down to the surrounding ground over this width (m).
const SCARP_M: f64 = 1500.0;
/// The floor stays this far above the sea (m).
const DRY_M: f64 = 30.0;
/// The canyon's line bends no tighter than this (m), for a ship at speed.
const FLY_BEND_M: f64 = 160.0;

/// What the choice of the region reads from the planet.
pub trait Country {
    /// The ground without the region (m above the base radius).
    fn ground(&self, dir: V3) -> f64;
    fn moisture(&self, dir: V3) -> f64;
    /// Chain and rift masks 0..1.
    fn plates(&self, dir: V3) -> (f64, f64);
    fn lake(&self, dir: V3) -> bool;
}

/// One rock layer: its top (m above the base radius), whether it is hard, and its colour.
#[derive(Debug, Clone, Copy)]
pub struct Layer {
    pub top: f64,
    pub hard: bool,
    pub color: [f32; 3],
}

#[derive(Debug, Clone, Copy, Default)]
struct Point {
    at: [f64; 2],
    floor: f64,
    half: f64,
    /// Height of the inner gorge and width of the bench over it (m).
    inner: f64,
    bench: f64,
    /// How much steeper one side is than the other (-1..1).
    lean: f64,
}

#[derive(Debug, Clone, Copy)]
struct Butte {
    at: [f64; 2],
    radius: f64,
    top: f64,
}

/// Where a place lies against one segment of a course.
struct Against {
    /// Distance outside the segment's floor (m).
    edge: f64,
    t: f64,
    /// Distance from the segment's line, and the way there.
    d: f64,
    off: [f64; 2],
    ab: [f64; 2],
    len2: f64,
    half: f64,
}

/// Segments of one course in a row (by their first points), and what bounds them all: most are
/// ruled out together.
#[derive(Debug, Clone, Copy)]
struct Block {
    first: u32,
    end: u32,
    lo: [f64; 2],
    hi: [f64; 2],
    half: f64,
    floor: f64,
    /// Least and most.
    inner: [f64; 2],
    bench: f64,
}

/// Segments in a block.
const BLOCK: usize = 8;

impl Block {
    /// How far `at` is from the box around the block's segments: no segment is closer.
    #[inline]
    fn distance(&self, at: [f64; 2]) -> f64 {
        let d = [0, 1].map(|c| (self.lo[c] - at[c]).max(at[c] - self.hi[c]).max(0.0));
        (d[0] * d[0] + d[1] * d[1]).sqrt()
    }
}

/// The blocks reaching each cell of a rectangle of cells.
#[derive(Default)]
struct Cells {
    lo: [i32; 2],
    size: [i32; 2],
    /// Where each cell's blocks start in `list`; one more than cells.
    start: Vec<u32>,
    list: Vec<u32>,
}

impl Cells {
    #[inline]
    fn at(&self, at: [f64; 2]) -> &[u32] {
        let x = (at[0] / CELL_M).floor() as i32 - self.lo[0];
        let y = (at[1] / CELL_M).floor() as i32 - self.lo[1];
        if x < 0 || y < 0 || x >= self.size[0] || y >= self.size[1] {
            return &[];
        }
        let k = (y * self.size[0] + x) as usize;
        &self.list[self.start[k] as usize..self.start[k + 1] as usize]
    }
}

/// What a place in the region is, for colour and scatter.
#[derive(Debug, Clone, Copy, Default)]
pub struct Place {
    /// How much it belongs to the region (0..1).
    pub weight: f64,
    /// Distance outside the nearest floor (m); 0 or less on it.
    pub from_floor: f64,
    /// How much it is a dry channel of the floor (0..1).
    pub bed: f64,
    /// The place in a region of the `regions` piece.
    pub region: Option<crate::regions::RegionPlace>,
}

#[derive(Default)]
pub struct Badlands {
    pub centre: V3,
    pub radius_m: f64,
    /// The plateau's height above the base radius.
    pub top_m: f64,
    /// Rock layers from the bottom up.
    pub layers: Vec<Layer>,
    /// The great canyon from its head to its mouth: index ranges into `points` per course, the
    /// first the main one.
    courses: Vec<(usize, usize)>,
    points: Vec<Point>,
    buttes: Vec<Butte>,
    /// The large side canyons: (main point they leave at, first point, end).
    bays: Vec<(usize, usize, usize)>,
    /// The layers lie tilted (rise per metre east and north) and two faults step them
    /// (normal east, normal north, distance along it, step), all in flat metres.
    pub tilt: [f64; 2],
    pub faults: [[f64; 4]; 2],
    blocks: Vec<Block>,
    cells: Cells,
    /// The thickest hard layer (m).
    hard_m: f64,
    e: V3,
    n: V3,
    planet_radius: f64,
    seed: f64,
    /// Rain over the region's samples that was dry (share), river nodes inside it, and the
    /// chain mask and rift mask nearest it: how well the chosen place fits.
    pub dry_share: f64,
    pub rivers_inside: usize,
    /// The plateau's outline comes from the `regions` piece.
    pub outlined: bool,
}

struct Rng(u64);
impl Rng {
    fn next(&mut self) -> f64 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        (self.0 >> 11) as f64 / (1u64 << 53) as f64
    }
    fn within(&mut self, lo: f64, hi: f64) -> f64 {
        lo + (hi - lo) * self.next()
    }
}

/// Smooth noise -1..1 over `wave` metres of the flat coordinates.
fn noise(at: [f64; 2], wave: f64, salt: f64) -> f64 {
    vnoise(v3(at[0] / wave + salt, at[1] / wave - salt * 0.37, salt * 1.91))
}

impl Badlands {
    pub fn is_empty(&self) -> bool {
        self.points.is_empty()
    }

    fn local(&self, dir: V3) -> Option<[f64; 2]> {
        let cos = dir.dot(self.centre);
        // Nothing of the region reaches further than twice its radius.
        if cos < (2.2 * self.radius_m / self.planet_radius).cos() {
            return None;
        }
        let (x, y) = (dir.dot(self.e), dir.dot(self.n));
        let flat = (x * x + y * y).sqrt();
        if flat < 1e-12 {
            return Some([0.0, 0.0]);
        }
        let k = self.planet_radius * cos.clamp(-1.0, 1.0).acos() / flat;
        Some([x * k, y * k])
    }

    pub fn dir_at(&self, at: [f64; 2]) -> V3 {
        let r = (at[0] * at[0] + at[1] * at[1]).sqrt();
        if r < 1e-9 {
            return self.centre;
        }
        walk(self.centre, self.e * (at[0] / r) + self.n * (at[1] / r), r, self.planet_radius)
    }

    /// The rock's profile: elevation `z` as the layers shape it. A hard layer holds back as a
    /// bench at its foot and stands as a cliff at its top; a soft one lies as a slope.
    /// `ledges` fades each hard layer's bench in and out, its own way: two noise values at
    /// the place, turned by the layer's number.
    fn strata(&self, z: f64, ledges: [f64; 2]) -> f64 {
        let mut below = f64::NAN;
        for (i, l) in self.layers.iter().enumerate() {
            if z < l.top {
                if below.is_nan() {
                    return z;
                }
                let f = (z - below) / (l.top - below);
                let g = if l.hard {
                    let turn = i as f64 * 2.4;
                    let k = smoothstep(-0.3, 0.2, ledges[0] * turn.cos() + ledges[1] * turn.sin());
                    f + (smoothstep(0.55, 0.85, f) - f) * k
                } else {
                    f
                };
                return below + (l.top - below) * g;
            }
            below = l.top;
        }
        z
    }

    /// The region's east and north at its middle.
    pub fn axes(&self) -> (V3, V3) {
        (self.e, self.n)
    }

    /// `lift` at a direction; 0 outside the region's reach.
    pub fn lift_at(&self, dir: V3) -> f64 {
        self.local(dir).map_or(0.0, |at| self.lift(at))
    }

    pub fn layer_at(&self, z: f64) -> Option<&Layer> {
        self.layers.iter().find(|l| z < l.top).or(self.layers.last())
    }

    /// How far the layers are lifted at flat place `at` (tilt and faults), in the same plane
    /// projection the terrain shader has.
    fn lift(&self, at: [f64; 2]) -> f64 {
        let a = (at[0] * at[0] + at[1] * at[1]).sqrt() / self.planet_radius;
        let k = 1.0 - a * a / 6.0;
        let (x, y) = (at[0] * k, at[1] * k);
        self.faults.iter().fold(x * self.tilt[0] + y * self.tilt[1], |h, f| h + f[3] * smoothstep(-25.0, 25.0, x * f[0] + y * f[1] - f[2]))
    }

    /// The distance outside the nearest floor at flat place `at` (0 or less on it) and that
    /// floor's half width, `f64::MAX` where no wall reaches; with it the segment it is.
    fn nearest(&self, at: [f64; 2]) -> (f64, f64, u32) {
        let (mut nearest, mut wide, mut seg) = (f64::MAX, 0.0, u32::MAX);
        for &b in self.cells.at(at) {
            let block = &self.blocks[b as usize];
            let edge = block.distance(at) - block.half;
            // (A millimetre, so rounding can not skip the segment that wins.)
            if edge - 1e-3 >= nearest || edge - 1e-3 > WALL_REACH_M {
                continue;
            }
            for i in block.first..block.end {
                let s = self.against(i, at);
                if s.edge <= WALL_REACH_M && s.edge < nearest {
                    (nearest, wide, seg) = (s.edge, s.half, i);
                }
            }
        }
        (nearest, wide, seg)
    }

    /// How flat place `at` lies against the segment from point `i`.
    #[inline]
    fn against(&self, i: u32, at: [f64; 2]) -> Against {
        let (p, q) = (&self.points[i as usize], &self.points[i as usize + 1]);
        let ab = [q.at[0] - p.at[0], q.at[1] - p.at[1]];
        let ap = [at[0] - p.at[0], at[1] - p.at[1]];
        let len2 = (ab[0] * ab[0] + ab[1] * ab[1]).max(1e-9);
        let t = ((ap[0] * ab[0] + ap[1] * ab[1]) / len2).clamp(0.0, 1.0);
        let off = [ap[0] - ab[0] * t, ap[1] - ab[1] * t];
        let d = (off[0] * off[0] + off[1] * off[1]).sqrt();
        let half = p.half + (q.half - p.half) * t;
        Against { edge: d - half, t, d, off, ab, len2, half }
    }

    /// The canyons' cut at flat place `at`: the ground they allow there, the distance outside
    /// the nearest floor, and how much it is a dry channel. Where they allow more than `cap`,
    /// the first is only some height of at least `cap` (but `f64::MAX` still means no canyon).
    fn canyon(&self, at: [f64; 2], cap: f64) -> (f64, f64, f64) {
        let (nearest, wide, closest) = self.nearest(at);
        if closest == u32::MAX {
            return (f64::MAX, f64::MAX, 0.0);
        }
        // Spurs and alcoves: the walls' distance wanders on three scales.
        // Flutes and gullies are creased (the absolute value), so cliffs break into ribs.
        let wander = noise(at, 620.0, self.seed) * 210.0 + noise(at, 210.0, self.seed + 3.0) * 85.0 + (noise(at, 75.0, self.seed + 7.0).abs() - 0.3) * 40.0 + (noise(at, 24.0, self.seed + 9.0).abs() - 0.3) * 11.0;
        // (Room for what the dry channels and terraces below take off.)
        let (mut low, mut floor_at) = (cap + 20.0, 0.0);
        // (The fine noises are built by the first segment that needs them.)
        let mut crags = None;
        let crag_noise = || (noise(at, 17.0, self.seed + 5.0).abs() - 0.3) * 13.0 + (noise(at, 6.0, self.seed + 6.0).abs() - 0.3) * 4.0;
        let mut ledge = None;
        let ledge_noise = || noise(at, 260.0, self.seed + 91.0) * 16.0 + noise(at, 40.0, self.seed + 93.0) * 4.0;
        let lift = self.lift(at);
        let ledges = [noise(at, 520.0, self.seed + 103.0), noise(at, 360.0, self.seed + 107.0)];
        // Stretches where the wall is one cliff through several layers, others where it is
        // gentle; ledges that widen and close; talus that buries them.
        let cliff = smoothstep(0.2, 0.55, noise(at, 640.0, self.seed + 109.0));
        let gentle = noise(at, 1100.0, self.seed + 113.0);
        let widen = (1.0 + 1.3 * noise(at, 330.0, self.seed + 127.0)).max(0.0);
        let talus = smoothstep(0.3, 0.5, noise(at, 300.0, self.seed + 131.0));
        // Rubble: lumps, and rills running down it.
        let mut rubble = None;
        let rubble_noise = || (noise(at, 13.0, self.seed + 139.0).abs() - 0.3) * 6.0 + (noise(at, 38.0, self.seed + 149.0).abs() - 0.3) * 11.0;
        let mut talus_top = None;
        // The most the layers, crags and ledges below take off a wall's smooth profile: a hard
        // layer's bench with its thin beds, the crags, the ledges.
        let dent = (0.55 * self.hard_m + 2.8) * (1.0 - 0.8 * cliff) + 5.2 + 10.8 * (1.0 - 0.7 * cliff) + 0.1;
        // The least steep a wall can be at its foot and above its bench, whichever way it leans.
        let (k1_low, k2_low) = (2.7 * 0.55, 1.05 * 0.55 * (1.0 + 0.45 * gentle) * (1.0 + 2.2 * cliff));
        let mut wall = |i: u32, s: Against, low: &mut f64| {
            let Against { edge, t, d, off, ab, len2, half } = s;
            let (p, q) = (&self.points[i as usize], &self.points[i as usize + 1]);
            let mix = |a: f64, b: f64| a + (b - a) * t;
            let mut u = edge;
            // (The narrows are too tight for the walls to wander.)
            let calm = if self.outlined { 0.05 + 0.95 * smoothstep(NARROW_HALF_M + 4.0, 60.0, half) } else { 1.0 };
            u += wander * smoothstep(-10.0, 70.0, u) * calm;
            let floor = mix(p.floor, q.floor);
            let mut rise = 0.0;
            if u > 0.0 {
                // Which side of the course, smoothly (the sine of the angle to it).
                let side = (ab[0] * off[1] - ab[1] * off[0]) / (len2.sqrt() * d.max(1.0));
                let lean = 1.0 + 0.45 * mix(p.lean, q.lean) * side.clamp(-1.0, 1.0);
                let (inner, bench) = (mix(p.inner, q.inner), mix(p.bench, q.bench) * widen);
                let (k1, k2) = (2.7 * lean, 1.05 * lean * (1.0 + 0.45 * gentle) * (1.0 + 2.2 * cliff));
                let u1 = inner / k1;
                rise = if u < u1 {
                    k1 * u
                } else if u < u1 + bench {
                    inner + 0.12 * (u - u1)
                } else {
                    inner + 0.12 * bench + k2 * (u - u1 - bench)
                };
            }
            let smooth = floor + rise;
            // (Not in the narrows: there the walls are bare rock.)
            let cone = if u > -30.0 { talus * smoothstep(45.0, 100.0, half) } else { 0.0 };
            let slope = if cone > 0.0 { floor + (u + 30.0) * 0.62 + *rubble.get_or_insert_with(rubble_noise) * smoothstep(-25.0, 0.0, u) } else { f64::MAX };
            // Most segments in reach are far off and lie above what a nearer one already cut.
            if (smooth - dent).min(slope).max(floor) >= *low {
                return;
            }
            // The floor keeps its own shape; the layers take over up the wall.
            // Thin beds inside the layers: small ledges all the way up.
            let bedded = smooth - lift;
            let beds = self.strata(bedded, ledges);
            let thin = beds / 13.0;
            let z = beds + (13.0 * (thin.floor() + smoothstep(0.35, 0.9, thin - thin.floor())) - beds) * 0.6;
            let mut z = smooth + (z - bedded) * smoothstep(3.0, 30.0, rise) * (1.0 - 0.8 * cliff);
            // Crags on the inner gorge: blocks and cracks some metres across.
            let inner = mix(p.inner, q.inner);
            let craggy = smoothstep(4.0, 18.0, rise) * (1.0 - smoothstep(inner, inner + 60.0, rise));
            if craggy > 0.0 {
                z += craggy * *crags.get_or_insert_with(crag_noise);
            }
            // Ledges in the inner gorge: benches at uneven heights, a few metres deep. After
            // the layers, which would flatten them again.
            let up = z - floor;
            let ledged = smoothstep(8.0, 24.0, up) * (1.0 - smoothstep(inner - 10.0, inner + 40.0, up)) * (1.0 - 0.7 * cliff);
            if ledged > 0.0 {
                let v = (up + *ledge.get_or_insert_with(ledge_noise)) / 23.0;
                let stepped = up + 23.0 * (v.floor() + smoothstep(0.52, 0.94, v - v.floor()) - v);
                z += (floor + stepped - z) * ledged * 0.9;
            }
            // The hard rock reaches the floor as a step.
            if u > 0.0 {
                z = z.max(floor + 9.0 * smoothstep(0.0, 3.0, u));
            }
            // Talus: a slope of rubble from the floor's edge up over the ledges.
            if cone > 0.0 {
                let here = slope.max(z) - floor;
                let talus_top = *talus_top.get_or_insert_with(|| 150.0 + 110.0 * noise(at, 500.0, self.seed + 137.0));
                z += (slope - z) * cone * (1.0 - smoothstep(talus_top * 0.7, talus_top, here));
            }
            let z = z.max(floor);
            if z < *low {
                (*low, floor_at) = (z, floor);
            }
        };
        // The one whose floor is closest goes first, so the rest have something low to be
        // measured against.
        wall(closest, self.against(closest, at), &mut low);
        for &b in self.cells.at(at) {
            let block = &self.blocks[b as usize];
            let edge = block.distance(at) - block.half;
            if edge - 1e-3 > WALL_REACH_M {
                continue;
            }
            // Nothing in the block is closer than this once the walls have wandered, nor lower.
            let u = edge - 1e-3 + wander.min(0.0);
            let rise = if u > 0.0 { (k1_low * u).min(block.inner[0]) + k2_low * (u - block.inner[1] / k1_low - block.bench * widen).max(0.0) } else { 0.0 };
            let slope = if talus > 0.0 { block.floor + (u + 30.0).max(0.0) * 0.62 - 5.2 } else { f64::MAX };
            if (block.floor + rise - dent).min(slope).max(block.floor) >= low {
                continue;
            }
            for i in block.first..block.end {
                let s = self.against(i, at);
                if s.edge > WALL_REACH_M {
                    continue;
                }
                // The same bound for this segment alone, before its wall is worked out.
                let (p, q) = (&self.points[i as usize], &self.points[i as usize + 1]);
                let mix = |a: f64, b: f64| a + (b - a) * s.t;
                let floor = mix(p.floor, q.floor);
                let u = s.edge + wander.min(0.0);
                let inner = mix(p.inner, q.inner);
                let rise = if u > 0.0 { (k1_low * u).min(inner) + k2_low * (u - inner / k1_low - mix(p.bench, q.bench) * widen).max(0.0) } else { 0.0 };
                let slope = if talus > 0.0 { floor + (u + 30.0).max(0.0) * 0.62 - 5.2 } else { f64::MAX };
                if (floor + rise - dent).min(slope).max(floor) >= low {
                    continue;
                }
                wall(i, s, &mut low);
            }
        }
        let mut bed = 0.0;
        if low < f64::MAX && nearest <= 0.0 {
            // (A river's way has the river instead of dry channels.)
            // Dry channels that part and join, gravel bars between them, and terraces left
            // along the walls where the floor is wide.
            // Cut banks: a metre or two over a few metres.
            let braid = |wave: f64, salt: f64| 1.0 - smoothstep(0.07, 0.12, noise(at, wave, self.seed + salt).abs());
            bed = if self.outlined { 0.0 } else { braid(95.0, 11.0).max(0.8 * braid(48.0, 12.0)) };
            let inside = -nearest + noise(at, 45.0, self.seed + 14.0) * 9.0;
            let terraces = 3.0 * (1.0 - smoothstep(13.0, 17.0, inside)) + 2.5 * (1.0 - smoothstep(30.0, 34.0, inside));
            low += noise(at, 90.0, self.seed + 13.0) * 2.5 + 2.2 * smoothstep(0.05, 0.3, noise(at, 22.0, self.seed + 17.0)) * (1.0 - bed) + noise(at, 7.0, self.seed + 18.0) * 0.5 - 2.6 * bed
                + terraces * smoothstep(0.0, 6.0, -nearest) * smoothstep(-0.2, 0.3, noise(at, 190.0, self.seed + 19.0)) * smoothstep(45.0, 90.0, wide);
        }
        // Buttes and mesas stand on the floor of the wide parts.
        for b in &self.buttes {
            let d = ((at[0] - b.at[0]).powi(2) + (at[1] - b.at[1]).powi(2)).sqrt();
            // (A butte only raises the ground, at most to its top; and its outline, ragged as
            // it is, ends within 0.55 radii and 18 m of this.)
            if d > b.radius * 1.6 + 200.0 || b.top <= low || b.radius * 1.55 + 128.0 < d {
                continue;
            }
            // A ragged outline: lobes, then buttresses and cracks (creased noise).
            let ragged = noise(at, b.radius * 1.3, self.seed + 79.0) * b.radius * 0.55 + (noise(at, 45.0, self.seed + 83.0).abs() - 0.3) * 45.0 + (noise(at, 16.0, self.seed + 89.0).abs() - 0.3) * 14.0;
            let out = b.radius + 110.0 - d - ragged;
            if out > 0.0 && low < f64::MAX {
                // A talus skirt, then walls.
                // Scree, a cliff, a bench, the upper cliff.
                let cliff = (b.top - floor_at - 60.0).max(0.0) * 0.55;
                let step = 110.0 + cliff / 5.0;
                let rise = if out < 110.0 {
                    out * 0.55
                } else if out < step {
                    60.5 + (out - 110.0) * 5.0
                } else if out < step + 34.0 {
                    60.5 + cliff + (out - step) * 0.35
                } else {
                    72.4 + cliff + (out - step - 34.0) * 5.0
                };
                let smooth = (floor_at + rise).min(b.top);
                let z = smooth + (self.strata(smooth - lift, ledges) - (smooth - lift)) * smoothstep(5.0, 45.0, rise);
                low = low.max(z.min(b.top));
            }
        }
        (low, nearest, bed)
    }

    /// How much of the plateau there is at flat place `at` (1 on it, 0 beyond its edge).
    fn plateau_weight(&self, at: [f64; 2]) -> f64 {
        let r = (at[0] * at[0] + at[1] * at[1]).sqrt() + noise(at, 1700.0, self.seed + 19.0) * 900.0 + noise(at, 500.0, self.seed + 23.0) * 220.0;
        1.0 - smoothstep(self.radius_m - 700.0, self.radius_m - 700.0 + SCARP_M, r)
    }

    /// The ground at `dir` with the region (`g` itself away from it) and what the place is.
    pub fn apply(&self, dir: V3, g: f64, outline: f64, dry: f64) -> (f64, Place) {
        if self.is_empty() {
            return (g, Place::default());
        }
        let Some(at) = self.local(dir) else { return (g, Place::default()) };
        // With the `regions` piece the plateau is in `g` already, its outline given.
        let w = if self.outlined { outline } else { self.plateau_weight(at) };
        let mut h = g;
        if w > 0.0 {
            if !self.outlined {
                let top = self.top_m + noise(at, 700.0, self.seed + 29.0) * 9.0 + noise(at, 160.0, self.seed + 31.0) * 2.0;
                h = g + (top - g) * w;
            }
            // The escarpment at the plateau's edge shows the layers too.
            let edge = (4.0 * w * (1.0 - w)).min(1.0);
            if edge != 0.0 {
                let lift = self.lift(at);
                // (Not in a river's way: the layers would move its bed.)
                h += (self.strata(h - lift, [0.5, 0.5]) - (h - lift)) * edge * dry;
            }
        }
        let (cut, from_floor, bed) = self.canyon(at, h);
        (h.min(cut), Self::placed(w, cut, from_floor, bed))
    }

    fn placed(plateau: f64, cut: f64, from_floor: f64, bed: f64) -> Place {
        let near = if cut < f64::MAX { 1.0 - smoothstep(150.0, 400.0, from_floor) } else { 0.0 };
        Place { weight: plateau.max(near), from_floor, bed, region: None }
    }

    /// Whether the plateau has replaced the ground at `dir` entirely: whatever `apply` is
    /// given there, it does not matter.
    pub fn replaces(&self, dir: V3) -> Option<f64> {
        let at = self.local(dir)?;
        (!self.outlined && self.plateau_weight(at) >= 1.0).then_some(self.top_m)
    }

    /// The region at `dir`: weight 0 away from it.
    pub fn place(&self, dir: V3) -> Place {
        if self.is_empty() {
            return Place::default();
        }
        let Some(at) = self.local(dir) else { return Place::default() };
        let (z, from_floor, bed) = self.canyon(at, f64::MIN);
        Self::placed(self.plateau_weight(at), z, from_floor, bed)
    }

    /// The canyon's floor under `dir`, where `dir` lies inside the canyon.
    pub fn floor_at(&self, dir: V3) -> Option<f64> {
        let at = self.local(dir)?;
        let (z, from_floor, _) = self.canyon(at, f64::MAX);
        (from_floor < 120.0 && z < f64::MAX).then_some(z - 1.0)
    }

    /// Whether rivers and lakes are kept out of `dir`: on the plateau or in the canyon. Not on
    /// the region's outer fringe: the water has to end where the ground has already risen over
    /// its bed, or it stands open there.
    pub fn covers(&self, dir: V3) -> bool {
        if self.is_empty() {
            return false;
        }
        let Some(at) = self.local(dir) else { return false };
        self.plateau_weight(at) > 0.06 || self.nearest(at).0 < 150.0
    }

    /// Spots to look from: (where, facing), both unit.
    pub fn view(&self, kind: &str, ground: impl Fn(V3) -> f64) -> Option<(V3, V3)> {
        let (first, end) = *self.courses.first()?;
        let inside = first + (end - first) / 6..first + (end - first) * 2 / 3;
        let narrow = inside.clone().min_by(|&a, &b| self.points[a].half.total_cmp(&self.points[b].half))?;
        let clear = |i: usize| self.buttes.iter().all(|b| (self.points[i].at[0] - b.at[0]).hypot(self.points[i].at[1] - b.at[1]) > b.radius + 260.0);
        let bowl = inside.clone().max_by(|&a, &b| (self.points[a].half + if clear(a) { 1000.0 } else { 0.0 }).total_cmp(&(self.points[b].half + if clear(b) { 1000.0 } else { 0.0 })))?;
        let along = |i: usize| {
            let (a, b) = (self.points[i].at, self.points[(i + 3).min(end - 1)].at);
            let l = ((b[0] - a[0]).powi(2) + (b[1] - a[1]).powi(2)).sqrt().max(1e-9);
            [(b[0] - a[0]) / l, (b[1] - a[1]) / l]
        };
        let spot = |at: [f64; 2], towards: [f64; 2]| {
            let d = self.dir_at(at);
            let f = self.dir_at([at[0] + towards[0] * 50.0, at[1] + towards[1] * 50.0]);
            (d, (f - d * d.dot(f)).normalized())
        };
        match kind {
            "narrow" => Some(spot(self.points[narrow].at, along(narrow))),
            "bowl" => Some(spot(self.points[bowl].at, along(bowl))),
            "fly" => {
                let i = bowl.saturating_sub(14).max(first);
                Some(spot(self.points[i].at, along(i)))
            }
            // Up a large side canyon, from near its mouth.
            "side" => {
                let &(_, a, b) = self.bays.first()?;
                let i = a + (b - a) / 3;
                let (from, to) = (self.points[i].at, self.points[(i + 4).min(b - 1)].at);
                let l = ((to[0] - from[0]).powi(2) + (to[1] - from[1]).powi(2)).sqrt().max(1e-9);
                Some(spot(from, [(to[0] - from[0]) / l, (to[1] - from[1]) / l]))
            }
            // On the plateau at the brink, looking in: across the great canyon into a large
            // side canyon, or where the ground drops most.
            "rim" => {
                let mut best: Option<(f64, [f64; 2], [f64; 2])> = None;
                let across = self.bays.iter().filter_map(|&(i, first, _)| {
                    let (p, q) = (self.points[first].at, self.points[first + 6].at);
                    let l = ((q[0] - p[0]).powi(2) + (q[1] - p[1]).powi(2)).sqrt().max(1e-9);
                    inside.contains(&i).then_some((i, Some([(p[0] - q[0]) / l, (p[1] - q[1]) / l])))
                });
                for (i, towards_bay) in across.chain(inside.clone().step_by(2).map(|i| (i, None))) {
                    let a = along(i);
                    let sides: Vec<[f64; 2]> = match towards_bay {
                        Some(v) => vec![v],
                        None => vec![[-a[1], a[0]], [a[1], -a[0]]],
                    };
                    for side in sides {
                        let p = self.points[i];
                        let out = |m: f64| [p.at[0] + side[0] * m, p.at[1] + side[1] * m];
                        let Some(m) = (1..300).map(|k| p.half + k as f64 * 8.0).find(|&m| ground(self.dir_at(out(m))) > self.top_m - 14.0) else { continue };
                        let edge = out(m + 1.0);
                        let here = ground(self.dir_at(edge));
                        // Nothing higher right beside the camera.
                        let blocked = [12.0, 35.0, 90.0].iter().any(|&r| [-1.0, 1.0].iter().any(|&t| ground(self.dir_at([edge[0] + a[0] * r * t, edge[1] + a[1] * r * t])) > here + r * 0.04));
                        if blocked {
                            continue;
                        }
                        let mut drop = here - ground(self.dir_at(out(m - 90.0))) + 0.4 * (here - ground(self.dir_at(out(m - 260.0))));
                        // A side canyon across counts for more than any drop.
                        if towards_bay.is_some() {
                            drop += 2000.0;
                        }
                        if best.is_none_or(|b| drop > b.0) {
                            let t = if towards_bay.is_some() { 0.0 } else { 0.3 };
                            let f = [a[0] * t - side[0], a[1] * t - side[1]];
                            let l = (f[0] * f[0] + f[1] * f[1]).sqrt();
                            best = Some((drop, edge, [f[0] / l, f[1] / l]));
                        }
                    }
                }
                best.map(|(_, at, f)| spot(at, f))
            }
            _ => None,
        }
    }

    /// Chooses the place and draws the canyon there. `avoid` is ground that stays as it is:
    /// (dir, radius in m). `rivers` are the drainage's vertices.
    pub fn build(spec: &BadlandsSpec, seed: u64, planet_radius: f64, sea: f64, ceiling: f64, land: &impl Country, rivers: &[V3], avoid: &[(V3, f64)]) -> Badlands {
        let radius = spec.radius_m;
        const CANDIDATES: usize = 2500;
        let golden = std::f64::consts::PI * (3.0 - 5f64.sqrt());
        let arc = |a: V3, b: V3| planet_radius * a.dot(b).clamp(-1.0, 1.0).acos();
        let mut best: Option<(f64, V3, f64, usize)> = None;
        for k in 0..CANDIDATES {
            let y = 1.0 - 2.0 * (k as f64 + 0.5) / CANDIDATES as f64;
            let q = (1.0 - y * y).sqrt();
            let c = v3(q * (golden * k as f64).cos(), y, q * (golden * k as f64).sin());
            if land.ground(c) < sea + 20.0 || land.plates(c).0 > 0.3 || avoid.iter().any(|&(d, r)| arc(c, d) < r + radius + 800.0) {
                continue;
            }
            let (e, n) = tangent_frame(c);
            let ring = |f: f64, turns: usize| (0..turns).map(move |t| {
                let a = t as f64 / turns as f64 * std::f64::consts::TAU;
                walk(c, e * a.cos() + n * a.sin(), f * radius, planet_radius)
            });
            let samples: Vec<V3> = std::iter::once(c).chain(ring(0.4, 6)).chain(ring(0.8, 10)).collect();
            let dry = samples.iter().filter(|&&d| land.moisture(d) < spec.dry_below).count() as f64 / samples.len() as f64;
            if dry < 0.6 {
                continue;
            }
            let heights: Vec<f64> = samples.iter().map(|&d| land.ground(d) - sea).collect();
            let low = heights.iter().filter(|&&h| h < 5.0).count() as f64 / heights.len() as f64;
            let lakes = samples.iter().filter(|&&d| land.lake(d)).count() as f64 / samples.len() as f64;
            let mean = heights.iter().sum::<f64>() / heights.len() as f64;
            let spread = heights.iter().map(|h| (h - mean).abs()).sum::<f64>() / heights.len() as f64;
            let inside = rivers.iter().filter(|&&r| arc(c, r) < radius).count();
            // A chain or a rift close by, not underneath.
            let near = ring(1.5, 8).map(|d| land.plates(d)).fold(0.0f64, |m, (ch, rift)| m.max(ch).max(rift));
            let score = 3.0 * dry + near.min(0.8) + mean.min(500.0) / 400.0 - spread / 250.0 - 4.0 * low - 6.0 * lakes - inside as f64 * 0.04;
            if best.is_none_or(|b| score > b.0) {
                best = Some((score, c, dry, inside));
            }
        }
        let Some((_, centre, dry_share, rivers_inside)) = best else { return Badlands::default() };
        let (e, n) = tangent_frame(centre);
        let top = (sea + spec.top_over_sea_m).min(ceiling * 0.9);
        let mut out = Badlands { centre, radius_m: radius, top_m: top, e, n, planet_radius, seed: (seed % 977) as f64 * 0.731, dry_share, rivers_inside, ..Default::default() };
        let mut rng = Rng(seed.wrapping_mul(0x9E3779B97F4A7C15) | 1);

        out.lay_strata(spec, sea, top, &mut rng);

        // The mouth faces the lowest ground around.
        let out_dir = (0..24)
            .map(|k| {
                let a = k as f64 / 24.0 * std::f64::consts::TAU;
                [a.cos(), a.sin()]
            })
            .min_by(|a, b| {
                let h = |d: &[f64; 2]| land.ground(out.dir_at([d[0] * radius * 1.3, d[1] * radius * 1.3]));
                h(a).total_cmp(&h(b))
            })
            .unwrap_or([1.0, 0.0]);
        let across = [-out_dir[1], out_dir[0]];
        let floor_min = sea + DRY_M;
        let [deep_lo, deep_hi] = spec.depth_m;
        let [narrow, bowl] = spec.floor_half_m;

        out.tilt = [rng.within(-0.012, 0.012), rng.within(-0.012, 0.012)];
        for f in &mut out.faults {
            let a = rng.within(0.0, std::f64::consts::TAU);
            *f = [a.cos(), a.sin(), rng.within(-0.3, 0.3) * radius, rng.within(30.0, 65.0) * if rng.next() < 0.5 { -1.0 } else { 1.0 }];
        }

        // The great canyon: from a head inside the plateau to past its edge.
        let (from, to) = (-0.68 * radius, 1.3 * radius);
        let count = ((to - from) / STEP_M).ceil() as usize + 1;
        for i in 0..count {
            let s = from + (to - from) * i as f64 / (count - 1) as f64;
            let t = i as f64 / (count - 1) as f64;
            let meander = noise([s, 0.0], 2600.0, out.seed + 41.0) * 1100.0 + noise([s, 0.0], 800.0, out.seed + 43.0) * 260.0;
            let at = [out_dir[0] * s + across[0] * meander, out_dir[1] * s + across[1] * meander];
            // Narrows and bowls by turns, a few kilometres apart.
            let wave = (s / 3100.0 * std::f64::consts::TAU + out.seed).sin() + noise([s, 0.0], 900.0, out.seed + 47.0) * 0.7;
            let wide = smoothstep(0.1, 1.2, wave);
            let half = narrow + (bowl - narrow) * wide * wide + 18.0 * smoothstep(-1.0, 0.0, wave);
            let depth = deep_lo + (deep_hi - deep_lo) * smoothstep(0.0, 0.65, t) + noise([s, 0.0], 700.0, out.seed + 53.0) * 45.0;
            let floor = (top - depth + noise([s, 0.0], 450.0, out.seed + 59.0) * 14.0).max(floor_min);
            out.points.push(Point {
                at,
                floor,
                half,
                inner: 150.0 + 70.0 * noise([s, 0.0], 1500.0, out.seed + 61.0),
                bench: (150.0 + 200.0 * noise([s, 0.0], 1100.0, out.seed + 67.0)).max(0.0),
                lean: (noise([s, 0.0], 2000.0, out.seed + 71.0) * 1.8).clamp(-1.0, 1.0),
            });
        }
        out.courses.push((0, count));

        out.dress(narrow, &mut rng);
        out
    }

    fn lay_strata(&mut self, spec: &BadlandsSpec, sea: f64, top: f64, rng: &mut Rng) {
        // The strata: irregular thickness, hard and soft mostly by turns.
        let mut z = sea - 60.0;
        let mut hard = false;
        while z < top - 85.0 {
            z += if hard { rng.within(30.0, 110.0) } else { rng.within(22.0, 80.0) };
            let i = self.layers.len();
            let color = spec.strata_colors[(i * 3 + (rng.next() * 2.0) as usize) % spec.strata_colors.len()];
            self.layers.push(Layer { top: z, hard, color });
            hard = if rng.next() < 0.2 { hard } else { !hard };
        }
        // The caprock: one hard bed at the brink, soft dust over it.
        for (up, hard) in [(6.0, true), (130.0, false)] {
            let i = self.layers.len();
            self.layers.push(Layer { top: top + up, hard, color: spec.strata_colors[(i * 3) % spec.strata_colors.len()] });
        }

    }

    /// Side canyons and buttes off the main course (the first), and the lookup cells.
    fn dress(&mut self, narrow: f64, rng: &mut Rng) {
        let (first_main, end_main) = self.courses[0];
        let top = self.top_m;
        // Side canyons, each rising to a cirque.
        let main: Vec<Point> = self.points[first_main..end_main].to_vec();
        let mut i = 8;
        let mut side = 1.0;
        let mut nth = 0;
        while i + 8 < main.len() * 4 / 5 {
            let p = main[i];
            let (a, b) = (main[i - 2].at, main[i + 2].at);
            let l = ((b[0] - a[0]).powi(2) + (b[1] - a[1]).powi(2)).sqrt().max(1e-9);
            let turn = rng.within(-0.6, 0.6);
            let base = [-(b[1] - a[1]) / l * side, (b[0] - a[0]) / l * side];
            let dir = [base[0] * turn.cos() - base[1] * turn.sin(), base[0] * turn.sin() + base[1] * turn.cos()];
            // Every third side canyon is a large one.
            let big = nth % 3 == 1;
            nth += 1;
            let length = p.half + if big { rng.within(2400.0, 3300.0) } else { rng.within(800.0, 2000.0) };
            let steps = (length / STEP_M).ceil() as usize;
            let climb = (top - p.floor) * if big { rng.within(0.2, 0.35) } else { rng.within(0.3, 0.55) };
            let salt = self.seed + 100.0 + i as f64;
            let first = self.points.len();
            for k in 0..=steps {
                let t = k as f64 / steps as f64;
                let s = length * t;
                let bend = noise([s, 0.0], 650.0, salt) * 260.0 * smoothstep(0.0, 0.3, t);
                let cirque = smoothstep(0.72, 0.95, t) * rng.within(0.9, 1.0);
                self.points.push(Point {
                    at: [p.at[0] + dir[0] * s - dir[1] * bend, p.at[1] + dir[1] * s + dir[0] * bend],
                    floor: p.floor + climb * t.powf(1.7),
                    half: narrow * 0.7 + 30.0 * (noise([s, 0.0], 300.0, salt + 1.0) + 1.0) * 0.5 + 110.0 * cirque + if big { 55.0 + 170.0 * cirque } else { 0.0 },
                    inner: 70.0,
                    bench: 40.0,
                    lean: noise([s, 0.0], 700.0, salt + 2.0),
                });
            }
            self.courses.push((first, self.points.len()));
            if big {
                self.bays.push((i, first, self.points.len()));
            }
            side = -side;
            i += 8 + (rng.next() * 9.0) as usize;
        }

        // Buttes and mesas where the floor is wide, off the middle.
        for k in (4..main.len().saturating_sub(4)).step_by(5) {
            let p = main[k];
            if p.half < 190.0 {
                continue;
            }
            let (a, b) = (main[k - 2].at, main[k + 2].at);
            let l = ((b[0] - a[0]).powi(2) + (b[1] - a[1]).powi(2)).sqrt().max(1e-9);
            let off = p.half * rng.within(0.35, 0.8) * if rng.next() < 0.5 { -1.0 } else { 1.0 };
            let size = rng.within(80.0, (p.half * 0.42).max(100.0));
            // No higher than the mesa is wide: flat tops, not needles.
            let top_here = p.floor + ((top - p.floor) * rng.within(0.2, 0.75)).min(60.0 + size * 1.7);
            self.buttes.push(Butte { at: [p.at[0] - (b[1] - a[1]) / l * off, p.at[1] + (b[0] - a[0]) / l * off], radius: size, top: top_here });
        }

        // Two narrows beside the flyable line: slots some 45 m wide, straight walls.
        if self.outlined {
            for (nth, at) in [main.len() * 3 / 10, main.len() * 2 / 5].into_iter().enumerate() {
                if at < 3 || at + 3 >= main.len() {
                    continue;
                }
                let p = main[at];
                let (a, b) = (main[at - 2].at, main[at + 2].at);
                let l = ((b[0] - a[0]).powi(2) + (b[1] - a[1]).powi(2)).sqrt().max(1e-9);
                let side = if nth == 0 { 1.0 } else { -1.0 };
                let dir = [-(b[1] - a[1]) / l * side, (b[0] - a[0]) / l * side];
                let length = p.half + 800.0;
                let steps = (length / STEP_M).ceil() as usize;
                let salt = self.seed + 300.0 + at as f64;
                let first = self.points.len();
                for k in 0..=steps {
                    let t = k as f64 / steps as f64;
                    let s = length * t;
                    // Winding, but only past the main floor.
                    let bend = noise([s, 0.0], 260.0, salt) * 90.0 * smoothstep(p.half, p.half + 200.0, s);
                    self.points.push(Point {
                        at: [p.at[0] + dir[0] * s - dir[1] * bend, p.at[1] + dir[1] * s + dir[0] * bend],
                        floor: p.floor + (top - p.floor) * 0.18 * t * t,
                        half: NARROW_HALF_M,
                        inner: 260.0,
                        bench: 0.0,
                        lean: 0.0,
                    });
                }
                self.courses.push((first, self.points.len()));
            }
        }
        self.index();
    }

    /// The blocks of the courses and the cells each one reaches.
    fn index(&mut self) {
        self.hard_m = self.layers.windows(2).filter(|l| l[1].hard).fold(0.0f64, |m, l| m.max(l[1].top - l[0].top));
        let mut cells: BTreeMap<(i32, i32), Vec<u32>> = BTreeMap::new();
        for &(first, end) in &self.courses {
            for from in (first..end - 1).step_by(BLOCK) {
                let to = (from + BLOCK).min(end - 1);
                let points = &self.points[from..=to];
                let fold = |f: fn(&Point) -> f64, best: fn(f64, f64) -> f64| points.iter().map(f).reduce(best).unwrap_or(0.0);
                let id = self.blocks.len() as u32;
                self.blocks.push(Block {
                    first: from as u32,
                    end: to as u32,
                    lo: [fold(|p| p.at[0], f64::min), fold(|p| p.at[1], f64::min)],
                    hi: [fold(|p| p.at[0], f64::max), fold(|p| p.at[1], f64::max)],
                    half: fold(|p| p.half, f64::max),
                    floor: fold(|p| p.floor, f64::min),
                    inner: [fold(|p| p.inner, f64::min), fold(|p| p.inner, f64::max)],
                    bench: fold(|p| p.bench, f64::max),
                });
                for i in from..to {
                    let (p, q) = (self.points[i], self.points[i + 1]);
                    let reach = p.half.max(q.half) + WALL_REACH_M;
                    let lo = [p.at[0].min(q.at[0]) - reach, p.at[1].min(q.at[1]) - reach];
                    let hi = [p.at[0].max(q.at[0]) + reach, p.at[1].max(q.at[1]) + reach];
                    for x in (lo[0] / CELL_M).floor() as i32..=(hi[0] / CELL_M).floor() as i32 {
                        for y in (lo[1] / CELL_M).floor() as i32..=(hi[1] / CELL_M).floor() as i32 {
                            // Only cells the segment's reach touches.
                            let c = [(x as f64 + 0.5) * CELL_M, (y as f64 + 0.5) * CELL_M];
                            let ab = [q.at[0] - p.at[0], q.at[1] - p.at[1]];
                            let t = (((c[0] - p.at[0]) * ab[0] + (c[1] - p.at[1]) * ab[1]) / (ab[0] * ab[0] + ab[1] * ab[1]).max(1e-9)).clamp(0.0, 1.0);
                            if (c[0] - p.at[0] - ab[0] * t).hypot(c[1] - p.at[1] - ab[1] * t) < reach + CELL_M * 0.71 {
                                let list = cells.entry((y, x)).or_default();
                                if list.last() != Some(&id) {
                                    list.push(id);
                                }
                            }
                        }
                    }
                }
            }
        }
        let Some(&(y0, _)) = cells.keys().next() else { return };
        let y1 = cells.keys().next_back().map_or(y0, |k| k.0);
        let x0 = cells.keys().map(|k| k.1).min().unwrap_or(0);
        let x1 = cells.keys().map(|k| k.1).max().unwrap_or(0);
        let size = [x1 - x0 + 1, y1 - y0 + 1];
        let mut grid = Cells { lo: [x0, y0], size, start: Vec::with_capacity((size[0] * size[1]) as usize + 1), list: Vec::new() };
        for y in y0..=y1 {
            for x in x0..=x1 {
                grid.start.push(grid.list.len() as u32);
                grid.list.extend(cells.get(&(y, x)).into_iter().flatten());
            }
        }
        grid.start.push(grid.list.len() as u32);
        self.cells = grid;
    }

    /// The canyon along the rivers that run through the plateau of a region: `courses` as
    /// (dir, floor, river's half width), the main one first, each upstream first.
    #[allow(clippy::too_many_arguments)]
    pub fn on_rivers(spec: &BadlandsSpec, seed: u64, planet_radius: f64, sea: f64, top: f64, centre: V3, radius: f64, courses: &[Vec<(V3, f64, f64)>]) -> Badlands {
        let (e, n) = tangent_frame(centre);
        let mut out = Badlands { centre, radius_m: radius, top_m: top, e, n, planet_radius, seed: (seed % 977) as f64 * 0.731, outlined: true, ..Default::default() };
        let mut rng = Rng(seed.wrapping_mul(0x9E3779B97F4A7C15) | 1);
        out.lay_strata(spec, sea, top, &mut rng);
        out.tilt = [rng.within(-0.012, 0.012), rng.within(-0.012, 0.012)];
        for f in &mut out.faults {
            let a = rng.within(0.0, std::f64::consts::TAU);
            *f = [a.cos(), a.sin(), rng.within(-0.3, 0.3) * radius, rng.within(30.0, 65.0) * if rng.next() < 0.5 { -1.0 } else { 1.0 }];
        }
        let [narrow, bowl] = spec.floor_half_m;
        for (k, course) in courses.iter().enumerate() {
            // Resampled at even steps.
            let flat: Vec<([f64; 2], f64, f64)> = course.iter().filter_map(|&(d, floor, hw)| out.local(d).map(|at| (at, floor, hw))).collect();
            let mut even: Vec<([f64; 2], f64, f64)> = Vec::new();
            for p in flat.windows(2) {
                let (a, b) = (p[0], p[1]);
                let len = (b.0[0] - a.0[0]).hypot(b.0[1] - a.0[1]);
                let steps = (len / STEP_M).ceil().max(1.0) as usize;
                for i in 0..steps {
                    let t = i as f64 / steps as f64;
                    even.push(([a.0[0] + (b.0[0] - a.0[0]) * t, a.0[1] + (b.0[1] - a.0[1]) * t], a.1 + (b.1 - a.1) * t, a.2 + (b.2 - a.2) * t));
                }
            }
            if even.len() < 8 {
                continue;
            }
            // The canyon's own line: the river's bends rounded until a ship can follow them.
            let mut line: Vec<[f64; 2]> = even.iter().map(|p| p.0).collect();
            for _ in 0..4000 {
                if tightest_bend(&line) >= FLY_BEND_M {
                    break;
                }
                let prev = line.clone();
                for i in 1..line.len() - 1 {
                    line[i] = [0, 1].map(|c| prev[i - 1][c] * 0.25 + prev[i][c] * 0.5 + prev[i + 1][c] * 0.25);
                }
            }
            let first = out.points.len();
            for (i, &(river, floor, hw)) in even.iter().enumerate() {
                let s = i as f64 * STEP_M;
                let at = line[i];
                // Narrows and wide reaches by turns, a few kilometres apart.
                let wave = (s / 3100.0 * std::f64::consts::TAU + out.seed + k as f64).sin() + noise([s, k as f64 * 900.0], 900.0, out.seed + 47.0) * 0.7;
                let wide = smoothstep(0.1, 1.2, wave);
                let own = if k == 0 { narrow + (bowl - narrow) * wide * wide + 18.0 * smoothstep(-1.0, 0.0, wave) } else { narrow * 0.6 + 60.0 * wide };
                out.points.push(Point {
                    at,
                    floor,
                    // The river stays on the floor, however the line was rounded.
                    half: own.max((river[0] - at[0]).hypot(river[1] - at[1]) + hw + 20.0),
                    inner: 150.0 + 70.0 * noise([s, 0.0], 1500.0, out.seed + 61.0),
                    bench: (150.0 + 200.0 * noise([s, 0.0], 1100.0, out.seed + 67.0)).max(0.0),
                    lean: (noise([s, 0.0], 2000.0, out.seed + 71.0) * 1.8).clamp(-1.0, 1.0),
                });
            }
            out.courses.push((first, out.points.len()));
        }
        if out.courses.is_empty() {
            return Badlands { outlined: true, ..Default::default() };
        }
        out.dress(narrow, &mut rng);
        out
    }

    /// The main course as (dir, floor, half width): what the measuring and the tests fly.
    pub fn main_course(&self) -> Vec<(V3, f64, f64)> {
        let Some(&(first, end)) = self.courses.first() else { return Vec::new() };
        self.points[first..end].iter().map(|p| (self.dir_at(p.at), p.floor, p.half)).collect()
    }
}

/// The radius of the sharpest bend of a course sampled every `STEP_M`, judged over three steps.
fn tightest_bend(line: &[[f64; 2]]) -> f64 {
    line.windows(5).fold(f64::MAX, |m, w| {
        let (a, b, c) = (w[0], w[2], w[4]);
        let (ab, bc, ca) = ((b[0] - a[0]).hypot(b[1] - a[1]), (c[0] - b[0]).hypot(c[1] - b[1]), (a[0] - c[0]).hypot(a[1] - c[1]));
        let area = ((b[0] - a[0]) * (c[1] - a[1]) - (b[1] - a[1]) * (c[0] - a[0])).abs();
        if area < 1.0 { m } else { m.min(ab * bc * ca / (2.0 * area)) }
    })
}
