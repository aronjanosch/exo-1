//! Piece `regions` (spike 15): places that own their shape, rock, ground colours and water.
//! Each is a disc with soft borders, chosen in the bake from plates, rain and height. A query
//! outside every disc costs one dot product each. (The `badlands` piece is the first such
//! place and keeps its own module.)

use crate::badlands::Country;
use crate::look::walk;
use crate::math::*;
use crate::recipe::RegionsSpec;
use crate::rivers::vnoise;

/// A region's rock, as the terrain shader knows it (`terrain.wesl`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Kind {
    /// Slim rock towers in narrow wet valleys.
    Needles = 1,
    /// Stepped dark columns at a rift.
    Basalt = 2,
    /// Horns, knife ridges and cirques on the longest chain.
    Mountains = 3,
}

/// What a place in a region is, for colour and climate.
#[derive(Debug, Clone, Copy)]
pub struct RegionPlace {
    pub kind: Kind,
    pub weight: f64,
    /// 1 on a valley or cirque floor, 0 up on the rock.
    pub floor: f64,
}

/// Rise over `base` of a mountain's crest between two points, `sag` lower in the middle.
#[derive(Debug, Clone, Copy)]
struct Ridge {
    a: [f64; 2],
    b: [f64; 2],
    rise: [f64; 2],
    sag: f64,
}

#[derive(Debug, Clone, Copy)]
struct Cirque {
    at: [f64; 2],
    /// Down and out: the side the bowl is open to.
    out: [f64; 2],
    /// The lake's floor over `base`.
    floor: f64,
    radius: f64,
}

#[derive(Debug, Clone)]
pub struct Region {
    pub kind: Kind,
    pub centre: V3,
    pub radius_m: f64,
    /// The level the region's shape is built on (m above the base radius): the valley floor
    /// of the needles, the foot of the massif.
    pub base: f64,
    /// The highest ground it can make (m above the base radius).
    pub top_m: f64,
    e: V3,
    n: V3,
    planet_radius: f64,
    seed: f64,
    spacing_m: f64,
    height_m: [f64; 2],
    ridges: Vec<Ridge>,
    cirques: Vec<Cirque>,
    peaks: Vec<([f64; 2], f64)>,
}

#[derive(Debug, Clone, Default)]
pub struct Regions {
    pub list: Vec<Region>,
}

fn noise(at: [f64; 2], wave: f64, salt: f64) -> f64 {
    vnoise(v3(at[0] / wave + salt, at[1] / wave - salt * 0.37, salt * 1.91))
}

fn smoothstep(a: f64, b: f64, x: f64) -> f64 {
    let t = ((x - a) / (b - a)).clamp(0.0, 1.0);
    t * t * (3.0 - 2.0 * t)
}

fn tangent_frame(c: V3) -> (V3, V3) {
    let up = if c.y.abs() < 0.9 { v3(0.0, 1.0, 0.0) } else { v3(1.0, 0.0, 0.0) };
    let e = up.cross(c).normalized();
    (e, c.cross(e))
}

/// A number 0..1 of a lattice cell.
fn cell_hash(i: i64, j: i64, salt: u32) -> f64 {
    hash01(salt, 7, i as u32, j as u32, 0) as f64
}

/// How far a region's border takes to fade in (m).
const BORDER_M: f64 = 900.0;

impl Region {
    /// Flat metres from the middle (east, north), `None` well away from the region.
    fn local(&self, dir: V3) -> Option<[f64; 2]> {
        let cos = dir.dot(self.centre);
        if cos < (1.4 * self.radius_m / self.planet_radius).cos() {
            return None;
        }
        let angle = cos.clamp(-1.0, 1.0).acos();
        let flat = dir - self.centre * cos;
        let l = flat.length();
        if l < 1e-12 {
            return Some([0.0, 0.0]);
        }
        let k = angle * self.planet_radius / l;
        Some([flat.dot(self.e) * k, flat.dot(self.n) * k])
    }

