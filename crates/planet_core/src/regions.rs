//! Piece `regions` (spike 15): places that own their shape, rock and ground colours. Where
//! they lie comes from the fields (`layout`). Each kind has a broad shape, part of the ground
//! before drainage and valleys run, and a fine shape per point, which gives way to the rivers.
//! (The `badlands` piece keeps its canyon in its own module.) A query far from every region
//! costs four grid reads.

use crate::layout::{Code, Layout, Spot};
use crate::look::{tangent_frame, walk};
use crate::math::*;
use crate::recipe::RegionsSpec;
use crate::rivers::vnoise;
use std::sync::OnceLock;

/// A region's rock, as the terrain shader knows it (`terrain.wesl`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Kind {
    /// Slim rock towers in wet country.
    Needles = 1,
    /// Lava flows at a rift.
    Basalt = 2,
    /// Ridges and glacial valleys on a chain.
    Mountains = 3,
}

/// What a place in a region is, for colour and climate.
#[derive(Debug, Clone, Copy)]
pub struct RegionPlace {
    pub kind: Kind,
    pub weight: f64,
    /// 1 on a valley floor, 0 up on the rock.
    pub floor: f64,
    /// The region's `base` (m above the base radius).
    pub base: f64,
}

#[derive(Debug, Clone)]
pub struct Region {
    pub kind: Kind,
    pub centre: V3,
    /// The radius of a disc of the region's size.
    pub radius_m: f64,
    /// The level the region's shape is built on (m above the base radius).
    pub base: f64,
    /// The highest ground it can make (m above the base radius).
    pub top_m: f64,
}

/// A landing spot: level within this far of its middle (80 x 80 m fit), back to the ground at
/// this far; one in each square of this side.
const PAD_FLAT_M: f64 = 58.0;
const PAD_EDGE_M: f64 = 105.0;
const PAD_CELL_M: f64 = 1350.0;

/// Tower lattice cells are kept in square blocks of this many a side.
const BLOCK: i64 = 8;

/// What of one lattice cell's tower or fin is the same from wherever it is looked at.
#[derive(Debug, Clone, Copy, Default)]
struct Tower {
    centre: [f64; 2],
    long: f64,
    short: f64,
    /// It stands where `h0 <= dense * odds`, `dense` the asking point's share of towers.
    h0: f64,
    odds: f64,
    sin: f64,
    cos: f64,
    tall: f64,
    stump: f64,
    wall: f64,
    ledge: f64,
    /// False where no point can see it: in a lane, or never dense enough.
    stands: bool,
}

/// The towers of one needle region, worked out block by block as they are asked for. Each is a
/// function of its cell alone, so it does not matter which thread fills it.
#[derive(Debug, Clone, Default)]
struct Towers {
    first: i64,
    side: i64,
    blocks: Vec<OnceLock<Box<[Tower; (BLOCK * BLOCK) as usize]>>>,
}

impl Towers {
    fn covering(half_m: f64, spacing_m: f64) -> Self {
        let reach = (half_m / (spacing_m * BLOCK as f64)).ceil() as i64;
        let side = 2 * reach;
        Towers { first: -reach, side, blocks: (0..side * side).map(|_| OnceLock::new()).collect() }
    }
}

/// A region's own flat coordinates and numbers.
#[derive(Debug, Clone)]
struct Frame {
    code: Code,
    centre: V3,
    e: V3,
    n: V3,
    radius_m: f64,
    base: f64,
    top_m: f64,
    /// Badlands: east, north of the side the plateau breaks off. Basalt: the cone's place.
    towards: [f64; 2],
    /// Badlands: the river the canyon follows: flat place and floor.
    path: Vec<([f64; 2], f64)>,
    towers: Towers,
    seed: f64,
}

/// Where a point lies with respect to the region near it.
#[derive(Debug, Clone, Copy)]
pub struct Loc {
    frame: usize,
    /// Flat metres from the region's middle (east, north).
    at: [f64; 2],
    /// Signed distance to the border (m), positive inside, warped on several scales.
    sd: f64,
    /// 1 inside, 0 outside, over a mixed zone of 1 to 3 km.
    pub weight: f64,
}

#[derive(Debug, Clone, Default)]
pub struct Regions {
    pub list: Vec<Region>,
    pub layout: Layout,
    frames: Vec<Frame>,
    spacing_m: f64,
    height_m: [f64; 2],
    rise_m: [f64; 2],
    planet_radius: f64,
    sea: f64,
    ceiling: f64,
    seed: f64,
    /// The lowest point of the canyons' ways: every point of the ground asks for it.
    canyon_floor: Option<f64>,
    /// Built for a planet with the piece (else everything here does nothing).
    planned: bool,
    /// Landing spots per spot: flat place and height.
    pads: Vec<Vec<([f64; 2], f64)>>,
}

fn noise(at: [f64; 2], wave: f64, salt: f64) -> f64 {
    vnoise(v3(at[0] / wave + salt, at[1] / wave - salt * 0.37, salt * 1.91))
}

fn smoothstep(a: f64, b: f64, x: f64) -> f64 {
    let t = ((x - a) / (b - a)).clamp(0.0, 1.0);
    t * t * (3.0 - 2.0 * t)
}

/// A number 0..1 of a lattice cell.
fn cell_hash(i: i64, j: i64, salt: u32) -> f64 {
    hash01(salt, 7, i as u32, j as u32, 0) as f64
}

/// The nearest and second nearest point of a jittered lattice: (cell, offset, distances).
fn cells(at: [f64; 2], size: f64, salt: u32) -> ((i64, i64), [f64; 2], f64, f64) {
    let (ci, cj) = ((at[0] / size).floor() as i64, (at[1] / size).floor() as i64);
    // Squares to compare: the roots are taken for the two that are kept.
    let (mut best, mut second, mut cell, mut off, mut other) = (f64::MAX, f64::MAX, (0, 0), [0.0; 2], [0.0; 2]);
    for i in ci - 1..=ci + 1 {
        for j in cj - 1..=cj + 1 {
            let p = [(i as f64 + 0.15 + 0.7 * cell_hash(i, j, salt)) * size, (j as f64 + 0.15 + 0.7 * cell_hash(i, j, salt ^ 0x55)) * size];
            let v = [at[0] - p[0], at[1] - p[1]];
            let d = v[0] * v[0] + v[1] * v[1];
            if d < best {
                (second, other, best, cell, off) = (best, off, d, (i, j), v);
            } else if d < second {
                (second, other) = (d, v);
            }
        }
    }
    (cell, off, off[0].hypot(off[1]), other[0].hypot(other[1]))
}

