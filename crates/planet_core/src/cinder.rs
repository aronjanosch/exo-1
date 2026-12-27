//! Spike 17, piece 6 (switch `cinder`): the large forms of a world that broke and dried out.
//! One rift along part of a great circle and impact basins by a size distribution, added to the
//! finished ground. They depend on the seed and the radius only: no bake, the same everywhere.
//! The planet with this piece is dry (no sea, lake or river surface) and mostly calm.

use crate::cinder_ground::{Laid, PanSpec, SeaSpec, ValleySpec};
use crate::look::{tangent_frame, Spot};
use crate::math::{smoothstep, v3, V3};
use crate::rivers::vnoise;
use serde::Deserialize;

/// Lengths in the data are for this radius; a smaller planet gets smaller forms.
const DESIGN_RADIUS_M: f64 = 30_000.0;
/// Bins per cube face edge for the small craters.
const BINS: usize = 24;

#[derive(Deserialize, Clone, Debug)]
#[serde(deny_unknown_fields)]
pub struct CinderSpec {
    #[serde(rename = "_comment", default)]
    pub comment: String,
    /// Ids of the recipe's landforms that stay: the large forms here take the place of the rest.
    pub keep_landforms: Vec<String>,
    pub calm: CalmSpec,
    pub rift: RiftSpec,
    pub basins: BasinSpec,
    pub craters: CraterSpec,
    pub look: LookSpec,
    pub pans: PanSpec,
    pub valleys: ValleySpec,
    pub dunes: SeaSpec,
}

#[derive(Deserialize, Clone, Debug)]
#[serde(deny_unknown_fields)]
pub struct LookSpec {
    #[serde(rename = "_comment", default)]
    pub comment: String,
    pub plain: [[f32; 3]; 2],
    /// The plain round the rift.
    pub plain_near: [f32; 3],
    pub plain_wavelength_m: f64,
    pub floor: [f32; 3],
    pub dust: [f32; 3],
    pub rock: [f32; 3],
    pub pan: [f32; 3],
    pub sand: [f32; 3],
    /// Slopes over which the ground takes the rock's colour.
    pub rock_slope_deg: [f32; 2],
    pub beds: Vec<BedSpec>,
    /// Share of the rift's wall that shows the beds.
    pub bed_share: f64,
}

#[derive(Deserialize, Clone, Copy, Debug)]
#[serde(deny_unknown_fields)]
pub struct BedSpec {
    pub top_m: f64,
    pub thick_m: f64,
    pub tone: f32,
}

/// Where a point lies among the forms, 0..1 each.
#[derive(Clone, Copy, Default, Debug)]
pub struct Zones {
    /// Floor of the rift or of a basin.
    pub floor: f64,
    /// In the rift or a basin, between brink and floor.
    pub wall: f64,
    /// Where broken rock lies: at the foot of walls and round young craters.
    pub rubble: f64,
    /// How much the rift's beds show, and how far they are moved (m).
    pub bed_show: f64,
    pub bed_offset_m: f64,
    /// From the rift's axis (m), and how much the rift counts here: 0 away from it, fading
    /// towards its ends.
    pub axis_m: f64,
    pub by_rift: f64,
}

/// What the ground and its bare rock look like at a point (sRGB).
#[derive(Clone, Copy, Debug)]
pub struct Paint {
    pub ground: [f32; 3],
    pub rock: [f32; 3],
}

#[derive(Deserialize, Clone, Copy, Debug)]
#[serde(deny_unknown_fields)]
pub struct CalmSpec {
    /// Size of the calm and the rough patches (m).
    pub wavelength_m: f64,
    /// Noise value above which the country is calm: lower = more calm.
    pub from: f64,
}

#[derive(Deserialize, Clone, Copy, Debug)]
#[serde(deny_unknown_fields)]
pub struct RiftSpec {
    /// Share of the way round (degrees of the great circle).
    pub arc_deg: [f64; 2],
    /// Rim to rim (m).
    pub width_m: [f64; 2],
    pub depth_m: [f64; 2],
    pub meander_m: f64,
    /// Cracks running off at an angle, besides the splits at the two ends.
    pub side_cracks: [usize; 2],
}

#[derive(Deserialize, Clone, Copy, Debug)]
#[serde(deny_unknown_fields)]
pub struct BasinSpec {
    pub count: [usize; 2],
    pub diameter_m: [f64; 2],
    /// Depth and rim height as shares of the diameter.
    pub depth_share: f64,
    pub rim_share: f64,
}

#[derive(Deserialize, Clone, Copy, Debug)]
#[serde(deny_unknown_fields)]
pub struct CraterSpec {
    pub count: usize,
    pub diameter_m: [f64; 2],
}

#[derive(Clone, Debug)]
struct Crack {
    /// Root in the rift's frame (m along, m across).
    at: [f64; 2],
    /// Unit direction there.
    way: [f64; 2],
    len: f64,
    half: f64,
    depth: f64,
}

#[derive(Clone, Debug)]
struct Rift {
    /// Pole of the great circle, the direction of the middle and the way along.
    pole: V3,
    mid: V3,
    along: V3,
    len: f64,
    cracks: Vec<Crack>,
    /// Sine of the furthest reach from the circle, to skip the rest of the planet.
    reach_sin: f64,
    salt: V3,
}

#[derive(Clone, Copy, Debug)]
pub struct Basin {
    pub centre: V3,
    pub radius_m: f64,
    pub depth_m: f64,
    pub rim_m: f64,
    /// Where the rim is broken (angle in the basin's frame).
    pub broken: f64,
    cos_reach: f64,
    salt: V3,
}

#[derive(Clone, Copy, Debug)]
struct Crater {
    centre: V3,
    radius_m: f64,
    depth_m: f64,
    rim_m: f64,
    /// 0 sharp .. 1 worn down.
    worn: f64,
}

/// A point as the rift sees it: what the ground's height and its colour both need.
#[derive(Clone, Copy, Default)]
struct Across {
    /// Along the rift from one end, and across from its meandering axis (m).
    s: f64,
    u: f64,
    ragged: f64,
    /// Half the width and the depth here; 0 beyond the ends.
    half: f64,
    depth: f64,
    /// 0 on the side u is below 0, else 17 (the noises' second coordinate).
    side: f64,
    /// The rim's distance from the axis (m), and how far in the floor begins (a share of it);
    /// next to nothing and 0 far from any rim, so that the share `u / edge` says "outside".
    edge: f64,
    foot: f64,
}

thread_local! {
    /// The last point asked about, and the planet's salt: a chunk asks for a vertex's colour
    /// right after its height.
    static LAST: std::cell::Cell<([u64; 4], Across)> = std::cell::Cell::new(([0; 4], Across::default()));
}

#[derive(Clone, Debug)]
pub struct Cinder {
    spec: CinderSpec,
    radius: f64,
    scale: f64,
    rift: Rift,
    pub basins: Vec<Basin>,
    craters: Vec<Crater>,
    bins: Vec<Vec<u16>>,
    /// What the bake lays on the finished ground: empty until then.
    pub laid: Laid,
}

