use planet_core::*;
use std::path::{Path, PathBuf};

const HEARTH: &str = include_str!("../../../content/planet/hearth.json");
const RADIUS_M: f64 = 30_000.0;
const CEILING_M: f64 = 1000.0;
const RELIEF: Pieces = Pieces { cinder: false, islands: false, relief: true, plates: false, rain: false, valleys: false, alpine: false, canyons: false, badlands: false, regions: false, farmap: false, coasts: false, dunes: false, borders: false };
const PLATES: Pieces = Pieces { cinder: false, islands: false, relief: true, plates: true, rain: false, valleys: false, alpine: false, canyons: false, badlands: false, regions: false, farmap: false, coasts: false, dunes: false, borders: false };
const RAIN: Pieces = Pieces { cinder: false, islands: false, relief: true, plates: true, rain: true, valleys: false, alpine: false, canyons: false, badlands: false, regions: false, farmap: false, coasts: false, dunes: false, borders: false };
const VALLEYS: Pieces = Pieces { cinder: false, islands: false, relief: true, plates: true, rain: true, valleys: true, alpine: false, canyons: false, badlands: false, regions: false, farmap: false, coasts: false, dunes: false, borders: false };
const COASTS: Pieces = Pieces { cinder: false, islands: false, relief: true, plates: true, rain: true, valleys: false, alpine: false, canyons: false, badlands: false, regions: false, farmap: false, coasts: true, dunes: false, borders: false };
const CANYONS: Pieces = Pieces { cinder: false, islands: false, relief: true, plates: true, rain: true, valleys: true, alpine: true, canyons: true, badlands: false, regions: false, farmap: false, coasts: false, dunes: false, borders: false };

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
fn switched_on_pieces_are_deterministic_and_their_heights_finite() {
    for (name, pieces) in [("relief", RELIEF), ("plates", PLATES), ("rain", RAIN), ("valleys", VALLEYS), ("canyons", CANYONS), ("coasts", COASTS)] {
        let d = dir(name);
        let (a, _) = baked(HEARTH, pieces, CEILING_M, 1, None);
        let (b, st) = baked(HEARTH, pieces, CEILING_M, 0, Some(&d));
        assert!(!st.coarse_from_cache);
        let (c, st) = baked(HEARTH, pieces, CEILING_M, 0, Some(&d));
        assert!(st.coarse_from_cache);
        let chunk = a.build_chunk(2, -0.3, 0.1, 0.0625).hash();
        for p in [&b, &c] {
            assert_eq!(a.coarse.hash(), p.coarse.hash(), "{name}");
            assert_eq!(format!("{:?}", a.canyons.list), format!("{:?}", p.canyons.list), "{name}");
            assert_eq!(chunk, p.build_chunk(2, -0.3, 0.1, 0.0625).hash(), "{name}");
        }
        for face in 0..6 {
            for j in 0..=40 {
                for i in 0..=40 {
                    let d = cube_to_sphere(face, i as f64 / 20.0 - 1.0, j as f64 / 20.0 - 1.0);
                    let h = a.height_at(d);
                    assert!(h.is_finite() && h < CEILING_M, "{name}: {h} at {d:?}");
                }
            }
        }
    }
}

#[test]
fn the_plates_leave_no_step_at_the_cube_s_edges() {
    let (p, _) = baked(HEARTH, PLATES, CEILING_M, 0, None);
    assert!(p.coarse.plates.chain.iter().any(|&c| c > 0) && p.coarse.plates.rift.iter().any(|&c| c > 0));
    for face in 0..6 {
        for side in 0..4 {
            for k in 0..=400 {
                let t = k as f64 / 200.0 - 1.0;
                let edge = |e: f64| match side {
                    0 => cube_to_sphere(face, e, t),
                    1 => cube_to_sphere(face, -e, t),
                    2 => cube_to_sphere(face, t, e),
                    _ => cube_to_sphere(face, t, -e),
                };
                // Two points a few centimetres apart, one on each face.
                let (inside, outside) = (edge(1.0 - 1e-6), edge(1.0 + 1e-6));
                let step = (p.height_at(inside) - p.height_at(outside)).abs();
                assert!(step < 0.5, "a step of {step} m at face {face}, side {side}, {t}");
            }
        }
    }
}

#[test]
fn the_rain_shadow_s_moisture_is_finite_and_has_no_step_at_the_cube_s_edges() {
    let (p, _) = baked(HEARTH, RAIN, CEILING_M, 0, None);
    assert!(!p.coarse.rain.is_empty());
    for face in 0..6 {
        for side in 0..4 {
            for k in 0..=400 {
                let t = k as f64 / 200.0 - 1.0;
                let edge = |e: f64| match side {
                    0 => cube_to_sphere(face, e, t),
                    1 => cube_to_sphere(face, -e, t),
                    2 => cube_to_sphere(face, t, e),
                    _ => cube_to_sphere(face, t, -e),
                };
                let (inside, outside) = (p.fields_at(edge(1.0 - 1e-6)).moist, p.fields_at(edge(1.0 + 1e-6)).moist);
                assert!(inside.is_finite() && (inside - outside).abs() < 0.01, "{inside} and {outside} at face {face}, side {side}, {t}");
            }
        }
    }
}

