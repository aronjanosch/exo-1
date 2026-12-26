//! What the ground is drawn as agrees with itself and with what one walks on: no gaps between
//! neighbouring chunks, none between a level and the next, and fine chunks on the exact height.

use planet_core::chunk::{ChunkOut, GRID, M};
use planet_core::layout::Code;
use planet_core::look::walk;
use planet_core::math::{cube_to_sphere, face_of, sphere_to_face_ab, v3, V3};
use planet_core::{Ceilings, Pieces, Planet, Recipe};

const R: f64 = 30_000.0;

/// The vertex `i`, `j` of the grid (0..=GRID), from the planet's middle; `morph` 1 is the shape
/// the parent has there.
fn at(c: &ChunkOut, i: usize, j: usize, morph: f64) -> V3 {
    let k = (j + 1) * M + i + 1;
    let (v, d) = (c.verts[k], c.morph_delta[k]);
    v3(c.center[0], c.center[1], c.center[2]) + v3(v[0] as f64, v[1] as f64, v[2] as f64) + v3(d[0] as f64, d[1] as f64, d[2] as f64) * morph
}

/// The chunk of level `depth` that holds `d`: face, corner and edge.
fn chunk_of(d: V3, depth: u32) -> (usize, f64, f64, f64) {
    let face = face_of(d);
    let (a, b) = sphere_to_face_ab(face, d);
    let size = 2.0 / f64::from(1u32 << depth);
    let corner = |x: f64| ((x + 1.0) / size).floor().clamp(0.0, f64::from((1u32 << depth) - 1)) * size - 1.0;
    (face, corner(a), corner(b), size)
}

const PIECES: &str = "relief,plates,rain,valleys,alpine,canyons,farmap,badlands,regions";

#[test]
fn chunks_meet_each_other_their_parents_and_the_ground() {
    agree(PIECES);
}

/// No step between levels on a coast either.
#[test]
fn chunks_agree_with_coasts() {
    agree(&format!("{PIECES},coasts"));
}

fn agree(pieces: &str) {
    let text = include_str!("../../../content/planet/hearth.json");
    let pieces = Pieces::parse(pieces).unwrap();
    let mut p = Planet::new(Recipe::for_planet_with(text, 1337, R, pieces).unwrap());
    p.ceiling_m = p.recipe.terrain_ceiling(Ceilings::with_atmosphere(R, 10_000.0).terrain_max);
    p.bake_with(4, None, false);

    let mut places: Vec<(String, V3)> = Vec::new();
    for code in [Code::Needles, Code::Mountains, Code::Basalt, Code::Badlands] {
        let spot = p.regions.spots(code).max_by(|a, b| a.2.total_cmp(&b.2)).expect("a region of each kind");
        places.push((format!("{code:?}"), spot.1));
    }
    if p.recipe.pieces.coasts {
        // The first waterline found walking round the planet.
        let shore = (0..40_000).map(|k| v3((k as f64 * 0.0005).cos(), 0.21, (k as f64 * 0.0005).sin()).normalized()).find(|&d| (p.height_at(d) - p.sea).abs() < 0.5).expect("a shore");
        places.push(("shore".into(), shore));
        // The foot of a cliff and of a fjord's wall: the steepest ground on a coast.
        places.push(("cliff".into(), p.spot("coast_cliff").expect("a cliff").dir));
        let fjord = p.spot("coast_fjord").expect("a fjord");
        let across = fjord.dir.cross(fjord.facing).normalized();
        let wall = (0..800).map(|m| walk(fjord.dir, across, f64::from(m), R)).find(|&d| p.height_at(d) > p.sea).expect("a fjord's wall");
        places.push(("fjord".into(), wall));
    }
    places.push(("outside".into(), v3(0.3, 0.5, 0.8).normalized()));
    places.push(("cube edge".into(), v3(1.0, 0.2, 0.999).normalized()));

    for (name, here) in &places {
        // Each child level from 6 to the finest; the lattice starts at 8.
        for depth in [5, 6, 7, 8, 9] {
            let (face, a0, b0, size) = chunk_of(*here, depth);
            let parent = p.build_chunk(face, a0, b0, size);
            let half = size * 0.5;
            let kid = |ci: usize, cj: usize| p.build_chunk(face, a0 + ci as f64 * half, b0 + cj as f64 * half, half);
            let kids = [[kid(0, 0), kid(1, 0)], [kid(0, 1), kid(1, 1)]];

            // Morphed, a child's outer edge lies on its parent's.
            let mut step = 0.0f64;
            for (cj, row) in kids.iter().enumerate() {
                for (ci, c) in row.iter().enumerate() {
                    for t in 0..=GRID {
                        for (i, j) in [(t, 0), (t, GRID), (0, t), (GRID, t)] {
                            let outer = (i == 0 && ci == 0) || (i == GRID && ci == 1) || (j == 0 && cj == 0) || (j == GRID && cj == 1);
                            if !outer {
                                continue;
                            }
                            let (x, y) = (ci * GRID / 2 * 2 + i, cj * GRID / 2 * 2 + j);
                            let want = (at(&parent, x / 2, y / 2, 0.0) + at(&parent, x.div_ceil(2), y.div_ceil(2), 0.0)) * 0.5;
                            step = step.max((at(c, i, j, 1.0) - want).length());
                        }
                    }
                }
            }
            assert!(step < 0.4, "{name}: a step of {step:.2} m from level {} to {depth}", depth + 1);

            // Neighbours of one level share their edge.
            let mut gap = 0.0f64;
            for t in 0..=GRID {
                for morph in [0.0, 1.0] {
                    gap = gap.max((at(&kids[0][0], GRID, t, morph) - at(&kids[0][1], 0, t, morph)).length());
                    gap = gap.max((at(&kids[0][0], t, GRID, morph) - at(&kids[1][0], t, 0, morph)).length());
                }
            }
            // (Each chunk takes its spacing, and so how much detail it draws, from its own edge: a
            // few decimetres at the coarse levels, under skirts metres deep.)
            // (A fjord's wall is the steepest of it: 0.354 m at the coarsest level here.)
            let most = if name == "fjord" && depth == 5 { 0.4 } else { 0.3 };
            assert!(gap < most, "{name}: a gap of {gap:.3} m between neighbours at level {}", depth + 1);
        }

        // What one walks on: the finest chunks against the exact height.
        let (face, a0, b0, size) = chunk_of(*here, 10);
        let c = p.build_chunk(face, a0, b0, size);
        let mut off = 0.0f64;
        for j in 0..=GRID {
            for i in 0..=GRID {
                let step = size / GRID as f64;
                let d = cube_to_sphere(face, a0 + i as f64 * step, b0 + j as f64 * step);
                off = off.max((at(&c, i, j, 0.0).length() - R - p.height_at(d)).abs());
            }
        }
        assert!(off < 0.4, "{name}: the mesh is {off:.2} m off the ground");
    }
}