/// Seeded numbers in order.
struct Dice(u64);

impl Dice {
    fn next(&mut self) -> f64 {
        self.0 = self.0.wrapping_add(0x9E3779B97F4A7C15);
        let mut z = self.0;
        z = (z ^ (z >> 30)).wrapping_mul(0xBF58476D1CE4E5B9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94D049BB133111EB);
        ((z ^ (z >> 31)) >> 11) as f64 / (1u64 << 53) as f64
    }
    fn range(&mut self, r: [f64; 2]) -> f64 {
        r[0] + (r[1] - r[0]) * self.next()
    }
    fn dir(&mut self) -> V3 {
        let z = 2.0 * self.next() - 1.0;
        let (s, c) = (self.next() * std::f64::consts::TAU).sin_cos();
        let r = (1.0 - z * z).sqrt();
        v3(r * c, z, r * s)
    }
}

/// Face and cell of the bin a direction lies in.
fn bin_of(d: V3) -> usize {
    let face = crate::math::face_of(d);
    let (a, b) = crate::math::sphere_to_face_ab(face, d);
    let i = |x: f64| (((x + 1.0) * 0.5 * BINS as f64) as usize).min(BINS - 1);
    (face * BINS + i(b)) * BINS + i(a)
}

/// Down the wall in `n` tilted fault blocks: `q` 0 at the rim, 1 at the floor, the result the
/// share of the depth. Each block drops in a scarp and leans back on its tread.
fn blocks(q: f64, n: f64) -> f64 {
    let q = q.clamp(0.0, 1.0) * n;
    let i = q.floor().min(n - 1.0);
    let r = q - i;
    // (A scarp no steeper than the mesh can hold, about 75 degrees on the rift's walls, and a
    // low lip: a high narrow one crossed by the grid at a slant came out as teeth.)
    let d = if r < 0.58 { 1.05 * smoothstep(0.0, 0.58, r) } else { 1.05 - 0.05 * (r - 0.58) / 0.42 };
    (i + d) / n
}

/// A value per stretch of `len` metres along the rift (0..1), changing over a short distance:
/// each stretch of wall is its own set of blocks.
fn stretch(s: f64, len: f64, salt: V3, side: f64) -> f64 {
    let at = s / len + 0.45 * vnoise(v3(s / (1.7 * len), side, 71.0) + salt);
    let i = at.floor();
    let value = |i: f64| (vnoise(v3(i * 7.31 + 0.5, side * 3.7 + 0.5, 0.5) + salt) * 1.6 + 0.5).clamp(0.0, 1.0);
    value(i) + (value(i + 1.0) - value(i)) * smoothstep(0.82, 1.0, at - i)
}

/// The slumped blocks of the floor at `at` (m in the rift's frame), in shares of their height:
/// angular pieces about `cell` across, most of them there, each tipped its own way.
fn slab(at: [f64; 2], cell: f64, salt: V3) -> f64 {
    let base = [(at[0] / cell).floor(), (at[1] / cell).floor()];
    let (mut first, mut second, mut own) = (f64::MAX, f64::MAX, (0u64, [0.0; 2]));
    for i in -1..=1 {
        for j in -1..=1 {
            let c = [base[0] + f64::from(i), base[1] + f64::from(j)];
            let mut dice = Dice((c[0] as i64 as u64).wrapping_mul(0xA24B_AED4_963E_E407) ^ (c[1] as i64 as u64).wrapping_mul(0x9FB2_1C65_1E98_DF25) ^ salt.x.to_bits());
            let q = [(c[0] + 0.15 + 0.7 * dice.next()) * cell, (c[1] + 0.15 + 0.7 * dice.next()) * cell];
            let (dx, dy) = (at[0] - q[0], at[1] - q[1]);
            let d = dx * dx + dy * dy;
            if d < first {
                (first, second, own) = (d, first, (dice.0, [at[0] - q[0], at[1] - q[1]]));
            } else {
                second = second.min(d);
            }
        }
    }
    let (state, from) = own;
    let (first, second) = (first.sqrt(), second.sqrt());
    let mut dice = Dice(state);
    if dice.next() < 0.45 {
        return 0.0;
    }
    let height = 0.35 + 0.65 * dice.next();
    let (sin, cos) = (dice.next() * std::f64::consts::TAU).sin_cos();
    let tip = 1.0 + 1.1 * (from[0] * cos + from[1] * sin) / cell;
    // Broken edges: a short steep face, and a gap to the next piece.
    height * tip.max(0.15) * smoothstep(0.03 * cell, 0.2 * cell, second - first)
}

