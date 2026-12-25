//! Spike 15, piece 3: rain shadow. A wind per latitude band carries moisture: from every cell of
//! a vertex-centred cube grid the air is followed upwind over a bounded way, then forwards again,
//! filling up over water, drying slowly over land and hard on rising ground. One pass in the
//! coarse bake, after the sea level and before the drainage. The result is ranked over the land
//! and given the old moisture noise's values, so the biome thresholds keep their meaning.
use crate::math::*;
use crate::planet::{par_map, par_rows};
use crate::recipe::RainSpec;
use fastnoise_lite::{FastNoiseLite, FractalType, NoiseType};

/// Stored moisture of 1.
const UNIT: f64 = 20_000.0;

pub struct RainModel {
    spec: RainSpec,
    /// The height that takes most of the air's water, in metres at this radius.
    rise_m: f64,
    wander: FastNoiseLite,
}

/// The height of a vertex of the macro grid, and the old moisture noise there.
#[derive(Clone, Copy)]
pub struct Ground {
    pub height: f32,
    pub noise: f32,
}

impl RainModel {
    /// `metres` scales the spec's heights (the relief's factor at this radius).
    pub fn new(spec: &RainSpec, seed: i32, metres: f64) -> RainModel {
        let mut wander = FastNoiseLite::with_seed(seed.wrapping_add(spec.seed_offset));
        wander.set_noise_type(Some(NoiseType::OpenSimplex2S));
        wander.set_frequency(Some(1.0 / spec.wander_radii as f32));
        wander.set_fractal_type(Some(FractalType::FBm));
        wander.set_fractal_octaves(Some(2));
        RainModel { spec: spec.clone(), rise_m: (spec.rise_m * metres).max(1.0), wander }
    }

    /// Where the wind blows to at `d`: a unit tangent. The heading comes from the latitude
    /// (0 = eastward, 90 = towards the pole, 180 = westward) plus noise.
    pub fn wind(&self, d: V3) -> V3 {
        let lat = d.y.clamp(-1.0, 1.0).asin().to_degrees();
        let east = v3(d.z, 0.0, -d.x);
        let east = if east.length() > 1e-6 { east.normalized() } else { v3(1.0, 0.0, 0.0) };
        let poleward = d.cross(east) * if lat < 0.0 { -1.0 } else { 1.0 };
        let wander = self.wander.get_noise_3d(d.x as f32, d.y as f32, d.z as f32) as f64 * self.spec.wander_deg;
        let heading = (along(&self.spec.heading, lat.abs()) + wander).to_radians();
        (east * heading.cos() + poleward * heading.sin()).normalized()
    }

    /// The wetness of the air that reaches `d`, plus what rising ground just took out of it.
    /// `high`: the ground above the sea (0 on water); `wind`: the wind's table.
    fn walk(&self, d: V3, high: &Grid, wind: &[Grid; 3]) -> f64 {
        let s = &self.spec;
        let steps = (s.walk_radii / s.step_radii).round().max(1.0) as usize;
        // Lengths in radii and rates per radius: one climate at every radius.
        let ds = s.step_radii;
        let mut path = Vec::with_capacity(steps + 1);
        let mut p = d;
        for _ in 0..=steps {
            // Every grid is read at the same place: its face coordinates are found once.
            let face = face_of(p);
            let (a, b) = sphere_to_face_ab(face, p);
            path.push(high.at_ab(face, a, b));
            let [x, y, z] = wind.each_ref().map(|g| g.at_ab(face, a, b));
            p = (p - v3(x, y, z).normalized() * ds).normalized();
        }
        let (gain, loss, fade) = (1.0 - (-s.sea_gain * ds).exp(), (-s.land_loss * ds).exp(), (-ds / s.lift_fade_radii).exp());
        let far = path[steps];
        let mut air = if far <= 0.0 { 1.0 } else { 0.5 };
        let mut lift = 0.0;
        let mut before = far;
        for &h in path.iter().rev() {
            lift *= fade;
            if h <= 0.0 {
                air += (1.0 - air) * gain;
            } else {
                air *= loss;
                let lost = air * (1.0 - (-(h - before).max(0.0) / self.rise_m).exp());
                air -= lost;
                air = air.max(s.floor);
                lift += lost;
            }
            before = h;
        }
        air + s.lift_gain * lift
    }

    /// The moisture grid from the macro grid's ground (`macro_n` cells per face edge).
    pub fn bake(&self, ground: &[Ground], macro_n: usize, n: usize, sea: f64, threads: usize) -> RainGrid {
        let w = n + 1;
        let sharp = |d: V3| bilinear(ground, macro_n, d, |g| (g.height as f64 - sea).max(0.0));
        // Only ground that is wide as well as high stops the air: every hill would else cast a
        // streak of its own.
        let mut high = Grid::sample(n, threads, sharp);
        for _ in 0..self.spec.ground_passes {
            high = high.blurred(threads);
        }
        let wind = [0, 1, 2].map(|c| {
            Grid::sample(n / 2, threads, |d| {
                let v = self.wind(d);
                [v.x, v.y, v.z][c]
            })
        });
        let mut wet = Grid::sample(n, threads, |d| self.walk(d, &high, &wind));
        // Each walk is its own line: smoothing hides the pattern.
        for _ in 0..self.spec.smooth_passes {
            wet = wet.blurred(threads);
        }
        // Ranked over the land and given the old noise's value of the same rank there, so the
        // biome thresholds keep their shares. Most of a continent gets much the same dry air:
        // there the broad noise decides, not the walk's small differences.
        let broad: Vec<f64> = par_map(6 * w * w, |k| bilinear(ground, macro_n, vertex_dir(n, k / w, k % w), |g| g.noise as f64));
        let value: Vec<f64> = wet.v.iter().zip(&broad).map(|(a, b)| a + self.spec.broad_noise * b).collect();
        let land: Vec<bool> = par_map(6 * w * w, |k| sharp(vertex_dir(n, k / w, k % w)) > 0.0);
        let over_land = |v: &[f64]| {
            let mut out: Vec<f64> = v.iter().zip(&land).filter(|x| *x.1).map(|x| *x.0).collect();
            out.sort_unstable_by(f64::total_cmp);
            out
        };
        let (air, noise) = std::thread::scope(|s| {
            let noise = s.spawn(|| over_land(&broad));
            (over_land(&value), noise.join().unwrap())
        });
        let moisture = par_map(6 * w * w, |k| {
            let Some(last) = noise.len().checked_sub(1) else { return 0 };
            let m = noise[air.partition_point(|&x| x < value[k]).min(last)];
            (m * self.spec.spread * UNIT).round().clamp(i16::MIN as f64, i16::MAX as f64) as i16
        });
        RainGrid { n, moisture }
    }

