//! The ground is this noise: a changed bit moves it, and the scalar and the four-lane shapes
//! must agree or co-op players on different call paths stand on different ground.
use fastnoise_lite::{FastNoiseLite, FractalType, NoiseType};
use planet_core::noise::Noise;
use planet_core::recipe::Fractal;

fn reference(seed: i32, frequency: f32, fractal: Fractal, octaves: i32) -> FastNoiseLite {
    let mut n = FastNoiseLite::with_seed(seed);
    n.set_noise_type(Some(NoiseType::OpenSimplex2S));
    n.set_frequency(Some(frequency));
    n.set_fractal_octaves(Some(octaves));
    n.set_fractal_type(Some(match fractal {
        Fractal::None => FractalType::None,
        Fractal::Fbm => FractalType::FBm,
        Fractal::Ridged => FractalType::Ridged,
    }));
    n
}

#[test]
fn bits_match_fastnoise_lite() {
    let mut s = 0x2545_F491u64;
    let mut next = move || {
        s ^= s << 13;
        s ^= s >> 7;
        s ^= s << 17;
        s
    };
    let unit = |u: u64| (u >> 40) as f32 / (1u64 << 24) as f32 * 2.0 - 1.0;
    for round in 0..3000 {
        let seed = next() as i32 / 2;
        let octaves = 1 + (next() % 8) as i32;
        let fractal = [Fractal::None, Fractal::Fbm, Fractal::Ridged][round % 3];
        let frequency = [1.0, 0.01, 0.0067, 1.3, 4.5, 1.0 / 37.0][(next() % 6) as usize];
        let (old, new) = (reference(seed, frequency, fractal, octaves), Noise::new(seed, frequency, fractal, octaves));
        let other = Noise::new(seed ^ 77, 0.5, Fractal::Fbm, 1 + (round % 3) as i32);
        let other_old = reference(seed ^ 77, 0.5, Fractal::Fbm, 1 + (round % 3) as i32);
        // Planet-sized coordinates, small ones, and whole and half numbers, where the lattice's
        // floors and comparisons turn.
        let mut point = || -> [f32; 3] {
            let scale = [60_000.0, 4.0, 1.0][(next() % 3) as usize];
            std::array::from_fn(|_| {
                let v = unit(next()) * scale;
                if next() % 8 == 0 { (v * 2.0).round() * 0.5 } else { v }
            })
        };
        let p: [[f32; 3]; 7] = std::array::from_fn(|_| point());
        let want = p.map(|p| old.get_noise_3d(p[0], p[1], p[2]).to_bits());
        assert_eq!(p.map(|p| new.get_noise_3d(p[0], p[1], p[2]).to_bits()), want, "scalar {seed} {octaves} {fractal:?} {p:?}");
        let many = new.many(&p.map(|p| p[0]), &p.map(|p| p[1]), &p.map(|p| p[2]));
        assert_eq!(many.map(f32::to_bits), want, "many {seed} {octaves} {fractal:?} {p:?}");
        let fewer = 1 + (octaves - 1) / 2;
        let both = new.with_fewer(&Noise::new(seed, frequency, fractal, fewer), p[0][0], p[0][1], p[0][2]);
        let low = reference(seed, frequency, fractal, fewer).get_noise_3d(p[0][0], p[0][1], p[0][2]);
        assert_eq!((both.0.to_bits(), both.1.to_bits()), (want[0], low.to_bits()), "with_fewer {seed} {octaves} {fractal:?} {p:?}");
        let each = Noise::each([&new, &other, &new], [p[0], p[1], p[2]]);
        let expected = [want[0], other_old.get_noise_3d(p[1][0], p[1][1], p[1][2]).to_bits(), want[2]];
        assert_eq!(each.map(f32::to_bits), expected, "each {seed} {octaves} {fractal:?} {p:?}");
    }
}