impl Cinder {
    pub fn new(spec: &CinderSpec, seed: u64, radius: f64) -> Cinder {
        let scale = (radius / DESIGN_RADIUS_M).min(1.0);
        let mut dice = Dice(seed ^ 0x6369_6e64_6572);
        let salt = v3(dice.range([0.0, 64.0]), dice.range([0.0, 64.0]), dice.range([0.0, 64.0]));

        let pole = dice.dir();
        let (e, n) = tangent_frame(pole);
        let turn = dice.next() * std::f64::consts::TAU;
        let mid = e * turn.cos() + n * turn.sin();
        let along = pole.cross(mid);
        let r = &spec.rift;
        let len = radius * dice.range(r.arc_deg).to_radians();
        let mut cracks = Vec::new();
        let n_side = r.side_cracks[0] + (dice.next() * (r.side_cracks[1] - r.side_cracks[0] + 1) as f64) as usize;
        for i in 0..n_side.min(r.side_cracks[1]) {
            let s = len * (0.15 + 0.7 * (i as f64 + dice.next()) / n_side as f64);
            let side = if dice.next() < 0.5 { 1.0 } else { -1.0 };
            let forward = if dice.next() < 0.5 { 1.0 } else { -1.0 };
            let a = dice.range([28.0, 55.0]).to_radians();
            cracks.push(Crack { at: [s, 0.0], way: [forward * a.cos(), side * a.sin()], len: scale * dice.range([5000.0, 11_000.0]), half: scale * dice.range([350.0, 700.0]), depth: scale * dice.range([160.0, 340.0]) });
        }
        // Both ends split into fingers that fade.
        for (s, out) in [(scale * 7000.0, -1.0), (len - scale * 7000.0, 1.0)] {
            for side in [-1.0, 1.0] {
                let a = dice.range([9.0, 20.0]).to_radians();
                cracks.push(Crack { at: [s, 0.0], way: [out * a.cos(), side * a.sin()], len: scale * dice.range([7500.0, 11_000.0]), half: scale * dice.range([450.0, 750.0]), depth: scale * dice.range([220.0, 380.0]) });
            }
        }
        let reach = scale * (r.meander_m * 1.3 + 0.5 * r.width_m[1] + 1400.0 + 11_000.0 * 55f64.to_radians().sin());
        let rift = Rift { pole, mid, along, len, cracks, reach_sin: (reach / radius).min(1.5).sin(), salt };

        let mut c = Cinder { spec: spec.clone(), radius, scale, rift, basins: Vec::new(), craters: Vec::new(), bins: vec![Vec::new(); 6 * BINS * BINS], laid: Laid::default() };

        let b = &spec.basins;
        let count = b.count[0] + (dice.next() * (b.count[1] - b.count[0] + 1) as f64) as usize;
        for _ in 0..4000 {
            if c.basins.len() == count.min(b.count[1]) {
                break;
            }
            // The first is the largest.
            let d_m = scale * if c.basins.is_empty() { dice.range([0.5 * (b.diameter_m[0] + b.diameter_m[1]), b.diameter_m[1]]) } else { dice.range(b.diameter_m) };
            let centre = dice.dir();
            let broken = dice.next() * std::f64::consts::TAU;
            let salt = v3(dice.range([0.0, 64.0]), dice.range([0.0, 64.0]), dice.range([0.0, 64.0]));
            let rad = 0.5 * d_m;
            let clear = c.rift_distance(centre) > 1.9 * rad + scale * 3000.0 && c.basins.iter().all(|o| radius * centre.dot(o.centre).clamp(-1.0, 1.0).acos() > 2.0 * (rad + o.radius_m) + scale * 2000.0);
            if clear {
                c.basins.push(Basin { centre, radius_m: rad, depth_m: d_m * b.depth_share, rim_m: d_m * b.rim_share, broken, cos_reach: (2.2 * rad / radius).cos(), salt });
            }
        }

        // Small ones by size: half as wide, four times as many.
        let s = &spec.craters;
        let [lo, hi] = [s.diameter_m[0] * scale, s.diameter_m[1] * scale];
        let tail = (lo / hi) * (lo / hi);
        for _ in 0..(s.count as f64 * scale * scale).round() as usize {
            let d_m = lo / (1.0 - dice.next() * (1.0 - tail)).sqrt();
            let centre = dice.dir();
            let age = dice.next();
            // (Most are old; a quarter is young and sharp.)
            let worn = smoothstep(0.2, 0.55, age);
            let rad = 0.5 * d_m;
            if c.rift_distance(centre) < scale * 2500.0 + rad {
                continue;
            }
            let k = c.craters.len() as u16;
            c.craters.push(Crater { centre, radius_m: rad, depth_m: d_m * (0.17 - 0.12 * worn), rim_m: d_m * (0.04 - 0.03 * worn), worn });
            let (e, n) = tangent_frame(centre);
            let reach = 1.8 * rad / radius;
            let steps = (1.8 * rad / (0.25 * radius * 2.0 / BINS as f64)).ceil() as i32 + 1;
            for i in -steps..=steps {
                for j in -steps..=steps {
                    let q = (centre + e * (reach * f64::from(i) / f64::from(steps)) + n * (reach * f64::from(j) / f64::from(steps))).normalized();
                    let bin = &mut c.bins[bin_of(q)];
                    if bin.last() != Some(&k) {
                        bin.push(k);
                    }
                }
            }
        }
        c
    }

    /// How calm the country is at `dir` (0..1): the relief there is damped by it.
    pub fn calm(&self, dir: V3) -> f64 {
        let c = self.spec.calm;
        let p = dir * (self.radius / (c.wavelength_m * self.scale)) + self.rift.salt;
        let n = vnoise(p) + 0.35 * vnoise(p * 2.7 + v3(7.0, 1.0, 3.0));
        // A basin was struck into the country and wiped its hills: calm inside and around.
        let struck = self.basins.iter().map(|b| smoothstep((1.9 * b.radius_m / self.radius).cos(), (1.25 * b.radius_m / self.radius).cos(), dir.dot(b.centre))).fold(0.0, f64::max);
        smoothstep(c.from - 0.12, c.from + 0.12, n).max(struck)
    }

    /// The rift's own coordinates: metres along from one end, metres across from the circle.
    fn frame(&self, d: V3) -> (f64, f64) {
        let r = &self.rift;
        let s = d.dot(r.along).atan2(d.dot(r.mid)) * self.radius + 0.5 * r.len;
        (s, d.dot(r.pole).clamp(-1.0, 1.0).asin() * self.radius)
    }

    fn meander(&self, s: f64) -> f64 {
        let k = self.scale;
        let m = self.spec.rift.meander_m * k;
        m * vnoise(v3(s / (11_000.0 * k), 0.37, 0.0) + self.rift.salt) + 0.25 * m * vnoise(v3(s / (3000.0 * k), 3.1, 0.0) + self.rift.salt)
    }

    /// Metres to the rift's axis, roughly; beyond the ends to the end.
    pub fn rift_distance(&self, d: V3) -> f64 {
        let (s, v) = self.frame(d);
        let at = s.clamp(0.0, self.rift.len);
        if s == at {
            (v - self.meander(s)).abs()
        } else {
            let (e, _) = self.point(at, 0.0);
            self.radius * d.dot(e).clamp(-1.0, 1.0).acos()
        }
    }

    /// Direction of the point `s` along the rift and `u` across its (meandering) axis, and the
    /// way along there.
    pub fn point(&self, s: f64, u: f64) -> (V3, V3) {
        let r = &self.rift;
        let t = (s - 0.5 * r.len) / self.radius;
        let on = r.mid * t.cos() + r.along * t.sin();
        let v = (self.meander(s) + u) / self.radius;
        let way = r.along * t.cos() - r.mid * t.sin();
        ((on * v.cos() + r.pole * v.sin()).normalized(), way)
    }

    pub fn rift_len_m(&self) -> f64 {
        self.rift.len
    }

    /// Half the rim-to-rim width and the depth at `s` along the rift.
    pub fn section(&self, s: f64) -> (f64, f64) {
        let k = self.scale;
        let r = &self.spec.rift;
        let salt = self.rift.salt;
        let end = smoothstep(0.0, 10_000.0 * k, s) * smoothstep(0.0, 10_000.0 * k, self.rift.len - s);
        let pick = |range: [f64; 2], wave: f64, o: f64| {
            let t = (0.5 + 0.9 * vnoise(v3(s / (wave * k), o, 0.0) + salt)).clamp(0.0, 1.0);
            k * (range[0] + (range[1] - range[0]) * t)
        };
        (0.5 * pick(r.width_m, 9000.0, 11.3) * (0.3 + 0.7 * end), pick(r.depth_m, 13_000.0, 23.7) * end)
    }

