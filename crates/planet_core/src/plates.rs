//! Spike 15, piece 2: seeded plates on the sphere. Each drifts about its own axis; where two
//! close, a chain rises along their border, where they part, a rift opens, where they slide,
//! nothing happens. One pass in the coarse bake, no simulation over time. The result is a pair of
//! masks on a vertex-centred cube grid (edge samples lie on the cube edges, so faces agree).
use crate::math::*;
use crate::recipe::PlateSpec;
use crate::planet::par_rows;
use fastnoise_lite::{FastNoiseLite, FractalType, NoiseType};

/// Stored mask value of 1.
const FULL: f64 = 60_000.0;

struct Plate {
    centre: V3,
    /// Drift: the surface velocity at `p` is `spin x p`.
    spin: V3,
}

pub struct PlateModel {
    plates: Vec<Plate>,
    spec: PlateSpec,
    radius: f64,
    warp: FastNoiseLite,
    warp_fine: FastNoiseLite,
    crest: FastNoiseLite,
    pass: FastNoiseLite,
}

/// What the plates do at a point.
#[derive(Clone, Copy, Debug, Default)]
pub struct PlateSample {
    /// Mountain chain 0..1: the profile across the border times its strength along it.
    pub chain: f64,
    /// Rift 0..1.
    pub rift: f64,
    /// The plate the point lies on.
    pub plate: usize,
}

fn hash01(seed: i32, i: u64) -> f64 {
    let mut x = (seed as u64).wrapping_mul(0x9E37_79B9_7F4A_7C15) ^ i.wrapping_add(1).wrapping_mul(0xBF58_476D_1CE4_E5B9);
    for _ in 0..3 {
        x ^= x >> 30;
        x = x.wrapping_mul(0x94D0_49BB_1331_11EB);
        x ^= x >> 27;
    }
    (x >> 11) as f64 / (1u64 << 53) as f64
}

fn smooth(a: f64, b: f64, x: f64) -> f64 {
    let t = ((x - a) / (b - a)).clamp(0.0, 1.0);
    t * t * (3.0 - 2.0 * t)
}

/// A bell across a border: 1 on it, 0 from `half` metres away.
fn profile(d: f64, half: f64) -> f64 {
    let x = (d / half).min(1.0);
    (1.0 - x * x) * (1.0 - x * x)
}

impl PlateModel {
    /// `metres` scales the spec's lengths (the relief's factor at this radius).
    pub fn new(spec: &PlateSpec, seed: i32, radius: f64, metres: f64) -> PlateModel {
        let seed = seed.wrapping_add(spec.seed_offset);
        let golden = std::f64::consts::PI * (3.0 - 5f64.sqrt());
        let count = spec.count.max(2);
        // Centres on a jittered Fibonacci lattice: even enough that no plate is a sliver.
        let plates = (0..count)
            .map(|i| {
                let k = i as u64 * 8;
                let y = 1.0 - 2.0 * (i as f64 + 0.5) / count as f64;
                let r = (1.0 - y * y).max(0.0).sqrt();
                let th = golden * i as f64 + hash01(seed, k) * 1.2;
                let jitter = v3(hash01(seed, k + 1) - 0.5, hash01(seed, k + 2) - 0.5, hash01(seed, k + 3) - 0.5);
                let centre = (v3(r * th.cos(), y, r * th.sin()) + jitter * 0.7).normalized();
                let z = hash01(seed, k + 4) * 2.0 - 1.0;
                let phi = hash01(seed, k + 5) * std::f64::consts::TAU;
                let q = (1.0 - z * z).sqrt();
                let spin = v3(q * phi.cos(), z, q * phi.sin()) * (0.4 + 0.6 * hash01(seed, k + 6));
                Plate { centre, spin }
            })
            .collect();
        // Noise on the unit sphere, so one layout at every radius.
        let noise = |offset: i32, frequency: f32, octaves: i32| {
            let mut n = FastNoiseLite::with_seed(seed.wrapping_add(offset));
            n.set_noise_type(Some(NoiseType::OpenSimplex2S));
            n.set_frequency(Some(frequency));
            n.set_fractal_type(Some(FractalType::FBm));
            n.set_fractal_octaves(Some(octaves));
            n
        };
        let mut spec = spec.clone();
        spec.chain_half_width_m *= metres;
        spec.rift_half_width_m *= metres;
        let arc = |m: f64| (radius / (m * metres).max(1.0)) as f32;
        PlateModel {
            warp: noise(1, 1.3, 3),
            warp_fine: noise(2, 4.5, 2),
            crest: noise(3, arc(spec.crest_wavelength_m), 2),
            pass: noise(4, arc(spec.pass_wavelength_m), 1),
            plates,
            spec,
            radius,
        }
    }

    fn warped(&self, d: V3) -> V3 {
        let at = |n: &FastNoiseLite, o: f64| n.get_noise_3d((d.x + o) as f32, d.y as f32, d.z as f32) as f64;
        let w = v3(at(&self.warp, 0.0), at(&self.warp, 11.3), at(&self.warp, 23.9)) * self.spec.warp;
        let f = v3(at(&self.warp_fine, 0.0), at(&self.warp_fine, 11.3), at(&self.warp_fine, 23.9)) * self.spec.warp_fine;
        (d + w + f).normalized()
    }

