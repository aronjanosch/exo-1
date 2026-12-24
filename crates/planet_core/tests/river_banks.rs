//! A river lies in its bed: no water surface stands above the ground beside it (#154, spike 15),
//! on the canyon floors as anywhere else. Without terrain pieces the carve is unchanged and rivers
//! do hang (`RiverIndex::banks`).
use planet_core::drainage::Mouth;
use planet_core::look::walk;
use planet_core::*;

const HEARTH: &str = include_str!("../../../content/planet/hearth.json");
const RADIUS_M: f64 = 30_000.0;
/// How far above the dry ground beside it a water surface may stand (m).
const OVER_M: f64 = 0.3;

fn hearth(seed: i32) -> Planet {
    let pieces = Pieces::parse("relief,plates,rain,valleys,alpine,canyons,badlands").unwrap();
    let mut p = Planet::new(Recipe::for_planet_with(HEARTH, seed, RADIUS_M, pieces).unwrap());
    p.ceiling_m = p.recipe.terrain_ceiling(Ceilings::with_atmosphere(RADIUS_M, 10_000.0).terrain_max);
    p.bake_with(0, None, false);
    p
}

fn water_depth(p: &Planet, d: V3, h: f64) -> f64 {
    let face = face_of(d);
    let (a, b) = sphere_to_face_ab(face, d);
    p.water_depth_ab(face, a, b, h)
}

/// The worst step from a river's water to dry ground beside it, per metre across each river at
/// two places of every node's piece: (places that break the rule, the worst step in m).
fn open_edges(p: &Planet) -> (usize, f64) {
    let across = |i: usize, t: f64| {
        let (d, next) = (p.river_point(i, t), p.river_point(i, t + 0.1));
        let along = (next - d * d.dot(next)).normalized();
        if !along.x.is_finite() || along.length() < 0.5 {
            return None;
        }
        let side = d.cross(along).normalized();
        let reach = p.rivers()[i].half_width_m + 8.0;
        let mut worst = 0.0f64;
        // (surface of a river's water here, ground, wet at all)
        let mut last: Option<(Option<f64>, f64, bool)> = None;
        let mut m = -reach;
        while m <= reach {
            let x = walk(d, side, m, RADIUS_M);
            let h = p.height_at(x);
            let wet = water_depth(p, x, h) > 0.0;
            let river = p.river_surface(x).filter(|&s| s > h && s > p.sea);
            if let Some((r, g, w)) = last {
                if let Some(r) = r.filter(|_| !wet) {
                    worst = worst.max(r - h);
                }
                if let Some(r) = river.filter(|_| !w) {
                    worst = worst.max(r - g);
                }
            }
            last = Some((river, h, wet));
            m += 1.0;
        }
        Some(worst)
    };
    let n = p.rivers().len();
    let threads = 4;
    std::thread::scope(|s| {
        let parts: Vec<_> = (0..threads)
            .map(|k| {
                s.spawn(move || {
                    let (mut bad, mut worst) = (0, 0.0f64);
                    for i in (k..n).step_by(threads) {
                        for t in [0.0, 0.5] {
                            let Some(w) = across(i, t) else { continue };
                            bad += (w > OVER_M) as usize;
                            worst = worst.max(w);
                        }
                    }
                    (bad, worst)
                })
            })
            .collect();
        parts.into_iter().map(|t| t.join().unwrap()).fold((0, 0.0f64), |a, b| (a.0 + b.0, a.1.max(b.1)))
    })
}

/// The river goes on below a wet canyon's mouth and comes in above its head: ten nodes each way
/// carry water.
fn continues(p: &Planet, seed: i32, canyon: usize, mouth: V3, head: V3) {
    let node = |d: V3| (0..p.rivers().len()).min_by(|&a, &b| (p.river_point(a, 0.0) - d).length().total_cmp(&(p.river_point(b, 0.0) - d).length())).unwrap();
    let down = |i: usize| match p.rivers()[i].next {
        Mouth::River(j) => Some(j as usize),
        _ => None,
    };
    let up = |i: usize| (0..p.rivers().len()).filter(|&k| down(k) == Some(i)).max_by(|&a, &b| p.rivers()[a].catchment_km2.total_cmp(&p.rivers()[b].catchment_km2));
    for (way, step, from) in [("below", &down as &dyn Fn(usize) -> Option<usize>, mouth), ("above", &up, head)] {
        let mut i = node(from);
        for n in 0..10 {
            let Some(j) = step(i) else { break };
            i = j;
            let d = p.river_point(i, 0.0);
            assert!(water_depth(p, d, p.height_at(d)) > 0.0, "seed {seed}: no water {n} nodes {way} canyon {canyon}");
        }
    }
}

/// Along a canyon's course: a wet one carries its river from the mouth to the head, under its
/// floor; a dry one has no river water. Returns how far under the floor the water stands (m).
fn canyon_water(p: &Planet, seed: i32) -> Vec<f64> {
    let mut under = Vec::new();
    for (k, c) in p.canyons.list.iter().enumerate() {
        for (i, &(d, _)) in c.course.iter().enumerate() {
            let h = p.height_at(d);
            if c.dry {
                // (The sea may stand in a mouth; a river may not.)
                assert!(p.river_surface(d).is_none_or(|s| s <= h), "seed {seed}: water in dry canyon {k} at point {i}");
                continue;
            }
            assert!(water_depth(p, d, h) > 0.0, "seed {seed}: the river of canyon {k} breaks at point {i} of {}", c.course.len());
            if let Some(s) = p.river_surface(d) {
                under.push(p.canyons.cut(d, f64::MAX) - s);
            }
        }
        if !c.dry {
            continues(p, seed, k, c.course[0].0, c.course[c.course.len() - 1].0);
        }
    }
    under
}

#[test]
fn no_river_stands_above_its_banks_and_canyons_keep_theirs() {
    let mut broken = Vec::new();
    for seed in [1337, 7, 1338] {
        let p = hearth(seed);
        let (bad, worst) = open_edges(&p);
        let mut under = canyon_water(&p, seed);
        under.sort_by(f64::total_cmp);
        let dry: Vec<usize> = (0..p.canyons.list.len()).filter(|&k| p.canyons.list[k].dry).collect();
        println!("seed {seed}: {} river nodes, {bad} places over {OVER_M} m, worst {worst:.2} m; dry canyons {dry:?}", p.rivers().len());
        if !under.is_empty() {
            let at = |q: f64| under[((under.len() - 1) as f64 * q) as usize];
            println!("  water under a wet canyon's floor: min {:.2} median {:.2} q90 {:.2} max {:.2} m over {} points", at(0.0), at(0.5), at(0.9), at(1.0), under.len());
            // 0.5 to 2 m under the floor, all but a few places at a step of it.
            assert!(at(0.0) > 0.3 && at(0.9) < 2.0, "seed {seed}: {} {}", at(0.0), at(0.9));
        }
        assert!(seed != 1337 || (!dry.is_empty() && dry.len() < p.canyons.list.len()), "seed 1337 has a wet and a dry canyon: {dry:?}");
        if bad > 0 {
            broken.push((seed, bad, worst));
        }
    }
    assert!(broken.is_empty(), "(seed, places, worst m): {broken:?}");
}