    fn across(&self, d: V3) -> Across {
        let salt = self.rift.salt;
        let key = [d.x.to_bits(), d.y.to_bits(), d.z.to_bits(), salt.x.to_bits() ^ self.radius.to_bits()];
        let (last, held) = LAST.get();
        if last == key {
            return held;
        }
        let k = self.scale;
        let (s, v) = self.frame(d);
        let p = d * (self.radius / k);
        // Ragged rims: spurs and bays.
        let ragged = 170.0 * vnoise(p * (1.0 / 800.0) + salt) + 70.0 * vnoise(p * (1.0 / 260.0) + salt) + 9.0 * vnoise(p * (1.0 / 90.0) + salt);
        let u = v - self.meander(s);
        let side = if u < 0.0 { 0.0 } else { 17.0 };
        let mut a = Across { s, u, ragged, side, edge: 1e-6, ..Default::default() };
        if s > 0.0 && s < self.rift.len {
            (a.half, a.depth) = self.section(s);
            // (The rim never stands further out than 1.2 half widths and the ragged part, and
            // nothing reaches beyond 2.2 of it.)
            if u.abs() < 2.2 * (1.2 * a.half + 280.0 * k) {
                // Whole stretches of rim stand further in or out.
                let step = stretch(s, 2300.0 * k, salt, side) - 0.5;
                a.edge = (a.half * (1.0 + 0.34 * step) + k * ragged).max(1.0);
                // How far in the floor begins; each side on its own.
                a.foot = 0.47 + 0.13 * vnoise(v3(s / (3500.0 * k), side, 5.0) + salt);
            }
        }
        LAST.set((key, a));
        a
    }

    /// The rift's part of the ground at `d` (m, mostly below 0).
    fn rift_cut(&self, d: V3) -> f64 {
        let rift = &self.rift;
        if d.dot(rift.pole).abs() > rift.reach_sin {
            return 0.0;
        }
        let k = self.scale;
        let (along, _) = self.frame(d);
        if along < -5000.0 * k || along > rift.len + 5000.0 * k {
            return 0.0;
        }
        let Across { s, u, ragged, half, depth, side, edge, foot } = self.across(d);
        let p = d * (self.radius / k);
        let salt = rift.salt;
        let mut cut: f64 = 0.0;
        let mut up = 0.0;
        if s > 0.0 && s < rift.len {
            let x = u.abs() / edge;
            if x < 1.0 {
                let q = (1.0 - x) / (1.0 - foot);
                // The fault blocks change along the rift.
                let own = 0.62 * (stretch(s, 1500.0 * k, salt, side + 1.0) - 0.5) + 0.1 * vnoise(p * (1.0 / 500.0) + salt);
                let shift = own * smoothstep(0.0, 0.34, q) * smoothstep(1.0, 0.66, q);
                cut = depth * blocks(q + shift, 3.0);
                let floor = smoothstep(0.92, 1.08, q);
                if floor > 0.0 {
                    // Slumped blocks, more of them under the walls.
                    let near = 0.35 + 0.65 * smoothstep(0.0, 1.0, x / foot);
                    let at = [s + k * 90.0 * vnoise(p * (1.0 / 300.0) + salt), u + k * 90.0 * vnoise(p * (1.0 / 300.0) + salt + v3(13.0, 0.0, 0.0))];
                    let rise = slab(at, 520.0 * k, salt) * near * k * 150.0 + 9.0 * k * vnoise(p * (1.0 / 150.0) + salt);
                    cut -= floor * rise * (depth / (600.0 * k)).min(1.0);
                    // A second, narrower crack in places.
                    let on = smoothstep(0.0, 0.2, vnoise(v3(s / (5500.0 * k), 41.0, 0.0) + salt));
                    if on > 0.0 {
                        let off = 0.28 * half * vnoise(v3(s / (2600.0 * k), 43.0, 0.0) + salt);
                        let w = k * (130.0 + 70.0 * vnoise(v3(s / (900.0 * k), 47.0, 0.0) + salt));
                        let q = 1.0 - (u - off + k * 40.0 * vnoise(p * (1.0 / 120.0) + salt)).abs() / w;
                        if q > 0.0 {
                            cut += floor * on * k * 150.0 * smoothstep(0.0, 0.7, q) * (depth / (600.0 * k)).min(1.0);
                        }
                    }
                }
            } else if x < 2.2 {
                // The flanks stand a little high: the crust was pulled apart.
                up = 0.09 * depth * smoothstep(2.2, 1.25, x) * smoothstep(1.0, 1.2, x);
            }
        }
        for (i, c) in rift.cracks.iter().enumerate() {
            let (dx, dy) = (s - c.at[0], u);
            let l = dx * c.way[0] + dy * c.way[1];
            if l <= 0.0 || l >= c.len {
                continue;
            }
            let t = l / c.len;
            let across = -dx * c.way[1] + dy * c.way[0] + k * 320.0 * vnoise(v3(l / (1700.0 * k), i as f64 * 7.3, 2.0) + salt) * smoothstep(0.0, 0.2, t);
            let half = c.half * (1.0 - 0.7 * t) + k * 0.5 * ragged;
            let q = 1.0 - across.abs() / half.max(1.0);
            if q > 0.0 {
                // (From nothing at the root, which lies on the rift's floor: the crack has a start.)
                let deep = c.depth * (1.0 - t * t) * smoothstep(0.0, 900.0 * k, l);
                cut = cut.max(deep * blocks(q / 0.75, 2.0));
            }
        }
        up - cut
    }

    /// An impact basin's part of the ground `rho` radii from its centre at angle `th`.
    fn basin_shape(&self, b: &Basin, d: V3, rho: f64, th: f64) -> f64 {
        let k = self.scale;
        let p = d * (self.radius / k);
        let rho = rho * (1.0 + 0.07 * vnoise(v3(th.cos() * 2.2, th.sin() * 2.2, 0.0) + b.salt)) + 0.025 * vnoise(p * (1.0 / 500.0) + b.salt);
        if rho >= 1.9 {
            return 0.0;
        }
        let broken = smoothstep(0.55, 0.92, (th - b.broken).cos());
        let rim = b.rim_m * (1.0 - broken);
        // The crest: the outer flank and the wall's top meet in an edge a few dozen metres wide.
        // The wall falls steepest right below it and flattens downwards, its two terraces too
        // shallow to rise into the line of sight: from the crest the floor and the peak lie open.
        let drop = b.depth_m + rim;
        let wall_m = 0.45 * b.radius_m;
        let beyond = (rho - 1.0) * b.radius_m;
        let lumps = 1.0 + 0.5 * vnoise(p * (1.0 / 330.0) + b.salt) * smoothstep(1.0, 1.25, rho);
        // Thrown-out rock, thinning outwards.
        let outer = if rho >= 1.0 { rim * ((1.9 - rho) / 0.9).powf(3.0) * lumps } else { rim - 3.0 * rim / (0.9 * b.radius_m) * beyond };
        let x = (1.0 - rho) / 0.45;
        let inner = if x <= 0.0 {
            rim + 1.8 * drop / wall_m * beyond
        } else {
            let x = x.min(1.0);
            let shift = 1.3 * vnoise(v3(th.cos() * 3.5, th.sin() * 3.5, 1.0) + b.salt);
            let terraces = 0.06 * (std::f64::consts::TAU * 2.0 * x + shift).sin() * smoothstep(0.08, 0.3, x) * smoothstep(1.0, 0.75, x);
            rim - drop * (1.0 - (1.0 - x).powf(1.8) + terraces)
        };
        // (The lower of the two, rounded over a few metres.)
        const ROUND_M: f64 = 10.0;
        let near = ((ROUND_M - (outer - inner).abs()) / ROUND_M).max(0.0);
        let mut h = outer.min(inner) - near * near * ROUND_M * 0.25 * smoothstep(0.0, 40.0, rim);
        if broken > 0.0 && rho < 1.3 {
            // The broken side collapsed into one long slope with debris on it.
            let slope = -b.depth_m * (1.0 - smoothstep(0.5, 1.2, rho)) + k * 45.0 * vnoise(p * (1.0 / 260.0) + b.salt) * smoothstep(1.2, 0.8, rho) * smoothstep(0.5, 0.7, rho);
            h += (slope - h) * broken * smoothstep(1.3, 1.2, rho);
        }
        if rho < 0.55 {
            h += k * 12.0 * vnoise(p * (1.0 / 300.0) + b.salt) * smoothstep(0.55, 0.4, rho);
        }
        if rho < 0.28 {
            // The central peak, a small massif of its own.
            let knobs = 0.75 + 0.6 * vnoise(p * (1.0 / 230.0) + b.salt);
            h += 0.62 * b.depth_m * smoothstep(0.28, 0.0, rho).powf(1.3) * knobs;
        }
        h
    }

