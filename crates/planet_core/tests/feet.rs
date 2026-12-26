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

/// A hand-placed place in water is raised above it. A cached bake must raise it the same, or a
/// second start (and a crewmate with a cache) has other ground than the first.
#[test]
fn a_wet_place_is_as_high_from_the_cache() {
    let dir = std::env::temp_dir().join(format!("exo-wet-place-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let text = include_str!("../../../content/planet/hearth.json");
    let pieces = Pieces::parse("relief,plates,rain,valleys,alpine,canyons,badlands,regions,farmap").unwrap();
    let start: planet_core::Place = serde_json::from_str(r#"{"id":"start_plot","planet":"hearth","lat_deg":90.0,"lon_deg":0.0,"edits":[{"type":"flatten","order":0,"radius_m":35.0,"rolloff_m":15.0}],"pads":[]}"#).unwrap();
    let bake = || {
        let mut p = Planet::new(Recipe::for_planet_with(text, 1337, 30_000.0, pieces).unwrap());
        p.ceiling_m = p.recipe.terrain_ceiling(Ceilings::with_atmosphere(30_000.0, 10_000.0).terrain_max);
        p.set_places(vec![start.clone()]).unwrap();
        let st = p.bake_with(0, Some(&dir), false);
        (p, st)
    };
    let (baked, st) = bake();
    assert!(st.quota_misses.iter().any(|m| m.contains("start_plot: stands in water")), "the start plot is dry now: pick a wet spot");
    let (loaded, st) = bake();
    std::fs::remove_dir_all(&dir).unwrap();
    assert!(st.coarse_from_cache);
    let pole = v3(0.0, 1.0, 0.0);
    assert_eq!(baked.height_at(pole).to_bits(), loaded.height_at(pole).to_bits());
}
