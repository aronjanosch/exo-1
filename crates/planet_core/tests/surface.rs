//! Surface data (spike 15 Q): whole, valid, the same near and far, the same every time.

use planet_core::farmap::cube_dir;
use planet_core::math::{v3, V3};
use planet_core::surface::{rock, Surface};
use planet_core::{chunk, math, Ceilings, Pieces, Planet, Recipe};

const ALL: &str = "relief,plates,rain,valleys,alpine,canyons,farmap,badlands,regions";

fn planet() -> Planet {
    let text = include_str!("../../../content/planet/hearth.json");
    let mut p = Planet::new(Recipe::for_planet_with(text, 1337, 30_000.0, Pieces::parse(ALL).unwrap()).unwrap());
    p.ceiling_m = p.recipe.terrain_ceiling(Ceilings::with_atmosphere(30_000.0, 10_000.0).terrain_max);
    p.bake_with(4, None, false);
    p
}

/// The leaf chunk of `depth` holding `d`.
fn chunk_at(d: V3, depth: u8) -> (usize, f64, f64, f64) {
    let face = math::face_of(d);
    let (mut a, mut b, mut size) = (-1.0, -1.0, 2.0);
    for _ in 0..depth {
        size /= 2.0;
        let mut best = (f64::MIN, a, b);
        for (i, j) in [(0.0, 0.0), (1.0, 0.0), (0.0, 1.0), (1.0, 1.0)] {
            let (x, y) = (a + i * size, b + j * size);
            let c = math::cube_to_sphere(face, x + size / 2.0, y + size / 2.0).dot(d);
            if c > best.0 {
                best = (c, x, y);
            }
        }
        (a, b) = (best.1, best.2);
    }
    (face, a, b, size)
}

/// The channels that depend on the place alone, as bytes: rock, moisture, temperature,
/// wetness, biome pair and share, height above water, bed offset.
fn placed(words: [u32; 4]) -> [u8; 11] {
    let [r, _, k, m] = words.map(u32::to_le_bytes);
    [r[0], r[1], r[2], r[3], k[0], k[1], k[2], m[0], m[1], m[2], m[3]]
}

/// One code of difference is the stated precision; the biome ids must be equal.
fn close(a: [u8; 11], b: [u8; 11]) -> bool {
    a[7] == b[7] && a.iter().zip(&b).all(|(x, y)| x.abs_diff(*y) <= 1)
}

fn check(planet: &Planet, words: [u32; 4]) {
    let [r, c, _, m] = words.map(u32::to_le_bytes);
    assert_eq!(r.iter().map(|&v| v as u32).sum::<u32>(), 255, "rock weights");
    assert!(c.iter().map(|&v| v as u32).sum::<u32>() <= 255, "cover weights");
    let s = Surface::unpack(words);
    assert!((s.cover.iter().sum::<f32>() - 1.0).abs() < 1e-5);
    for id in [m[0] & 15, m[0] >> 4] {
        assert!(planet.recipe.biomes.iter().any(|b| b.id == id), "biome {id}");
    }
}

