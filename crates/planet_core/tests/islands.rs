//! Floating islands: the height on top is the collision mesh's, and only for what is above it.
use planet_core::*;

#[test]
fn the_top_is_ground_for_what_stands_on_it_and_not_for_what_flies_under_it() {
    let text = include_str!("../../../content/planet/hearth.json");
    let pieces = Pieces::parse("relief,plates,rain,farmap,islands").unwrap();
    let mut p = Planet::new(Recipe::for_planet_with(text, 1337, 30_000.0, pieces).unwrap());
    p.ceiling_m = p.recipe.terrain_ceiling(Ceilings::with_atmosphere(30_000.0, 10_000.0).terrain_max);
    p.bake_with(0, None, false);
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
