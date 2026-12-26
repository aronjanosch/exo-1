//! Floating islands: the height on top is the collision mesh's, and only for what is above it;
//! the props stand in the same places on every machine.
use planet_core::*;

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
