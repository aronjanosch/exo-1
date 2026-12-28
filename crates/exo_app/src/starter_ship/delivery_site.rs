//! Where the Rustbucket may stand at the relay (#384): the landing options of the delivery variant
//! and the clearance check that chose them. Pure geometry in the relay's place frame (x east,
//! y north, z up; heading h faces (sin h, -cos h), the layout's convention), so it runs without
//! a window or physics.
//!
//! The ship is the manifest's boxes (`geometry.json`, bounding boxes in the ship frame) plus the
//! lowered ramp leaf; the site is the relay's box colliders. Two boxes only count when their
//! height ranges overlap (the plateau is levelled, so both stand on the same ground).
use super::geometry::Geometry;
use bevy::math::{DVec2, DVec3};
use display_core::map::Landing;

/// A landing option at the relay, place frame of `ridge_relay`.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Site {
    pub id: &'static str,
    /// What the map and the HUD call it.
    pub label: &'static str,
    pub kind: Landing,
    /// Ship origin (between the feet, on the ground), metres east and north of the receiver mouth.
    pub at: [f64; 2],
    /// Where the nose points (layout convention). 90: east, so the ramp opens west to the receiver.
    pub nose_heading_deg: f64,
    /// Radius of the painted ring (m): the feet's outer corners reach 12.1 m from the origin.
    pub ring_m: f64,
}

/// The two options the delivery compares (#384): the relay's broad pad, far out on the crest,
/// and a freighter apron next to the receiver. Positions are starting values. TODO(initiator).
pub const SITES: [Site; 2] = [
    Site { id: "pad", label: "broad pad", kind: Landing::Pad, at: [75.0, 0.0], nose_heading_deg: 90.0, ring_m: 14.0 },
    Site { id: "apron", label: "freighter apron", kind: Landing::Pad, at: [34.0, 0.0], nose_heading_deg: 90.0, ring_m: 13.0 },
];

/// The Home Run's clearing (r 9, 20 m west of the receiver) between its boulders: too small for
/// this hull (see the test); the delivery variant does not offer it.
pub const UNAVAILABLE: Site = Site { id: "clearing", label: "clearing pad", kind: Landing::Pad, at: [-20.0, 0.0], nose_heading_deg: 270.0, ring_m: 9.0 };

/// Relay colliders farther than this from the receiver (east or north, m) belong to the Home
/// Run's own pads (guide posts, boulders); the delivery variant leaves them out.
pub const RELAY_KEEP_M: f64 = 15.0;

/// A box standing on the ground: centre and half extents in the place frame (z up from the
/// ground), turned `turn_deg` about up.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Block {
    pub centre: DVec3,
    pub half: DVec3,
    pub turn_deg: f64,
}

impl Block {
    fn corners(&self) -> [DVec2; 4] {
        let (s, c) = self.turn_deg.to_radians().sin_cos();
        let r = |x: f64, y: f64| DVec2::new(self.centre.x + x * c - y * s, self.centre.y + x * s + y * c);
        let (hx, hy) = (self.half.x, self.half.y);
        [r(-hx, -hy), r(hx, -hy), r(hx, hy), r(-hx, hy)]
    }

    fn heights(&self) -> (f64, f64) {
        (self.centre.z - self.half.z, self.centre.z + self.half.z)
    }
}

/// The hull's boxes as ship-frame bounding boxes (min, max), with the ramp leaf lowered.
pub fn hull_boxes(geo: &Geometry) -> Vec<(DVec3, DVec3)> {
    let mut out: Vec<(DVec3, DVec3)> = geo
        .boxes
        .iter()
        .map(|b| {
            let h = b.size * 0.5;
            let mut lo = DVec3::splat(f64::INFINITY);
            let mut hi = DVec3::splat(f64::NEG_INFINITY);
            for i in 0..8 {
                let s = DVec3::new(if i & 1 == 0 { -1.0 } else { 1.0 }, if i & 2 == 0 { -1.0 } else { 1.0 }, if i & 4 == 0 { -1.0 } else { 1.0 });
                let p = b.centre + b.rot * (h * s);
                lo = lo.min(p);
                hi = hi.max(p);
            }
            (lo, hi)
        })
        .collect();
    let hinge = geo.anchor("ramp_hinge");
    let drop = geo.anchor("ramp_lowered_deg").at.x.to_radians();
    let (w, len) = (hinge.size.x, hinge.size.y);
    // The lowered leaf runs aft (+z) from the hinge down to the ground.
    out.push((DVec3::new(hinge.at.x - w * 0.5, 0.0, hinge.at.z), DVec3::new(hinge.at.x + w * 0.5, hinge.at.y, hinge.at.z + len * drop.cos())));
    out
}

