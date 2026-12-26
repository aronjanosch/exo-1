//! Times the bake and the chunk builds of the spike planet, and compares the ground with a saved
//! reference, so an optimisation shows its gain and that nothing moved.
//!
//! `cargo run --profile fast -p planet_core --example terrain_bench -- [--today] [--seed=N]
//!  [--bake=N] [--runs=N] [--no-chunks] [--places=A,B] [--depths=8,9] [--cache=DIR]
//!  [--save=FILE | --check=FILE]`
//!
//! On a machine that does other things, wall times mean little: `scripts/terrain-perf` counts
//! instructions and cycles instead.
use planet_core::chunk::ChunkOut;
use planet_core::layout::Code;
use planet_core::math::{face_of, sphere_to_face_ab, v3, V3};
use planet_core::{Ceilings, Pieces, Planet, Recipe};
use std::hint::black_box;
use std::io::{Read, Write};
use std::time::Instant;

const R: f64 = 30_000.0;
const ALL: &str = "relief,plates,rain,valleys,alpine,canyons,farmap,badlands,regions";

fn chunk_of(d: V3, depth: u32) -> (usize, f64, f64, f64) {
    let face = face_of(d);
    let (a, b) = sphere_to_face_ab(face, d);
    let n = f64::from(1u32 << depth);
    let size = 2.0 / n;
    let corner = |x: f64| ((x + 1.0) / size).floor().clamp(0.0, n - 1.0) * size - 1.0;
    (face, corner(a), corner(b), size)
}

/// A 4 x 4 block of chunks around `d`.
fn block(d: V3, depth: u32) -> Vec<(usize, f64, f64, f64)> {
    let (face, a, b, size) = chunk_of(d, depth);
    let fit = |x: f64| x.clamp(-1.0, 1.0 - 4.0 * size);
    let (a, b) = (fit(a - 2.0 * size), fit(b - 2.0 * size));
    (0..16).map(|i| (face, a + f64::from(i % 4) * size, b + f64::from(i / 4) * size, size)).collect()
}