#[test]
fn surface_is_whole_and_the_same_near_far_and_again() {
    let p = planet();

    // Ids in data: stable, named, and the code's numbers.
    let names: Vec<(u8, &str)> = p.recipe.rock_types.iter().map(|r| (r.id, r.name.as_str())).collect();
    assert_eq!(names, [(0, "sediment"), (1, "granite"), (2, "basalt"), (3, "slate")]);
    assert_eq!(names.len(), rock::COUNT);
    assert!(p.recipe.biomes.iter().all(|b| !b.name.is_empty() && b.id < 16));

    // Near: chunk vertices against the function, in every region and between them.
    let mut places: Vec<V3> = p.regions.list.iter().map(|r| r.centre).collect();
    places.push(p.badlands.centre);
    places.extend([v3(1.0, 0.2, 0.1), v3(-0.3, 0.9, 0.2), v3(0.1, -0.4, -1.0)].map(V3::normalized));
    let (mut compared, mut ties) = (0, 0);
    for &place in &places {
        for depth in [6u8, 10] {
            let (face, a, b, size) = chunk_at(place, depth);
            let out = p.build_chunk(face, a, b, size);
            assert_eq!(out.surface.len(), chunk::M * chunk::M);
            out.surface.iter().for_each(|&w| check(&p, w));
            let again = p.build_chunk(face, a, b, size);
            assert_eq!((&out.surface, &out.river), (&again.surface, &again.river), "the same every time");
            if let Some((w, _)) = &out.inland_water {
                assert_eq!(out.river.len(), w.len(), "one datum per water vertex");
            }
            let step = size / chunk::GRID as f64;
            for j in (1..=chunk::GRID + 1).step_by(5) {
                for i in (1..=chunk::GRID + 1).step_by(5) {
                    // The vertex's own direction, as the chunk computes it.
                    let dir = math::cube_to_sphere(face, a + (i as f64 - 1.0) * step, b + (j as f64 - 1.0) * step);
                    let (near, here) = (placed(out.surface[j * chunk::M + i]), placed(p.surface_at(dir).pack()));
                    compared += 1;
                    if !close(near, here) {
                        // Two biomes tied for second place: a last bit decides which.
                        let mut same_but_pair = near;
                        same_but_pair[7] = here[7];
                        assert!(near[7] & 15 == here[7] & 15 && close(same_but_pair, here), "{near:?} {here:?}");
                        ties += 1;
                    }
                }
            }
        }
    }
    assert!(ties * 100 <= compared, "{ties} of {compared} vertices with a tied second biome");

    // Far: the maps' texels against the function at their middles.
    let n = 32;
    let far = p.far_maps(n, 4);
    assert_eq!(far.surface.len(), 6 * n * n * 16);
    let word = |plane: usize, face: usize, x: usize, y: usize| {
        let k = ((plane * 6 + face) * n * n + y * n + x) * 4;
        u32::from_le_bytes(far.surface[k..k + 4].try_into().unwrap())
    };
    let at = |k: usize| (k as f64 + 0.5) * 2.0 / n as f64 - 1.0;
    for face in 0..6 {
        for y in (0..n).step_by(3) {
            for x in (0..n).step_by(3) {
                let words = [0, 1, 2, 3].map(|plane| word(plane, face, x, y));
                check(&p, words);
                let here = p.surface_at(cube_dir(face, at(x), at(y))).pack();
                assert!(close(placed(words), placed(here)), "face {face} {x} {y}: {:?} {:?}", placed(words), placed(here));
            }
        }
    }
    assert!(p.far_maps(n, 1).surface == far.surface, "the same on any number of threads");

    // Rivers: a flow, a direction of length one, a width; flags only on flowing water.
    let (mut flowing, mut rapids) = (0, 0);
    for i in 0..p.rivers().len().min(400) {
        let (face, a, b, size) = chunk_at(p.river_point(i, 0.5), 9);
        for words in p.build_chunk(face, a, b, size).river {
            let [f, g] = words.map(u32::to_le_bytes);
            let flags = g[3];
            if flags & 1 == 1 {
                let flow = f.map(|v| v as i8 as f64 / 127.0);
                let length = (flow[0] * flow[0] + flow[1] * flow[1] + flow[2] * flow[2]).sqrt();
                assert!((length - 1.0).abs() < 0.03, "flow of length {length}");
                assert!(g[1] > 0 && g[2] as f64 * 0.25 <= g[1] as f64, "width {} bank {}", g[1], g[2]);
                flowing += 1;
                rapids += usize::from(flags & 2 != 0);
            } else {
                assert_eq!((flags, f[3]), (0, 0), "still water flows");
            }
        }
    }
    assert!(flowing > 0 && rapids < flowing, "{flowing} river vertices, {rapids} rapid");
}
