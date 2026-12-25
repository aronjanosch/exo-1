//! The starter ship's hull from the manifest: compound box colliders, cabin volumes, the helm,
//! and in proxy mode the boxes drawn as ship parts. Mass and inertia stay the ship type's
//! (explicit, `ship::spawn_ship_body`): nothing here adds any.
use super::geometry::{Geometry, Kind};
use crate::ship::{Helm, ShipPart};
use crate::Layer;
use avian3d::prelude::*;
use bevy::math::DVec3;
use bevy::prelude::*;
use bevy::world_serialization::WorldAssetRoot;

/// Marks the hull's GLB root (window runs), a child of the ship.
#[derive(Component)]
pub struct HullModel;

pub fn colour(name: &str) -> Color {
    match name {
        "hull" => Color::srgb(0.95, 0.5, 0.15),
        "inner" => Color::srgb(0.55, 0.55, 0.6),
        "floor" => Color::srgb(0.22, 0.23, 0.25),
        "glass" => Color::srgba(0.3, 0.8, 0.9, 0.12),
        "accent" => Color::srgb(0.95, 0.85, 0.2),
        "dark" => Color::srgb(0.12, 0.12, 0.13),
        _ => Color::srgb(0.8, 0.2, 0.8),
    }
}

/// Colliders, volumes and helm on the ship entity. Proxy boxes are drawn when the manifest has no model.
pub fn add_hull(commands: &mut Commands, ship: Entity, geo: &Geometry) {
    let draw = geo.model.is_none();
    let floor_box = geo.boxes.iter().position(|b| b.kind == Kind::Floor).expect("a floor box");
    commands.entity(ship).with_children(|c| {
        for (i, b) in geo.boxes.iter().enumerate() {
            let t = Transform::from_translation(b.centre.as_vec3()).with_rotation(b.rot.as_quat());
            let mut e = c.spawn((
                t,
                Visibility::default(),
                Name::new(format!("hull:{}", b.name)),
                Collider::cuboid(b.size.x as f32, b.size.y as f32, b.size.z as f32),
                // Crate bodies hit the hull too; only the ramp's walker wedge is out of their contact.
                CollisionLayers::new(Layer::Ship, [Layer::World, Layer::Ship, Layer::Crate]),
            ));
            if draw && b.draw {
                e.insert(ShipPart { size: b.size.as_vec3(), color: colour(&b.colour) });
            }
            if b.name.starts_with("foot_") {
                e.insert(super::gear::GearCollider { at: b.centre.as_vec3(), column: b.kind != Kind::Foot });
            }
            // The support decision reads these colliders' contacts (#376).
            if b.kind == Kind::Foot {
                e.insert(super::support::LandingFoot { bottom: DVec3::new(b.centre.x, b.centre.y - b.size.y * 0.5, b.centre.z) });
            }
            // The walker reads the cabin's frame from one child collider (`walker::cabin_frame`).
            if i == floor_box {
                e.insert(crate::walker::CabinFloor);
            }
        }
    });
    let seat = geo.anchor("seat");
    let stand = geo.anchor("seat_stand");
    // Feet 2 cm above the floor top: the walker's skin, so the first step does not depenetrate.
    commands.entity(ship).insert((geo.cabin(), crate::ship::LandingFeet::STARTER, Helm { seat: seat.at + DVec3::Y * 0.02, stand: stand.at + DVec3::Y * 0.02, forward: seat.forward }));
}

/// Window runs: the hull's GLB under the ship, placed once by the manifest's model transform.
pub fn add_model(commands: &mut Commands, ship: Entity, geo: &Geometry, assets: &AssetServer) {
    let Some(m) = &geo.model else { return };
    let path = m.path.clone();
    commands.entity(ship).with_children(|c| {
        c.spawn((
            WorldAssetRoot(assets.load(GltfAssetLabel::Scene(0).from_asset(path))),
            Transform::from_translation(m.offset.as_vec3()).with_rotation(Quat::from_rotation_y((m.turn_y_deg as f32).to_radians())),
            Visibility::default(),
            HullModel,
        ));
    });
}

/// Centre of mass for contact response, ship frame: the volume-weighted centre of the structure
/// boxes (floor, stair, wall, roof, glass, rail, foot), as if the hull were one shell of even
/// thickness. Furniture, doors, the ramp leaf and dressing do not count; mass and inertia stay the
/// ship type's (`spawn_ship_body`). An approximation: the real hull would carry engines aft and
/// the reactor low, which the box shell does not know.
pub fn centre_of_mass(geo: &Geometry) -> DVec3 {
    let (mut sum, mut total) = (DVec3::ZERO, 0.0);
    for b in geo.boxes.iter().filter(|b| b.kind != Kind::Furniture) {
        let v = b.size.x * b.size.y * b.size.z;
        sum += b.centre * v;
        total += v;
    }
    if total > 0.0 { sum / total } else { DVec3::new(0.0, geo.lower_deck, 0.0) }
}

