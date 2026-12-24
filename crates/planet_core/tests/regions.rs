//! Piece `regions` (spike 15): the ground stays finite and whole, and nothing outside the
//! regions moves.

use planet_core::math::V3;
use planet_core::regions::Kind;
use planet_core::{look, Ceilings, Pieces, Planet, Recipe};

fn planet(pieces: &str) -> Planet {
    let text = include_str!("../../../content/planet/hearth.json");
    let mut p = Planet::new(Recipe::for_planet_with(text, 1337, 30_000.0, Pieces::parse(pieces).unwrap()).unwrap());
    p.ceiling_m = p.recipe.terrain_ceiling(Ceilings::with_atmosphere(30_000.0, 10_000.0).terrain_max);
    p.bake_with(4, None, false);
    p
}

#[test]
fn regions_are_whole_and_leave_the_rest_alone() {
    let off = planet("relief,plates,rain,valleys,alpine");
    let on = planet("relief,plates,rain,valleys,alpine,regions");
    let kinds: Vec<Kind> = on.regions.list.iter().map(|r| r.kind).collect();
    assert!(kinds.contains(&Kind::Needles) && kinds.contains(&Kind::Mountains), "{kinds:?}");

    // The formations stand in the ground, not over it.
    assert!(on.formations.len() > 60, "{}", on.formations.len());
    for f in &on.formations {
        let dir = f.pos.normalized();
        let under = f.pos.length() - 30_000.0;
        assert!(under.is_finite() && under <= on.height_at(dir) - 0.4, "{} stands {} over the ground", f.prop, under - on.height_at(dir));
    }

    for r in &on.regions.list {
        let east = V3 { x: -r.centre.z, y: 0.0, z: r.centre.x }.normalized();
        // Straight out from the middle, well past the border, a metre at a time.
        let mut last = on.height_at(r.centre);
        let mut walked = 1.0;
        while walked < r.radius_m * 1.6 {
            let d = look::walk(r.centre, east, walked, 30_000.0);
            let h = on.height_at(d);
            assert!(h.is_finite() && h <= on.ceiling_m, "{:?} {walked} m: {h}", r.kind);
            // The border adds no cliff of its own. (Further in the shape's own cliffs begin:
            // basalt's steps reach nearly to its edge.)
            let rim = if r.kind == Kind::Basalt { 120.0 } else { 450.0 };
            if walked > r.radius_m - rim {
                let natural = (off.height_at(d) - off.height_at(look::walk(r.centre, east, walked - 1.0, 30_000.0))).abs();
                assert!((h - last).abs() < natural + 8.0, "{:?} {walked} m: step of {}", r.kind, h - last);
            }
            last = h;
            walked += 1.0;
        }
        // Well outside, the ground is the ground without the piece.
        let out = look::walk(r.centre, east, r.radius_m * 1.55, 30_000.0);
        if on.regions.list.iter().all(|o| o.centre.dot(out) < (1.4 * o.radius_m / 30_000.0).cos()) {
            assert_eq!(on.height_at(out), off.height_at(out), "{:?}", r.kind);
        }
    }
}