    pub fn dir_at(&self, at: [f64; 2]) -> V3 {
        let d = (at[0] * at[0] + at[1] * at[1]).sqrt();
        if d < 1e-9 {
            return self.centre;
        }
        let angle = d / self.planet_radius;
        self.centre * angle.cos() + (self.e * (at[0] / d) + self.n * (at[1] / d)) * angle.sin()
    }

    /// 1 inside, 0 outside, over `BORDER_M` with a wandering edge.
    fn weight(&self, at: [f64; 2]) -> f64 {
        let r = (at[0] * at[0] + at[1] * at[1]).sqrt() + noise(at, 900.0, self.seed + 3.0) * 350.0;
        1.0 - smoothstep(self.radius_m - BORDER_M, self.radius_m, r)
    }

    /// The towers' rise over the floor at `at`: one tower or fin per lattice cell, or none.
    fn towers(&self, at: [f64; 2]) -> f64 {
        let s = self.spacing_m;
        // Flutes and cracks: the walls' distance wanders.
        let wobble = noise(at, 55.0, self.seed + 11.0) * 9.0 + (noise(at, 19.0, self.seed + 13.0).abs() - 0.3) * 11.0 + (noise(at, 7.0, self.seed + 14.0).abs() - 0.3) * 4.5 + (noise(at, 3.2, self.seed + 15.0).abs() - 0.3) * 1.6;
        let (ci, cj) = ((at[0] / s).floor() as i64, (at[1] / s).floor() as i64);
        let salt = (self.seed * 977.0) as u32;
        let mut top = 0.0f64;
        for i in ci - 1..=ci + 1 {
            for j in cj - 1..=cj + 1 {
                let h = |k: u32| cell_hash(i, j, salt.wrapping_add(k));
                let centre = [(i as f64 + 0.15 + 0.7 * h(1)) * s, (j as f64 + 0.15 + 0.7 * h(2)) * s];
                // Clusters and gaps.
                let cluster = noise(centre, 750.0, self.seed + 17.0);
                if h(0) > 0.5 + 0.6 * cluster {
                    continue;
                }
                let (long, short) = (0.1 * s + 0.3 * s * h(3) * h(3), 0.075 * s + 0.09 * s * h(4));
                let p = [at[0] - centre[0], at[1] - centre[1]];
                if p[0].abs().max(p[1].abs()) > long + 55.0 {
                    continue;
                }
                // Fins of a neighbourhood run the same way.
                let turn = noise(centre, 1300.0, self.seed + 19.0) * 2.5 + (h(5) - 0.5) * 0.7;
                let (sin, cos) = turn.sin_cos();
                let q = [(p[0] * cos + p[1] * sin) / long.max(short), (p[1] * cos - p[0] * sin) / short];
                let m = (q[0].abs().powf(2.6) + q[1].abs().powf(2.6)).powf(1.0 / 2.6);
                let d = (m - 1.0) * short + wobble;
                if d > 46.0 {
                    continue;
                }
                let [lo, hi] = self.height_m;
                let tall = (h(6) * 0.75 + (cluster + 0.4).clamp(0.0, 0.8) * 0.45).clamp(0.0, 1.0);
                let height = lo + (hi - lo) * tall;
                // From the top down: a wall, a ledge, a wall, a ledge, the foot, talus.
                let (a, b) = (0.55 + 0.2 * h(7), 0.22 + 0.14 * h(8));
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
                let crown = if d < 0.0 { noise(at, 34.0, self.seed + 23.0) * 9.0 + noise(at, 11.0, self.seed + 29.0) * 3.0 } else { 0.0 };
                top = top.max(height * share + crown);
            }
        }
        top
    }