#[test]
fn rivers_cross_the_chains_to_the_sea_or_a_lake() {
    use planet_core::drainage::Mouth;
    for pieces in [PLATES, RAIN] {
        let (p, _) = baked(HEARTH, pieces, CEILING_M, 0, None);
        let rivers = &p.coarse.rivers;
        assert!(!rivers.is_empty());
        for start in 0..rivers.len() {
            let mut at = start;
            let mut steps = 0;
            while let Mouth::River(next) = rivers[at].next {
                at = next as usize;
                steps += 1;
                assert!(steps <= rivers.len(), "river {start} runs in a circle");
            }
        }
    }
}

#[test]
fn a_changed_switch_never_reads_the_old_bake() {
    let d = dir("switch");
    let run = |pieces, ceiling| baked(HEARTH, pieces, ceiling, 0, Some(&d)).1.coarse_from_cache;
    assert!(!run(Pieces::default(), CEILING_M));
    assert!(!run(RELIEF, CEILING_M), "off, then relief");
    assert!(!run(PLATES, CEILING_M), "relief, then plates");
    assert!(!run(RAIN, CEILING_M), "plates, then rain");
    assert!(!run(COASTS, CEILING_M), "rain, then coasts");
    assert!(run(COASTS, CEILING_M));
    assert!(!run(RELIEF, 900.0), "another ceiling: the cached sites hold ground heights");
    assert!(run(RELIEF, CEILING_M));
    assert!(run(PLATES, CEILING_M));
    assert!(run(RAIN, CEILING_M));
    assert!(run(Pieces::default(), CEILING_M));
}

#[test]
fn an_unknown_piece_is_refused() {
    assert_eq!(Pieces::parse("relief"), Ok(RELIEF));
    assert_eq!(Pieces::parse("relief,plates"), Ok(PLATES));
    assert!(Pieces::parse("plates").is_err(), "plates stand on the relief");
    assert_eq!(Pieces::parse("relief,plates,rain"), Ok(RAIN));
    assert!(Pieces::parse("relief,rain").is_err(), "the rain shadow needs the chains");
    assert_eq!(Pieces::parse(""), Ok(Pieces::default()));
    assert!(Pieces::parse("relief,plate").is_err());
    assert!(Pieces::parse("relief,plates,coasts").is_err(), "the coasts ask the wind");
}

#[test]
fn with_valleys_the_rivers_still_run_downhill() {
    let (p, _) = baked(HEARTH, VALLEYS, CEILING_M, 0, None);
    assert!(!p.coarse.rivers.is_empty());
    for r in &p.coarse.rivers {
        if let drainage::Mouth::River(j) = r.next {
            let j = &p.coarse.rivers[j as usize];
            assert!(j.bed_m <= r.bed_m && j.level_m <= r.level_m, "a river rises from {r:?} to {j:?}");
        }
    }
}

#[test]
fn valleys_only_lower_chain_ground_and_stop_at_the_foot() {
    use drainage::Mesh;
    let grid = drainage::MacroGrid::new(64, RADIUS_M, 0);
    // A ridge along the equator, rough, with the chain mask on it.
    let chain: Vec<f32> = (0..grid.len()).map(|v| (1.0 - (grid.dir(v).y.abs() / 0.2).min(1.0)) as f32).collect();
    let h0: Vec<f32> = (0..grid.len()).map(|v| chain[v] * 900.0 + 40.0 * (grid.dir(v).x * 37.0).sin() as f32 + 20.0 * grid.dir(v).z as f32).collect();
    let spec = Recipe::from_json(HEARTH).unwrap().piece_data.valleys.unwrap();
    let h = valleys::grow(&grid, &h0, &chain, 0.0, &spec);
    let mut cut = 0.0f32;
    for v in (0..grid.len()).filter(|&v| grid.is_node(v)) {
        assert!(h[v].is_finite() && h[v] <= h0[v], "raised or broken at {v}");
        assert!(h[v] >= h0[v].min(spec.foot_m as f32) - 1e-3, "below the foot at {v}");
        if chain[v] == 0.0 {
            assert_eq!(h[v], h0[v], "cut outside the chain at {v}");
        }
        cut = cut.max(h0[v] - h[v]);
    }
    assert!(cut > 20.0, "no valley: {cut}");
}

