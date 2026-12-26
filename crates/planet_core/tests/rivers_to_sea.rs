//! Piece `regions` (spike 15): every river runs from its source to the sea, a lake or a dry
//! sink, never uphill, and its water stays between its banks.

use planet_core::drainage::Mouth;
use planet_core::math::{face_of, sphere_to_face_ab, V3};
use planet_core::{look, Ceilings, Pieces, Planet, Recipe};

/// Whether water gets along the river's segments, followed step by step: `false` where a whole
/// cross-section is dry.
fn flows(p: &Planet, segments: &[usize]) -> bool {
    let wet = |d: V3| {
        let face = face_of(d);
        let (a, b) = sphere_to_face_ab(face, d);
        let h = p.height_at(d);
        h < p.sea_m() || p.water_level_ab(face, a, b).is_some_and(|w| w > h + 0.05)
    };
    // The water reached so far, across the channel.
    let mut live: Vec<bool> = Vec::new();
    for &i in segments {
        let across_m = (p.rivers()[i].half_width_m * 3.0).min(70.0);
        let n = (across_m / 2.0).ceil() as i32;
        for k in 0..4 {
            let (a, b) = (p.river_point(i, k as f64 / 4.0), p.river_point(i, (k + 1) as f64 / 4.0));
            let side = a.cross(b - a).normalized();
            let steps = ((b - a).length() * 30_000.0 / 3.0).ceil().max(1.0) as usize;
            for s in 0..=steps {
                let d = (a + (b - a) * (s as f64 / steps as f64)).normalized();
                let now: Vec<bool> = (-n..=n).map(|x| wet(look::walk(d, side * if x < 0 { -1.0 } else { 1.0 }, x.abs() as f64 * 2.0, 30_000.0))).collect();
                if !live.iter().any(|&w| w) {
                    live = now;
                    continue;
                }
                // Wet here next to water reached before, then spreading sideways.
                let len = now.len();
                let mut next: Vec<bool> = (0..len).map(|j| now[j] && (j.saturating_sub(3)..(j + 4).min(live.len())).any(|q| live[q])).collect();
                for j in 1..len {
                    next[j] |= now[j] && next[j - 1];
                }
                for j in (0..len - 1).rev() {
                    next[j] |= now[j] && next[j + 1];
                }
                if !next.iter().any(|&w| w) {
                    return false;
                }
                live = next;
            }
        }
    }
    true
}

/// Water (the sea, a lake, a river) within 100 m of `at`.
fn water_near(p: &Planet, at: V3) -> bool {
    let (e, n) = look::tangent_frame(at);
    (0..16).any(|k| {
        let a = f64::from(k) * std::f64::consts::TAU / 16.0;
        [0.0, 25.0, 50.0, 100.0].iter().any(|&m| {
            let d = look::walk(at, e * a.cos() + n * a.sin(), m, 30_000.0);
            let face = face_of(d);
            let (u, v) = sphere_to_face_ab(face, d);
            let h = p.height_at(d);
            h < p.sea_m() || p.water_level_ab(face, u, v).is_some_and(|w| w > h)
        })
    })
}

/// Big rivers and a sample of the rest are never cut into ponds, and each lake's outflow starts
/// in its water.
fn unbroken(p: &Planet, seed: i32) {
    let rivers = p.rivers();
    let broken: Vec<usize> = (0..rivers.len()).filter(|&i| rivers[i].wet >= 1.0 && (rivers[i].catchment_km2 > 100.0 || i % 97 == 0) && !flows(p, &[i])).collect();
    assert!(broken.is_empty(), "seed {seed}: {} rivers are cut: {:?}", broken.len(), &broken[..broken.len().min(8)]);

    let mut checked = 0;
    let mut cut = Vec::new();
    for (n, lake) in p.coarse.lakes.iter().enumerate() {
        // (A tarn lies on its stream's first vertex.)
        let Some(out) = lake.outlet.filter(|o| o.dot(lake.deepest) < 1.0 - 1e-12) else { continue };
        let Some(into) = (0..rivers.len()).find(|&i| rivers[i].dir.dot(out) > 1.0 - 1e-12 && rivers[i].wet >= 1.0) else { continue };
        // (A canyon or the badlands may have taken a lake of the drainage.)
        let holds = |d: V3| {
            let face = face_of(d);
            let (a, b) = sphere_to_face_ab(face, d);
            p.water_level_ab(face, a, b).is_some_and(|w| (w - lake.level_m).abs() < 1.0)
        };
        if !holds(lake.deepest) {
            continue;
        }
        checked += 1;
        // Back up to the head of the channel that leads into the outlet, then down it.
        let mut at = into;
        let mut line = vec![into];
        for _ in 0..3 {
            // (The channel out of the lake was laid last.)
            let Some(up) = (0..rivers.len()).rfind(|&u| rivers[u].next == Mouth::River(at as u32)) else { break };
            line.insert(0, up);
            at = up;
        }
        let head = p.river_point(at, 0.0);
        let in_lake = at != into && holds(head);
        if !in_lake || !flows(p, &line) {
            cut.push((n, in_lake));
        }
    }
    assert!(checked > 5, "seed {seed}: {checked} outflows");
    assert!(cut.is_empty(), "seed {seed}: {} of {checked} lake outflows are cut (lake, channel starts in it): {:?}", cut.len(), &cut[..cut.len().min(8)]);
}

