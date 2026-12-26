//! The dune sea (`dunes`): the outline survives the coarse cache, and the ground in it stays
//! finite.
use planet_core::{look, Ceilings, Pieces, Planet, Recipe};

fn planet(cache: &std::path::Path) -> (Planet, bool) {
    let text = include_str!("../../../content/planet/hearth.json");
    let pieces = Pieces::parse("relief,plates,rain,valleys,alpine,canyons,farmap,badlands,regions,coasts,dunes").unwrap();
    let mut p = Planet::new(Recipe::for_planet_with(text, 1337, 30_000.0, pieces).unwrap());
    p.ceiling_m = p.recipe.terrain_ceiling(Ceilings::with_atmosphere(30_000.0, 10_000.0).terrain_max);
    let st = p.bake_with(0, Some(cache), false);
    (p, st.coarse_from_cache)
}

#[test]
fn dune_seas_survive_the_cache() {
    let dir = std::env::temp_dir().join(format!("exo-dunes-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let (baked, cached) = planet(&dir);
    assert!(!cached);
    let (loaded, cached) = planet(&dir);
    std::fs::remove_dir_all(&dir).unwrap();
    assert!(cached, "the second bake did not read the cache");
    assert!(!baked.coarse.dunes.seas.is_empty());
    assert_eq!(baked.coarse.dunes, loaded.coarse.dunes);
    for sea in &baked.coarse.dunes.seas {
        let (east, north) = look::tangent_frame(sea.centre);
        for k in 0..400 {
            let d = look::walk(look::walk(sea.centre, east, f64::from(k % 20 - 10) * 137.0, 30_000.0), north, f64::from(k / 20 - 10) * 137.0, 30_000.0);
            let h = baked.height_at(d);
            assert!(h.is_finite());
            assert_eq!(h.to_bits(), loaded.height_at(d).to_bits());
        }
    }
}