/// Clusters of towers are cells of this size (m); the lanes between them are their borders.
const CLUSTER_M: f64 = 900.0;

/// How far `at` lies from the middle of the nearest lane between clusters, and the lane's
/// clear half width there (m).
fn lane_at(f: &Frame, at: [f64; 2]) -> (f64, f64) {
    let bent = [at[0] + noise(at, 520.0, f.seed + 71.0) * 90.0, at[1] + noise(at, 520.0, f.seed + 72.0) * 90.0];
    let (_, _, near, next) = cells(bent, CLUSTER_M, f.seed.to_bits() as u32 ^ 0x6c61);
    (0.5 * (next - near), 66.0 + 14.0 * noise(at, 900.0, f.seed + 73.0))
}

/// Scattered blocks of rock: up to some metres, on a lattice of this size.
fn blocks(at: [f64; 2], size: f64, seed: f64, share: f64) -> f64 {
    let salt = seed.to_bits() as u32 ^ 0x626c6f;
    let ((i, j), off, _, _) = cells(at, size, salt);
    let k = |n: u32| cell_hash(i, j, salt ^ n);
    if k(1) >= share {
        return 0.0;
    }
    let half = size * (0.12 + 0.18 * k(2));
    let d = off[0].abs().max(off[1].abs());
    if d > half + 1.0 { 0.0 } else { (1.0 + 4.5 * k(3) * k(3)) * (1.0 - smoothstep(half - 0.6, half + 1.0, d)) }
}

impl Frame {
    fn local(&self, dir: V3, planet_radius: f64) -> [f64; 2] {
        let cos = dir.dot(self.centre).clamp(-1.0, 1.0);
        let flat = dir - self.centre * cos;
        let l = flat.length();
        if l < 1e-12 {
            return [0.0, 0.0];
        }
        let k = cos.acos() * planet_radius / l;
        [flat.dot(self.e) * k, flat.dot(self.n) * k]
    }
}

impl Regions {
    pub fn is_empty(&self) -> bool {
        self.frames.is_empty()
    }

    /// Lays out the regions of `layout` at this radius.
    pub fn build(spec: &RegionsSpec, layout: Layout, seed: u64, planet_radius: f64, sea: f64, ceiling: f64) -> Regions {
        let mut out = Regions { spacing_m: spec.needles.spacing_m, height_m: spec.needles.height_m, rise_m: spec.mountains.rise_m, planet_radius, sea, ceiling, seed: (seed % 997) as f64 * 0.311, planned: true, ..Default::default() };
        for (k, s) in layout.spots.iter().enumerate() {
            let Spot { code, centre, area_m2, mean_m, towards, ref path, .. } = *s;
            let (e, n) = tangent_frame(centre);
            let radius_m = (area_m2 / std::f64::consts::PI).sqrt();
            let base = match code {
                Code::Needles => sea + (mean_m - 60.0).max(25.0),
                _ => sea + mean_m.max(20.0),
            };
            let top_m = match code {
                Code::Needles => base + spec.needles.height_m[1] + 60.0,
                Code::Mountains => base + spec.mountains.rise_m[1] * 1.2 + 100.0,
                Code::Basalt => base + 480.0,
                Code::Badlands => base,
            }
            .min(if ceiling.is_finite() { ceiling * 0.95 } else { f64::MAX });
            let mut f = Frame { code, centre, e, n, radius_m, base, top_m, towards: [0.0; 2], path: Vec::new(), towers: Towers::default(), seed: (seed % 977) as f64 * 0.517 + (k as f64 + 1.0) * 13.0 };
            if code == Code::Needles {
                f.towers = Towers::covering(3.0 * radius_m, spec.needles.spacing_m);
            }
            f.towards = [towards.dot(e), towards.dot(n)];
            f.path = path.iter().map(|&(d, h)| (f.local(d, planet_radius), sea + h)).collect();
            out.frames.push(f);
            let kind = match code {
                Code::Needles => Some(Kind::Needles),
                Code::Basalt => Some(Kind::Basalt),
                Code::Mountains => Some(Kind::Mountains),
                Code::Badlands => None,
            };
            if let Some(kind) = kind {
                out.list.push(Region { kind, centre, radius_m, base, top_m });
            }
        }
        out.canyon_floor = out.frames.iter().flat_map(|f| &f.path).map(|p| p.1).min_by(f64::total_cmp);
        out.layout = layout;
        out
    }

    /// How calm the country at `dir` is (0..1): broad plains away from every region and chain,
    /// where hills and fine relief lie low.
    pub fn calm(&self, loc: Option<Loc>, dir: V3, chain: f64) -> f64 {
        self.calm_of(loc, self.calm_noise(dir), chain)
    }

    /// The noise of `calm`, kilometres wide.
    pub(crate) fn calm_noise(&self, dir: V3) -> f64 {
        if !self.planned {
            return 0.0;
        }
        let p = dir * (self.planet_radius / 3600.0);
        vnoise(p + v3(self.seed, 0.0, 0.0)) + 0.45 * vnoise(p * 2.7 + v3(0.0, self.seed, 0.0))
    }

    /// `calm` with its noise already known.
    pub(crate) fn calm_of(&self, loc: Option<Loc>, broad: f64, chain: f64) -> f64 {
        if !self.planned {
            return 0.0;
        }
        let region = loc.map_or(0.0, |l| smoothstep(-1800.0, -200.0, l.sd));
        smoothstep(-0.42, -0.04, broad) * (1.0 - region) * (1.0 - smoothstep(0.03, 0.25, chain))
    }

    /// Where `dir` lies with respect to a region near it.
    pub fn locate(&self, dir: V3) -> Option<Loc> {
        let (k, sd) = self.outline(dir)?;
        let (off, width) = self.warp(k, dir);
        Some(self.loc_from(k, dir, sd + off, width))
    }

    /// The layout's region near `dir` and the signed distance to its border before the noise: a
    /// cheap lookup, creased at its grid's lines.
    pub(crate) fn outline(&self, dir: V3) -> Option<(usize, f64)> {
        self.layout.at(dir)
    }

    /// What noise adds to frame `k`'s border distance at `dir`, and the width of its mixed
    /// zone: dear, and smooth over metres.
    pub(crate) fn warp(&self, k: usize, dir: V3) -> (f64, f64) {
        let f = &self.frames[k];
        let at = f.local(dir, self.planet_radius);
        let off = noise(at, 1400.0, f.seed + 3.0) * 520.0 + noise(at, 420.0, f.seed + 4.0) * 210.0 + noise(at, 130.0, f.seed + 5.0) * 60.0;
        let mut width = 2000.0 + 1000.0 * noise(at, 2600.0, f.seed + 6.0).clamp(-1.0, 1.0);
        // A small region's mixed zone is no wider than its heart; a lava flow ends in a front.
        width = width.min(0.8 * f.radius_m);
        if f.code == Code::Badlands {
            width = width + (260.0 - width) * self.scarp_side(f, at);
        }
        if f.code == Code::Basalt {
            width = 340.0 + 120.0 * noise(at, 900.0, f.seed + 7.0);
        }
        (off, width)
    }

