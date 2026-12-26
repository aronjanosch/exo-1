//! Room to fly (`borders`): around a landing place the ground rises no steeper than the limit,
//! and its levelled ground stands dry. A wall beside the start catches a ship that goes forward
//! early and never lets go of it.
use planet_core::room::{FULL_M, SLOPE_DEG, is_landing_place};
use planet_core::*;

/// Every place of Hearth, as the game loads them.
fn places() -> Vec<Place> {
    std::fs::read_dir(concat!(env!("CARGO_MANIFEST_DIR"), "/../../content/place"))
        .unwrap()
        .map(|e| e.unwrap().path())
        .filter(|p| p.extension().is_some_and(|x| x == "json"))
        .filter_map(|p| {
            let mut v: serde_json::Value = serde_json::from_str(&std::fs::read_to_string(p).unwrap()).unwrap();
            v.as_object_mut().unwrap().remove("_comment");
            let place: Place = serde_json::from_value(v).unwrap();
            (place.planet == "hearth").then_some(place)
        })
        .collect()
}

#[test]
fn landing_places_have_room_to_fly() {
    let text = include_str!("../../../content/planet/hearth.json");
    let pieces = Pieces::parse("relief,plates,rain,valleys,alpine,canyons,badlands,regions,farmap,coasts,dunes,borders").unwrap();
    let mut p = Planet::new(Recipe::for_planet_with(text, 1337, 30_000.0, pieces).unwrap());
    p.ceiling_m = p.recipe.terrain_ceiling(Ceilings::with_atmosphere(30_000.0, 10_000.0).terrain_max);
    let all = places();
    p.set_places(all.clone()).unwrap();
    p.bake_with(0, None, false);
    for place in all.iter().filter(|x| is_landing_place(x)) {
        let site = p.sites.iter().find(|s| s.id == place.id).unwrap();
        for d in p.levelled_points(&place.id) {
            assert!(p.sample(d).water_depth <= 0.0, "{}: water on its levelled ground", place.id);
        }
        // From the centre, so the levelled ground's own size only adds room.
        let (east, north) = (v3(0.0, 0.0, 1.0).cross(site.dir).normalized(), site.dir.cross(v3(0.0, 0.0, 1.0).cross(site.dir).normalized()));
        for r in [50.0, 100.0, 150.0, 200.0, FULL_M] {
            for k in 0..72 {
                let a = f64::from(k) * std::f64::consts::TAU / 72.0;
                let d = (site.dir * (r / p.radius).cos() + (east * a.cos() + north * a.sin()) * (r / p.radius).sin()).normalized();
                let rise = p.height_at(d) - site.ground_m;
                let limit = r * SLOPE_DEG.to_radians().tan() + 10.0;
                assert!(rise <= limit, "{}: {rise:.0} m up at {r} m, limit {limit:.0}", place.id);
            }
        }
    }
}
