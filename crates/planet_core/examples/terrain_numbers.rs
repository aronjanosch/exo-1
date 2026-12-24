//! Spike 15: the numbers of a 30 km Hearth, to compare terrain pieces back to back.
//! `cargo run --release -p planet_core --example terrain_numbers -- [pieces] [atmosphere_m] [shape | map <file.ppm> | climate <path without suffix>]`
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
/// longest shortest way through it, km), mean width (area over length, km) and that way, longest
/// first.
fn chains(p: &Planet) -> Vec<(f64, f64, Vec<V3>)> {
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
        let mut back = std::collections::HashMap::new();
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
                    back.insert(u, v);
                    queue.push((std::cmp::Reverse((du * 100.0) as u64), u));
                }
            }
        }
        (best, dist.into_keys().collect::<Vec<_>>(), back)
    };
    let mut seen = vec![false; dirs.len()];
    let mut out = Vec::new();
    for v in 0..dirs.len() {
        if seen[v] {
            continue;
        }
        let ((_, end), members, _) = far(v);
        let mut area = 0.0;
        for m in members {
            seen[m] = true;
            area += areas[m];
        }
        let ((len, other), _, back) = far(end);
        if len > 0.0 {
            let mut path = vec![dirs[other]];
            let mut at = other;
            while let Some(&before) = back.get(&at) {
                at = before;
                path.push(dirs[at]);
            }
            out.push((len / 1000.0, area / len / 1000.0, path));
        }
    }
    out.sort_by(|a, b| b.0.total_cmp(&a.0));
    out
}

/// The dips of a height profile: low points between two tops that both stand at least `rise`
/// above them; their depths below the lower top.
fn dips(profile: &[f64], rise: f64) -> Vec<f64> {
    let mut out = Vec::new();
    let Some(&first) = profile.first() else { return out };
    // `end` follows the way the profile is going; it turns when the profile comes back by `rise`.
    let (mut end, mut up, mut top, mut low) = (first, true, f64::NAN, f64::NAN);
    for &h in profile {
        if up {
            end = end.max(h);
            if h <= end - rise {
                if !low.is_nan() && !top.is_nan() {
                    out.push(top.min(end) - low);
                }
                (top, up, end) = (end, false, h);
            }
        } else {
            end = end.min(h);
            if h >= end + rise {
                (low, up, end) = (end, true, h);
            }
        }
    }
    if up && !low.is_nan() && end - low >= rise {
        out.push(top.min(end) - low);
    }
    out
}

/// The chains' ways, smoothed over about a kilometre and sampled every `step` metres.
fn spines(p: &Planet, step: f64) -> Vec<Vec<V3>> {
    chains(p)
        .into_iter()
        .map(|(_, _, path)| {
            let mut fine = Vec::new();
            for s in path.windows(2) {
                let n = (RADIUS_M * s[0].dot(s[1]).clamp(-1.0, 1.0).acos() / step).ceil().max(1.0) as usize;
                fine.extend((0..n).map(|k| (s[0] + (s[1] - s[0]) * (k as f64 / n as f64)).normalized()));
            }
            let half = (500.0 / step) as usize;
            (0..fine.len())
                .map(|k| {
                    let w = &fine[k.saturating_sub(half)..(k + half + 1).min(fine.len())];
                    w.iter().fold(v3(0.0, 0.0, 0.0), |a, &b| a + b).normalized()
                })
                .collect()
        })
        .collect()
}