    fn crater_shape(c: &Crater, rho: f64) -> f64 {
        if rho < 1.0 {
            // Young: a bowl to a sharp crest. Old: filled to a shallow dish.
            let bowl = rho * rho;
            let dish = smoothstep(0.35, 1.0, rho);
            let t = bowl + (dish - bowl) * c.worn;
            -c.depth_m + (c.depth_m + c.rim_m * (1.0 - 0.5 * c.worn)) * t
        } else {
            let t = smoothstep(1.8, 1.0, rho);
            c.rim_m * (1.0 - 0.5 * c.worn) * t * t
        }
    }

    /// What the large forms add to the ground at `dir` (m).
    pub fn height(&self, dir: V3) -> f64 {
        let mut h = self.rift_cut(dir);
        for b in &self.basins {
            let c = dir.dot(b.centre);
            if c <= b.cos_reach {
                continue;
            }
            let (e, n) = tangent_frame(b.centre);
            let (x, y) = (dir.dot(e), dir.dot(n));
            let rho = self.radius * c.clamp(-1.0, 1.0).acos() / b.radius_m;
            h += self.basin_shape(b, dir, rho, y.atan2(x));
        }
        for &k in &self.bins[bin_of(dir)] {
            let c = &self.craters[k as usize];
            let chord = (dir - c.centre).length() * self.radius / c.radius_m;
            if chord < 1.8 {
                h += Self::crater_shape(c, chord);
            }
        }
        h
    }

    pub fn spec(&self) -> &CinderSpec {
        &self.spec
    }

    /// Lengths are the data's times this.
    pub fn scale(&self) -> f64 {
        self.scale
    }

    /// The winds go round this pole, one way over the whole planet.
    pub fn wind_pole(&self) -> V3 {
        Dice(self.rift.salt.x.to_bits() ^ 0x77696e64).dir()
    }

    /// `h` with what the bake laid: valleys cut, pans filled.
    pub fn finish(&self, dir: V3, h: f64) -> f64 {
        self.laid.finish(dir, h, self.radius, &self.spec.valleys)
    }

    /// How much the ground is a pan's salt (0..1).
    pub fn salt(&self, dir: V3, h: f64) -> f64 {
        self.laid.salt(dir, h, self.radius)
    }

    pub fn zones(&self, dir: V3) -> Zones {
        let mut z = Zones::default();
        let k = self.scale;
        let rift = &self.rift;
        let p = dir * (self.radius / k);
        let salt = rift.salt;
        if dir.dot(rift.pole).abs() <= rift.reach_sin {
            let Across { s, u, depth, side, edge, foot, .. } = self.across(dir);
            if s > 0.0 && s < rift.len {
                z.by_rift = smoothstep(0.0, 5000.0 * k, s) * smoothstep(0.0, 5000.0 * k, rift.len - s);
                z.axis_m = u.abs();
                let x = u.abs() / edge;
                if x < 1.2 {
                    // (Nothing to see where the rift has faded out.)
                    let deep = smoothstep(40.0 * k, 160.0 * k, depth);
                    z.floor = smoothstep(foot + 0.1, foot - 0.03, x) * deep;
                    z.wall = smoothstep(1.06, 0.98, x) * (1.0 - z.floor) * deep;
                    z.rubble = smoothstep(foot - 0.28, foot - 0.05, x) * smoothstep(foot + 0.14, foot + 0.02, x) * deep;
                    if z.wall > 0.0 {
                        let n = vnoise(v3(s / (2400.0 * k), side, 63.0) + salt) + 0.3 * vnoise(p * (1.0 / 700.0) + salt);
                        let from = 0.4 * (0.5 - self.spec.look.bed_share) - 0.07;
                        z.bed_show = smoothstep(from, from + 0.14, n) * z.wall.min(1.0);
                        z.bed_offset_m = k * (130.0 * (stretch(s, 1500.0 * k, salt, side + 1.0) - 0.5) + 45.0 * vnoise(p * (1.0 / 900.0) + salt));
                    }
                }
            }
        }
        for b in &self.basins {
            let c = dir.dot(b.centre);
            if c <= b.cos_reach {
                continue;
            }
            let rho = self.radius * c.clamp(-1.0, 1.0).acos() / b.radius_m + 0.04 * vnoise(p * (1.0 / 500.0) + b.salt);
            z.floor = z.floor.max(smoothstep(0.66, 0.5, rho));
            z.wall = z.wall.max(smoothstep(0.52, 0.62, rho) * smoothstep(1.05, 0.95, rho));
            z.rubble = z.rubble.max(smoothstep(0.42, 0.53, rho) * smoothstep(0.66, 0.56, rho));
        }
        for &n in &self.bins[bin_of(dir)] {
            let c = &self.craters[n as usize];
            let rho = (dir - c.centre).length() * self.radius / c.radius_m;
            if c.worn < 0.4 && rho < 1.8 {
                z.rubble = z.rubble.max((1.0 - c.worn / 0.4) * smoothstep(1.8, 1.1, rho) * smoothstep(0.6, 0.95, rho));
            }
        }
        // A dry valley's bed is as dark as a floor.
        z.floor = z.floor.max(0.8 * self.laid.bed(dir, self.radius, &self.spec.valleys));
        z
    }