    pub(crate) fn loc_from(&self, k: usize, dir: V3, sd: f64, width: f64) -> Loc {
        Loc { frame: k, at: self.frames[k].local(dir, self.planet_radius), sd, weight: smoothstep(-0.5 * width, 0.5 * width, sd) }
    }

    /// 1 on the side of a badlands plateau that breaks off, 0 on the side it rises from.
    fn scarp_side(&self, f: &Frame, at: [f64; 2]) -> f64 {
        smoothstep(-0.25, 0.45, (at[0] * f.towards[0] + at[1] * f.towards[1]) / f.radius_m + noise(at, 1900.0, f.seed + 8.0) * 0.3)
    }

    /// The broad shape: what the region makes of the ground `g`, before water cuts into it.
    pub fn broad(&self, loc: Option<Loc>, g: f64) -> f64 {
        let Some(l) = loc else { return g };
        let f = &self.frames[l.frame];
        let (at, w) = (l.at, l.weight);
        match f.code {
            Code::Needles => g + (f.base + (g - f.base) * 0.35 - g) * w,
            Code::Mountains => {
                let m = smoothstep(-1500.0, 2200.0, l.sd);
                if m <= 0.0 {
                    return g;
                }
                let [lo, hi] = self.rise_m;
                let tall = lo + (hi - lo) * (0.5 + 0.8 * noise(at, 2800.0, f.seed + 61.0)).clamp(0.0, 1.0);
                let q = [at[0] + noise(at, 900.0, f.seed + 62.0) * 350.0, at[1] + noise(at, 900.0, f.seed + 63.0) * 350.0];
                let ridged = 1.0 - noise(q, 1700.0, f.seed + 64.0).abs().min(1.0);
                let up = m.powf(1.5) * tall * (0.45 + 0.55 * ridged * ridged) + m * noise(q, 640.0, f.seed + 65.0) * 80.0;
                // Summits bend under the ceiling.
                let h = g + up;
                let knee = f.top_m - 250.0;
                if h <= knee { h } else { knee.max(g) + 240.0 * ((h - knee.max(g)) / 240.0).tanh() }
            }
            Code::Basalt => {
                // Lava buries what was there: a field with swells, not the old hills.
                let top = f.base + 25.0 + noise(at, 1800.0, f.seed + 97.0) * 35.0 + noise(at, 560.0, f.seed + 99.0) * 34.0;
                let mut h = g + (top - g) * w;
                // The cone the lava came from, with its crater.
                let c = [f.towards[0] * f.radius_m * 0.4, f.towards[1] * f.radius_m * 0.4];
                let d = (at[0] - c[0]).hypot(at[1] - c[1]) + noise(at, 260.0, f.seed + 98.0) * 70.0;
                if d < 1500.0 {
                    h += (290.0 * (1.0 - d.max(0.0) / 1500.0).powf(1.6) - 90.0 * (1.0 - smoothstep(60.0, 210.0, d))) * (2.0 * w).min(1.0);
                }
                h
            }
            Code::Badlands => g,
        }
    }

    /// `broad` for a badlands plateau of height `top` (m above the base radius): rising gently
    /// on one side, breaking off on the other, with a lower step and buttes before the scarp.
    pub fn plateau(&self, loc: Option<Loc>, g: f64, top: f64) -> f64 {
        let Some(l) = loc else { return g };
        let f = &self.frames[l.frame];
        if f.code != Code::Badlands {
            return g;
        }
        let at = l.at;
        let along = (at[0] * f.towards[0] + at[1] * f.towards[1]) / f.radius_m;
        let side = self.scarp_side(f, at);
        let top = top - 260.0 * (1.0 - smoothstep(-1.0, 0.5, along)) + noise(at, 700.0, f.seed + 29.0) * 9.0 + noise(at, 160.0, f.seed + 31.0) * 2.0;
        let rise = (top - g).max(0.0);
        let mut h = g + rise * l.weight;
        let (step, outlier) = self.remains(f, at, l.sd, side);
        h = h.max(g + rise * step).max(g + rise * outlier);
        h
    }

    /// What is left of the plateau in front of its scarp, as shares of its rise: a lower step some
    /// hundred metres out, and outliers further out.
    fn remains(&self, f: &Frame, at: [f64; 2], sd: f64, side: f64) -> (f64, f64) {
        let step = smoothstep(-160.0, 160.0, sd + 850.0 + noise(at, 380.0, f.seed + 33.0) * 320.0);
        let step = (0.34 + 0.08 * noise(at, 900.0, f.seed + 34.0)) * step * side;
        let mut outlier = 0.0;
        if side > 0.3 && sd > -2300.0 && sd < -100.0 {
            let ((i, j), _, d, _) = cells(at, 520.0, f.seed.to_bits() as u32);
            let k = |n: u32| cell_hash(i, j, f.seed.to_bits() as u32 ^ n);
            if k(1) < 0.42 {
                let radius = 45.0 + 150.0 * k(2) * k(2);
                let d = d + noise(at, 70.0, f.seed + 35.0) * 26.0 + (noise(at, 24.0, f.seed + 36.0).abs() - 0.3) * 14.0;
                let share = if d < radius { 1.0 } else if d < radius + 22.0 { 1.0 - 0.6 * (d - radius) / 22.0 } else { 0.4 * (1.0 - (d - radius - 22.0) / (130.0 + radius)).max(0.0).powf(1.4) };
                outlier = (0.3 + 0.65 * k(3)) * share * smoothstep(0.3, 0.6, side);
            }
        }
        (step, outlier)
    }

    /// How much `loc` stands on such a remnant (0..1): there the rock is the plateau's own.
    pub fn remnant(&self, loc: Option<Loc>) -> f64 {
        let Some(l) = loc else { return 0.0 };
        let f = &self.frames[l.frame];
        if f.code != Code::Badlands {
            return 0.0;
        }
        let (step, outlier) = self.remains(f, l.at, l.sd, self.scarp_side(f, l.at));
        smoothstep(0.04, 0.2, step.max(outlier))
    }

