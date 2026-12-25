//! Cost of one 3D noise: `noise_bench <mode> [octaves]`, run under `/usr/bin/time -l` for the
//! instructions. Modes: empty, crate (fastnoise-lite), point (`get_noise_3d`), batch4 (`many`).
use fastnoise_lite::{FastNoiseLite, FractalType, NoiseType};
use planet_core::noise::Noise;
use planet_core::recipe::Fractal;
use std::hint::black_box;

const POINTS: usize = 4096;
const ROUNDS: usize = 500;

fn main() {
    let args: Vec<String> = std::env::args().collect();
    let mode = args.get(1).map_or("crate", |s| s);
    let octaves: i32 = args.get(2).and_then(|s| s.parse().ok()).unwrap_or(1);
    let mut old = FastNoiseLite::with_seed(1337);
    old.set_noise_type(Some(NoiseType::OpenSimplex2S));
    old.set_frequency(Some(0.01));
    old.set_fractal_type(Some(FractalType::FBm));
    old.set_fractal_octaves(Some(octaves));
    let new = Noise::new(1337, 0.01, Fractal::Fbm, octaves);
    let mut s = 1u32;
    let mut next = || {
        s ^= s << 13;
        s ^= s >> 17;
        s ^= s << 5;
        (s as f32 / u32::MAX as f32 - 0.5) * 60_000.0
    };
    let (x, y, z): (Vec<f32>, Vec<f32>, Vec<f32>) = (0..POINTS).map(|_| (next(), next(), next())).collect();
    let start = std::time::Instant::now();
    let mut sum = 0.0f32;
    for _ in 0..ROUNDS {
        let (x, y, z) = (black_box(&x), black_box(&y), black_box(&z));
        match mode {
            "crate" => (0..POINTS).for_each(|i| sum += old.get_noise_3d(x[i], y[i], z[i])),
            "point" => (0..POINTS).for_each(|i| sum += new.get_noise_3d(x[i], y[i], z[i])),
            "batch4" => (0..POINTS).step_by(4).for_each(|i| {
                let at = |v: &[f32]| -> [f32; 4] { v[i..i + 4].try_into().unwrap() };
                new.many(&at(x), &at(y), &at(z)).iter().for_each(|v| sum += v);
            }),
            _ => (0..POINTS).for_each(|i| sum += x[i] + y[i] + z[i]),
        }
    }
    let n = (POINTS * ROUNDS) as f64;
    println!("{mode} {octaves} octaves: {:.2} ns/point (sum {sum})", start.elapsed().as_secs_f64() * 1e9 / n);
}
