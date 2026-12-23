//! Spike 15: the numbers of a 30 km Hearth, to compare terrain pieces back to back.
//! `cargo run --release -p planet_core --example terrain_numbers -- [pieces] [atmosphere_m] [shape | map <file.ppm>]`
//! Without an atmosphere the ceilings rule of the radius applies, as with `--radius=30000`.
//! `shape` stops after the shape numbers (for tuning).
use planet_core::*;
use std::time::Instant;

const HEARTH: &str = include_str!("../../../content/planet/hearth.json");
const RADIUS_M: f64 = 30_000.0;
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

/// The chains as connected regions of the mask (above `THRESHOLD`): for each its length (the
/// longest shortest way through it, km) and mean width (area over length, km), longest first.
fn chains(p: &Planet) -> Vec<(f64, f64)> {
    const THRESHOLD: f64 = 0.25;
    let g = &p.coarse.plates;
    if g.is_empty() {
        return Vec::new();
    }
    let (n, w) = (g.n, g.n + 1);
    let mut ids = std::collections::HashMap::new();
    let (mut dirs, mut areas, mut edges): (Vec<V3>, Vec<f64>, Vec<Vec<usize>>) = Default::default();
    let cell = std::f64::consts::FRAC_PI_2 * RADIUS_M / n as f64;
    for face in 0..6 {
        let mut at = vec![usize::MAX; w * w];
        for j in 0..w {
            for i in 0..w {
                let (a, b) = (-1.0 + i as f64 * 2.0 / n as f64, -1.0 + j as f64 * 2.0 / n as f64);
                if g.at(face, a, b).0 <= THRESHOLD {
                    continue;
                }
                let d = cube_to_sphere(face, a, b);
                // Vertices on a cube edge belong to two faces: one node for both.
                let key = [d.x, d.y, d.z].map(|c| (c * 1e7).round() as i64);
                let id = *ids.entry(key).or_insert_with(|| {
                    dirs.push(d);
                    areas.push(0.0);
                    edges.push(Vec::new());
                    dirs.len() - 1
                });
                at[j * w + i] = id;
                let share = if i == 0 || i == n { 0.5 } else { 1.0 } * if j == 0 || j == n { 0.5 } else { 1.0 };
                // Cells shrink towards the cube's corners.
                areas[id] += share * cell * cell * (1.0 + a * a + b * b).powf(-1.5) * 16.0 / std::f64::consts::PI.powi(2);
                for (di, dj) in [(-1i64, 0i64), (-1, -1), (0, -1), (1, -1)] {
                    let (x, y) = (i as i64 + di, j as i64 + dj);
                    if x < 0 || y < 0 || x >= w as i64 {
                        continue;
                    }
                    let other = at[y as usize * w + x as usize];
                    if other != usize::MAX {
                        edges[id].push(other);
                        edges[other].push(id);
                    }
                }
            }
        }
    }
    let far = |from: usize| {
        let mut dist = std::collections::HashMap::from([(from, 0.0f64)]);
        let mut queue = std::collections::BinaryHeap::from([(std::cmp::Reverse(0u64), from)]);
        let mut best = (0.0, from);
        while let Some((std::cmp::Reverse(k), v)) = queue.pop() {
            let dv = dist[&v];
            if (dv * 100.0) as u64 != k {
                continue;
            }
            if dv > best.0 {
                best = (dv, v);
            }
            for &u in &edges[v] {
                let du = dv + RADIUS_M * dirs[v].dot(dirs[u]).clamp(-1.0, 1.0).acos();
                if dist.get(&u).is_none_or(|&old| du < old) {
                    dist.insert(u, du);
                    queue.push((std::cmp::Reverse((du * 100.0) as u64), u));
                }
            }
        }
        (best, dist.into_keys().collect::<Vec<_>>())
    };
    let mut seen = vec![false; dirs.len()];
    let mut out = Vec::new();
    for v in 0..dirs.len() {
        if seen[v] {
            continue;
        }
        let ((_, end), members) = far(v);
        let mut area = 0.0;
        for m in members {
            seen[m] = true;
            area += areas[m];
        }
        let len = far(end).0.0;
        if len > 0.0 {
            out.push((len / 1000.0, area / len / 1000.0));
        }
    }
    out.sort_by(|a, b| b.0.total_cmp(&a.0));
    out
}

/// An equirectangular map (binary PPM): ground height with a hillshade, sea blue, the plate
/// borders black, chains tinted red, rifts purple.
fn map(p: &Planet, path: &str) {
    let (w, h) = (1600usize, 800usize);
    let px: Vec<(f64, f64, f64, usize)> = (0..w * h)
        .map(|k| {
            let d = look::pixel_dir(k % w, k / w, w, h);
            let s = p.plate_model.as_ref().map(|m| m.sample(d)).unwrap_or_default();
            let face = face_of(d);
            let (a, b) = sphere_to_face_ab(face, d);
            let (chain, rift) = p.plates_ab(face, a, b);
            (p.height_at(d) - p.sea, chain, rift, s.plate)
        })
        .collect();
    let mut out = format!("P6 {w} {h} 255\n").into_bytes();
    let my = std::f64::consts::PI * RADIUS_M / h as f64;
    for y in 0..h {
        let lat = std::f64::consts::FRAC_PI_2 - (y as f64 + 0.5) / h as f64 * std::f64::consts::PI;
        let mx = (std::f64::consts::TAU * RADIUS_M * lat.cos() / w as f64).max(my * 0.5);
        for x in 0..w {
            let at = |x: usize, y: usize| px[y * w + x];
            let (ha, chain, rift, plate) = at(x, y);
            let gx = (at((x + 1) % w, y).0 - at((x + w - 1) % w, y).0) / (2.0 * mx);
            let gy = (at(x, y.saturating_sub(1)).0 - at(x, (y + 1).min(h - 1)).0) / (2.0 * my);
            let shade = (0.75 + 0.9 * (gx - gy)).clamp(0.3, 1.25);
            let mut c = if ha <= 0.0 {
                [40.0, 80.0, 140.0]
            } else {
                let t = (ha / 800.0).clamp(0.0, 1.0);
                [90.0 + 160.0 * t, 140.0 + 100.0 * t, 80.0 + 170.0 * t].map(|v| v * shade)
            };
            for (k, tint) in [(chain, [230.0, 60.0, 20.0]), (rift, [150.0, 40.0, 200.0])] {
                for i in 0..3 {
                    c[i] += (tint[i] - c[i]) * k * 0.55;
                }
            }
            if plate != at((x + 1) % w, y).3 || plate != at(x, (y + 1).min(h - 1)).3 {
                c = [0.0, 0.0, 0.0];
            }
            out.extend(c.map(|v: f64| v.clamp(0.0, 255.0) as u8));
        }
    }
    std::fs::write(path, out).unwrap();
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
    let seed = std::env::var("TERRAIN_SEED").map_or(1337, |s| s.parse().unwrap());
    let mut p = Planet::new(Recipe::for_planet_with(&text, seed, RADIUS_M, pieces).unwrap());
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
    println!("longest chains (length x mean width, km): {}", chains(&p).iter().take(3).map(|c| format!("{:.0} x {:.1}", c.0, c.1)).collect::<Vec<_>>().join(", "));
    if args.get(2).is_some_and(|a| a == "map") {
        map(&p, &args[3]);
        return;
    }
    if args.get(2).is_some_and(|a| a == "shape") {
        return;
    }
    println!("plates {:.0} ms", st.plates_ms);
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