/// Exact cast of a ray against the manifest's boxes (ship frame): the distance and kind of the
/// first box it hits. `solid`: a ray starting inside a box hits it at 0. The colliders are these
/// boxes one to one (`add_hull`), so this is the hull's collision without a physics world.
pub fn cast_boxes(geo: &Geometry, origin: DVec3, dir: DVec3, max: f64) -> Option<(f64, Option<Kind>)> {
    let mut best: Option<(f64, Option<Kind>)> = None;
    for b in &geo.boxes {
        let inv = b.rot.inverse();
        let (o, d, h) = (inv * (origin - b.centre), inv * dir, b.size * 0.5);
        let (mut t0, mut t1) = (f64::NEG_INFINITY, f64::INFINITY);
        for i in 0..3 {
            if d[i].abs() < 1e-12 {
                if o[i].abs() > h[i] {
                    t0 = f64::INFINITY;
                }
                continue;
            }
            let (a, c) = ((-h[i] - o[i]) / d[i], (h[i] - o[i]) / d[i]);
            t0 = t0.max(a.min(c));
            t1 = t1.min(a.max(c));
        }
        if t0 > t1 || t1 < 0.0 {
            continue;
        }
        let t = t0.max(0.0);
        if t <= max && best.is_none_or(|(bt, _)| t < bt) {
            best = Some((t, Some(b.kind)));
        }
    }
    best
}

/// What a grid of probes over the cabin volumes found (`survey`).
#[derive(Debug, Default)]
pub struct Survey {
    /// Grid points per volume at its own deck.
    pub points: usize,
    /// Floor within 8 cm of the deck height under the point.
    pub floor: usize,
    /// Something above the deck (stair, furniture, a wall's foot): not standing room.
    pub blocked: usize,
    /// Floor points with a free 1.8 m column above (walker height).
    pub headroom: usize,
    /// Floor points not in sight of their volume's middle (behind a wall or a console): no side check.
    pub walled_off: usize,
    /// Probes over holes at the other deck's height (the bay under the gallery level).
    pub hole_probes: usize,
    /// Broken: a fall through, a hole in a deck, an invisible floor, a side that lets a walker out.
    pub faults: Vec<String>,
}

/// Probe the hull with `cast(origin, dir, max) -> (distance, kind)` in the ship frame:
/// - every 0.5 m over each volume (0.4 m in from its sides) a ray down from 1 m above its deck
///   must stop at the deck or on something above it, never below (hole) or nowhere (fall through);
/// - over the volumes at the other deck's height, where no volume has that deck, a ray down must
///   not stop at that height unless it is the stair or a rail top (no invisible floor across the bay);
/// - from each floor point, rays to port, starboard and the bow at knee and chest height must hit
///   the hull before they leave the cabin (+0.5 m): walls keep a walker in. Aft is the ramp opening.
pub fn survey(geo: &Geometry, cast: impl Fn(DVec3, DVec3, f64) -> Option<(f64, Option<Kind>)>) -> Survey {
    let cabin = geo.cabin();
    let mut s = Survey::default();
    let tol = 0.08;
    let grid = |v: &crate::ship::CabinVolume| {
        let mut pts = Vec::new();
        let (inset, step) = (0.4, 0.5);
        let mut x = v.min.x + inset;
        while x <= v.max.x - inset + 1e-9 {
            let mut z = v.min.z + inset;
            while z <= v.max.z - inset + 1e-9 {
                pts.push((x, z));
                z += step;
            }
            x += step;
        }
        pts
    };
    for v in &cabin.volumes {
        let deck = v.floor();
        for (x, z) in grid(v) {
            s.points += 1;
            let top = DVec3::new(x, deck + 1.0, z);
            match cast(top, DVec3::NEG_Y, deck + 1.5) {
                None => s.faults.push(format!("{}: falls through at x {x:.2} z {z:.2}", v.name)),
                Some((t, _)) => {
                    let y = top.y - t;
                    if (y - deck).abs() <= tol {
                        s.floor += 1;
                        let feet = DVec3::new(x, deck + 0.02, z);
                        if cast(feet, DVec3::Y, 1.8).is_none() {
                            s.headroom += 1;
                        }
                        // Only spots a walker can reach from the volume's middle: a volume's box corner
                        // may lie beyond an angled wall (the bridge nose), outside the hull.
                        let mid = DVec3::new((v.min.x + v.max.x) * 0.5, deck + 1.4, (v.min.z + v.max.z) * 0.5);
                        let to = feet + DVec3::Y * 1.4 - mid;
                        if to.length() > 1e-6 && cast(mid, to.normalize(), to.length()).is_some() {
                            s.walled_off += 1;
                            continue;
                        }
                        for (dir, what) in [(DVec3::X, "starboard"), (DVec3::NEG_X, "port"), (DVec3::NEG_Z, "bow")] {
                            for h in [0.5, 1.4] {
                                let o = feet + DVec3::Y * h;
                                // March to the first point out of the cabin, then ask for a hit before it.
                                let mut d = 0.0;
                                while cabin.contains(o + dir * d, 0.5) && d < 40.0 {
                                    d += 0.1;
                                }
                                if cast(o, dir, d).is_none() {
                                    s.faults.push(format!("{}: open to {what} at x {x:.2} z {z:.2} h {h}", v.name));
                                }
                            }
                        }
                    } else if y > deck {
                        s.blocked += 1;
                    } else {
                        s.faults.push(format!("{}: hole at x {x:.2} z {z:.2} (first hit y {y:.2}, deck {deck:.2})", v.name));
                    }
                }
            }
        }
        // The other decks' heights inside this volume: no floor there unless a volume with that deck covers the spot.
        for other in [geo.lower_deck, geo.main_deck] {
            if (other - deck).abs() < 0.5 || other < v.min.y + 0.5 || other > v.max.y - 0.5 {
                continue;
            }
            for (x, z) in grid(v) {
                let p = DVec3::new(x, other + 0.05, z);
                if cabin.volumes.iter().any(|u| (u.floor() - other).abs() < 0.05 && u.contains(p, 0.4)) {
                    continue;
                }
                s.hole_probes += 1;
                let top = DVec3::new(x, other + 1.0, z);
                if let Some((t, kind)) = cast(top, DVec3::NEG_Y, 1.5)
                    && ((top.y - t) - other).abs() <= tol
                    && !matches!(kind, Some(Kind::Stair | Kind::Rail))
                {
                    s.faults.push(format!("{}: invisible floor at y {other:.2}, x {x:.2} z {z:.2} ({kind:?})", v.name));
                }
            }
        }
    }
    s
}

