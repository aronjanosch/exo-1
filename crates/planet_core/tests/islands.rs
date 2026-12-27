//! Floating islands: the height on top is the collision mesh's, and only for what is above it;
//! the props stand in the same places on every machine.
use planet_core::*;
use planet_core::islands;

fn planet() -> Planet {
    let text = include_str!("../../../content/planet/hearth.json");
    let pieces = Pieces::parse("relief,plates,rain,farmap,islands").unwrap();
    let mut p = Planet::new(Recipe::for_planet_with(text, 1337, 30_000.0, pieces).unwrap());
    p.ceiling_m = p.recipe.terrain_ceiling(Ceilings::with_atmosphere(30_000.0, 10_000.0).terrain_max);
    p.bake_with(0, None, false);
    p
}

#[test]
fn the_top_is_ground_for_what_stands_on_it_and_not_for_what_flies_under_it() {
    let p = planet();
    let i = &p.islands[0];
    let [x, y, z] = i.axes;
    assert!(x.cross(y).dot(z) > 0.99, "the model's axes are mirrored");
    // The level landing place: flat, at the origin's height.
    for (a, b) in [(0.0, 0.0), (28.0, 28.0), (-28.0, 20.0)] {
        assert!(i.top_at(a, b).unwrap().abs() < 0.05, "not level at {a}, {b}");
    }
    let on = p.ground_under(i.point([10.0, 1.0, 5.0]));
    let sunk = p.ground_under(i.point([10.0, -1.0, 5.0]));
    let height = i.point([10.0, 0.0, 5.0]).length() - p.radius;
    assert!((on - height).abs() < 0.01 && (sunk - height).abs() < 0.01);
    // Under the island and past its edge the ground is the planet's.
    for l in [[10.0, -200.0, 5.0], [400.0, 10.0, 0.0]] {
        let q = i.point(l);
        assert_eq!(p.ground_under(q), p.height_at(q.normalized()));
    }
    // Clear of the ground: the lowest point stands high over everything under it.
    let low = i.point([0.0, i.lowest_m(), 0.0]);
    assert!(low.length() - p.radius - p.height_at(low.normalized()) >= 250.0);
}

/// The props have collision, so host and client must place them alike.
#[test]
fn two_bakes_place_the_same_props_and_none_on_the_landing_place() {
    let (a, b) = (planet(), planet());
    let mut solid = 0;
    for storey in 0..a.storeys().len() {
        let cell = a.island_scatter(&a.islands[0], storey);
        assert_eq!(cell.instances, b.island_scatter(&b.islands[0], storey).instances);
        let entries = a.scatter_entries();
        for i in &cell.instances {
            if planet_core::islands::prop_solids(&entries[i.entry as usize].prop).is_empty() {
                continue;
            }
            solid += 1;
            let at = a.islands[0].origin + v3(f64::from(i.pos[0]), f64::from(i.pos[1]), f64::from(i.pos[2]));
            let l = a.islands[0].local(at);
            assert!(l[0].abs().max(l[2].abs()) > 30.0, "a solid prop on the landing place at {l:?}");
        }
    }
    assert!(solid > 100, "only {solid} solid props");
}

/// The group's arrangement over many seeds: its sizes, the clear distances on the outlines and
/// the line through the middle. The outline is checked against the models' own vertices by the
/// first test's planet.
#[test]
fn no_two_islands_are_closer_than_the_clear_distance_over_many_seeds() {
    for seed in 0..300u64 {
        let (group, line) = islands::arrange(seed);
        assert!((5..=9).contains(&group.len()), "seed {seed}: {} islands", group.len());
        assert_eq!(group, islands::arrange(seed).0);
        for (i, a) in group.iter().enumerate() {
            assert!((0.8..=1.25).contains(&a.scale) && (250.0..=700.0).contains(&a.under_m));
            let outline = a.outline();
            for p in &outline {
                assert!((p[1] * line[0] - p[0] * line[1]).abs() >= 110.0, "seed {seed}: island {i} reaches into the line");
            }
            for b in &group[i + 1..] {
                for q in b.outline() {
                    for p in &outline {
                        assert!((p[0] - q[0]).hypot(p[1] - q[1]) >= 90.0, "seed {seed}: two islands too close");
                    }
                }
            }
        }
    }
}

#[test]
fn two_bakes_place_the_same_group_and_no_island_hangs_into_another() {
    let (a, b) = (planet(), planet());
    assert_eq!(a.island_site, b.island_site);
    assert_eq!(a.islands.len(), b.islands.len());
    for (x, y) in a.islands.iter().zip(&b.islands) {
        assert_eq!((x.origin, x.axes, x.model), (y.origin, y.axes, y.model));
    }
    // The collision meshes themselves, as they stand: no vertex of one near any of another.
    let points: Vec<Vec<V3>> = a.islands.iter().map(|i| i.mesh.verts.iter().step_by(7).map(|&v| i.point(v)).collect()).collect();
    for (i, mine) in points.iter().enumerate() {
        for theirs in &points[i + 1..] {
            let (p, q) = (a.islands[i].origin, theirs.iter().fold(v3(0.0, 0.0, 0.0), |s, &v| s + v) * (1.0 / theirs.len() as f64));
            if (p - q).length() > 700.0 {
                continue;
            }
            assert!(mine.iter().all(|&m| theirs.iter().all(|&t| (m - t).length() >= 90.0)));
        }
    }
}

/// A host with a cached coarse layer and a client baking afresh must stand on the same group.
#[test]
fn the_group_survives_the_cache() {
    let dir = std::env::temp_dir().join(format!("exo-islands-cache-{}", std::process::id()));
    let bake = || {
        let text = include_str!("../../../content/planet/hearth.json");
        let pieces = Pieces::parse("relief,plates,rain,valleys,alpine,canyons,badlands,regions,farmap,coasts,dunes,borders,islands").unwrap();
        let mut p = Planet::new(Recipe::for_planet_with(text, 1337, 30_000.0, pieces).unwrap());
        p.ceiling_m = p.recipe.terrain_ceiling(Ceilings::with_atmosphere(30_000.0, 10_000.0).terrain_max);
        let cached = p.bake_with(0, Some(&dir), false).coarse_from_cache;
        (p, cached)
    };
    let ((fresh, first), (again, second)) = (bake(), bake());
    let _ = std::fs::remove_dir_all(&dir);
    assert!(!first && second);
    assert_eq!(fresh.island_site, again.island_site);
    for (a, b) in fresh.islands.iter().zip(&again.islands) {
        assert_eq!((a.origin, a.axes), (b.origin, b.axes));
    }
}
