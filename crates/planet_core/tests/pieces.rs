use planet_core::*;
use std::path::{Path, PathBuf};

const HEARTH: &str = include_str!("../../../content/planet/hearth.json");
const RADIUS_M: f64 = 30_000.0;
const CEILING_M: f64 = 1000.0;
const RELIEF: Pieces = Pieces { relief: true };

fn baked(text: &str, pieces: Pieces, ceiling: f64, threads: usize, cache: Option<&Path>) -> (Planet, BakeStats) {
    let text = text.replace("\"resolution\": 512", "\"resolution\": 128");
    let mut p = Planet::new(Recipe::for_planet_with(&text, 1337, RADIUS_M, pieces).unwrap());
    p.ceiling_m = ceiling;
    let st = p.bake_with(threads, cache, false);
    (p, st)
}

fn dir(name: &str) -> PathBuf {
    let d = PathBuf::from(env!("CARGO_TARGET_TMPDIR")).join("pieces-cache").join(name);
    let _ = std::fs::remove_dir_all(&d);
    d
}

#[test]
fn a_switched_off_piece_leaves_the_planet_alone() {
    // The same recipe without any piece data: what the planet was before the pieces.
    let from = HEARTH.find("\"pieces\":").unwrap();
    let to = HEARTH.find("\"shape\":").unwrap();
    let before = format!("{}{}", &HEARTH[..from], &HEARTH[to..]);
    let (a, _) = baked(&before, Pieces::default(), CEILING_M, 0, None);
    let (b, _) = baked(HEARTH, Pieces::default(), CEILING_M, 0, None);
    assert_eq!(a.coarse.hash(), b.coarse.hash());
    assert_eq!(a.build_chunk(2, -0.3, 0.1, 0.0625).hash(), b.build_chunk(2, -0.3, 0.1, 0.0625).hash());
    assert_ne!(b.coarse.hash(), baked(HEARTH, RELIEF, CEILING_M, 0, None).0.coarse.hash(), "the switch does something");
}

#[test]
fn a_switched_on_piece_is_deterministic_and_its_heights_are_finite() {
    let d = dir("deterministic");
    let (a, _) = baked(HEARTH, RELIEF, CEILING_M, 1, None);
    let (b, st) = baked(HEARTH, RELIEF, CEILING_M, 0, Some(&d));
    assert!(!st.coarse_from_cache);
    let (c, st) = baked(HEARTH, RELIEF, CEILING_M, 0, Some(&d));
    assert!(st.coarse_from_cache);
    let chunk = a.build_chunk(2, -0.3, 0.1, 0.0625).hash();
    for p in [&b, &c] {
        assert_eq!(a.coarse.hash(), p.coarse.hash());
        assert_eq!(chunk, p.build_chunk(2, -0.3, 0.1, 0.0625).hash());
    }
    for face in 0..6 {
        for j in 0..=40 {
            for i in 0..=40 {
                let d = cube_to_sphere(face, i as f64 / 20.0 - 1.0, j as f64 / 20.0 - 1.0);
                let h = a.height_at(d);
                assert!(h.is_finite() && h < CEILING_M, "{h} at {d:?}");
            }
        }
    }
}

#[test]
fn a_changed_switch_never_reads_the_old_bake() {
    let d = dir("switch");
    let run = |pieces, ceiling| baked(HEARTH, pieces, ceiling, 0, Some(&d)).1.coarse_from_cache;
    assert!(!run(Pieces::default(), CEILING_M));
    assert!(!run(RELIEF, CEILING_M), "off, then on");
    assert!(!run(RELIEF, 900.0), "another ceiling: the cached sites hold ground heights");
    assert!(run(RELIEF, CEILING_M));
    assert!(run(Pieces::default(), CEILING_M));
}

#[test]
fn an_unknown_piece_is_refused() {
    assert_eq!(Pieces::parse("relief"), Ok(RELIEF));
    assert_eq!(Pieces::parse(""), Ok(Pieces::default()));
    assert!(Pieces::parse("relief,plate").is_err());
}