/// Ship-frame box (min, max) to a place-frame block for a ship origin `at` (east, north) and
/// nose heading. Ship axes: x starboard, y up, z aft; the nose looks along -z.
fn place_block(lo: DVec3, hi: DVec3, at: DVec2, nose_heading_deg: f64) -> Block {
    let (s, c) = nose_heading_deg.to_radians().sin_cos();
    let nose = DVec2::new(s, -c);
    let starboard = DVec2::new(nose.y, -nose.x);
    let aft = -nose;
    let mid = (lo + hi) * 0.5;
    let half = (hi - lo) * 0.5;
    let p = at + starboard * mid.x + aft * mid.z;
    // The block's own x runs along starboard: its turn is starboard's angle from east.
    let turn = starboard.y.atan2(starboard.x).to_degrees();
    Block { centre: DVec3::new(p.x, p.y, mid.y), half: DVec3::new(half.x, half.z, half.y), turn_deg: turn }
}

fn seg_point(p: DVec2, a: DVec2, b: DVec2) -> f64 {
    let ab = b - a;
    let t = ((p - a).dot(ab) / ab.length_squared().max(1e-12)).clamp(0.0, 1.0);
    p.distance(a + ab * t)
}

fn overlap(a: &[DVec2; 4], b: &[DVec2; 4]) -> bool {
    // Separating axes: the edge normals of both rectangles.
    for poly in [a, b] {
        for i in 0..4 {
            let e = poly[(i + 1) % 4] - poly[i];
            let n = DVec2::new(-e.y, e.x);
            let (amin, amax) = a.iter().map(|p| p.dot(n)).fold((f64::INFINITY, f64::NEG_INFINITY), |(lo, hi), v| (lo.min(v), hi.max(v)));
            let (bmin, bmax) = b.iter().map(|p| p.dot(n)).fold((f64::INFINITY, f64::NEG_INFINITY), |(lo, hi), v| (lo.min(v), hi.max(v)));
            if amax < bmin || bmax < amin {
                return false;
            }
        }
    }
    true
}

/// Horizontal gap between two blocks (m); 0 when their footprints overlap.
fn gap(a: &Block, b: &Block) -> f64 {
    let (ca, cb) = (a.corners(), b.corners());
    if overlap(&ca, &cb) {
        return 0.0;
    }
    let mut d = f64::INFINITY;
    for i in 0..4 {
        for p in &ca {
            d = d.min(seg_point(*p, cb[i], cb[(i + 1) % 4]));
        }
        for p in &cb {
            d = d.min(seg_point(*p, ca[i], ca[(i + 1) % 4]));
        }
    }
    d
}

/// The nearest obstacle to the parked hull and the gap to it (m, horizontal; 0 = they touch).
/// Only obstacles whose heights overlap a hull box's count.
pub fn clearance(hull: &[(DVec3, DVec3)], obstacles: &[Block], at: DVec2, nose_heading_deg: f64) -> (f64, Option<usize>) {
    let mut best = (f64::INFINITY, None);
    for (lo, hi) in hull {
        let hb = place_block(*lo, *hi, at, nose_heading_deg);
        let (h0, h1) = hb.heights();
        for (i, o) in obstacles.iter().enumerate() {
            let (o0, o1) = o.heights();
            if o1 <= h0 || o0 >= h1 {
                continue;
            }
            let g = gap(&hb, o);
            if g < best.0 {
                best = (g, Some(i));
            }
        }
    }
    best
}

/// The smallest clearance over a pilot's error box: the origin off by up to `off_m` along and
/// across the nose and the heading off by up to `turn_deg`.
pub fn worst_clearance(hull: &[(DVec3, DVec3)], obstacles: &[Block], site: &Site, off_m: f64, turn_deg: f64) -> f64 {
    let at = DVec2::from(site.at);
    let mut worst = f64::INFINITY;
    for dx in [-off_m, 0.0, off_m] {
        for dy in [-off_m, 0.0, off_m] {
            for dt in [-turn_deg, 0.0, turn_deg] {
                worst = worst.min(clearance(hull, obstacles, at + DVec2::new(dx, dy), site.nose_heading_deg + dt).0);
            }
        }
    }
    worst
}

/// The relay colliders the delivery variant keeps (the relay itself), as blocks.
pub fn relay_blocks(colliders: &[crate::home_run::anchors::BoxCollider]) -> Vec<Block> {
    colliders
        .iter()
        .filter(|c| c.centre[0].abs() <= RELAY_KEEP_M && c.centre[1].abs() <= RELAY_KEEP_M)
        .map(|c| Block { centre: DVec3::from_array(c.centre), half: DVec3::from_array(c.half), turn_deg: c.turn_deg })
        .collect()
}

/// Every relay collider (the Home Run's pads included), as blocks.
pub fn all_relay_blocks(colliders: &[crate::home_run::anchors::BoxCollider]) -> Vec<Block> {
    colliders.iter().map(|c| Block { centre: DVec3::from_array(c.centre), half: DVec3::from_array(c.half), turn_deg: c.turn_deg }).collect()
}

