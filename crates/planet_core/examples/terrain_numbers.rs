//! Spike 15: the numbers of a 30 km Hearth, to compare terrain pieces back to back.
//! `cargo run --release -p planet_core --example terrain_numbers -- [pieces] [atmosphere_m] [shape]`
//! Without an atmosphere the ceilings rule of the radius applies, as with `--radius=30000`.
//! `shape` stops after the shape numbers (for tuning).
use planet_core::*;
use std::time::Instant;

const HEARTH: &str = include_str!("../../../content/planet/hearth.json");
const RADIUS_M: f64 = 30_000.0;
const SEED: i32 = 1337;
const THREADS: usize = 4;
const SAMPLES: usize = 40_000;

struct Rng(u64);
impl Rng {
    fn next(&mut self) -> f64 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        (self.0 >> 11) as f64 / (1u64 << 53) as f64
    }
    fn dir(&mut self) -> V3 {
        let z = self.next() * 2.0 - 1.0;
        let phi = self.next() * std::f64::consts::TAU;
        let r = (1.0 - z * z).sqrt();
        v3(r * phi.cos(), z, r * phi.sin())
    }
}

fn percentile(v: &mut [f64], p: f64) -> f64 {
    v.sort_by(f64::total_cmp);
    v[((v.len() - 1) as f64 * p).round() as usize]
}

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let pieces = Pieces::parse(args.first().map_or("", |s| s)).unwrap();
    let ceilings = match args.get(1).and_then(|a| a.parse().ok()) {
        Some(a) => Ceilings::with_atmosphere(RADIUS_M, a),
        None => Ceilings::for_radius(RADIUS_M),
    };
    // A recipe file instead of the built-in one, for tuning without a rebuild.
    let text = std::env::var("TERRAIN_RECIPE").map_or(HEARTH.to_string(), |p| std::fs::read_to_string(p).unwrap());
    let mut p = Planet::new(Recipe::for_planet_with(&text, SEED, RADIUS_M, pieces).unwrap());
    p.ceiling_m = ceilings.terrain_max;
    let st = p.bake_with(THREADS, None, false);
    let sh = p.shape_stats(SAMPLES, THREADS);
    let knee = 0.7 * p.ceiling_m;
    let golden = std::f64::consts::PI * (3.0 - 5f64.sqrt());
    let (mut land, mut high) = (0, 0);
    for i in 0..SAMPLES {
        let y = 1.0 - 2.0 * (i as f64 + 0.5) / SAMPLES as f64;
        let r = (1.0 - y * y).sqrt();
        let th = golden * i as f64;
        let d = v3(r * th.cos(), y, r * th.sin());
        let h = p.height_at(d);
        if h > p.sea {
            land += 1;
            high += (h > knee) as usize;
        }
    }
    println!("pieces {pieces:?}, ceiling {:.0} m", p.ceiling_m);
    println!("tallest above radius {:.0} m, above sea {:.0} m, p99 land above sea {:.0} m, sea {:.1} m", sh.max_above_radius_m, sh.max_above_sea_m, sh.p99_land_above_sea_m, p.sea);
    println!("plain {:.1} % of land, dry land {:.1} % (bake land {:.1} %), biomes present {}", sh.plain_share_land * 100.0, sh.land_share * 100.0, st.land_fraction_full * 100.0, sh.biomes_present);
    println!("land above 70 % of the cap: {:.2} %", 100.0 * high as f64 / land as f64);
    println!("biome share of land: {:?}", sh.biome_share_land.iter().map(|(k, v)| (*k, (v * 1000.0).round() / 10.0)).collect::<Vec<_>>());
    println!("quota misses: {:?}", st.quota_misses);
    if args.get(2).is_some_and(|a| a == "shape") {
        return;
    }
    println!("coarse bake {:.0} ms, sites {:.0} ms, {} sites, {} river nodes, {} lakes", st.coarse_ms, st.sites_ms, p.sites.len(), st.river_nodes, st.lake_count);
    let places = coarse::fnv(format!("{:?}", p.places).as_bytes(), coarse::FNV_START);
    println!("coarse cache {} bytes", p.coarse.encode(p.cache_key(places)).len());

    // The same chunks at every run: seeded places, four depths, one thread.
    let mut all = Vec::new();
    for depth in [4u32, 6, 8, 10] {
        let mut rng = Rng(0x9E3779B97F4A7C15 ^ depth as u64);
        let per = 1u32 << depth;
        let size = 2.0 / per as f64;
        let mut ms = Vec::new();
        for _ in 0..100 {
            let face = (rng.next() * 6.0) as usize;
            let (i, j) = ((rng.next() * per as f64) as u32, (rng.next() * per as f64) as u32);
            let t = Instant::now();
            std::hint::black_box(p.build_chunk(face, -1.0 + i as f64 * size, -1.0 + j as f64 * size, size));
            ms.push(t.elapsed().as_secs_f64() * 1e3);
        }
        println!("chunk depth {depth}: median {:.2} ms, p99 {:.2} ms", percentile(&mut ms, 0.5), percentile(&mut ms, 0.99));
        all.extend(ms);
    }
    println!("chunk all depths: median {:.2} ms, p99 {:.2} ms", percentile(&mut all, 0.5), percentile(&mut all, 0.99));

    let mut rng = Rng(0x2545F4914F6CDD1D);
    let mut ms = Vec::new();
    for _ in 0..200 {
        let up = rng.dir();
        let (t, b) = look::tangent_frame(up);
        let start = Instant::now();
        std::hint::black_box(p.patch_heights(up, t, b, 32));
        ms.push(start.elapsed().as_secs_f64() * 1e3);
    }
    println!("collision patch 32x32: median {:.2} ms, p99 {:.2} ms", percentile(&mut ms, 0.5), percentile(&mut ms, 0.99));
}