    /// The valley floor of the needles over `base`, and how deep its stream channel is here.
    fn needle_floor(&self, at: [f64; 2]) -> f64 {
        let roll = noise(at, 420.0, self.seed + 31.0) * 6.0 + noise(at, 110.0, self.seed + 37.0) * 2.5 + noise(at, 30.0, self.seed + 39.0) * 0.8;
        // Streams wind between the towers and widen to ponds in places.
        let wide = 0.05 + 0.2 * smoothstep(0.15, 0.6, noise(at, 520.0, self.seed + 41.0));
        let stream = 1.0 - smoothstep(wide, wide + 0.09, noise(at, 330.0, self.seed + 43.0).abs());
        9.0 + roll - (14.0 + roll.max(0.0)) * stream
    }

    /// The massif's rise over `base` at `at`, and how much the place is a cirque floor.
    fn massif(&self, at: [f64; 2]) -> (f64, f64) {
        // Couloirs and buttresses: the distance to a crest wanders in creases.
        let crease = (noise(at, 190.0, self.seed + 47.0).abs() - 0.3) * 120.0 + (noise(at, 67.0, self.seed + 53.0).abs() - 0.3) * 42.0 + (noise(at, 23.0, self.seed + 59.0).abs() - 0.3) * 13.0;
        let warp = [at[0] + noise(at, 600.0, self.seed + 61.0) * 130.0, at[1] + noise(at, 600.0, self.seed + 67.0) * 130.0];
        let mut rise = 0.0f64;
        for r in &self.ridges {
            let ab = [r.b[0] - r.a[0], r.b[1] - r.a[1]];
            let ap = [warp[0] - r.a[0], warp[1] - r.a[1]];
            let len2 = (ab[0] * ab[0] + ab[1] * ab[1]).max(1e-9);
            let t = ((ap[0] * ab[0] + ap[1] * ab[1]) / len2).clamp(0.0, 1.0);
            let d = (ap[0] - ab[0] * t).hypot(ap[1] - ab[1] * t);
            let crest = r.rise[0] + (r.rise[1] - r.rise[0]) * t - r.sag * 4.0 * t * (1.0 - t);
            if crest <= rise {
                continue;
            }
            let d = (d + crease * smoothstep(8.0, 140.0, d)).max(0.0);
            // A steep face under the crest, then scree; some sides are far steeper.
            let side = (ab[0] * ap[1] - ab[1] * ap[0]).signum();
            let steep = 1.45 + 1.3 * smoothstep(-0.1, 0.45, noise(at, 800.0, self.seed + 71.0 + side));
            let face = 0.66 * crest;
            let fall = if d * steep < face { d * steep } else { face + (d - face / steep) * 0.6 };
            rise = rise.max(crest - fall);
        }
        // Horns: each peak a sharp pyramid of three or four faces over its ridges.
        for (k, &(p, tall)) in self.peaks.iter().enumerate() {
            let q = [warp[0] - p[0], warp[1] - p[1]];
            if q[0].hypot(q[1]) > tall {
                continue;
            }
            let faces = 3 + k % 2;
            let turn = cell_hash(k as i64, 5, self.seed as u32) * std::f64::consts::TAU;
            let out = (0..faces).fold(0.0f64, |m, i| {
                let (sin, cos) = (turn + i as f64 / faces as f64 * std::f64::consts::TAU).sin_cos();
                m.max(q[0] * cos + q[1] * sin)
            });
            let out = (out + crease * 0.5 * smoothstep(8.0, 140.0, out)).max(0.0);
            rise = rise.max(tall - out * 2.1);
        }
        // Jagged crests.
        rise += (noise(at, 90.0, self.seed + 73.0).abs() - 0.3) * 60.0 * smoothstep(150.0, 500.0, rise);
        let mut floor = 0.0f64;
        for c in &self.cirques {
            let p = [at[0] - c.at[0], at[1] - c.at[1]];
            let d = p[0].hypot(p[1]) + noise(at, 130.0, self.seed + 79.0) * 75.0 + noise(at, 40.0, self.seed + 81.0) * 18.0;
            if d > c.radius * 2.2 {
                continue;
            }
            // Flat in the middle, a head wall uphill, open downhill.
            let downhill = smoothstep(0.2, 0.9, (p[0] * c.out[0] + p[1] * c.out[1]) / d.max(1.0));
            let bowl = c.floor + (d - c.radius * 0.55).max(0.0) * (2.6 * (1.0 - downhill) + 0.04 * downhill);
            rise = rise.min(bowl);
            // The tarn in the middle and the lip that holds it.
            let tarn = c.radius * 0.34;
            if d < tarn {
                rise = rise.min(c.floor - 9.0 * (1.0 - (d / tarn).powi(2)));
            } else {
                rise = rise.max(c.floor + 1.0 - (d - c.radius * 0.55).max(0.0) * 1.1);
            }
            floor = floor.max(1.0 - smoothstep(c.radius * 0.5, c.radius * 0.8, d));
        }
        (rise, floor)
    }

