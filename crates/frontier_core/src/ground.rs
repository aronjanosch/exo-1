//! A square patch of ground around a site as a height grid, from a planet or made up for tests.
use glam::{DVec2, dvec2};
use planet_core::{Planet, V3, look::tangent_frame};

/// Half the patch's edge (m). A port of 25 buildings needs about 120 m around its pad.
pub const HALF: f64 = 170.0;
/// Grid spacing (m).
pub const CELL: f64 = 2.0;
/// Samples per edge.
pub const N: usize = (2.0 * HALF / CELL) as usize + 1;

#[derive(Clone)]
pub struct Ground {
    /// Height at each sample, row by row from the south-west corner.
    pub z: Vec<f64>,
    /// Depth of water over the ground, 0 when dry.
    pub water: Vec<f64>,
}

impl Ground {
    pub fn from_fn(f: impl Fn(DVec2) -> f64) -> Ground {
        let z = (0..N * N).map(|k| f(Self::at(k))).collect();
        Ground { z, water: vec![0.0; N * N] }
    }

    /// Samples the planet's ground around `dir`. Costs N² height samples.
    pub fn from_planet(p: &Planet, dir: V3) -> Ground {
        let (east, north) = tangent_frame(dir);
        let (mut z, mut water) = (Vec::with_capacity(N * N), Vec::with_capacity(N * N));
        for k in 0..N * N {
            let q = Self::at(k);
            let s = p.sample((dir * p.radius + east * q.x + north * q.y).normalized());
            z.push(s.height);
            water.push(s.water_depth);
        }
        Ground { z, water }
    }

    /// The same patch without what places and sites have levelled: what a plan was made on, also
    /// after its own pad is in the planet.
    pub fn bare(p: &Planet, dir: V3) -> Ground {
        let mut g = Self::from_planet(p, dir);
        let (east, north) = tangent_frame(dir);
        for (k, z) in g.z.iter_mut().enumerate() {
            let q = Self::at(k);
            *z = p.base_height_at((dir * p.radius + east * q.x + north * q.y).normalized());
        }
        g
    }

    /// The place of sample `k`.
    pub fn at(k: usize) -> DVec2 {
        dvec2((k % N) as f64, (k / N) as f64) * CELL - HALF
    }

    /// The sample nearest to `q`, clamped to the patch.
    pub fn index(q: DVec2) -> usize {
        let c = |v: f64| ((v + HALF) / CELL).round().clamp(0.0, (N - 1) as f64) as usize;
        c(q.y) * N + c(q.x)
    }

    pub fn inside(q: DVec2, margin: f64) -> bool {
        q.x.abs() <= HALF - margin && q.y.abs() <= HALF - margin
    }

    pub fn height(&self, q: DVec2) -> f64 {
        let g = ((q + HALF) / CELL).clamp(DVec2::ZERO, DVec2::splat((N - 1) as f64 - 1e-9));
        let (i, j) = (g.x as usize, g.y as usize);
        let (u, v) = (g.x - i as f64, g.y - j as f64);
        let k = j * N + i;
        let lo = self.z[k] + (self.z[k + 1] - self.z[k]) * u;
        let hi = self.z[k + N] + (self.z[k + N + 1] - self.z[k + N]) * u;
        lo + (hi - lo) * v
    }

    pub fn wet(&self, q: DVec2) -> bool {
        self.water[Self::index(q)] > 0.0
    }

    /// Uphill direction times the rise per metre, over a base of `2 * reach` m.
    pub fn gradient(&self, q: DVec2, reach: f64) -> DVec2 {
        let (dx, dy) = (dvec2(reach, 0.0), dvec2(0.0, reach));
        dvec2(self.height(q + dx) - self.height(q - dx), self.height(q + dy) - self.height(q - dy)) / (2.0 * reach)
    }

    pub fn slope_deg(&self, q: DVec2, reach: f64) -> f64 {
        self.gradient(q, reach).length().atan().to_degrees()
    }

    /// Lowest and highest ground among points of a disc.
    pub fn span(&self, c: DVec2, r: f64) -> (f64, f64) {
        let (mut lo, mut hi) = (self.height(c), self.height(c));
        for ring in 1..=4 {
            for k in 0..16 {
                let h = self.height(c + DVec2::from_angle(k as f64 / 16.0 * std::f64::consts::TAU) * r * ring as f64 / 4.0);
                (lo, hi) = (lo.min(h), hi.max(h));
            }
        }
        (lo, hi)
    }

    /// Any water within the disc.
    pub fn wet_within(&self, c: DVec2, r: f64) -> bool {
        self.wet(c) || (1..=3).any(|ring| (0..16).any(|k| self.wet(c + DVec2::from_angle(k as f64 / 16.0 * std::f64::consts::TAU) * r * ring as f64 / 3.0)))
    }

    /// Whether a line from `a` to `b` (heights in the site frame) clears the bare ground.
    pub fn sees(&self, a: DVec2, az: f64, b: DVec2, bz: f64) -> bool {
        let n = (a.distance(b) / CELL).ceil().max(1.0) as usize;
        (1..n).all(|i| {
            let t = i as f64 / n as f64;
            self.height(a.lerp(b, t)) < az + (bz - az) * t
        })
    }
}
