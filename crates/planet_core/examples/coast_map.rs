//! The planet's coasts from above (spike 17): a map of the whole sphere and the numbers the
//! coast piece is judged by.
//!
//! `cargo run --profile fast -p planet_core --example coast_map -- --out=DIR [--seed=N]
//!  [--pieces=LIST]`
use planet_core::math::{face_of, sphere_to_face_ab, v3, V3};
use planet_core::{Ceilings, Pieces, Planet, Recipe};
use std::io::Write;

const R: f64 = 30_000.0;
const ALL: &str = "relief,plates,rain,valleys,alpine,canyons,farmap,badlands,regions";
const W: usize = 2048;
const H: usize = 1024;

#[derive(Clone, Copy)]
struct Px {
    sea: bool,
    lake: bool,
    above: f64,
    biome: u8,
}

fn dir(x: usize, y: usize) -> V3 {
    let lon = (x as f64 + 0.5) / W as f64 * std::f64::consts::TAU - std::f64::consts::PI;
    let lat = std::f64::consts::FRAC_PI_2 - (y as f64 + 0.5) / H as f64 * std::f64::consts::PI;
    v3(lat.cos() * lon.cos(), lat.sin(), lat.cos() * lon.sin())
}

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let val = |k: &str| args.iter().find_map(|a| a.strip_prefix(k).map(str::to_owned));
    let seed: i32 = val("--seed=").and_then(|v| v.parse().ok()).unwrap_or(1337);
    let out = std::path::PathBuf::from(val("--out=").expect("--out=DIR"));
    let pieces = Pieces::parse(&val("--pieces=").unwrap_or_else(|| ALL.into())).unwrap();
    let text = include_str!("../../../content/planet/hearth.json");
    let mut p = Planet::new(Recipe::for_planet_with(text, seed, R, pieces).unwrap());
    p.ceiling_m = p.recipe.terrain_ceiling(Ceilings::with_atmosphere(R, 10_000.0).terrain_max);
    let t = std::time::Instant::now();
    p.bake_with(0, None, false);
    println!("bake {:.0} ms, sea {:.2} m", t.elapsed().as_secs_f64() * 1e3, p.sea);

    let threads = std::thread::available_parallelism().map_or(1, |t| t.get());
    let p = &p;
    let px: Vec<Px> = std::thread::scope(|s| {
        let jobs: Vec<_> = (0..threads)
            .map(|k| {
                s.spawn(move || {
                    (k * H / threads..(k + 1) * H / threads)
                        .flat_map(|y| (0..W).map(move |x| (x, y)))
                        .map(|(x, y)| {
                            let d = dir(x, y);
                            let face = face_of(d);
                            let (a, b) = sphere_to_face_ab(face, d);
                            let (h, f) = p.height_ab(face, a, b, d);
                            let water = p.water_level_ab(face, a, b).unwrap_or(f64::MIN);
                            let above = h - p.sea;
                            Px { sea: above <= 0.0, lake: above > 0.0 && water > h, above, biome: p.biome_for(above, &f, p.stamp_height(d).1) }
                        })
                        .collect::<Vec<_>>()
                })
            })
            .collect();
        jobs.into_iter().flat_map(|j| j.join().unwrap()).collect()
    });

    let weight = |y: usize| ((std::f64::consts::FRAC_PI_2 - (y as f64 + 0.5) / H as f64 * std::f64::consts::PI).cos()).max(0.0);
    let pixel_m = std::f64::consts::TAU * R / W as f64;
    let area = |k: usize| weight(k / W) * pixel_m * (std::f64::consts::PI * R / H as f64);
    let total: f64 = (0..W * H).map(area).sum();
    let land: f64 = (0..W * H).filter(|&k| !px[k].sea).map(area).sum();
    println!("land share {:.1} %", land / total * 100.0);
    let mut biomes = std::collections::BTreeMap::<u8, f64>::new();
    for k in (0..W * H).filter(|&k| !px[k].sea) {
        *biomes.entry(px[k].biome).or_default() += area(k) / land;
    }
    println!("biomes on land: {}", biomes.iter().map(|(b, s)| format!("{b}: {:.1} %", s * 100.0)).collect::<Vec<_>>().join(", "));

    // Islands and pockets: connected areas of the raster (four neighbours, round in longitude).
    for (label, sea) in [("land", false), ("sea", true)] {
        let mut seen = vec![false; W * H];
        let mut sizes = Vec::new();
        let mut islets = Vec::new();
        for start in 0..W * H {
            if seen[start] || px[start].sea != sea {
                continue;
            }
            seen[start] = true;
            let (mut stack, mut size) = (vec![start], 0.0);
            while let Some(k) = stack.pop() {
                size += area(k);
                let (x, y) = (k % W, k / W);
                let mut next = vec![y * W + (x + 1) % W, y * W + (x + W - 1) % W];
                if y > 0 {
                    next.push(k - W);
                }
                if y + 1 < H {
                    next.push(k + W);
                }
                for n in next {
                    if !seen[n] && px[n].sea == sea {
                        seen[n] = true;
                        stack.push(n);
                    }
                }
            }
            sizes.push(size / 1e6);
            if (0.05..1.5).contains(&(size / 1e6)) {
                islets.push(dir(start % W, start / W));
            }
        }
        let below = |km2: f64| sizes.iter().filter(|&&s| s < km2).count();
        // Where the small islands crowd: a viewpoint for an archipelago.
        if !sea {
            let near = |c: V3| islets.iter().filter(|&&o| R * c.dot(o).clamp(-1.0, 1.0).acos() < 3000.0).count();
            if let Some(&c) = islets.iter().max_by_key(|&&c| near(c)) {
                println!("most islets (0.05 to 1.5 km²) within 3 km: {} at {:.6},{:.6},{:.6}", near(c), c.x, c.y, c.z);
            }
        }
        println!("{label} areas: {} in all, {} under 0.1 km², {} under 1 km²", sizes.len(), below(0.1), below(1.0));
    }

    // How far inland the shore biome (row 4) reaches: distance to the sea in pixels, on the raster.
    let mut dist = vec![f64::MAX; W * H];
    let mut queue = std::collections::VecDeque::new();
    for k in 0..W * H {
        if px[k].sea {
            dist[k] = 0.0;
            queue.push_back(k);
        }
    }
    while let Some(k) = queue.pop_front() {
        let (x, y) = (k % W, k / W);
        let across = pixel_m * weight(y).max(0.05);
        let along = std::f64::consts::PI * R / H as f64;
        let mut next = vec![(y * W + (x + 1) % W, across), (y * W + (x + W - 1) % W, across)];
        if y > 0 {
            next.push((k - W, along));
        }
        if y + 1 < H {
            next.push((k + W, along));
        }
        for (n, step) in next {
            if dist[k] + step < dist[n] - 1.0 {
                dist[n] = dist[k] + step;
                queue.push_back(n);
            }
        }
    }
    let tallest = |within: f64| (0..W * H).filter(|&k| !px[k].sea && dist[k] <= within).map(|k| px[k].above).fold(0.0, f64::max);
    println!("tallest over the sea: {:.0} m within 2 km of it, {:.0} m anywhere", tallest(2000.0), tallest(f64::MAX));
    std::fs::create_dir_all(&out).unwrap();
    std::fs::write(out.join("heights.f32"), px.iter().flat_map(|q| (q.above as f32).to_le_bytes()).collect::<Vec<_>>()).unwrap();
    std::fs::write(out.join("dist.f32"), dist.iter().flat_map(|&d| (d as f32).to_le_bytes()).collect::<Vec<_>>()).unwrap();
    let beach: f64 = (0..W * H).filter(|&k| !px[k].sea && px[k].biome == 4).map(area).sum();
    for m in [100.0, 300.0, 1000.0] {
        let far: f64 = (0..W * H).filter(|&k| !px[k].sea && px[k].biome == 4 && dist[k] > m).map(area).sum();
        println!("shore biome farther than {m} m from the sea: {:.1} % of it", far / beach.max(1.0) * 100.0);
    }

    // What decides where the coast runs: over 500 m across the shore, how much the continent
    // curve changes against everything else.
    let (mut curve, mut rest) = (Vec::new(), Vec::new());
    for k in (0..W * H).step_by(97) {
        let d = dir(k % W, k / W);
        if px[k].above.abs() > 3.0 {
            continue;
        }
        let (e, n) = planet_core::look::tangent_frame(d);
        for t in [e, n] {
            let at = |m: f64| {
                let q = planet_core::look::walk(d, t, m, R);
                let c = p.shape_offset(&p.fields_at(q));
                (c, p.height_at(q) - c)
            };
            let (a, b) = (at(-250.0), at(250.0));
            curve.push((a.0 - b.0).abs());
            rest.push((a.1 - b.1).abs());
        }
    }
    let median = |v: &mut Vec<f64>| {
        v.sort_by(f64::total_cmp);
        v.get(v.len() / 2).copied().unwrap_or(0.0)
    };
    println!("across 500 m at the shore ({} looks): continent curve changes {:.1} m (median), everything else {:.1} m", curve.len(), median(&mut curve), median(&mut rest));
    let stats = p.shape_stats(20_000, 0);
    println!("shape_stats: land {:.1} %, plains {:.1} % of land", stats.land_share * 100.0, stats.plain_share_land * 100.0);
    for (spot, centre, area_m2) in [planet_core::layout::Code::Mountains, planet_core::layout::Code::Needles, planet_core::layout::Code::Basalt, planet_core::layout::Code::Badlands].into_iter().flat_map(|c| p.regions.spots(c).map(move |(s, c2, a)| ((c, s), c2, a))) {
        println!("region {:?} at {:.4} {:.4} {:.4}, {:.1}", spot, centre.x, centre.y, centre.z, area_m2);
    }

    std::fs::create_dir_all(&out).unwrap();
    let mut file = std::io::BufWriter::new(std::fs::File::create(out.join("map.ppm")).unwrap());
    write!(file, "P6\n{W} {H}\n255\n").unwrap();
    for q in &px {
        let c = if q.sea {
            let deep = (-q.above / 60.0).clamp(0.0, 1.0);
            [0.16 - 0.11 * deep, 0.42 - 0.26 * deep, 0.55 - 0.25 * deep]
        } else if q.lake {
            [0.3, 0.55, 0.75]
        } else {
            let base = p.biome_color(q.biome).map(f64::from);
            let lift = 0.85 + (q.above / 400.0).clamp(0.0, 0.4);
            base.map(|v| v * lift)
        };
        file.write_all(&c.map(|v| (v.clamp(0.0, 1.0) * 255.0) as u8)).unwrap();
    }
    if p.coarse.shore.is_empty() {
        return;
    }
    // The shore field: the type in colour near the shore (low green, beach yellow, cliff red,
    // fjord violet), the distance as shade.
    let mut file = std::io::BufWriter::new(std::fs::File::create(out.join("type.ppm")).unwrap());
    write!(file, "P6\n{W} {H}\n255\n").unwrap();
    let mut length = [0.0f64; 4];
    for (k, q) in px.iter().enumerate() {
        let d = dir(k % W, k / W);
        let face = face_of(d);
        let (a, b) = sphere_to_face_ab(face, d);
        let s = p.coarse.shore.at(face, a, b);
        let low = (1.0 - s.beach - s.cliff - s.fjord).max(0.0);
        let shade = 0.35 + 0.65 * (1.0 - (s.dist_m.abs() / planet_core::coast::REACH_M)).powi(2);
        let mut c = if q.sea { [0.08, 0.2, 0.36].map(|v| v * (1.6 - shade)) } else { [0.55, 0.55, 0.55].map(|v| v * shade) };
        if s.dist_m.abs() < 260.0 {
            let colours = [[0.2, 0.75, 0.3], [1.0, 0.9, 0.2], [0.9, 0.15, 0.1], [0.6, 0.2, 0.9]];
            let weights = [low, s.beach, s.cliff, s.fjord];
            c = [0, 1, 2].map(|i| (0..4).map(|t| colours[t][i] * weights[t]).sum::<f64>());
            for t in 0..4 {
                length[t] += weights[t] * area(k);
            }
        }
        file.write_all(&c.map(|v| (v.clamp(0.0, 1.0) * 255.0) as u8)).unwrap();
    }
    let all: f64 = length.iter().sum::<f64>().max(1.0);
    println!("shore by type: low {:.0} %, beach {:.0} %, cliff {:.0} %, fjord {:.0} %", length[0] / all * 100.0, length[1] / all * 100.0, length[2] / all * 100.0, length[3] / all * 100.0);
}