    /// The ground at `at` where `g` is what the planet has there.
    fn apply(&self, at: [f64; 2], g: f64) -> (f64, Option<RegionPlace>) {
        let w = self.weight(at);
        if w <= 0.0 {
            return (g, None);
        }
        let (h, floor) = match self.kind {
            Kind::Needles => {
                let ground = self.base + self.needle_floor(at);
                let rise = self.towers(at) * smoothstep(0.55, 1.0, w);
                (g + (ground - g) * w + rise, 1.0 - smoothstep(0.5, 6.0, rise))
            }
            Kind::Mountains => {
                let (rise, floor) = self.massif(at);
                // Broken foothills and moraine under the faces.
                let foot = noise(at, 900.0, self.seed + 83.0) * 110.0 + (0.3 - noise(at, 480.0, self.seed + 85.0).abs()) * 320.0 + (0.3 - noise(at, 170.0, self.seed + 87.0).abs()) * 90.0 + noise(at, 60.0, self.seed + 89.0) * 9.0;
                (g + (self.base + foot.max(rise) - g) * w, floor)
            }
            Kind::Basalt => {
                // Flows that broke off in steps.
                let step = self.spacing_m;
                let lumpy = g + noise(at, 260.0, self.seed + 97.0) * 40.0 + (noise(at, 80.0, self.seed + 101.0).abs() - 0.3) * 24.0;
                let v = (lumpy - self.base) / step;
                let stepped = self.base + step * (v.floor() + smoothstep(0.72, 0.9, v - v.floor()) + 0.5);
                (g + (stepped.max(g) - g) * w, 0.0)
            }
        };
        (h, Some(RegionPlace { kind: self.kind, weight: w, floor }))
    }

    /// The region's own still water at `at` (m above the base radius), if any.
    fn water(&self, at: [f64; 2]) -> Option<f64> {
        match self.kind {
            Kind::Needles => (self.weight(at) >= 1.0).then_some(self.base + 1.0),
            Kind::Mountains => self.cirques.iter().find(|c| (at[0] - c.at[0]).hypot(at[1] - c.at[1]) < c.radius * 0.55).map(|c| self.base + c.floor - 1.5),
            Kind::Basalt => None,
        }
    }
}

impl Regions {
    pub fn is_empty(&self) -> bool {
        self.list.is_empty()
    }

    /// The region `dir` is near, and where in it. Regions do not overlap.
    fn at(&self, dir: V3) -> Option<(&Region, [f64; 2])> {
        self.list.iter().find_map(|r| r.local(dir).map(|at| (r, at)))
    }

    pub fn apply(&self, dir: V3, g: f64) -> (f64, Option<RegionPlace>) {
        match self.at(dir) {
            Some((r, at)) => r.apply(at, g),
            None => (g, None),
        }
    }

    /// `Some` where the region says what water there is (rivers and lakes of the planet end at
    /// its border).
    pub fn water(&self, dir: V3) -> Option<Option<f64>> {
        let (r, at) = self.at(dir)?;
        (r.weight(at) > 0.06 && r.kind != Kind::Basalt).then(|| r.water(at))
    }