    /// The plateau's top (m over its broad height): shallow washes that branch, low ledges, a
    /// pavement of blocks and small mesas.
    fn plateau_top(&self, f: &Frame, at: [f64; 2]) -> f64 {
        let s = f.seed;
        let warp = [at[0] + noise(at, 130.0, s + 51.0) * 45.0, at[1] + noise(at, 130.0, s + 52.0) * 45.0];
        let wash = |wave: f64, salt: f64, width: f64| 1.0 - smoothstep(0.02, width, noise(warp, wave, s + salt).abs());
        let washes = -6.0 * wash(340.0, 53.0, 0.13) - 2.5 * wash(105.0, 54.0, 0.14) * (1.0 - wash(340.0, 53.0, 0.3));
        // Ledges: a slow swell cut into level steps with short risers.
        let swell = noise(warp, 480.0, s + 55.0) * 16.0 + noise(at, 90.0, s + 56.0) * 2.0;
        let level = swell / 4.0;
        let ledges = 4.0 * (level.floor() + smoothstep(0.82, 1.0, level - level.floor()));
        // Pavement: slabs a few metres across, standing a step apart, where the rock is bare.
        let bare = smoothstep(-0.05, 0.2, noise(at, 260.0, s + 57.0));
        let ((i, j), _, _, edge) = cells(warp, 9.0, s.to_bits() as u32 ^ 0x5a);
        let slab = (cell_hash(i, j, 0x71) - 0.5) * 1.3 - 0.7 * (1.0 - smoothstep(0.2, 1.1, edge));
        // Small mesas.
        let ((i, j), _, d, _) = cells(at, 380.0, s.to_bits() as u32 ^ 0xa5);
        let k = |n: u32| cell_hash(i, j, s.to_bits() as u32 ^ n);
        let mut mesa = 0.0;
        if k(11) < 0.3 {
            let radius = 22.0 + 50.0 * k(12) * k(12);
            let d = d + noise(at, 38.0, s + 58.0) * 14.0 + noise(at, 11.0, s + 59.0) * 4.0;
            let high = 9.0 + 20.0 * k(13);
            // A scree foot, then a short cliff.
            mesa = high * (0.3 * (1.0 - smoothstep(radius, radius + 34.0, d)) + 0.7 * (1.0 - smoothstep(radius - 5.0, radius + 3.0, d)));
        }
        washes + ledges + slab * bare + mesa
    }

    /// The canyon as the drainage sees it: a broad floor along the river's way, so the river
    /// runs through the plateau instead of round it.
    pub fn canyon_for_drainage(&self, loc: Option<Loc>, h: f64) -> f64 {
        let Some(l) = loc else { return h };
        let f = &self.frames[l.frame];
        let mut out = h;
        for p in f.path.windows(2) {
            let (a, b) = (p[0], p[1]);
            let ab = [b.0[0] - a.0[0], b.0[1] - a.0[1]];
            let t = (((l.at[0] - a.0[0]) * ab[0] + (l.at[1] - a.0[1]) * ab[1]) / (ab[0] * ab[0] + ab[1] * ab[1]).max(1e-9)).clamp(0.0, 1.0);
            let d = (l.at[0] - a.0[0] - ab[0] * t).hypot(l.at[1] - a.0[1] - ab[1] * t);
            // A little down along the way, or a flat floor would pond.
            let floor = a.1 + (b.1 - a.1) * t - 6.0;
            out = out.min(floor + (d - 200.0).max(0.0) * 1.1 + d * 0.01);
        }
        out
    }