#[cfg(test)]
mod tests {
    use super::*;

    fn shipped() -> Geometry {
        let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../content").join(super::super::geometry::PATH);
        Geometry::parse(&std::fs::read_to_string(path).unwrap()).unwrap()
    }

    #[test]
    fn the_hull_has_floor_under_every_deck_and_walls_around_it() {
        let geo = shipped();
        let s = survey(&geo, |o, d, m| cast_boxes(&geo, o, d, m));
        println!("survey ({}): {} points, {} floor, {} with headroom, {} blocked, {} walled off, {} hole probes", geo.source, s.points, s.floor, s.headroom, s.blocked, s.walled_off, s.hole_probes);
        assert!(s.faults.is_empty(), "{} faults:\n{}", s.faults.len(), s.faults.join("\n"));
        // A convex envelope or a stray box filling the decks would leave little standing room.
        assert!(s.headroom as f64 > 0.6 * s.points as f64, "standing room {} of {}", s.headroom, s.points);
        assert!(s.hole_probes > 0, "the bay is open above the lower deck");
    }

    #[test]
    fn the_survey_finds_a_hole_and_an_invisible_floor() {
        // The probe itself: drop the main floor, then lay a slab across the bay at main-deck height.
        let geo = shipped();
        let mut holed = geo.clone();
        holed.boxes.retain(|b| b.name != "main_floor");
        assert!(survey(&holed, |o, d, m| cast_boxes(&holed, o, d, m)).faults.iter().any(|f| f.contains("hole") || f.contains("falls through")));
        let mut slab = geo.clone();
        let mut b = geo.boxes.iter().find(|b| b.name == "main_floor").unwrap().clone();
        b.centre = DVec3::new(-1.0, geo.main_deck - 0.125, 10.0);
        b.size = DVec3::new(2.0, 0.25, 2.0);
        slab.boxes.push(b);
        assert!(survey(&slab, |o, d, m| cast_boxes(&slab, o, d, m)).faults.iter().any(|f| f.contains("invisible floor")));
    }

    #[test]
    fn the_centre_of_mass_lies_inside_the_hull_between_the_feet() {
        let geo = shipped();
        let c = centre_of_mass(&geo);
        let feet: Vec<DVec3> = geo.footprint();
        let (lo, hi) = feet.iter().fold((DVec3::MAX, DVec3::MIN), |(a, b), p| (a.min(*p), b.max(*p)));
        assert!(c.x > lo.x && c.x < hi.x && c.z > lo.z && c.z < hi.z, "{c:?} outside the feet {lo:?}..{hi:?}");
        assert!(c.y > 0.5 && c.y < geo.main_deck + 3.0, "{c:?}");
    }
}