/// Profiles along each large chain: the highest ground across it (its crest line; dips there are
/// passes) and the ground 1.5 km to each side (dips there are the valleys running down).
fn chain_profiles(p: &Planet) {
    const STEP: f64 = 60.0;
    const RISE: f64 = 60.0;
    let spines = spines(p, STEP);
    let (mut passes, mut depths, mut side_km) = (Vec::new(), Vec::new(), 0.0);
    for spine in spines.iter().take(4) {
        let mut crest = Vec::new();
        let mut sides = [Vec::new(), Vec::new()];
        for k in 0..spine.len() {
            let d = spine[k];
            let along = spine[(k + 8).min(spine.len() - 1)] - spine[k.saturating_sub(8)];
            let across = d.cross(along).normalized();
            if !across.x.is_finite() || along.length() == 0.0 {
                continue;
            }
            let at = |m: f64| p.height_at((d + across * (m / RADIUS_M)).normalized()) - p.sea;
            // The spine runs through the mask, not on the crest: the highest ground across.
            let (mut best, mut off) = (f64::MIN, 0.0);
            for i in -50..=50 {
                let h = at(i as f64 * STEP);
                if h > best {
                    (best, off) = (h, i as f64 * STEP);
                }
            }
            crest.push(best);
            sides[0].push(at(off - 1500.0));
            sides[1].push(at(off + 1500.0));
        }
        passes.push((dips(&crest, RISE).len(), crest.len() as f64 * STEP / 1000.0));
        for s in &sides {
            depths.extend(dips(s, RISE));
            side_km += s.len() as f64 * STEP / 1000.0;
        }
    }
    if depths.is_empty() {
        depths.push(0.0);
    }
    let count = depths.len();
    println!("passes on the crest line of the 4 longest chains (count, km): {:?}", passes.iter().map(|(n, km)| (*n, km.round())).collect::<Vec<_>>());
    println!("valleys 1.5 km beside the crest: {:.2} per km, depth median {:.0} m, p90 {:.0} m", count as f64 / side_km, percentile(&mut depths, 0.5), percentile(&mut depths, 0.9));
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
    // Canyon courses on top, too narrow to show at this scale: yellow, the signature one white.
    let head = out.len() - w * h * 3;
    for (rank, canyon) in p.canyons.list.iter().enumerate().rev() {
        let color: [u8; 3] = if rank == 0 { [255, 255, 255] } else { [255, 230, 0] };
        for pair in canyon.course.windows(2) {
            for step in 0..12 {
                let d = (pair[0].0 + (pair[1].0 - pair[0].0) * (step as f64 / 12.0)).normalized();
                // The inverse of `look::pixel_dir`.
                let tau = std::f64::consts::TAU;
                let x = (((d.z.atan2(d.x) + std::f64::consts::PI) / tau * w as f64) as usize).min(w - 1);
                let y = (((std::f64::consts::FRAC_PI_2 - d.y.clamp(-1.0, 1.0).asin()) / std::f64::consts::PI * h as f64) as usize).min(h - 1);
                for (ox, oy) in [(0, 0), (1, 0), (0, 1), (1, 1)] {
                    let k = head + (((y + oy).min(h - 1)) * w + (x + ox) % w) * 3;
                    out[k..k + 3].copy_from_slice(&color);
                }
            }
        }
    }
    std::fs::write(path, out).unwrap();
}

/// How patchy the biomes are on land: border length per area (km per km²) and the size (km²)
/// of the region the median point of land lies in.
fn confetti(p: &Planet) -> (f64, f64) {
    let (n, w) = (256usize, 257usize);
    let mut ids = std::collections::HashMap::new();
    let mut nodes: Vec<(u8, bool, f64)> = Vec::new();
    let mut at = vec![0usize; 6 * w * w];
    for face in 0..6 {
        for j in 0..w {
            for i in 0..w {
                let (a, b) = (-1.0 + i as f64 * 2.0 / n as f64, -1.0 + j as f64 * 2.0 / n as f64);
                let d = cube_to_sphere(face, a, b);
                let key = [d.x, d.y, d.z].map(|c| (c * 1e7).round() as i64);
                let id = *ids.entry(key).or_insert_with(|| {
                    let s = p.sample(d);
                    nodes.push((s.biome as u8, s.height_above_sea > 0.0, 0.0));
                    nodes.len() - 1
                });
                let share = if i == 0 || i == n { 0.5 } else { 1.0 } * if j == 0 || j == n { 0.5 } else { 1.0 };
                let cell = std::f64::consts::FRAC_PI_2 * RADIUS_M / n as f64 / 1000.0;
                nodes[id].2 += share * cell * cell * (1.0 + a * a + b * b).powf(-1.5) * 16.0 / std::f64::consts::PI.powi(2);
                at[(face * w + j) * w + i] = id;
            }
        }
    }
    fn find(up: &mut [usize], mut v: usize) -> usize {
        while up[v] != v {
            up[v] = up[up[v]];
            v = up[v];
        }
        v
    }
    let mut up: Vec<usize> = (0..nodes.len()).collect();
    let mut border = 0.0;
    let cell_km = std::f64::consts::FRAC_PI_2 * RADIUS_M / n as f64 / 1000.0;
    for face in 0..6 {
        for j in 0..w {
            for i in 0..w {
                let k = at[(face * w + j) * w + i];
                for (di, dj) in [(1, 0), (0, 1)] {
                    // A row along a shared edge is walked from both faces: half each.
                    if i + di >= w || j + dj >= w {
                        continue;
                    }
                    let other = at[(face * w + j + dj) * w + i + di];
                    let share = if (di == 1 && (j == 0 || j == n)) || (dj == 1 && (i == 0 || i == n)) { 0.5 } else { 1.0 };
                    if !(nodes[k].1 && nodes[other].1) {
                        continue;
                    }
                    if nodes[k].0 == nodes[other].0 {
                        let (x, y) = (find(&mut up, k), find(&mut up, other));
                        up[x] = y;
                    } else {
                        // A line across a square grid meets 4/pi as many links as its length.
                        border += share * cell_km * std::f64::consts::FRAC_PI_4;
                    }
                }
            }
        }
    }
    let mut region = std::collections::HashMap::new();
    let mut land = 0.0;
    for k in 0..nodes.len() {
        if nodes[k].1 {
            let root = find(&mut up, k);
            *region.entry(root).or_insert(0.0) += nodes[k].2;
            land += nodes[k].2;
        }
    }
    let mut sizes: Vec<f64> = region.into_values().collect();
    sizes.sort_by(f64::total_cmp);
    let mut acc = 0.0;
    let median = sizes.iter().copied().find(|s| {
        acc += s;
        acc >= land * 0.5
    });
    (border / land, median.unwrap_or(0.0))
}