const PIECES: &str = "relief,plates,rain,valleys,alpine,canyons,badlands,regions";

fn check(seed: i32, pieces: &str) {
    let text = include_str!("../../../content/planet/hearth.json");
    let pieces = Pieces::parse(pieces).unwrap();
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
            Mouth::Sea => assert!(r.wet < 1.0 || water_near(&p, p.river_point(i, 1.0)), "seed {seed}: river {i} reaches no water"),
            Mouth::Lake(_) | Mouth::Sink(_) => {}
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
    unbroken(&p, seed);
    // One sea: no standing water lies under its level as a second one.
    if p.recipe.pieces.coasts {
        for lake in &p.coarse.lakes {
            assert!(lake.level_m >= p.sea_m() - 0.01, "seed {seed}: a lake {} m under the sea", p.sea_m() - lake.level_m);
        }
        // Every fjord is the sea's from its mouth to its head: under water all along its way.
        assert!(!p.coarse.shore.fjords.is_empty(), "seed {seed}: no fjord to check");
        for (n, fjord) in p.coarse.shore.fjords.iter().enumerate() {
            for (i, w) in fjord.path.windows(2).enumerate() {
                for s in 0..8 {
                    let d = (w[0].dir + (w[1].dir - w[0].dir) * (f64::from(s) / 8.0)).normalized();
                    assert!(p.height_at(d) < p.sea_m(), "seed {seed}: fjord {n} is dry at station {i}");
                }
            }
        }
    }
}

/// From a river's last node there is a way under the water's level out to open sea: a rim of
/// land round a mouth would shut a boat, and the water, in.
fn mouths_open(seed: i32) {
    let text = include_str!("../../../content/planet/hearth.json");
    let pieces = Pieces::parse(&format!("{PIECES},coasts")).unwrap();
    let mut p = Planet::new(Recipe::for_planet_with(text, seed, 30_000.0, pieces).unwrap());
    p.ceiling_m = p.recipe.terrain_ceiling(Ceilings::with_atmosphere(30_000.0, 10_000.0).terrain_max);
    p.bake_with(4, None, false);
    let rivers = p.rivers();
    let offshore = |d: V3| {
        let face = face_of(d);
        let (a, b) = sphere_to_face_ab(face, d);
        p.coarse.shore.dist_at(face, a, b)
    };
    let mut mouths: Vec<usize> = (0..rivers.len()).filter(|&i| rivers[i].next == Mouth::Sea && rivers[i].wet >= 1.0 && rivers[i].level_m < p.sea_m() + 2.0).collect();
    mouths.sort_by(|&a, &b| rivers[b].catchment_km2.total_cmp(&rivers[a].catchment_km2));
    // The drainage also ends rivers in enclosed basins under the sea's level far inland. Those are
    // no mouths, and most have no way out: they are not asked for one.
    let all = mouths.len();
    mouths.retain(|&m| offshore(p.river_point(m, 1.0)) < 900.0);
    println!("seed {seed}: {} mouths, {} ends in inland basins", mouths.len(), all - mouths.len());
    assert!(mouths.len() >= 10, "seed {seed}: {} mouths", mouths.len());
    let mut shut = Vec::new();
    for &m in mouths.iter().take(20) {
        // Steps of 3 m on the tangent plane, the one farthest out to sea first.
        let from = p.river_point(m, 0.0);
        let east = from.cross(planet_core::math::v3(0.0, 1.0, 0.0)).normalized();
        let north = east.cross(from);
        let at = |x: i32, y: i32| (from + east * (f64::from(x) * 3.0 / 30_000.0) + north * (f64::from(y) * 3.0 / 30_000.0)).normalized();
        let key = |x: i32, y: i32| ((offshore(at(x, y)) * 100.0) as i64, x, y);
        let mut next = std::collections::BinaryHeap::from([std::cmp::Reverse(key(0, 0))]);
        let mut seen = std::collections::HashSet::from([(0, 0)]);
        let mut out = false;
        while let Some(std::cmp::Reverse((_, x, y))) = next.pop() {
            if offshore(at(x, y)) < -300.0 {
                out = true;
                break;
            }
            if seen.len() > 200_000 {
                break;
            }
            for (dx, dy) in [(1, 0), (-1, 0), (0, 1), (0, -1)] {
                let (x, y) = (x + dx, y + dy);
                if seen.insert((x, y)) && p.height_at(at(x, y)) < p.sea_m() {
                    next.push(std::cmp::Reverse(key(x, y)));
                }
            }
        }
        if !out {
            shut.push((m, offshore(from).round(), (p.height_at(from) - p.sea_m()) as f32));
        }
    }
    assert!(shut.is_empty(), "seed {seed}: no way out to sea from (river, offshore m, ground over sea m) {shut:?}");
}

#[test]
fn river_mouths_are_open_to_the_sea() {
    for seed in [1337, 7, 1338] {
        mouths_open(seed);
    }
}

#[test]
fn rivers_end_and_stay_in_their_beds_1337() {
    check(1337, PIECES);
}

#[test]
fn rivers_end_and_stay_in_their_beds_7() {
    check(7, PIECES);
}

#[test]
fn rivers_end_and_stay_in_their_beds_1338() {
    check(1338, PIECES);
}

#[test]
fn rivers_reach_the_water_with_coasts() {
    check(1337, &format!("{PIECES},coasts"));
}