    /// The ground's and the bare rock's colour at `dir`, `h` above the base radius.
    pub fn paint(&self, dir: V3, h: f64, z: &Zones) -> Paint {
        let l = &self.spec.look;
        let p = dir * (self.radius / self.scale);
        let salt = self.rift.salt;
        let mix = |a: [f32; 3], b: [f32; 3], t: f64| std::array::from_fn(|c| a[c] + (b[c] - a[c]) * t as f32);
        let patch = vnoise(p * (1.0 / 1100.0) + salt) as f32;
        let tone = 1.0 + 0.16 * patch;
        // (Not asked where nothing of the plain shows.)
        let plain: [f32; 3] = if z.floor < 1.0 && z.wall < 1.0 {
            let wide = vnoise(p * (1.0 / l.plain_wavelength_m) + salt) + 0.35 * vnoise(p * (2.9 / l.plain_wavelength_m) + salt);
            // Calm, and lightest round the rift, which it sets off. (The halo's edge is ragged:
            // a band beside the rift would read as a stripe.)
            let k = self.scale;
            let near = z.by_rift * smoothstep(12_000.0 * k, 3500.0 * k, z.axis_m - k * 3500.0 * wide);
            mix(mix(l.plain[0], l.plain[1], smoothstep(-0.12, 0.2, wide)), l.plain_near, near).map(|c| c * (1.0 + 0.06 * patch) / tone)
        } else {
            l.floor
        };
        let floor: [f32; 3] = if z.floor > 0.0 { mix(l.floor, l.dust, smoothstep(0.35, 0.6, vnoise(p * (1.0 / 180.0) + salt) + 0.4 * vnoise(p * (1.0 / 70.0) + salt))) } else { l.floor };
        // Ledges inside a wall carry dust near the rock's own colour: the plain's rust on a narrow
        // tread drew every vertex of its edge.
        let ledge = mix(l.rock, l.floor, 0.6);
        let ground: [f32; 3] = mix(mix(plain, ledge, z.wall), floor, z.floor).map(|c| c * tone);
        let salt_crust = self.salt(dir, h);
        let pan = l.pan.map(|c| c * (1.0 + 0.4 * (tone - 1.0)));
        let ground: [f32; 3] = mix(ground, pan, salt_crust);
        Paint { ground, rock: l.rock.map(|c| c * (1.0 + 0.5 * (tone - 1.0))) }
    }

    pub fn look(&self) -> &LookSpec {
        &self.spec.look
    }

    /// The deepest and highest the forms reach (m), for the planet's height range.
    pub fn range(&self) -> (f64, f64) {
        let k = self.scale;
        let deep = (k * (self.spec.rift.depth_m[1] + 250.0)).max(self.basins.iter().map(|b| b.depth_m).fold(0.0, f64::max) + k * 80.0);
        let high = self.basins.iter().map(|b| b.rim_m * 1.5).fold(k * 90.0, f64::max);
        (-deep, high)
    }

    /// A straight run of `len` metres through the rift's widest, deepest stretch: its two ends.
    pub fn run(&self, len: f64) -> (V3, V3) {
        let s = self.showpiece();
        (self.point(s - 0.5 * len, 0.0).0, self.point(s + 0.5 * len, 0.0).0)
    }

    /// From the largest pan across the nearest dune sea and a way beyond: the two ends. `None`
    /// before the bake, or on a planet with no pan or no sea.
    pub fn pan_run(&self) -> Option<(V3, V3)> {
        let pan = self.laid.pans.iter().max_by(|a, b| a.area_km2.total_cmp(&b.area_km2))?;
        let sea = self.laid.seas.iter().max_by(|a, b| pan.centre.dot(a.sea.centre).total_cmp(&pan.centre.dot(b.sea.centre)))?;
        let to = sea.sea.centre;
        let way = (to - pan.centre * pan.centre.dot(to)).normalized();
        let len = self.radius * pan.centre.dot(to).clamp(-1.0, 1.0).acos() + sea.radius_m;
        Some((pan.centre, crate::look::walk(pan.centre, way * len, 1.0, self.radius)))
    }

    /// The `s` of the rift's deepest and widest stretch, away from the ends.
    fn showpiece(&self) -> f64 {
        let n = 200;
        (0..n)
            .map(|i| self.rift.len * (0.2 + 0.6 * f64::from(i) / f64::from(n)))
            .max_by(|&a, &b| {
                let score = |s: f64| {
                    let (w, d) = self.section(s);
                    d + 0.15 * w
                };
                score(a).total_cmp(&score(b))
            })
            .unwrap_or(0.5 * self.rift.len)
    }

    /// How far ahead of `d` the ground breaks away, looking along `facing` (m); `None` within
    /// `reach_m`. A break falls steeper than about 30 degrees and goes on falling.
    pub fn break_ahead(&self, ground: impl Fn(V3) -> f64, d: V3, facing: V3, reach_m: f64) -> Option<f64> {
        let at = |m: f64| ground(crate::look::walk(d, facing, m, self.radius));
        (0..(reach_m / 10.0) as u32).map(|i| 10.0 * f64::from(i)).find(|&m| {
            let h = at(m);
            h - at(m + 10.0) > 6.0 && h - at(m + 60.0) > 25.0
        })
    }

    /// How much of the rift's opposite wall an eye `eye_m` over `d` sees, looking along
    /// `facing` or a little aside: the height of the wall in view (degrees).
    pub fn far_wall_deg(&self, ground: impl Fn(V3) -> f64, d: V3, facing: V3, eye_m: f64) -> f64 {
        let r = self.radius;
        let eye = r + ground(d) + eye_m;
        let right = facing.cross(d);
        [0.0f64, -0.26, 0.26].iter().map(|&turn| {
            let way = facing * turn.cos() + right * turn.sin();
            let line: Vec<(f64, V3)> = (1..500).map(|i| 12.0 * f64::from(i)).map(|m| (m / r, crate::look::walk(d, way, m, r))).collect();
            // (The wall beyond the rift's middle.)
            let middle = line.iter().enumerate().min_by(|a, b| self.rift_distance(a.1 .1).total_cmp(&self.rift_distance(b.1 .1))).map_or(0, |x| x.0);
            let (mut top, mut seen) = (-std::f64::consts::FRAC_PI_2, 0.0);
            for (i, &(a, p)) in line.iter().enumerate() {
                let h = r + ground(p);
                let up = ((h * a.cos() - eye) / (h * a.sin())).atan();
                if up > top {
                    let (s, _) = self.frame(p);
                    if i > middle && self.rift_distance(p) < self.section(s.clamp(0.0, self.rift.len)).0 {
                        seen += up - top;
                    }
                    top = up;
                }
            }
            seen.to_degrees()
        })
        .fold(0.0, f64::max)
    }