    /// The fine shape over the broad ground `g`: (metres to add, how much this is a floor).
    /// It gives way to the rivers by the caller's `relief`.
    pub fn fine(&self, loc: Option<Loc>, dir: V3, g: f64) -> (f64, f64) {
        let Some(l) = loc else { return (0.0, 1.0) };
        let f = &self.frames[l.frame];
        let at = l.at;
        match f.code {
            Code::Needles => {
                let rise = self.towers(f, at, l.sd);
                let roll = if l.weight > 0.0 { noise(at, 420.0, f.seed + 31.0) * 7.0 + noise(at, 110.0, f.seed + 37.0) * 3.0 + noise(at, 30.0, f.seed + 39.0) } else { 0.0 };
                // Low granite outcrops on the hills around.
                let band = smoothstep(-2300.0, -700.0, l.sd) * (1.0 - smoothstep(200.0, 900.0, l.sd));
                let lumps = if band > 0.0 {
                    let q = (noise(at, 210.0, f.seed + 44.0) - 0.22).max(0.0);
                    if q > 0.0 { band * smoothstep(0.0, 0.16, q) * (14.0 + 50.0 * q + (noise(at, 31.0, f.seed + 45.0).abs() - 0.3) * 16.0) } else { 0.0 }
                } else {
                    0.0
                };
                // Fallen blocks at the towers' feet and on the outcrops.
                let strewn = if rise + lumps > 0.5 && rise < 45.0 { blocks(at, 8.0, f.seed, 0.3) } else { blocks(at, 14.0, f.seed + 1.0, 0.05) * l.weight };
                (rise + lumps + strewn + roll * l.weight, 1.0 - smoothstep(0.5, 6.0, rise + lumps))
            }
            Code::Mountains => {
                let m = smoothstep(-900.0, 900.0, l.sd);
                if m <= 0.0 {
                    return (0.0, 1.0);
                }
                let high = smoothstep(90.0, 420.0, g - f.base);
                // Gullies and buttresses: the noise changes slowly with height, so it runs down
                // the faces.
                let p = dir * (self.planet_radius + g * 0.14);
                let gully = |wave: f64, salt: f64| vnoise(p * (1.0 / wave) + v3(salt, f.seed, 0.0)).abs() - 0.3;
                // Big buttresses with sharp edges (the fold of the noise, turned up), gullies on them.
                let buttress = |wave: f64, salt: f64| 0.55 - vnoise(p * (1.0 / wave) + v3(salt, f.seed, 0.0)).abs().sqrt();
                let faces = if high > 0.0 { buttress(230.0, 4.0) * 120.0 + buttress(90.0, 1.0) * 45.0 + gully(28.0, 2.0) * 14.0 + gully(10.0, 3.0) * 4.0 } else { 0.0 };
                // Moraines and hummocks on the floors and slopes under them.
                let low = 1.0 - high;
                let ground = if low > 0.0 { noise(at, 170.0, f.seed + 87.0) * 12.0 + (noise(at, 48.0, f.seed + 89.0).abs() - 0.3) * 9.0 - (noise(at, 260.0, f.seed + 90.0).abs() - 0.06).min(0.0) * 140.0 } else { 0.0 };
                // Ledges up the faces and blocks on the floors: something to measure a wall by.
                let ledged = if high > 0.0 { smoothstep(-0.1, 0.4, noise(at, 240.0, f.seed + 92.0)) } else { 0.0 };
                let ledges = if ledged > 0.0 {
                    let v = g / 7.5 + noise(at, 90.0, f.seed + 91.0) * 1.6;
                    let t = v - v.floor();
                    (smoothstep(0.55, 0.9, t) - t) * 7.5 * ledged
                } else {
                    0.0
                };
                let littered = smoothstep(0.0, 0.35, noise(at, 130.0, f.seed + 93.0));
                let strewn = if littered > 0.0 { blocks(at, 11.0, f.seed, 0.12) * littered } else { 0.0 };
                (((faces + ledges) * high + ground * low + strewn) * m, low)
            }
            Code::Basalt => {
                if l.weight <= 0.0 {
                    return (0.0, 1.0);
                }
                // Flows of uneven thickness that broke off: a stepped level that bends.
                let v = g / 30.0 + noise(at, 850.0, f.seed + 101.0) * 2.6 + noise(at, 230.0, f.seed + 102.0) * 0.8 + noise(at, 60.0, f.seed + 103.0) * 0.18;
                let t = v - v.floor();
                let step = (smoothstep(0.8, 0.9, t) - t) * 30.0;
                let strength = smoothstep(-0.45, 0.25, noise(at, 700.0, f.seed + 104.0));
                // Blocks, each tipped its own way, with cracks between.
                let salt = f.seed.to_bits() as u32 ^ 0x626c;
                let ((i, j), off, d1, d2) = cells(at, 150.0, salt);
                let k = |n: u32| cell_hash(i, j, salt ^ n) - 0.5;
                let block = (k(1) * 16.0 + off[0] * k(2) * 0.22 + off[1] * k(3) * 0.22) * smoothstep(0.0, 14.0, d2 - d1);
                let gap = 1.0 - smoothstep(0.0, 7.0, d2 - d1);
                let crack = if gap > 0.0 { -9.0 * gap * smoothstep(0.0, 0.3, noise(at, 420.0, f.seed + 105.0)) } else { 0.0 };
                // Broken columns along the fronts.
                let front = smoothstep(0.68, 0.8, t) * (1.0 - smoothstep(0.93, 0.99, t)) * strength;
                let columns = if front > 0.0 {
                    let ((i, j), _, c1, c2) = cells(at, 9.0, salt ^ 0x77);
                    ((cell_hash(i, j, salt ^ 9) - 0.5) * 9.0 - 3.0 * (1.0 - smoothstep(0.0, 1.6, c2 - c1)) + 0.0 * c1) * front
                } else {
                    0.0
                };
                // At a walker's scale: pressure ridges that split along their crests, and clinker.
                let ridged = smoothstep(-0.1, 0.3, noise(at, 190.0, f.seed + 107.0));
                let ridge = if ridged > 0.0 {
                    let crest = noise(at, 46.0, f.seed + 106.0);
                    ((1.0 - crest.abs() * 4.0).max(0.0).powi(2) * 3.6 - 2.2 * (1.0 - smoothstep(0.0, 0.035, crest.abs()))) * ridged
                } else {
                    0.0
                };
                let clinkered = smoothstep(-0.25, 0.25, noise(at, 90.0, f.seed + 108.0));
                let clinker = if clinkered > 0.0 {
                    let ((i, j), _, c1, c2) = cells(at, 7.0, salt ^ 0x31);
                    ((cell_hash(i, j, salt ^ 5) - 0.5) * 2.0 * smoothstep(0.0, 1.0, c2 - c1) - 0.6 * (1.0 - smoothstep(0.0, 0.8, c2 - c1))) * clinkered
                } else {
                    0.0
                };
                let rough = (ridge + clinker) * (1.0 - front);
                ((step * strength + block + crack + columns + rough) * l.weight, 0.0)
            }
            Code::Badlands => {
                let on = smoothstep(0.55, 0.95, l.weight);
                (if on > 0.0 { self.plateau_top(f, at) * on } else { 0.0 }, 0.0)
            }
        }
    }

    /// One lattice cell's tower.
    fn tower_cell(&self, f: &Frame, i: i64, j: i64) -> Tower {
        let s = self.spacing_m;
        let salt = (f.seed * 977.0) as u32;
        let h = |k: u32| cell_hash(i, j, salt.wrapping_add(k));
        let centre = [(i as f64 + 0.15 + 0.7 * h(1)) * s, (j as f64 + 0.15 + 0.7 * h(2)) * s];
        let (long, short) = (0.1 * s + 0.3 * s * h(3) * h(3), 0.075 * s + 0.09 * s * h(4));
        let joint = |p: [f64; 2], turn: f64, wave: f64, salt: f64| {
            let (sin, cos) = turn.sin_cos();
            let x = (p[0] * cos + p[1] * sin + noise(p, 700.0, salt) * 130.0) / wave;
            ((x - x.floor() - 0.5).abs() * 2.0).powi(2)
        };
        let first = cell_hash(0, 0, salt) * std::f64::consts::PI;
        // Clusters, lines along two sets of joints, and clearings between.
        let cluster = noise(centre, 750.0, f.seed + 17.0);
        let line = joint(centre, first, 430.0, f.seed + 18.0).max(joint(centre, first + 1.15, 610.0, f.seed + 20.0));
        let mut t = Tower { centre, long, short, h0: h(0), odds: 0.0, sin: 0.0, cos: 0.0, tall: 0.0, stump: 0.0, wall: 0.0, ledge: 0.0, stands: false };
        t.odds = (0.4 + 0.9 * line) * (1.0 + 1.2 * cluster);
        if t.h0 > t.odds.max(0.0) {
            return t;
        }
        // A lane wide enough to fly runs between the clusters.
        let (lane, half) = lane_at(f, centre);
        if lane < half + 0.6 * long + 14.0 {
            return t;
        }
        // Fins of a neighbourhood run the same way.
        let turn = noise(centre, 1300.0, f.seed + 19.0) * 2.5 + (h(5) - 0.5) * 0.7;
        (t.sin, t.cos) = turn.sin_cos();
        t.tall = (h(6) * 0.75 + (cluster + 0.4).clamp(0.0, 0.8) * 0.45).clamp(0.0, 1.0);
        (t.stump, t.wall, t.ledge, t.stands) = (h(9), h(7), h(8), true);
        t
    }