    /// Snow of a mountain region at height `h`: from well under the summits.
    pub fn snow(&self, place: RegionPlace, h: f64) -> f32 {
        let line = self.list.iter().find(|r| r.kind == place.kind && r.kind == Kind::Mountains).map(|r| r.base + 420.0);
        line.map_or(0.0, |line| ((h - line) / 160.0).clamp(0.0, 1.0) as f32 * place.weight as f32)
    }

    /// The highest ground any region makes.
    pub fn top_m(&self) -> f64 {
        self.list.iter().fold(f64::MIN, |m, r| m.max(r.top_m))
    }

    /// Picks and lays out the regions. `avoid` are places they keep away from.
    #[allow(clippy::too_many_arguments)]
    pub fn build(spec: &RegionsSpec, seed: u64, planet_radius: f64, sea: f64, ceiling: f64, land: &impl Country, avoid: &[(V3, f64)]) -> Regions {
        const CANDIDATES: usize = 2500;
        let golden = std::f64::consts::PI * (3.0 - 5f64.sqrt());
        let arc = |a: V3, b: V3| planet_radius * a.dot(b).clamp(-1.0, 1.0).acos();
        let mut taken: Vec<(V3, f64)> = avoid.to_vec();
        let mut out = Regions::default();
        for (kind, radius) in [(Kind::Mountains, spec.mountains.radius_m), (Kind::Needles, spec.needles.radius_m), (Kind::Basalt, spec.basalt.radius_m)] {
            let mut best: Option<(f64, V3, f64, f64)> = None;
            for k in 0..CANDIDATES {
                let y = 1.0 - 2.0 * (k as f64 + 0.5) / CANDIDATES as f64;
                let q = (1.0 - y * y).sqrt();
                let c = v3(q * (golden * k as f64).cos(), y, q * (golden * k as f64).sin());
                if land.ground(c) < sea + 20.0 || taken.iter().any(|&(d, r)| arc(c, d) < r + radius + 400.0) {
                    continue;
                }
                let (e, n) = tangent_frame(c);
                let ring = |f: f64, turns: usize| (0..turns).map(move |t| {
                    let a = t as f64 / turns as f64 * std::f64::consts::TAU;
                    walk(c, e * a.cos() + n * a.sin(), f * radius, planet_radius)
                });
                let samples: Vec<V3> = std::iter::once(c).chain(ring(0.45, 6)).chain(ring(0.9, 10)).collect();
                let count = samples.len() as f64;
                if kind == Kind::Basalt && samples.iter().any(|&d| land.lake(d)) {
                    continue;
                }
                let heights: Vec<f64> = samples.iter().map(|&d| land.ground(d) - sea).collect();
                let low = heights.iter().filter(|&&h| h < 5.0).count() as f64 / count;
                let mean = heights.iter().sum::<f64>() / count;
                let moist = samples.iter().map(|&d| land.moisture(d)).sum::<f64>() / count;
                let plates: Vec<(f64, f64)> = samples.iter().map(|&d| land.plates(d)).collect();
                let chain = plates.iter().map(|p| p.0).sum::<f64>() / count;
                let rift = plates.iter().map(|p| p.1).sum::<f64>() / count;
                let score = match kind {
                    Kind::Mountains => 3.0 * chain + mean / 600.0 - 5.0 * low,
                    Kind::Needles => 2.0 * moist.min(0.6) - chain - mean.min(900.0) / 900.0 - 5.0 * low,
                    Kind::Basalt => 3.0 * rift + mean.min(300.0) / 600.0 - 5.0 * low,
                };
                if best.is_none_or(|b| score > b.0) {
                    let floor = heights.iter().copied().fold(f64::MAX, f64::min);
                    best = Some((score, c, mean, floor));
                }
            }
            let Some((_, centre, mean, lowest)) = best else { continue };
            taken.push((centre, radius * 1.1));
            let (e, n) = tangent_frame(centre);
            let seed_of = (seed % 977) as f64 * 0.517 + kind as u64 as f64 * 13.0;
            let mut r = Region { kind, centre, radius_m: radius, base: sea + mean, top_m: 0.0, e, n, planet_radius, seed: seed_of, spacing_m: 0.0, height_m: [0.0; 2], ridges: Vec::new(), cirques: Vec::new(), peaks: Vec::new() };
            match kind {
                Kind::Needles => {
                    // Valleys under the country around, so the towers stand in them.
                    r.base = sea + (mean - 60.0).max(25.0);
                    r.spacing_m = spec.needles.spacing_m;
                    let [a, b] = spec.needles.height_m;
                    r.height_m = [a, b.min(ceiling * 0.94 - r.base)];
                    r.top_m = r.base + r.height_m[1] + 40.0;
                }
                Kind::Mountains => {
                    r.base = sea + (mean * 0.5 + lowest * 0.5).max(20.0);
                    let [a, b] = spec.mountains.rise_m;
                    let b = b.min(ceiling * 0.92 - r.base);
                    lay_massif(&mut r, seed, spec.mountains.peaks, [a.min(b), b]);
                    r.top_m = r.base + b + 40.0;
                }
                Kind::Basalt => {
                    r.spacing_m = spec.basalt.step_m;
                    r.top_m = sea + mean + 400.0;
                }
            }
            out.list.push(r);
        }
        out
    }

