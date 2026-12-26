//! The mountain feet (`borders`): the field survives the coarse cache, and the loaded planet's
//! ground is the baked one's.
use planet_core::{math::v3, Ceilings, Pieces, Planet, Recipe};

fn planet(cache: &std::path::Path) -> (Planet, bool) {
    let text = include_str!("../../../content/planet/hearth.json");
    let pieces = Pieces::parse("relief,plates,rain,valleys,alpine,canyons,farmap,badlands,regions,coasts,dunes,borders").unwrap();
    let mut p = Planet::new(Recipe::for_planet_with(text, 1337, 30_000.0, pieces).unwrap());
    p.ceiling_m = p.recipe.terrain_ceiling(Ceilings::with_atmosphere(30_000.0, 10_000.0).terrain_max);
    let st = p.bake_with(0, Some(cache), false);
    (p, st.coarse_from_cache)
}

#[test]
fn feet_survive_the_cache() {
    let dir = std::env::temp_dir().join(format!("exo-feet-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let (baked, cached) = planet(&dir);
    assert!(!cached);
    let (loaded, cached) = planet(&dir);
    std::fs::remove_dir_all(&dir).unwrap();
    assert!(cached, "the second bake did not read the cache");
    assert!(!baked.coarse.foot.is_empty());
    assert_eq!(baked.coarse.foot, loaded.coarse.foot);
    for k in 0..2000 {
        let y = 1.0 - 2.0 * (f64::from(k) + 0.5) / 2000.0;
        let (s, c) = (f64::from(k) * 2.399963).sin_cos();
        let r = (1.0 - y * y).sqrt();
        let d = v3(r * c, y, r * s);
        let h = baked.height_at(d);
        assert!(h.is_finite());
        assert_eq!(h.to_bits(), loaded.height_at(d).to_bits());
    }
}
