//! Piece `regions` (spike 15): every river runs from its source to the sea, a lake or a dry
//! sink, never uphill, and its water stays between its banks.

use planet_core::drainage::Mouth;
use planet_core::math::{face_of, sphere_to_face_ab};
use planet_core::{look, Ceilings, Pieces, Planet, Recipe};

fn check(seed: i32) {
    let text = include_str!("../../../content/planet/hearth.json");
    let pieces = Pieces::parse("relief,plates,rain,valleys,alpine,canyons,badlands,regions").unwrap();
    let mut p = Planet::new(Recipe::for_planet_with(text, seed, 30_000.0, pieces).unwrap());
    p.ceiling_m = p.recipe.terrain_ceiling(Ceilings::with_atmosphere(30_000.0, 10_000.0).terrain_max);
    p.bake_with(4, None, false);
    let rivers = p.rivers();
    assert!(rivers.len() > 100, "seed {seed}: {} rivers", rivers.len());

    for (i, r) in rivers.iter().enumerate() {
        match r.next {
            Mouth::River(j) => {
                let n = &rivers[j as usize];
                // (A stretch a canyon has dried carries nothing: its bed may be uneven.)
                assert!(r.wet == 0.0 && n.wet == 0.0 || n.bed_m <= r.bed_m + 0.01, "seed {seed}: river {i}'s bed runs uphill, {} to {}", r.bed_m, n.bed_m);
                assert!(r.wet < 1.0 || n.wet < 1.0 || n.level_m <= r.level_m + 0.01, "seed {seed}: river {i} runs uphill, {} to {}", r.level_m, n.level_m);
            }
            Mouth::Lake(_) | Mouth::Sea | Mouth::Sink(_) => {}
        }
        // Following it down ends somewhere.
        let mut at = i;
        for step in 0.. {
            assert!(step <= rivers.len(), "seed {seed}: river {i} runs in a circle");
            match rivers[at].next {
                Mouth::River(j) => at = j as usize,
                _ => break,
            }
        }
    }

    // Across the channel at many places: beyond the water's edge the ground stands above it.
    let (mut seen, mut over) = (0, Vec::new());
    for i in (0..rivers.len()).step_by(rivers.len() / 400) {
        if !matches!(rivers[i].next, Mouth::River(_)) {
            continue;
        }
        let (at, ahead) = (p.river_point(i, 0.5), p.river_point(i, 0.6));
        let across = at.cross(ahead - at).normalized();
        for side in [-1.0, 1.0] {
            // Out until the water ends: there the bank is at least as high as the water was.
            let mut level = None;
            for k in 0..160 {
                let d = look::walk(at, across * side, 0.1 + k as f64, 30_000.0);
                let face = face_of(d);
                let (a, b) = sphere_to_face_ab(face, d);
                let h = p.height_at(d);
                let water = p.water_level_ab(face, a, b).filter(|&w| w > h);
                match (level, water) {
                    (_, Some(w)) => level = Some(w),
                    (Some(w), None) => {
                        seen += 1;
                        if h < w - 0.6 {
                            over.push((i, w - h));
                        }
                        break;
                    }
                    (None, None) if k > 30 => break,
                    _ => {}
                }
            }
        }
    }
    assert!(seen > 200, "seed {seed}: {seen} banks seen");
    assert!(over.len() * 100 <= seen, "seed {seed}: water stands above its bank at {} of {seen}: {:?}", over.len(), &over[..over.len().min(8)]);
}

#[test]
fn rivers_end_and_stay_in_their_beds_1337() {
    check(1337);
}

#[test]
fn rivers_end_and_stay_in_their_beds_7() {
    check(7);
}

#[test]
fn rivers_end_and_stay_in_their_beds_1338() {
    check(1338);
}