    /// Spots to look from: (where, facing), both unit. `kind` is `<region>_<view>`.
    pub fn view(&self, kind: &str, ground: impl Fn(V3) -> f64) -> Option<(V3, V3)> {
        let (name, view) = kind.split_once('_')?;
        let r = self.list.iter().find(|r| match r.kind {
            Kind::Needles => name == "needles",
            Kind::Basalt => name == "basalt",
            Kind::Mountains => name == "mountains",
        })?;
        let spot = |at: [f64; 2], to: [f64; 2]| {
            let d = r.dir_at(at);
            let f = r.dir_at(to);
            (d, (f - d * d.dot(f)).normalized())
        };
        // The lowest open place near `from`: a floor to stand on.
        let floor_near = |from: [f64; 2], reach: f64| {
            let mut best = (f64::MAX, from);
            for i in -12..=12 {
                for j in -12..=12 {
                    let at = [from[0] + i as f64 / 12.0 * reach, from[1] + j as f64 / 12.0 * reach];
                    let h = ground(r.dir_at(at));
                    let water = r.water(at).unwrap_or(f64::MIN);
                    // Room around: no wall within some tens of metres.
                    let walls = [28.0, 55.0].iter().flat_map(|&d| (0..8).map(move |k| (d, k as f64 * std::f64::consts::FRAC_PI_4))).fold(0.0f64, |m, (d, a): (f64, f64)| m.max(ground(r.dir_at([at[0] + a.cos() * d, at[1] + a.sin() * d])) - h - 0.1 * d));
                    let score = h + 3.0 * walls + 0.05 * (at[0] - from[0]).hypot(at[1] - from[1]);
                    if h > water + 1.0 && score < best.0 {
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
                    let h = ground(r.dir_at(at));
                    if h > best.0 {
                        best = (h, at);
                    }
                }
            }
            best.1
        };
        let main = r.peaks.first().map_or_else(|| tallest([0.0; 2], 700.0), |p| p.0);
        Some(match view {
            // On the floor, looking up at the highest thing near.
            "floor" => {
                let from = match r.cirques.first() {
                    Some(c) => [c.at[0] + c.out[0] * c.radius * 0.7, c.at[1] + c.out[1] * c.radius * 0.7],
                    None => floor_near([0.0, 0.0], 500.0),
                };
                spot(from, if r.cirques.is_empty() { tallest(from, 220.0) } else { main })
            }
            "high" => {
                let from = [main[0] - r.radius_m * 0.33, main[1] - r.radius_m * 0.25];
                spot(from, main)
            }
            "fly" => {
                let from = [-r.radius_m * 0.45, -r.radius_m * 0.1];
                if r.kind == Kind::Needles {
                    let from = floor_near(from, 450.0);
                    spot(from, tallest(from, 600.0))
                } else {
                    spot(from, main)
                }
            }
            // The massif from 5 km off its main summit; the towers from 5 km off their edge.
            "far" if r.kind == Kind::Mountains => spot([main[0] - 4500.0, main[1] - 2200.0], main),
            "far" => spot([-5000.0 - r.radius_m * 0.4, -2500.0], main),
            // Over a cirque's lake, looking back at its head wall.
            "tarn" => {
                let c = r.cirques.first()?;
                spot([c.at[0] + c.out[0] * c.radius * 0.9, c.at[1] + c.out[1] * c.radius * 0.9], c.at)
            }
            _ => return None,
        })
    }
}

/// The massif's peaks, the ridges between and below them, and its cirques.
fn lay_massif(r: &mut Region, seed: u64, count: usize, rise: [f64; 2]) {
    let salt = seed as u32 ^ 0x6d61_7373;
    let mut n = 0;
    let mut next = move || {
        n += 1;
        hash01(salt, 11, n, 0, 0) as f64
    };
    let reach = r.radius_m - BORDER_M - 500.0;
    // The main peak near the middle, the rest about it, none too close.
    r.peaks.push(([(next() - 0.5) * 500.0, (next() - 0.5) * 500.0], rise[1]));
    let mut tries = 0;
    while r.peaks.len() < count && tries < 400 {
        tries += 1;
        let (a, d) = (next() * std::f64::consts::TAU, (0.15 + 0.85 * next().sqrt()) * reach * 0.85);
        let at = [a.cos() * d, a.sin() * d];
        if r.peaks.iter().any(|p| (p.0[0] - at[0]).hypot(p.0[1] - at[1]) < reach * 0.34) {
            continue;
        }
        let tall = rise[0] + (rise[1] - rise[0]) * 0.85 * next() * (1.0 - 0.4 * d / reach);
        r.peaks.push((at, tall));
    }
    // Each peak joins the nearest one already joined: a tree of ridges with saddles.
    let mut joined = vec![0usize];
    while joined.len() < r.peaks.len() {
        let mut best: Option<(f64, usize, usize)> = None;
        for &i in &joined {
            for j in 0..r.peaks.len() {
                let d = (r.peaks[i].0[0] - r.peaks[j].0[0]).hypot(r.peaks[i].0[1] - r.peaks[j].0[1]);
                if !joined.contains(&j) && best.is_none_or(|b| d < b.0) {
                    best = Some((d, i, j));
                }
            }
        }
        let Some((_, i, j)) = best else { break };
        let (p, q) = (r.peaks[i], r.peaks[j]);
        let sag = (0.22 + 0.2 * next()) * p.1.min(q.1);
        r.ridges.push(Ridge { a: p.0, b: q.0, rise: [p.1, q.1], sag });
        joined.push(j);
    }
    // Spurs run down from every peak.
    for &(at, tall) in &r.peaks {
        let turn = next() * std::f64::consts::TAU;
        for k in 0..4 {
            let a = turn + k as f64 * 1.57 + (next() - 0.5) * 0.8;
            let l = tall * (1.1 + 1.1 * next());
            r.ridges.push(Ridge { a: at, b: [at[0] + a.cos() * l, at[1] + a.sin() * l], rise: [tall, 0.0], sag: 0.12 * tall * next() });
        }
    }
    // Cirques bite into the taller peaks, high over the valleys.
    for k in 0..r.peaks.len().min(6) {
        let (at, tall) = r.peaks[k];
        let a = next() * std::f64::consts::TAU;
        let out = [a.cos(), a.sin()];
        let radius = 210.0 + 110.0 * next();
        let off = radius * 0.95;
        r.cirques.push(Cirque { at: [at[0] + out[0] * off, at[1] + out[1] * off], out, floor: tall * (0.38 + 0.14 * next()), radius });
    }
}