    /// `tower_cell`, kept.
    fn tower(&self, f: &Frame, i: i64, j: i64) -> Tower {
        let (bi, bj) = (i.div_euclid(BLOCK) - f.towers.first, j.div_euclid(BLOCK) - f.towers.first);
        let side = f.towers.side;
        if bi < 0 || bj < 0 || bi >= side || bj >= side {
            return self.tower_cell(f, i, j);
        }
        let block = f.towers.blocks[(bj * side + bi) as usize].get_or_init(|| {
            let (i0, j0) = (i.div_euclid(BLOCK) * BLOCK, j.div_euclid(BLOCK) * BLOCK);
            Box::new(std::array::from_fn(|n| self.tower_cell(f, i0 + n as i64 % BLOCK, j0 + n as i64 / BLOCK)))
        });
        block[(j.rem_euclid(BLOCK) * BLOCK + i.rem_euclid(BLOCK)) as usize]
    }

    /// The towers' rise over the ground at `at`: one tower or fin per lattice cell, or none.
    /// They stand in clusters and along joints, and thin out to stumps towards the border.
    fn towers(&self, f: &Frame, at: [f64; 2], sd: f64) -> f64 {
        let dense = smoothstep(-500.0, 1500.0, sd);
        if dense <= 0.0 {
            return 0.0;
        }
        let s = self.spacing_m;
        let (ci, cj) = ((at[0] / s).floor() as i64, (at[1] / s).floor() as i64);
        let salt = (f.seed * 977.0) as u32;
        // How far the walls wander and how a prism breaks off: asked for once a tower is near.
        let walls = || {
            // Flutes and cracks: the walls' distance wanders.
            let wobble = noise(at, 55.0, f.seed + 11.0) * 9.0 + (noise(at, 19.0, f.seed + 13.0).abs() - 0.3) * 11.0 + (noise(at, 7.0, f.seed + 14.0).abs() - 0.3) * 4.5 + (noise(at, 3.2, f.seed + 15.0).abs() - 0.3) * 1.6;
            // Granite breaks along upright joints into prisms some metres across: the faces step
            // in and out, slots run down them, and each prism breaks off at its own heights.
            let bent = [at[0] + noise(at, 33.0, f.seed + 24.0) * 7.0, at[1] + noise(at, 33.0, f.seed + 25.0) * 7.0];
            let ((pi, pj), _, near, next) = cells(bent, 13.0, salt ^ 0x6a);
            let prism = cell_hash(pi, pj, salt ^ 0x6b) - 0.5;
            (wobble + prism * 5.0 + 4.0 * (1.0 - smoothstep(0.2, 1.8, next - near)), prism)
        };
        /// Below anything `wobble` can be.
        const WOBBLE_MIN: f64 = -17.0;
        let mut drawn: Option<(f64, f64)> = None;
        let mut top = 0.0f64;
        for i in ci - 1..=ci + 1 {
            for j in cj - 1..=cj + 1 {
                let t = self.tower(f, i, j);
                if !t.stands || t.h0 > dense * t.odds {
                    continue;
                }
                let (long, short) = (t.long, t.short);
                let p = [at[0] - t.centre[0], at[1] - t.centre[1]];
                // Too far to matter: before the costlier questions.
                if p[0].abs().max(p[1].abs()) > long + 55.0 {
                    continue;
                }
                let q = [(p[0] * t.cos + p[1] * t.sin) / long.max(short), (p[1] * t.cos - p[0] * t.sin) / short];
                // The outline lies outside the box of its two halves.
                let boxed = (q[0].abs().max(q[1].abs()) - 1.0) * short;
                if boxed + WOBBLE_MIN > 46.0 {
                    continue;
                }
                let (wobble, prism) = *drawn.get_or_insert_with(walls);
                if boxed + wobble > 46.0 + 1e-6 {
                    continue;
                }
                let [lo, hi] = self.height_m;
                // Stumps at the thin end.
                let height = (lo + (hi - lo) * t.tall) * (0.22 + 0.78 * smoothstep(0.0, 1300.0, sd + (t.stump - 0.5) * 900.0));
                // No higher than what stands here already, crown and all.
                if height + 13.0 <= top {
                    continue;
                }
                let m = (q[0].abs().powf(2.6) + q[1].abs().powf(2.6)).powf(1.0 / 2.6);
                let d = (m - 1.0) * short + wobble;
                if d > 46.0 {
                    continue;
                }
                // From the top down: a wall, a ledge, a wall, a ledge, the foot, talus.
                let (a, b) = (0.55 + 0.2 * t.wall + 0.22 * prism, 0.22 + 0.14 * t.ledge - 0.16 * prism);
                let share = if d <= 0.0 {
                    1.0 - 0.05 * smoothstep(-9.0, 0.0, d)
                } else if d < 6.0 {
                    0.95 + (a - 0.95) * (d / 6.0)
                } else if d < 15.0 {
                    a - 0.02 * (d - 6.0) / 9.0
                } else if d < 21.0 {
                    a - 0.02 + (b - a + 0.02) * (d - 15.0) / 6.0
                } else if d < 30.0 {
                    b - 0.02 * (d - 21.0) / 9.0
                } else if d < 37.0 {
                    b - 0.02 + (0.06 - b + 0.02) * (d - 30.0) / 7.0
                } else {
                    0.06 * (1.0 - (d - 37.0) / 9.0)
                };
                // Broken tops: knobs and notches.
                let crown = if d < 0.0 { noise(at, 34.0, f.seed + 23.0) * 9.0 + noise(at, 11.0, f.seed + 29.0) * 3.0 } else { 0.0 };
                top = top.max(height * share + crown);
            }
        }
        top
    }

    /// What the region makes of a point with the ground `g`, for colour and climate.
    pub fn place(&self, loc: Option<Loc>, g: f64, floor: f64) -> Option<RegionPlace> {
        let l = loc.filter(|l| l.weight > 0.0)?;
        let f = &self.frames[l.frame];
        let (kind, floor) = match f.code {
            Code::Needles => (Kind::Needles, floor),
            Code::Basalt => (Kind::Basalt, 0.0),
            Code::Mountains => (Kind::Mountains, 1.0 - smoothstep(90.0, 420.0, g - f.base)),
            Code::Badlands => return None,
        };
        Some(RegionPlace { kind, weight: l.weight, floor, base: f.base })
    }

    /// `place` at a direction with the ground `g`, for what is painted after the fact.
    pub fn place_at(&self, dir: V3, g: f64) -> Option<RegionPlace> {
        let loc = self.locate(dir);
        self.place(loc, g, self.fine(loc, dir, g).1)
    }

    /// The lowest point of the river's way through the badlands (m above the base radius).
    pub fn canyon_floor(&self) -> Option<f64> {
        self.canyon_floor
    }