    /// How much of the finer moisture noise is added per point, and how much finer it is.
    pub fn fine(&self) -> (f64, f32) {
        (self.spec.fine_noise, self.spec.fine_scale)
    }
}

/// Linear between the points, constant beyond the ends.
fn along(points: &[[f64; 2]], x: f64) -> f64 {
    let i = points.partition_point(|p| p[0] <= x).clamp(1, points.len() - 1);
    let (a, b) = (points[i - 1], points[i]);
    a[1] + (b[1] - a[1]) * ((x - a[0]) / (b[0] - a[0])).clamp(0.0, 1.0)
}

/// The direction of vertex `i` of `row` (all faces' rows in a line) on a grid of `n` cells.
fn vertex_dir(n: usize, row: usize, i: usize) -> V3 {
    let w = n + 1;
    cube_to_sphere(row / w, -1.0 + i as f64 * 2.0 / n as f64, -1.0 + (row % w) as f64 * 2.0 / n as f64)
}

/// A working grid of values, vertex-centred like the baked ones.
struct Grid {
    n: usize,
    v: Vec<f64>,
}

impl Grid {
    fn sample(n: usize, threads: usize, f: impl Fn(V3) -> f64 + Sync) -> Grid {
        let w = n + 1;
        let v = par_rows(6 * w, threads, |r0, r1| (r0..r1).flat_map(|row| (0..w).map(move |i| vertex_dir(n, row, i))).map(&f).collect::<Vec<_>>()).concat();
        Grid { n, v }
    }

    fn at(&self, d: V3) -> f64 {
        bilinear(&self.v, self.n, d, |x| *x)
    }

    fn at_ab(&self, face: usize, a: f64, b: f64) -> f64 {
        bilinear_ab(&self.v, self.n, face, a, b, |x| *x)
    }

    /// Each value averaged with its surroundings, by direction, so it crosses the cube's edges.
    fn blurred(&self, threads: usize) -> Grid {
        let step = 1.5 * std::f64::consts::FRAC_PI_2 / self.n as f64;
        Grid::sample(self.n, threads, |d| {
            let (e, north) = crate::look::tangent_frame(d);
            let at = |v: V3| self.at((d + v * step).normalized());
            (self.at(d) * 2.0 + at(e) + at(-e) + at(north) + at(-north)) / 6.0
        })
    }
}

/// Bilinear read of a vertex-centred cube grid at a direction.
fn bilinear<T>(g: &[T], n: usize, d: V3, f: impl Fn(&T) -> f64) -> f64 {
    let face = face_of(d);
    let (a, b) = sphere_to_face_ab(face, d);
    bilinear_ab(g, n, face, a, b, f)
}

fn bilinear_ab<T>(g: &[T], n: usize, face: usize, a: f64, b: f64, f: impl Fn(&T) -> f64) -> f64 {
    let u = ((a + 1.0) * 0.5 * n as f64).clamp(0.0, n as f64);
    let v = ((b + 1.0) * 0.5 * n as f64).clamp(0.0, n as f64);
    let (i, j) = ((u as usize).min(n - 1), (v as usize).min(n - 1));
    let (fu, fv) = (u - i as f64, v - j as f64);
    let k = (face * (n + 1) + j) * (n + 1) + i;
    let x0 = f(&g[k]) + (f(&g[k + 1]) - f(&g[k])) * fu;
    let x1 = f(&g[k + n + 1]) + (f(&g[k + n + 2]) - f(&g[k + n + 1])) * fu;
    x0 + (x1 - x0) * fv
}

/// The moisture on its grid: `(n + 1)²` vertices per face, `(face * w + j) * w + i`.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct RainGrid {
    pub n: usize,
    pub moisture: Vec<i16>,
}

impl RainGrid {
    pub fn is_empty(&self) -> bool {
        self.moisture.is_empty()
    }

    pub fn bytes(&self) -> usize {
        self.moisture.len() * 2
    }

    pub fn at(&self, d: V3) -> f64 {
        bilinear(&self.moisture, self.n, d, |&x| x as f64 / UNIT)
    }

    /// `at` for a caller that knows the face coordinates: finding them from a direction is an
    /// iteration, and the height function asks once per point.
    pub fn at_ab(&self, face: usize, a: f64, b: f64) -> f64 {
        bilinear_ab(&self.moisture, self.n, face, a, b, |&x| x as f64 / UNIT)
    }
}
