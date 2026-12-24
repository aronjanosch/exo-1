use planet_core::farmap::{cube_dir, with_mips, FarMaps};
use planet_core::*;
use std::path::PathBuf;

const HEARTH: &str = include_str!("../../../content/planet/hearth.json");
const RADIUS_M: f64 = 30_000.0;
const N: usize = 64;

fn planet(pieces: &str) -> Planet {
    let text = HEARTH.replace("\"resolution\": 512", "\"resolution\": 128");
    let mut p = Planet::new(Recipe::for_planet_with(&text, 1337, RADIUS_M, Pieces::parse(pieces).unwrap()).unwrap());
    p.ceiling_m = 1000.0;
    p.bake_with(0, None, false);
    p
}

fn scratch() -> PathBuf {
    let dir = std::env::temp_dir().join(format!("exo-farmap-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    dir
}

fn decoded(t: &[u8]) -> V3 {
    let f = |b: u8| b as f64 / 255.0 * 2.0 - 1.0;
    v3(f(t[0]), f(t[1]), f(t[2]))
}

fn texel(data: &[u8], face: usize, x: usize, y: usize) -> &[u8] {
    let at = (face * N * N + y * N + x) * 4;
    &data[at..at + 4]
}

fn centre(k: usize) -> f64 {
    (k as f64 + 0.5) * 2.0 / N as f64 - 1.0
}

#[test]
fn a_face_s_direction_is_on_that_face() {
    for face in 0..6 {
        for (u, v) in [(0.0, 0.0), (0.99, -0.99), (-0.99, 0.5)] {
            assert_eq!(face_of(cube_dir(face, u, v)), face, "face {face} at {u}, {v}");
        }
    }
}

#[test]
fn normals_are_unit_and_point_out_and_the_cube_s_edges_show_no_step() {
    let p = planet("relief,plates,rain,farmap");
    let m = p.far_maps(N, 0);
    assert_eq!((m.color.len(), m.normal.len()), (6 * N * N * 4, 6 * N * N * 4));
    for face in 0..6 {
        for y in 0..N {
            for x in 0..N {
                let n = decoded(texel(&m.normal, face, x, y));
                assert!((n.length() - 1.0).abs() < 0.03 && n.dot(cube_dir(face, centre(x), centre(y))) > 0.0, "face {face} at {x}, {y}: {n:?}");
            }
        }
    }
    // A texel and its neighbour across an edge differ no more than neighbours inside a face do: a
    // face laid out the wrong way round would jump.
    let step = |a: (usize, usize, usize), b: (usize, usize, usize)| {
        let diff = |d: &[u8]| texel(d, a.0, a.1, a.2).iter().zip(texel(d, b.0, b.1, b.2)).map(|(x, y)| x.abs_diff(*y) as f64).sum::<f64>();
        diff(&m.color) + diff(&m.normal)
    };
    let (mut across, mut crossings, mut inside, mut steps) = (0.0, 0, 0.0, 0);
    for face in 0..6 {
        for k in 1..N - 1 {
            let past = 1.0 + 1.0 / N as f64;
            for (x, y, u, v) in [(0, k, -past, centre(k)), (N - 1, k, past, centre(k)), (k, 0, centre(k), -past), (k, N - 1, centre(k), past)] {
                let d = cube_dir(face, u, v);
                let other = face_of(d);
                assert_ne!(other, face);
                let (a, b) = (0..N * N)
                    .map(|i| (i % N, i / N))
                    .max_by(|a, b| cube_dir(other, centre(a.0), centre(a.1)).dot(d).total_cmp(&cube_dir(other, centre(b.0), centre(b.1)).dot(d)))
                    .unwrap();
                across += step((face, x, y), (other, a, b));
                crossings += 1;
            }
            inside += step((face, k, N / 2), (face, k + 1, N / 2)) + step((face, N / 2, k), (face, N / 2, k + 1));
            steps += 2;
        }
    }
    let (across, inside) = (across / crossings as f64, inside / steps as f64);
    assert!(across < inside * 1.3, "mean step across an edge {across:.1}, inside a face {inside:.1}");
}

#[test]
fn the_maps_are_the_same_on_any_thread_count_and_out_of_the_cache() {
    let p = planet("farmap");
    let one = p.far_maps(N, 1);
    let dir = scratch();
    let (baked, from_cache) = p.far_maps_cached(N, Some(&dir), 3);
    assert!(!from_cache);
    assert!(one.color == baked.color && one.normal == baked.normal);
    let (loaded, from_cache) = p.far_maps_cached(N, Some(&dir), 3);
    assert!(from_cache && loaded.color == one.color && loaded.normal == one.normal);

    let key = p.far_key(N);
    let mut bytes = one.encode(key);
    assert!(FarMaps::decode(&bytes, key ^ 1).is_none(), "another key");
    assert!(FarMaps::decode(&bytes[..bytes.len() / 2], key).is_none(), "half a file");
    bytes[100] ^= 1;
    assert!(FarMaps::decode(&bytes, key).is_none(), "a flipped bit");
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn the_switch_changes_no_ground() {
    for (on, off) in [("farmap", ""), ("relief,plates,rain,farmap", "relief,plates,rain")] {
        let (a, b) = (planet(on), planet(off));
        assert_eq!(a.coarse.hash(), b.coarse.hash());
        assert_eq!(a.build_chunk(2, -0.3, 0.1, 0.0625).hash(), b.build_chunk(2, -0.3, 0.1, 0.0625).hash());
    }
}

#[test]
fn every_face_keeps_its_mips_together() {
    let level0: Vec<u8> = (0..6u8).flat_map(|face| vec![face * 40; 4 * 4 * 4]).collect();
    let (data, levels) = with_mips(&level0, 4);
    assert_eq!(levels, 3);
    let per_face = (16 + 4 + 1) * 4;
    assert_eq!(data.len(), 6 * per_face);
    for (face, chunk) in data.chunks(per_face).enumerate() {
        assert!(chunk.iter().all(|&b| b == face as u8 * 40));
    }
}