    /// The ground with the landing spot at `dir` levelled into it.
    pub fn pad(&self, loc: Loc, dir: V3, g: f64) -> f64 {
        let Some(list) = self.pads.get(loc.frame) else { return g };
        let mut at = None;
        for &(p, height) in list {
            // Cheap first: a pad is small.
            if (loc.at[0] - p[0]).abs() < PAD_EDGE_M && (loc.at[1] - p[1]).abs() < PAD_EDGE_M {
                at = Some((p, height));
                break;
            }
        }
        let _ = dir;
        let Some((p, height)) = at else { return g };
        let d = (loc.at[0] - p[0]).hypot(loc.at[1] - p[1]);
        height + (g - height) * smoothstep(PAD_FLAT_M, PAD_EDGE_M, d)
    }

    /// Whether `loc` is on a landing spot's level square: nothing grows there.
    pub fn on_landing_spot(&self, loc: Option<Loc>) -> bool {
        loc.is_some_and(|l| self.pads.get(l.frame).is_some_and(|list| list.iter().any(|&(p, _)| (l.at[0] - p[0]).hypot(l.at[1] - p[1]) < PAD_FLAT_M + 4.0)))
    }

    /// Levels one landing spot in each `PAD_CELL_M` square of every region, where the ground
    /// is flattest; `ground` without any pad, `wet` where water is near.
    pub fn lay_pads(&mut self, ground: impl Fn(V3) -> f64 + Sync, wet: impl Fn(V3) -> bool + Sync) {
        let mut pads = Vec::with_capacity(self.frames.len());
        for (k, f) in self.frames.iter().enumerate() {
            // Regions are far from round.
            let cells = (2.4 * f.radius_m / PAD_CELL_M).ceil() as i32;
            let side = (2 * cells).max(0) as usize;
            let list = crate::planet::par_map(side * side, |n| {
                    let (i, j) = ((n / side) as i32 - cells, (n % side) as i32 - cells);
                    let mut best: Option<(f64, [f64; 2], f64)> = None;
                    for c in 0..16 {
                        let at = [(i as f64 + 0.14 + 0.24 * (c % 4) as f64) * PAD_CELL_M, (j as f64 + 0.14 + 0.24 * (c / 4) as f64) * PAD_CELL_M];
                        let d = at[0].hypot(at[1]);
                        let dir = if d < 1e-9 { f.centre } else { walk(f.centre, f.e * (at[0] / d) + f.n * (at[1] / d), d, self.planet_radius) };
                        if !self.layout.at(dir).is_some_and(|(s, sd)| s == k && sd > 0.0) || wet(dir) {
                            continue;
                        }
                        let (e, n) = tangent_frame(dir);
                        let h = ground(dir);
                        let spread = [[50.0, 0.0], [-50.0, 0.0], [0.0, 50.0], [0.0, -50.0]].iter().fold(0.0f64, |m, o| {
                            let t = e * o[0] + n * o[1];
                            m.max((ground(walk(dir, t * (1.0 / 50.0), 50.0, self.planet_radius)) - h).abs())
                        });
                        // Flat, and low rather than on a summit.
                        let score = spread + 0.02 * (h - f.base);
                        if h > self.sea + 3.0 && best.is_none_or(|b| score < b.0) {
                            best = Some((score, at, h));
                        }
                    }
                    best.map(|(_, at, h)| (at, h))
            });
            pads.push(list.into_iter().flatten().collect());
        }
        self.pads = pads;
    }

    /// The landing spots of the region at spot `k`: (dir, height).
    pub fn pads_of(&self, k: usize) -> Vec<(V3, f64)> {
        let Some(f) = self.frames.get(k) else { return Vec::new() };
        self.pads.get(k).into_iter().flatten().map(|&(at, h)| {
            let d = at[0].hypot(at[1]);
            let dir = if d < 1e-9 { f.centre } else { walk(f.centre, f.e * (at[0] / d) + f.n * (at[1] / d), d, self.planet_radius) };
            (dir, h)
        }).collect()
    }

    /// Whether `loc` is of this kind of spot, and how much.
    pub fn weight_of(&self, loc: Option<Loc>, code: Code) -> f64 {
        loc.filter(|l| self.frames[l.frame].code == code).map_or(0.0, |l| l.weight)
    }

    /// Snow of a mountain region at height `h`: from well under the summits.
    pub fn snow(&self, place: RegionPlace, h: f64) -> f32 {
        if place.kind != Kind::Mountains {
            return 0.0;
        }
        ((h - place.base - 380.0) / 170.0).clamp(0.0, 1.0) as f32 * place.weight as f32
    }

    /// The highest ground any region makes.
    pub fn top_m(&self) -> f64 {
        self.frames.iter().fold(f64::MIN, |m, f| m.max(f.top_m))
    }

