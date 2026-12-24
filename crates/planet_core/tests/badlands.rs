//! The `badlands` region (spike 15): finite ground, no canyon floor under the sea, and no water
//! on dry ground in it.
use planet_core::look::{tangent_frame, walk};
use planet_core::*;

const HEARTH: &str = include_str!("../../../content/planet/hearth.json");
const RADIUS_M: f64 = 30_000.0;

fn hearth(seed: i32) -> Planet {
    let pieces = Pieces::parse("relief,plates,rain,valleys,alpine,canyons,badlands").unwrap();
    let mut p = Planet::new(Recipe::for_planet_with(HEARTH, seed, RADIUS_M, pieces).unwrap());
    p.ceiling_m = p.recipe.terrain_ceiling(Ceilings::with_atmosphere(RADIUS_M, 10_000.0).terrain_max);
    p.bake_with(0, None, false);
    p
}

#[test]
fn the_region_is_finite_and_dry() {
    for seed in [1337, 7, 1338] {
        let p = hearth(seed);
        let b = &p.badlands;
        assert!(!b.is_empty(), "seed {seed}: no region");
        let (e, n) = tangent_frame(b.centre);
        let (mut inside, mut floor) = (0, 0);
        // A 40 m grid out to past the canyon's mouth.
        for i in -220..=220 {
            for j in -220..=220 {
                let (x, y) = (i as f64 * 40.0 + 7.0, j as f64 * 40.0 + 13.0);
                let r = x.hypot(y);
                let d = walk(b.centre, e * (x / r) + n * (y / r), r, RADIUS_M);
                let h = p.height_at(d);
                assert!(h.is_finite() && h <= p.height_range.1, "seed {seed}: height {h} at {x} {y}");
                // Whatever the ground was, the region never takes it down to the sea.
                for g in [p.sea - 200.0, p.sea + 100.0, p.sea + 1500.0] {
                    let cut = b.apply(d, g, 0.0, 1.0).0;
                    assert!(cut >= g.min(p.sea + 15.0), "seed {seed}: {g} cut to {cut} at {x} {y}");
                }
                let place = b.place(d);
                if place.weight > 0.5 && h > p.sea {
                    inside += 1;
                    floor += (place.from_floor < 0.0) as usize;
                    let face = face_of(d);
                    let (a, c) = sphere_to_face_ab(face, d);
                    assert!(p.water_depth_ab(face, a, c, h) <= 0.0, "seed {seed}: water on dry ground at {x} {y}");
                }
            }
        }
        assert!(inside > 20_000 && floor > 500, "seed {seed}: {inside} samples in the region, {floor} on floors");
    }
}