/// The numbers a chunk is compared by: heights, vertices, colours.
fn numbers(c: &ChunkOut) -> [Vec<f32>; 3] {
    let flat3 = |v: &[[f32; 3]]| v.iter().flatten().copied().collect::<Vec<f32>>();
    let colours = c.colors.iter().chain(&c.rock).chain(&c.ground_b).flatten().copied().collect();
    let mut shape = flat3(&c.verts);
    shape.extend(flat3(&c.morph_delta));
    [c.heights.clone(), shape, colours]
}

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let has = |k: &str| args.iter().any(|a| a == k);
    let val = |k: &str| args.iter().find_map(|a| a.strip_prefix(k).map(str::to_owned));
    let num = |k: &str, d: usize| val(k).and_then(|v| v.parse().ok()).unwrap_or(d);
    let text = include_str!("../../../content/planet/hearth.json");
    let seed = num("--seed=", 1337) as i32;
    let make = || {
        let mut pieces = if has("--today") { Pieces::default() } else { Pieces::parse(ALL).unwrap() };
        pieces.coasts = has("--coasts");
        pieces.dunes = has("--dunes");
        pieces.borders = has("--borders");
        let mut p = Planet::new(Recipe::for_planet_with(text, seed, R, pieces).unwrap());
        p.ceiling_m = p.recipe.terrain_ceiling(Ceilings::with_atmosphere(R, 10_000.0).terrain_max);
        p
    };
    let cache = val("--cache=").map(std::path::PathBuf::from);
    let depths: Vec<u32> = val("--depths=").map_or(vec![4, 6, 7, 8, 9, 10], |v| v.split(',').map(|d| d.parse().unwrap()).collect());
    let mut p = make();
    for run in 0..num("--bake=", 1).max(1) {
        p = make();
        let t = Instant::now();
        let st = p.bake_with(0, cache.as_deref(), false);
        println!("bake {run}: {:.0} ms on {} threads", t.elapsed().as_secs_f64() * 1e3, st.threads);
        println!("  plates {:.0} macro {:.0} sea {:.0} rain {:.0} drainage {:.0} coarse {:.0} sites {:.0} stats {:.0}", st.plates_ms, st.macro_ms, st.sea_ms, st.rain_ms, st.drainage_ms, st.coarse_ms, st.sites_ms, st.stats_ms);
        println!("  {}", st.drainage_phases_ms.iter().map(|(k, v)| format!("{k} {v:.0}")).collect::<Vec<_>>().join(" | "));
    }

    let mut places: Vec<(String, V3)> = Vec::new();
    for code in [Code::Needles, Code::Mountains, Code::Basalt, Code::Badlands] {
        if let Some(s) = p.regions.spots(code).max_by(|a, b| a.2.total_cmp(&b.2)) {
            places.push((format!("{code:?}"), s.1));
        }
    }
    places.push(("Outside".into(), v3(0.3, 0.5, 0.8).normalized()));
    places.push(("Coast".into(), v3(1.0, 0.2, 0.6).normalized()));

    // The coasts' forms on seed 1337 (their `coast_*` spots), fixed so a run without coasts
    // builds the same chunks. Not in `--save`/`--check` unless asked for.
    if has("--forms") {
        places.push(("Cliff".into(), v3(0.237877, 0.544872, 0.804070).normalized()));
        places.push(("Fjord".into(), v3(0.591189, -0.159460, 0.790612).normalized()));
        // Deep in seed 1337's first dune sea (the `dunes` spot).
        places.push(("Dune".into(), v3(0.741433, 0.344366, 0.575925).normalized()));
    }

    if let Some(only) = val("--places=") {
        places.retain(|(n, _)| only.split(',').any(|o| o == n));
    }

    let mut reference: Vec<[Vec<f32>; 3]> = Vec::new();
    println!("ms per chunk   {}", depths.iter().map(|d| format!("d{d:<6}")).collect::<Vec<_>>().join(" "));
    if !has("--no-chunks") {
        for (name, d) in &places {
            let mut line = format!("{name:<14}");
            for &depth in &depths {
                let list = block(*d, depth);
                let mut best = f64::MAX;
                for _ in 0..num("--runs=", 5) {
                    let t = Instant::now();
                    for &(f, a, b, s) in &list {
                        black_box(p.build_chunk(f, a, b, s));
                    }
                    best = best.min(t.elapsed().as_secs_f64() * 1e3 / list.len() as f64);
                }
                line += &format!(" {best:<7.3}");
                for &(f, a, b, s) in list.iter().step_by(5) {
                    reference.push(numbers(&p.build_chunk(f, a, b, s)));
                }
            }
            println!("{line}");
        }
    }

    if has("--no-heights") {
        return;
    }
    // The exact ground: what one walks on.
    let points: Vec<V3> = (0..40_000)
        .map(|i| {
            let z = 1.0 - 2.0 * (f64::from(i) + 0.5) / 40_000.0;
            let (s, c) = (f64::from(i) * 2.399_963_229_728_653).sin_cos();
            let r = (1.0 - z * z).sqrt();
            v3(r * c, z, r * s)
        })
        .chain(places.iter().flat_map(|(_, d)| (0..2000).map(move |i| (*d + v3(f64::from(i % 50) * 3e-4, f64::from(i / 50) * 3e-4, 1e-4)).normalized())))
        .collect();
    let mut best = f64::MAX;
    let mut heights = Vec::new();
    for _ in 0..3 {
        let t = Instant::now();
        heights = points.iter().map(|&d| p.height_at(d) as f32).collect();
        best = best.min(t.elapsed().as_secs_f64() * 1e6 / points.len() as f64);
    }
    println!("height_at {best:.2} us | sea {:.4} | sites {} | rivers {} | lakes {} | formations {}", p.sea, p.sites.len(), p.rivers().len(), p.coarse.lakes.len(), p.formations.len());
    reference.push([heights, vec![p.sea as f32, p.sites.len() as f32, p.rivers().len() as f32], Vec::new()]);

    if let Some(file) = val("--save=") {
        let mut out = std::io::BufWriter::new(std::fs::File::create(&file).unwrap());
        for v in reference.iter().flatten() {
            out.write_all(&(v.len() as u32).to_le_bytes()).unwrap();
            v.iter().for_each(|x| out.write_all(&x.to_le_bytes()).unwrap());
        }
        println!("saved {file}");
    }
    if let Some(file) = val("--check=") {
        let mut bytes = Vec::new();
        std::fs::File::open(&file).unwrap().read_to_end(&mut bytes).unwrap();
        let mut words = bytes.chunks_exact(4).map(|b| [b[0], b[1], b[2], b[3]]);
        let mut ok = true;
        for (kind, name) in ["heights m", "shape m", "colours"].iter().enumerate() {
            let mut it = words.clone();
            let (mut off, mut count, mut moved, mut far) = (0.0f32, 0usize, 0usize, 0usize);
            for v in reference.iter().flat_map(|r| r.iter().enumerate()) {
                let n = u32::from_le_bytes(it.next().expect("reference too short")) as usize;
                assert_eq!(n, v.1.len(), "the reference has another shape");
                for x in v.1 {
                    let d = (f32::from_le_bytes(it.next().unwrap()) - x).abs();
                    if v.0 == kind {
                        off = off.max(d);
                        count += 1;
                        moved += usize::from(d != 0.0);
                        far += usize::from(d > 0.01);
                    }
                }
            }
            ok &= moved == 0;
            println!("check {name:<10}: max {off:.6}, {moved} of {count} moved, {far} by more than 0.01");
        }
        words.by_ref().for_each(drop);
        println!("{}", if ok { "IDENTICAL" } else { "DIFFERENT" });
    }
}