    /// The regions of one spot code: (spot index, middle, radius).
    pub fn spots(&self, code: Code) -> impl Iterator<Item = (usize, V3, f64)> + '_ {
        self.frames.iter().enumerate().filter(move |(_, f)| f.code == code).map(|(k, f)| (k, f.centre, f.radius_m))
    }

    pub fn planet_sea(&self) -> (f64, f64) {
        (self.sea, self.ceiling)
    }

    /// Spots to look from: (where, facing), both unit. `kind` is `<region>_<view>`, or
    /// `<region><n>_<view>` for the n-th of its kind.
    pub fn view(&self, kind: &str, ground: impl Fn(V3) -> f64) -> Option<(V3, V3)> {
        let (name, view) = kind.split_once('_')?;
        let (name, nth) = match name.strip_suffix('2') {
            Some(n) => (n, 1),
            None => (name, 0),
        };
        let code = match name {
            "needles" => Code::Needles,
            "basalt" => Code::Basalt,
            "mountains" => Code::Mountains,
            "plateau" => Code::Badlands,
            _ => return None,
        };
        // The largest of the kind first.
        let mut of_kind: Vec<usize> = (0..self.frames.len()).filter(|&k| self.frames[k].code == code).collect();
        of_kind.sort_by(|&a, &b| self.frames[b].radius_m.total_cmp(&self.frames[a].radius_m));
        let k = *of_kind.get(nth)?;
        let f = &self.frames[k];
        let dir_of = |at: [f64; 2]| {
            let d = at[0].hypot(at[1]);
            if d < 1e-9 { f.centre } else { walk(f.centre, f.e * (at[0] / d) + f.n * (at[1] / d), d, self.planet_radius) }
        };
        let spot = |at: [f64; 2], to: [f64; 2]| {
            let d = dir_of(at);
            let t = dir_of(to);
            (d, (t - d * d.dot(t)).normalized())
        };
        // A walk over the border on dry land: (outwards, metres to the border).
        let border = |dry_at: &[f64]| {
            (0..16).filter_map(|i| {
                let a = i as f64 * std::f64::consts::FRAC_PI_8 + std::f64::consts::PI;
                let out = [a.cos(), a.sin()];
                let reach = (1..200).map(|m| m as f64 * 60.0).find(|&m| self.locate(dir_of([out[0] * m, out[1] * m])).is_none_or(|l| l.weight < 0.5))?;
                if !dry_at.iter().all(|&o| ground(dir_of([out[0] * (reach + o), out[1] * (reach + o)])) > self.sea + 4.0) {
                    return None;
                }
                // How steeply the ground rises before the three cameras.
                let rise = [900.0, 0.0, -900.0].iter().fold(0.0f64, |m, &o| {
                    let h = ground(dir_of([out[0] * (reach + o), out[1] * (reach + o)]));
                    [40.0, 100.0, 220.0, 420.0].iter().fold(m, |m, &d| m.max((ground(dir_of([out[0] * (reach + o - d), out[1] * (reach + o - d)])) - h) / d))
                });
                Some((rise, out, reach))
            })
            .min_by(|a, b| a.0.total_cmp(&b.0))
            .map(|(_, out, reach)| (out, reach))
        };
        // The lowest open place near `from`: a floor to stand on.
        let floor_near = |from: [f64; 2], reach: f64| {
            let mut best = (f64::MAX, from);
            for i in -12..=12 {
                for j in -12..=12 {
                    let at = [from[0] + i as f64 / 12.0 * reach, from[1] + j as f64 / 12.0 * reach];
                    let h = ground(dir_of(at));
                    // Room around: no wall within some tens of metres.
                    let walls = [28.0, 55.0].iter().flat_map(|&d| (0..8).map(move |k| (d, k as f64 * std::f64::consts::FRAC_PI_4))).fold(0.0f64, |m, (d, a): (f64, f64)| m.max(ground(dir_of([at[0] + a.cos() * d, at[1] + a.sin() * d])) - h - 0.1 * d));
                    let score = h + 3.0 * walls + 0.05 * (at[0] - from[0]).hypot(at[1] - from[1]);
                    if h > self.sea + 1.0 && score < best.0 {
                        best = (score, at);
                    }
                }
            }
            best.1
        };
        // The highest ground in `reach` of `from`.
        let tallest = |from: [f64; 2], reach: f64| {
            let mut best = (f64::MIN, from);
            for i in -20..=20 {
                for j in -20..=20 {
                    let at = [from[0] + i as f64 / 20.0 * reach, from[1] + j as f64 / 20.0 * reach];
                    let h = ground(dir_of(at));
                    if h > best.0 {
                        best = (h, at);
                    }
                }
            }
            best.1
        };
        // The basalt's landmark is its cone, not whatever rises beside the field.
        let main = if code == Code::Basalt { [f.towards[0] * f.radius_m * 0.4, f.towards[1] * f.radius_m * 0.4] } else { tallest([0.0; 2], f.radius_m * 0.7) };
        Some(match view {
            // On the floor, looking up at the highest thing near.
            "floor" => {
                let from = floor_near([main[0] - 500.0, main[1] - 350.0], 450.0);
                // Looking the open way: where the ground ahead rises least.
                let h = ground(dir_of(from));
                let open = (0..24)
                    .map(|k| {
                        let a = k as f64 / 24.0 * std::f64::consts::TAU;
                        let rise = [40.0, 80.0, 140.0, 260.0].iter().fold(0.0f64, |m, &d| m.max((ground(dir_of([from[0] + a.cos() * d, from[1] + a.sin() * d])) - h) / d));
                        // Towards the summit where that is as open.
                        let to = (main[1] - from[1]).atan2(main[0] - from[0]);
                        (rise + 0.04 * (1.0 - (a - to).cos()), [from[0] + a.cos() * 500.0, from[1] + a.sin() * 500.0])
                    })
                    .min_by(|a, b| a.0.total_cmp(&b.0))
                    .map_or(main, |b| b.1);
                spot(from, open)
            }
            // On a landing spot with something to see behind the ship: camera and ship both on
            // the level square.
            "pad" => self
                .pads_of(k)
                .into_iter()
                .flat_map(|(dir, _)| {
                    let at = f.local(dir, self.planet_radius);
                    (0..24).map(move |i| (at, i as f64 / 24.0 * std::f64::consts::TAU))
                })
                .filter_map(|(at, a)| {
                    let along = |m: f64| [at[0] + a.cos() * m, at[1] + a.sin() * m];
                    let from = along(-32.0);
                    let h = ground(dir_of(from));
                    if h <= self.sea + 3.0 {
                        return None;
                    }
                    let rise = |list: &[f64]| list.iter().fold(f64::MIN, |m, &d| m.max((ground(dir_of(along(d - 32.0))) - h) / d));
                    let (near, far) = (rise(&[90.0, 130.0, 180.0]), rise(&[260.0, 400.0, 600.0]));
                    // (The badlands are to be seen from the canyon floor.)
                    let low = if code == Code::Badlands { (h - self.sea) / 600.0 } else { 0.0 };
                    Some(((far - 0.25).abs() + 3.0 * (near - 0.08).max(0.0) + low, from, along(400.0)))
                })
                .min_by(|a, b| a.0.total_cmp(&b.0))
                .map(|(_, from, to)| spot(from, to))?,
            "high" => spot([main[0] - f.radius_m * 0.33, main[1] - f.radius_m * 0.25], main),
            "fly" => {
                let from = floor_near([-f.radius_m * 0.45, -f.radius_m * 0.1], 450.0);
                spot(from, if code == Code::Needles { tallest(from, 600.0) } else { main })
            }
            // From 5 km off its highest point.
            "far" => spot([main[0] - 4500.0, main[1] - 2200.0], main),
            // Three places on one line from outside to inside, looking in.
            "out" | "edge" | "in" => {
                // Dry where the three cameras stand, and ahead of the one inside (no lake there);
                // where no heading gives that, the three cameras; on a coast, this view's own.
                let own = match view { "out" => 900.0, "edge" => 0.0, _ => -900.0 };
                let (out, reach) = border(&[900.0, 0.0, -900.0, -1000.0, -1100.0, -1250.0, -1400.0]).or_else(|| border(&[900.0, 0.0, -900.0])).or_else(|| border(&[own]))?;
                let m = reach + own;
                spot([out[0] * m, out[1] * m], [out[0] * (m - 1000.0), out[1] * (m - 1000.0)])
            }
            _ => return None,
        })
    }
}