    /// Where `--planet=cinder` begins and the way to look there: on the rift's raised flank, as
    /// near the brink as is safe, nose across it. At least 250 m of gentle ground every way, the
    /// opposite wall in view from the pilot's seat (else from 50 m up), room to fly, clear of the
    /// split ends. `ground` is the finished ground.
    pub fn start(&self, ground: impl Fn(V3) -> f64) -> Option<(V3, V3)> {
        let k = self.scale;
        let show = self.showpiece();
        // (The ends split into fingers from 7 km in.)
        let (from, to) = (10_000.0 * k, self.rift.len - 10_000.0 * k);
        const STEP_M: f64 = 250.0;
        /// The ground the ship keeps between itself and any break (m).
        const SAFE_M: f64 = 250.0;
        /// The pilot's eye over level ground with the ship parked (m).
        const SEAT_M: f64 = 5.5;
        let mut alongs: Vec<f64> = (0..).map(|i| from + STEP_M * f64::from(i)).take_while(|&s| s <= to).collect();
        // (By the deepest and widest stretch first.)
        alongs.sort_by(|a, b| (a - show).abs().total_cmp(&(b - show).abs()));
        // Every place on both rims: a point well outside, the way in and how far the brink is.
        let brinks: Vec<std::cell::OnceCell<Option<(V3, V3, f64)>>> = (0..2 * alongs.len()).map(|_| Default::default()).collect();
        let brink = |i: usize| {
            *brinks[i].get_or_init(|| {
                let (s, side) = (alongs[i / 2], [-1.0, 1.0][i % 2]);
                let out = self.point(s, side * (self.section(s).0 + 1200.0 * k)).0;
                let axis = self.point(s, 0.0).0;
                let way = (axis - out * out.dot(axis)).normalized();
                self.break_ahead(&ground, out, way, 2400.0 * k).map(|m| (out, way, m))
            })
        };
        // Level under the ship and the cargo, gentle ground out to the safe distance, and
        // nothing rising more than 20 degrees beyond it, as at the landing places.
        let fits = |d: V3| {
            if self.laid.sand(d, self.radius, self.spec.dunes.size, 0, [0.0; 2]).cover > 0.0 {
                return false;
            }
            let (e, n) = tangent_frame(d);
            let h = ground(d);
            let steep = 20f64.to_radians().tan();
            let way = |i: u32| {
                let (sin, cos) = (f64::from(i) * std::f64::consts::TAU / 16.0).sin_cos();
                e * cos + n * sin
            };
            let at = |i: u32, m: f64| ground(crate::look::walk(d, way(i), m, self.radius));
            // (The ship is parked level: ground that slopes under it leaves feet in the air.)
            (0..16).all(|i| [(5.0, 0.15), (10.0, 0.25), (15.0, 0.4), (30.0, 1.5)].iter().all(|&(m, off)| (at(i, m) - h).abs() < off))
                && (0..16).all(|i| [350.0, 500.0].iter().all(|&m| at(i, m) - h < SAFE_M * steep))
                && (0..16).all(|i| {
                    let mut last = h;
                    (1..=(SAFE_M / 10.0) as u32).all(|j| {
                        let next = at(i, 10.0 * f64::from(j));
                        let gentle = (next - last).abs() < 10.0 * steep;
                        last = next;
                        gentle
                    })
                })
        };
        for eye_m in [SEAT_M, 50.0] {
            for back in (0..9).map(|i| SAFE_M + 25.0 * f64::from(i)) {
                for i in 0..2 * alongs.len() {
                    let Some((out, way, at)) = brink(i) else { continue };
                    let d = crate::look::walk(out, way, at - back, self.radius);
                    let axis = self.point(alongs[i / 2], 0.0).0;
                    let facing = (axis - d * d.dot(axis)).normalized();
                    if fits(d) && self.break_ahead(&ground, d, facing, back + 100.0).is_some_and(|m| m >= SAFE_M) && self.far_wall_deg(&ground, d, facing, eye_m) > 1.0 {
                        return Some((d, facing));
                    }
                }
            }
        }
        None
    }