    pub fn sample(&self, dir: V3) -> PlateSample {
        let q = self.warped(dir);
        let mut ang = [0.0f64; 32];
        let ang = &mut ang[..self.plates.len().min(32)];
        let mut near = (f64::MAX, 0);
        for (i, a) in ang.iter_mut().enumerate() {
            *a = q.dot(self.plates[i].centre).clamp(-1.0, 1.0).acos();
            if *a < near.0 {
                near = (*a, i);
            }
        }
        // Every pair of plates, each faded out where a third one is much nearer than both:
        // continuous across all borders, also where three plates meet.
        let fade = self.spec.chain_half_width_m.max(self.spec.rift_half_width_m) / self.radius * 1.5;
        let (mut chain, mut rift) = (0.0f64, 0.0f64);
        for i in 0..ang.len() {
            for j in i + 1..ang.len() {
                let outside = ang[i].min(ang[j]) - near.0;
                // Distance to the pair's border (half the difference of the arcs to the centres).
                let dist = (ang[i] - ang[j]).abs() * 0.5 * self.radius;
                if outside >= fade || dist >= self.spec.chain_half_width_m.max(self.spec.rift_half_width_m) {
                    continue;
                }
                let g = 1.0 - smooth(0.0, fade, outside);
                let (a, b) = (&self.plates[i], &self.plates[j]);
                let towards = b.centre - a.centre;
                let towards = (towards - q * towards.dot(q)).normalized();
                let closing = (a.spin.cross(q) - b.spin.cross(q)).dot(towards);
                if closing > 0.0 {
                    let c = g * smooth(0.1, 0.8, closing) * profile(dist, self.spec.chain_half_width_m);
                    chain = chain.max(c);
                } else {
                    let r = g * smooth(0.15, 0.9, -closing) * profile(dist, self.spec.rift_half_width_m);
                    rift = rift.max(r);
                }
            }
        }
        if chain > 0.0 {
            let at = |n: &FastNoiseLite| n.get_noise_3d(dir.x as f32, dir.y as f32, dir.z as f32) as f64;
            // The crest rises and falls; in a narrow band of the pass noise it drops to a saddle.
            let crest = 1.0 - self.spec.crest_variation * smooth(0.5, -0.5, at(&self.crest));
            let gap = 1.0 - smooth(0.04, 0.18, at(&self.pass).abs());
            chain *= crest * (1.0 - self.spec.pass_depth * gap);
        }
        PlateSample { chain, rift, plate: near.1 }
    }
}

/// The masks on the grid: `(n + 1)²` vertices per face, `(face * w + j) * w + i`.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct PlateGrid {
    pub n: usize,
    pub chain: Vec<u16>,
    pub rift: Vec<u16>,
}

impl PlateGrid {
    pub fn is_empty(&self) -> bool {
        self.chain.is_empty()
    }

    pub fn bytes(&self) -> usize {
        (self.chain.len() + self.rift.len()) * 2
    }

    pub fn bake(model: &PlateModel, n: usize, threads: usize) -> PlateGrid {
        let w = n + 1;
        let parts = par_rows(6 * w, threads, |r0, r1| {
            let mut out = Vec::with_capacity((r1 - r0) * w);
            for row in r0..r1 {
                let (face, j) = (row / w, row % w);
                let b = -1.0 + j as f64 * 2.0 / n as f64;
                for i in 0..w {
                    let a = -1.0 + i as f64 * 2.0 / n as f64;
                    let s = model.sample(cube_to_sphere(face, a, b));
                    out.push(((s.chain * FULL).round() as u16, (s.rift * FULL).round() as u16));
                }
            }
            out
        });
        let (chain, rift) = parts.into_iter().flatten().unzip();
        PlateGrid { n, chain, rift }
    }

    /// (chain, rift) at face coordinates, bilinear between the vertices.
    pub fn at(&self, face: usize, a: f64, b: f64) -> (f64, f64) {
        let n = self.n;
        let u = ((a + 1.0) * 0.5 * n as f64).clamp(0.0, n as f64);
        let v = ((b + 1.0) * 0.5 * n as f64).clamp(0.0, n as f64);
        let (i, j) = ((u as usize).min(n - 1), (v as usize).min(n - 1));
        let (fu, fv) = (u - i as f64, v - j as f64);
        let k = (face * (n + 1) + j) * (n + 1) + i;
        let bil = |g: &[u16]| {
            let x0 = g[k] as f64 + (g[k + 1] as f64 - g[k] as f64) * fu;
            let x1 = g[k + n + 1] as f64 + (g[k + n + 2] as f64 - g[k + n + 1] as f64) * fu;
            (x0 + (x1 - x0) * fv) / FULL
        };
        (bil(&self.chain), bil(&self.rift))
    }
}