/// Ship origin to the lowered ramp's foot (m along the hull, aft).
pub fn ramp_foot_aft(geo: &Geometry) -> f64 {
    let h = geo.anchor("ramp_hinge");
    h.at.z + h.size.y * geo.anchor("ramp_lowered_deg").at.x.to_radians().cos()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::home_run::anchors::load_relay;

    fn data() -> (Vec<(DVec3, DVec3)>, Vec<Block>, Vec<Block>) {
        let geo = Geometry::load();
        let relay = load_relay();
        (hull_boxes(&geo), relay_blocks(&relay.colliders), all_relay_blocks(&relay.colliders))
    }

    #[test]
    fn a_lone_box_keeps_its_gap_and_turn() {
        let hull = vec![(DVec3::new(-1.0, 0.0, -1.0), DVec3::new(1.0, 2.0, 1.0))];
        let post = [Block { centre: DVec3::new(5.0, 0.0, 1.0), half: DVec3::new(0.5, 0.5, 1.0), turn_deg: 0.0 }];
        let (g, i) = clearance(&hull, &post, DVec2::ZERO, 0.0);
        assert!((g - 3.5).abs() < 1e-9 && i == Some(0), "{g}");
        // A post above the hull's height range does not count.
        let high = [Block { centre: DVec3::new(0.0, 0.0, 5.0), half: DVec3::splat(0.5), turn_deg: 0.0 }];
        assert!(clearance(&hull, &high, DVec2::ZERO, 0.0).0.is_infinite());
        // Overlap is 0.
        assert_eq!(clearance(&hull, &post, DVec2::new(4.0, 0.0), 30.0).0, 0.0);
    }

    #[test]
    fn the_nose_heading_turns_the_hull_into_place() {
        // A long hull (z from -10 to 10) with its nose east lies along east-west.
        let hull = vec![(DVec3::new(-1.0, 0.0, -10.0), DVec3::new(1.0, 2.0, 10.0))];
        let east = [Block { centre: DVec3::new(12.0, 0.0, 1.0), half: DVec3::splat(0.5), turn_deg: 0.0 }];
        let north = [Block { centre: DVec3::new(0.0, 12.0, 1.0), half: DVec3::splat(0.5), turn_deg: 0.0 }];
        assert!((clearance(&hull, &east, DVec2::ZERO, 90.0).0 - 1.5).abs() < 1e-9);
        assert!((clearance(&hull, &north, DVec2::ZERO, 90.0).0 - 10.5).abs() < 1e-9);
        assert!((clearance(&hull, &north, DVec2::ZERO, 0.0).0 - 1.5).abs() < 1e-9);
    }

    /// The real hull and the real relay: both delivery options are clear for a pilot who parks
    /// within 2 m and 5 degrees, the Home Run clearing is not (#384).
    #[test]
    fn the_delivery_sites_clear_the_actual_hull_and_ramp() {
        let (hull, kept, all) = data();
        assert!(!kept.is_empty() && kept.len() < all.len());
        for s in SITES {
            let (g, _) = clearance(&hull, &kept, DVec2::from(s.at), s.nose_heading_deg);
            let worst = worst_clearance(&hull, &kept, &s, 2.0, 5.0);
            println!("site {}: clearance {g:.2} m nominal, {worst:.2} m worst within 2 m / 5 deg", s.id);
            assert!(worst >= 2.0, "{} too tight: {worst:.2} m", s.id);
        }
        // The clearing's boulders and post stand in the hull's way, in either direction.
        for nose in [90.0, 270.0] {
            let c = Site { nose_heading_deg: nose, ..UNAVAILABLE };
            let (g, i) = clearance(&hull, &all, DVec2::from(c.at), nose);
            println!("clearing, nose {nose}: clearance {g:.2} m (obstacle {i:?})");
            assert_eq!(g, 0.0, "the clearing should not fit the trial hull");
        }
        // For the report: the broad pad with the Home Run's guide posts (left out of the variant).
        let posts = worst_clearance(&hull, &all, &SITES[0], 2.0, 5.0);
        println!("broad pad with its guide posts: {:.2} m nominal, {posts:.2} m worst", clearance(&hull, &all, DVec2::from(SITES[0].at), SITES[0].nose_heading_deg).0);
    }

    #[test]
    fn the_feet_stand_inside_each_ring() {
        let geo = Geometry::load();
        let reach = geo.boxes.iter().filter(|b| b.kind == super::super::geometry::Kind::Foot).map(|b| DVec2::new(b.centre.x.abs() + b.size.x * 0.5, b.centre.z.abs() + b.size.z * 0.5).length()).fold(0.0, f64::max);
        println!("feet reach {reach:.2} m from the ship origin; ramp foot {:.2} m aft", ramp_foot_aft(&geo));
        for s in SITES {
            assert!(reach < s.ring_m, "{}: feet {reach:.2} m, ring {}", s.id, s.ring_m);
        }
    }
}