#[test]
fn canyon_floors_fall_to_their_mouths_with_the_river_on_them_and_no_site_on_them() {
    let (p, _) = baked(HEARTH, CANYONS, 1600.0, 0, None);
    assert!(!p.canyons.list.is_empty());
    for c in &p.canyons.list {
        assert!(c.course.windows(2).all(|w| w[1].1 >= w[0].1 - 1e-9), "the floor runs uphill");
        for &(d, floor) in &c.course {
            let s = p.sample(d);
            assert!(s.height <= floor + 1e-6, "the floor is not cut: {} over {floor}", s.height);
            assert!(s.water_depth < 40.0 || s.height < p.sea, "water hangs {} m over the floor", s.water_depth);
        }
    }
    for s in p.sites.iter().filter(|s| s.kind.is_some()) {
        assert!(!p.canyons.touches(s.dir, s.footprint_m), "site {} on a canyon", s.id);
    }
}

#[test]
fn the_cinder_switch_leaves_hearth_alone_and_makes_cinder_dry() {
    let cinder = Pieces { cinder: true, ..Pieces::default() };
    let (a, _) = baked(HEARTH, RELIEF, CEILING_M, 0, None);
    let (b, _) = baked(HEARTH, Pieces { cinder: true, ..RELIEF }, CEILING_M, 0, None);
    assert_eq!(a.coarse.hash(), b.coarse.hash());
    assert_eq!(a.build_chunk(2, -0.3, 0.1, 0.0625).hash(), b.build_chunk(2, -0.3, 0.1, 0.0625).hash());

    let text = include_str!("../../../content/planet/cinder.json");
    let d = dir("cinder");
    let (p, _) = baked(text, cinder, f64::INFINITY, 1, Some(&d));
    let (q, st) = baked(text, cinder, f64::INFINITY, 0, Some(&d));
    assert!(st.coarse_from_cache);
    let c = p.cinder.as_ref().unwrap();
    let mut below = 0;
    for i in 0..60 {
        let at = c.point(c.rift_len_m() * f64::from(i) / 60.0, f64::from(i % 7) * 100.0 - 300.0).0;
        let h = p.height_at(at);
        assert!(h.is_finite() && h == q.height_at(at), "{h} at {at:?}");
        assert!(h >= p.height_range.0 && h <= p.height_range.1, "{h} outside {:?}", p.height_range);
        below += u32::from(h < p.sea_m());
        assert_eq!(p.sample(at).water_depth, 0.0, "water at {at:?}");
        let s = p.surface_at(at);
        assert!(s.wetness == 0.0 && s.above_water_m > 100.0, "near water at {at:?}: {s:?}");
    }
    assert!(below > 10, "the rift goes below the old sea level: {below} of 60");

    let (start, nose) = c.start(|d| p.height_at(d)).expect("a start");
    let brink = c.break_ahead(|d| p.height_at(d), start, nose, 600.0).expect("the rift ahead of the start");
    assert!(brink >= 250.0, "the start is {brink:.0} m from the break");

    // What the bake lays on the ground tears nothing, and a pan is level to land on.
    let laid = &c.laid;
    assert!(!laid.pans.is_empty() && !laid.valleys.is_empty() == (c.spec().valleys.per_pan > 0));
    let radius = p.radius;
    let walk = planet_core::look::walk;
    let steps = |from: V3, way: V3, len: f64| {
        let h = |m: f64| p.height_at(walk(from, way * m, 1.0, radius));
        let mut last = h(0.0);
        for i in 1..(len / 4.0) as usize {
            let m = 4.0 * f64::from(i as u32);
            let now = h(m);
            // A steep face spreads over the step; a jump stays whole in a centimetre.
            if (now - last).abs() > 3.0 {
                let jump = (0..400).map(|k| (h(m - 4.0 + 0.01 * f64::from(k + 1)) - h(m - 4.0 + 0.01 * f64::from(k))).abs()).fold(0.0, f64::max);
                assert!(jump < 0.5, "a step of {jump:.2} m at {m:.0} m from {from:?}");
            }
            last = now;
        }
    };
    for pan in &laid.pans {
        let (e, n) = planet_core::look::tangent_frame(pan.centre);
        for way in [e, -e, n, -n] {
            steps(pan.centre, way, pan.reach_m + 500.0);
        }
        // Somewhere in it, 500 m of ground within 1 m.
        let level = |at: V3| (p.height_at(at) - pan.level_m).abs() <= 0.5;
        let round = |at: V3| [125.0, 250.0].iter().all(|&r| (0..12).all(|k| {
            let t = f64::from(k) * 0.5236;
            level(walk(at, (e * t.cos() + n * t.sin()) * r, 1.0, radius))
        }));
        let found = (-12..=12).any(|i| (-12..=12).any(|j| round(walk(pan.centre, e * f64::from(i) + n * f64::from(j), 80.0, radius))));
        assert!(found, "no 500 m of level ground in {pan:?}");
    }
    for v in &laid.valleys {
        for w in v.line.windows(2).step_by(4) {
            let side = w[0].cross(w[1]).normalized();
            steps(walk(w[0], side * -300.0, 1.0, radius), side, 600.0);
        }
    }
}