/// Equirectangular maps (binary PPM): `<path>-moisture.ppm` and `<path>-biome.ppm`, both with the
/// chains outlined; the moisture one with wind arrows.
fn climate_maps(p: &Planet, path: &str) {
    let (w, h) = (1600usize, 800usize);
    let px: Vec<(f64, bool, u8, f64)> = (0..w * h)
        .map(|k| {
            let d = look::pixel_dir(k % w, k / w, w, h);
            let face = face_of(d);
            let (a, b) = sphere_to_face_ab(face, d);
            let s = p.sample(d);
            (s.moisture, s.height_above_sea > 0.0, s.biome as u8, p.plates_ab(face, a, b).0)
        })
        .collect();
    for layer in ["moisture", "biome"] {
        let mut img: Vec<[u8; 3]> = (0..w * h)
            .map(|k| {
                let (m, land, biome, chain) = px[k];
                let edge = (chain > 0.25) != (px[k / w * w + (k % w + 1) % w].3 > 0.25) || (chain > 0.25) != (px[(k + w).min(w * h - 1)].3 > 0.25);
                if edge {
                    return [0, 0, 0];
                }
                let c = if !land {
                    [0.16, 0.31, 0.55]
                } else if layer == "biome" {
                    p.biome_color(biome).map(|v| v as f64)
                } else {
                    // Dry brown, middle pale, wet blue-green.
                    let t = (m / 0.5).clamp(-1.0, 1.0);
                    let (to, k) = if t < 0.0 { ([0.55, 0.33, 0.12], -t) } else { ([0.05, 0.45, 0.35], t) };
                    [0, 1, 2].map(|i| 0.92 + (to[i] - 0.92) * k)
                };
                c.map(|v| (v * 255.0) as u8)
            })
            .collect();
        if layer == "moisture"
            && let Some(wind) = &p.rain_model
        {
            for gy in (25..h).step_by(50) {
                for gx in (25..w).step_by(50) {
                    let d = look::pixel_dir(gx, gy, w, h);
                    let v = wind.wind(d);
                    let (e, _) = (v3(d.z, 0.0, -d.x).normalized(), ());
                    let north = d.cross(e);
                    let (dx, dy) = (v.dot(e), -v.dot(north));
                    for s in 0..24 {
                        let (x, y) = (gx as f64 + dx * s as f64, gy as f64 + dy * s as f64);
                        let dot = if s > 18 { 2 } else { 0 };
                        for ox in -dot..=dot {
                            for oy in -dot..=dot {
                                let (x, y) = (x as i64 + ox, y as i64 + oy);
                                if x >= 0 && y >= 0 && x < w as i64 && y < h as i64 {
                                    img[y as usize * w + x as usize] = [20, 20, 20];
                                }
                            }
                        }
                    }
                }
            }
        }
        let mut out = format!("P6 {w} {h} 255\n").into_bytes();
        out.extend(img.into_iter().flatten());
        std::fs::write(format!("{path}-{layer}.ppm"), out).unwrap();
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
    let seed = std::env::var("TERRAIN_SEED").map_or(1337, |s| s.parse().unwrap());
    let mut p = Planet::new(Recipe::for_planet_with(&text, seed, RADIUS_M, pieces).unwrap());
    p.ceiling_m = p.recipe.terrain_ceiling(ceilings.terrain_max);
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
    for (i, c) in p.canyons.list.iter().enumerate() {
        let d = c.course[c.course.len() / 2].0;
        println!("canyon {i}: {:.1} km, depth median {:.0} m max {:.0} m, floor {:.0} m, dry {:.0} %, rift {:.0} %, side canyons {}, mouth floor {:.0} m above sea, mid at {:.3},{:.3},{:.3}", c.length_m * 1e-3, c.median_depth_m, c.max_depth_m, c.floor_m, c.dry_share * 100.0, c.rift_share * 100.0, c.side_canyons, c.course[0].1 - p.sea, d.x, d.y, d.z);
    }
    println!("pieces {pieces:?}, ceiling {:.0} m", p.ceiling_m);
    println!("tallest above radius {:.0} m, above sea {:.0} m, p99 land above sea {:.0} m, sea {:.1} m", sh.max_above_radius_m, sh.max_above_sea_m, sh.p99_land_above_sea_m, p.sea);
    println!("plain {:.1} % of land, dry land {:.1} % (bake land {:.1} %), biomes present {}", sh.plain_share_land * 100.0, sh.land_share * 100.0, st.land_fraction_full * 100.0, sh.biomes_present);
    println!("land above 70 % of the cap: {:.2} %", 100.0 * high as f64 / land as f64);
    println!("biome share of land: {:?}", sh.biome_share_land.iter().map(|(k, v)| (*k, (v * 1000.0).round() / 10.0)).collect::<Vec<_>>());
    println!("quota misses: {:?}", st.quota_misses);
    println!("longest chains (length x mean width, km): {}", chains(&p).iter().take(3).map(|c| format!("{:.0} x {:.1}", c.0, c.1)).collect::<Vec<_>>().join(", "));
    if pieces.plates {
        chain_profiles(&p);
    }
    let (border, median) = confetti(&p);
    println!("biome borders on land {border:.2} km per km², median point of land lies in a region of {median:.1} km²");
    if args.get(2).is_some_and(|a| a == "climate") {
        climate_maps(&p, &args[3]);
        return;
    }
    if args.get(2).is_some_and(|a| a == "map") {
        map(&p, &args[3]);
        return;
    }
    if args.get(2).is_some_and(|a| a == "shape") {
        return;
    }
    println!("plates {:.0} ms, rain {:.0} ms", st.plates_ms, st.rain_ms);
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

    // One thread, the same directions at every run.
    let mut rng = Rng(0xD1B54A32D192ED03);
    let dirs: Vec<_> = (0..100_000).map(|_| rng.dir()).collect();
    let mut ns = Vec::new();
    for _ in 0..5 {
        let t = Instant::now();
        std::hint::black_box(dirs.iter().map(|&d| p.height_at(d)).sum::<f64>());
        ns.push(t.elapsed().as_secs_f64() * 1e9 / dirs.len() as f64);
    }
    println!("height sample: {:.0} ns (median of 5 passes)", percentile(&mut ns, 0.5));

    // Chunks with and without a canyon in them, at the depths a player flies and walks at.
    if let Some(c) = p.canyons.list.first().cloned() {
        for depth in [6u32, 8, 10] {
            let per = 1u32 << depth;
            let size = 2.0 / per as f64;
            let chunk = |d| {
                let face = face_of(d);
                let (a, b) = sphere_to_face_ab(face, d);
                let at = |x: f64| -1.0 + (((x + 1.0) / size) as u32).min(per - 1) as f64 * size;
                (face, at(a), at(b))
            };
            let timed = |list: &[(usize, f64, f64)]| {
                let mut ms: Vec<f64> = list
                    .iter()
                    .map(|&(face, a, b)| {
                        let t = Instant::now();
                        std::hint::black_box(p.build_chunk(face, a, b, size));
                        t.elapsed().as_secs_f64() * 1e3
                    })
                    .collect();
                (percentile(&mut ms, 0.5), percentile(&mut ms, 0.99))
            };
            let with: Vec<_> = p.canyons.list.iter().flat_map(|c| c.course.iter()).take(100).map(|&(d, _)| chunk(d)).collect();
            let without: Vec<_> = dirs.iter().filter(|&&d| !p.canyons.touches(d, RADIUS_M * size)).take(with.len()).map(|&d| chunk(d)).collect();
            let (w, n) = (timed(&with), timed(&without));
            println!("chunk depth {depth}: with a canyon median {:.2} p99 {:.2} ms, without median {:.2} p99 {:.2} ms ({} each), signature {:.1} km", w.0, w.1, n.0, n.1, with.len(), c.length_m * 1e-3);
        }
    }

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
