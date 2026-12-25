//! Piece `regions` (spike 15): the regions lie where the fields put them, the ground stays
//! finite and whole across their borders, and formations stand in it.

use planet_core::layout::Code;
use planet_core::{look, Ceilings, Pieces, Planet, Recipe};

fn planet() -> Planet {
    let text = include_str!("../../../content/planet/hearth.json");
    let pieces = Pieces::parse("relief,plates,rain,valleys,alpine,canyons,badlands,regions").unwrap();
    let mut p = Planet::new(Recipe::for_planet_with(text, 1337, 30_000.0, pieces).unwrap());
    p.ceiling_m = p.recipe.terrain_ceiling(Ceilings::with_atmosphere(30_000.0, 10_000.0).terrain_max);
    p.bake_with(4, None, false);
    p
}

#[test]
fn regions_are_whole_and_their_borders_are_no_cliffs() {
    let p = planet();
    let spots = &p.regions.layout.spots;
    for code in [Code::Needles, Code::Basalt, Code::Mountains, Code::Badlands] {
        assert!(spots.iter().any(|s| s.code == code), "no {code:?}");
    }

    // The formations stand in the ground, not over it.
    assert!(!p.formations.is_empty());
    for f in &p.formations {
        let dir = f.pos.normalized();
        let under = f.pos.length() - 30_000.0;
        assert!(under.is_finite() && under <= p.height_at(dir) - 0.4, "{} stands {} over the ground", f.prop, under - p.height_at(dir));
    }

    // Straight out from the middle of every region, a metre at a time: no holes in the height,
    // and the grid under the outlines leaves no step.
    for s in spots {
        let (east, _) = look::tangent_frame(s.centre);
        let reach = (s.area_m2 / std::f64::consts::PI).sqrt() * 1.8;
        let mut walked = 0.0;
        let mut last: Option<f64> = None;
        while walked < reach {
            let d = look::walk(s.centre, east, walked.max(0.1), 30_000.0);
            let loc = p.regions.locate(d);
            let weight = p.regions.weight_of(loc, s.code);
            assert!((0.0..=1.0).contains(&weight));
            if let Some(before) = last {
                assert!((weight - before).abs() < 0.04, "{:?} {walked} m: weight steps {before} to {weight}", s.code);
            }
            let h = p.height_at(d);
            assert!(h.is_finite() && h <= p.ceiling_m + 1.0, "{:?} {walked} m: {h}", s.code);
            last = Some(weight);
            walked += 1.0;
        }
    }
}