    /// Viewpoints: `cinder_start`, `rift_high`, `rift_rim`, `rift_floor`, `rift_fly`, `impact_rim`,
    /// `impact_peak`, `rift_plain` (calm ground looking at the rift) and `rift_start` (where a
    /// flight along it begins).
    pub fn spot(&self, kind: &str, ground: impl Fn(V3) -> f64) -> Option<Spot> {
        let k = self.scale;
        let s = self.showpiece();
        let (half, _) = self.section(s);
        let towards = |from: V3, to: V3| (to - from * to.dot(from)).normalized();
        Some(match kind {
            "rift_high" | "rift_floor" | "rift_fly" | "rift_start" => {
                let at = if kind == "rift_start" { 0.12 * self.rift.len } else { s };
                // On the floor: the most level place beside the axis.
                let u = if kind == "rift_floor" {
                    let rough = |u: f64| {
                        let h = |ds: f64, du: f64| self.height(self.point(at + ds, u + du).0);
                        let h0 = h(0.0, 0.0);
                        [(40.0, 0.0), (-40.0, 0.0), (0.0, 40.0), (0.0, -40.0), (120.0, 0.0), (250.0, 0.0)].iter().map(|&(a, b)| (h(a, b) - h0).abs()).sum::<f64>()
                    };
                    (-8..=8).map(|i| f64::from(i) * 0.04 * half).min_by(|&a, &b| rough(a).total_cmp(&rough(b))).unwrap_or(0.0)
                } else {
                    0.0
                };
                let (dir, way) = self.point(at, u);
                let (next, _) = self.point(at + k * 2500.0, 0.0);
                Spot { dir, facing: if kind == "rift_start" { way } else { towards(dir, next) } }
            }
            "cinder_start" => {
                let (dir, facing) = self.start(&ground)?;
                Spot { dir, facing }
            }
            "rift_rim" => {
                // The brink that looks furthest down: nothing in front of it stands as high.
                let brink = |at: f64, side: f64| {
                    let (half, _) = self.section(at);
                    let edge = (0..200).map(|i| half * 1.6 - f64::from(i) * half * 0.006).find(|&u| self.height(self.point(at, side * (u - k * 25.0)).0) < self.height(self.point(at, side * u).0) - k * 12.0).unwrap_or(half);
                    let h = |u: f64| ground(self.point(at, side * u).0);
                    let ahead = [40.0, 90.0, 160.0, 260.0, 420.0].iter().map(|&m| h(edge - k * m) + 0.12 * m).fold(f64::MIN, f64::max);
                    (h(edge) - ahead, at, side, edge)
                };
                let best = (-12..=12).flat_map(|i| [-1.0, 1.0].map(|side| brink(s + k * 450.0 * f64::from(i), side))).max_by(|a, b| a.0.total_cmp(&b.0))?;
                let (_, at, side, edge) = best;
                let (dir, _) = self.point(at, side * edge);
                let (over, _) = self.point(at + k * 1500.0, -side * 0.4 * self.section(at).0);
                Spot { dir, facing: towards(dir, over) }
            }
            "impact_rim" | "impact_peak" => {
                let b = self.basins.first()?;
                let (e, n) = tangent_frame(b.centre);
                let out = |rho: f64, th: f64| {
                    let a = rho * b.radius_m / self.radius;
                    (b.centre * a.cos() + (e * th.cos() + n * th.sin()) * a.sin()).normalized()
                };
                if kind == "impact_rim" {
                    // The highest place on the whole side of the rim, looking at the broken one.
                    let dir = (-24..=24)
                        .flat_map(|i| (0..16).map(move |j| (0.9 + 0.012 * f64::from(j), b.broken + std::f64::consts::PI + 0.07 * f64::from(i))))
                        .map(|(rho, th)| out(rho, th))
                        .max_by(|&x, &y| ground(x).total_cmp(&ground(y)))?;
                    Spot { dir, facing: towards(dir, b.centre) }
                } else {
                    // The peak's summit, looking at the broken side.
                    let dir = (0..24).flat_map(|i| (0..10).map(move |j| (0.025 * f64::from(j), f64::from(i) * 0.262))).map(|(rho, th)| out(rho, th)).max_by(|&x, &y| ground(x).total_cmp(&ground(y)))?;
                    Spot { dir, facing: towards(dir, out(1.0, b.broken)) }
                }
            }
            "pan" => {
                // Near the shore of the largest pan, looking across it.
                let p = self.laid.pans.iter().max_by(|a, b| a.area_km2.total_cmp(&b.area_km2))?;
                let (e, _) = tangent_frame(p.centre);
                let dir = (0..80).map(|i| crate::look::walk(p.centre, e * (f64::from(i) * 25.0), 1.0, self.radius)).take_while(|&d| ground(d) < p.level_m + 0.6).last().unwrap_or(p.centre);
                Spot { dir, facing: towards(dir, p.centre) }
            }
            "dunes" => {
                // On the flank of the first sea, looking across the wind.
                let s = self.laid.seas.first()?;
                let side = s.sea.centre.cross(s.sea.wind).normalized();
                let dir = crate::look::walk(s.sea.centre, side * (-0.5 * s.radius_m), 1.0, self.radius);
                Spot { dir, facing: towards(dir, s.sea.centre) }
            }
            "impact_horizon" => {
                // Calm ground just outside a basin, from where its rim stands highest over
                // everything between.
                let out = |b: &Basin, rho: f64, th: f64| {
                    let (e, n) = tangent_frame(b.centre);
                    let a = rho * b.radius_m / self.radius;
                    (b.centre * a.cos() + (e * th.cos() + n * th.sin()) * a.sin()).normalized()
                };
                let mut best: Option<(f64, V3, V3)> = None;
                for b in &self.basins {
                    for i in 0..48 {
                        let th = f64::from(i) * std::f64::consts::TAU / 48.0;
                        for rho in [1.5, 1.65, 1.8] {
                            let at = out(b, rho, th);
                            if self.calm(at) < 0.8 {
                                continue;
                            }
                            let eye = ground(at) + 12.0;
                            // The slope up to a point `r` out from the basin's centre.
                            let up = |r: f64| {
                                let d = (rho - r) * b.radius_m;
                                (ground(out(b, r, th)) - eye - d * d / (2.0 * self.radius)) / d
                            };
                            let rim = [0.96, 1.0, 1.04].map(up).into_iter().fold(f64::MIN, f64::max);
                            let before = (1..10).map(|j| up(rho - (rho - 1.1) * f64::from(j) / 10.0)).fold(f64::MIN, f64::max);
                            let score = rim - before.max(0.0);
                            if best.is_none_or(|x| score > x.0) {
                                best = Some((score, at, b.centre));
                            }
                        }
                    }
                }
                let (_, dir, to) = best?;
                Spot { dir, facing: towards(dir, to) }
            }
            "rift_plain" => {
                // The calmest ground a few radii out from the largest basin, looking at it.
                let b = self.basins.first()?;
                let (e, n) = tangent_frame(b.centre);
                let dir = (0..96)
                    .map(|i| {
                        let t = f64::from(i % 32) / 32.0 * std::f64::consts::TAU;
                        let a = (2.0 + 0.35 * f64::from(i / 32)) * b.radius_m / self.radius;
                        (b.centre * a.cos() + (e * t.cos() + n * t.sin()) * a.sin()).normalized()
                    })
                    .max_by(|&x, &y| {
                        let score = |d: V3| self.calm(d) - 0.02 * self.height(d).abs();
                        score(x).total_cmp(&score(y))
                    })?;
                Spot { dir, facing: towards(dir, b.centre) }
            }
            _ => return None,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn cinder(seed: u64) -> Cinder {
        let v: serde_json::Value = serde_json::from_str(include_str!("../../../content/planet/cinder.json")).unwrap();
        Cinder::new(&serde_json::from_value(v["pieces"]["cinder"].clone()).unwrap(), seed, 30_000.0)
    }

    /// Steep faces are meant; a jump in the ground is a wall the mesh and the collision tear at.
    #[test]
    fn the_forms_have_no_jumps() {
        let mut worst: (f64, String) = (0.0, String::new());
        for seed in [4242, 7] {
            let c = cinder(seed);
            let mut walk = |name: String, at: &dyn Fn(f64) -> V3, from: f64, to: f64| {
                let mut last = c.height(at(from));
                let mut m = from;
                while m < to {
                    m += 0.5;
                    let h = c.height(at(m));
                    if (h - last).abs() > 1.0 {
                        // A cliff spreads over the half metre; a jump stays whole in a centimetre.
                        let jump = (0..50).map(|i| (c.height(at(m - 0.5 + 0.01 * f64::from(i + 1))) - c.height(at(m - 0.5 + 0.01 * f64::from(i)))).abs()).fold(0.0, f64::max);
                        if jump > worst.0 {
                            worst = (jump, format!("{name} at {m:.1} m, seed {seed}"));
                        }
                    }
                    last = h;
                }
            };
            for i in 0..24 {
                let s = c.rift_len_m() * (f64::from(i) - 0.5) / 22.0;
                walk(format!("across the rift at {s:.0}"), &|u| c.point(s, u).0, -5000.0, 5000.0);
            }
            for u in [-600.0, 0.0, 250.0, 900.0] {
                walk(format!("along the rift {u} m off"), &|s| c.point(s, u).0, -3000.0, c.rift_len_m() + 3000.0);
            }
            for b in &c.basins {
                let (e, n) = tangent_frame(b.centre);
                for i in 0..12 {
                    let (sin, cos) = (f64::from(i) * 0.53).sin_cos();
                    walk("from a basin's middle".into(), &|m| (b.centre + (e * cos + n * sin) * (m / 30_000.0)).normalized(), 0.0, 2.4 * b.radius_m);
                }
            }
            for i in 0..300 {
                let k = c.craters[i * 7 % c.craters.len()];
                let (e, _) = tangent_frame(k.centre);
                walk("over a crater".into(), &|m| (k.centre + e * (m / 30_000.0)).normalized(), -2.0 * k.radius_m, 2.0 * k.radius_m);
            }
        }
        assert!(worst.0 < 0.5, "a step of {:.2} m within 1 cm: {}", worst.0, worst.1);

        // Far from the rift it cuts nothing.
        let c = cinder(4242);
        for i in 0..2000 {
            let d = Dice(i).dir();
            if c.rift_distance(d) > 15_000.0 {
                assert_eq!(c.rift_cut(d), 0.0, "cut {:.0} m from the rift", c.rift_distance(d));
            }
        }
    }
}
