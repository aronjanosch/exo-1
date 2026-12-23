//! Site anchors of the home-run trial: where things stand, in metres in a place frame
//! (x east, y north, z up) with a heading. No Bevy types except glam maths, so the layout
//! files can be parsed and checked without a window.
use bevy::math::{DQuat, DVec3};
use serde_json::Value;

/// Position and heading in a place frame. `heading_deg` turns counter-clockwise seen from above,
/// 0 faces south (the city plan's convention, see `town::Frame::rotation`).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct SitePose {
    pub at: DVec3,
    pub heading_deg: f64,
}

/// A wall screen: its pose and its size (width, height) in metres.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ScreenMount {
    pub at: SitePose,
    pub size_m: [f64; 2],
}

#[derive(Clone, Debug, PartialEq)]
pub struct PortAnchors {
    pub ship_park: SitePose,
    pub player_start: SitePose,
    pub desk: SitePose,
    pub desk_screen: ScreenMount,
    pub pickups: [SitePose; 2],
    /// Rectangle of the port's yard (metres east, north of the place) where the old city plan's placements are dropped.
    pub town_exclude: ([f64; 2], [f64; 2]),
}

#[derive(Clone, Debug, PartialEq)]
pub struct Landing {
    pub id: String,
    /// Pad centre; `heading_deg` is the ship's heading when parked there (layout `ship_heading_deg`).
    pub pose: SitePose,
    pub radius_m: f64,
    /// The layout's `approach_from_deg`, as the terrain lane measured it.
    pub approach_heading_deg: f64,
}

/// A box that detects the parcel: an axis-aligned box in its own turned frame.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ReceiverVolume {
    pub centre: DVec3,
    pub half: DVec3,
    pub heading_deg: f64,
}

impl ReceiverVolume {
    /// Whether `p` (place frame) is inside the turned box.
    pub fn contains(&self, p: DVec3) -> bool {
        let d = p - self.centre;
        let a = (-self.heading_deg).to_radians();
        let (s, c) = a.sin_cos();
        let local = DVec3::new(d.x * c - d.y * s, d.x * s + d.y * c, d.z);
        local.x.abs() <= self.half.x && local.y.abs() <= self.half.y && local.z.abs() <= self.half.z
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct RelayAnchors {
    pub landings: Vec<Landing>,
    pub receiver: ReceiverVolume,
    pub receiver_use: SitePose,
    pub screen: ScreenMount,
    pub masts: [DVec3; 2],
    /// Top of each mast (beacon height); the layout's `mast_tops`, else 20 m over the base.
    pub mast_tops: [DVec3; 2],
}

#[derive(Clone, Debug, PartialEq)]
pub struct Piece {
    pub model: String,
    pub at: [f64; 3],
    pub turn_deg: f64,
}

#[derive(Clone, Debug, PartialEq)]
pub struct BoxCollider {
    pub centre: [f64; 3],
    pub half: [f64; 3],
    pub turn_deg: f64,
}

/// A site's `layout.json`: model pieces, box colliders and the typed anchors.
#[derive(Clone, Debug, PartialEq)]
pub struct Layout<A> {
    pub pieces: Vec<Piece>,
    pub colliders: Vec<BoxCollider>,
    pub anchors: A,
}

fn num(v: &Value, what: &str) -> Result<f64, String> {
    v.as_f64().ok_or_else(|| format!("{what}: expected a number"))
}

fn vec3(v: &Value, what: &str) -> Result<[f64; 3], String> {
    let a = v.as_array().filter(|a| a.len() == 3).ok_or_else(|| format!("{what}: expected 3 numbers"))?;
    Ok([num(&a[0], what)?, num(&a[1], what)?, num(&a[2], what)?])
}

fn dvec(v: &Value, what: &str) -> Result<DVec3, String> {
    vec3(v, what).map(DVec3::from_array)
}

fn pose(v: &Value, what: &str) -> Result<SitePose, String> {
    Ok(SitePose { at: dvec(&v["at"], &format!("{what}.at"))?, heading_deg: num(&v["heading_deg"], &format!("{what}.heading_deg"))? })
}

/// A screen is a pose with `size_m` beside `at` and `heading_deg`.
fn screen(v: &Value, what: &str) -> Result<ScreenMount, String> {
    let s = v["size_m"].as_array().filter(|a| a.len() == 2).ok_or_else(|| format!("{what}.size_m: expected 2 numbers"))?;
    Ok(ScreenMount { at: pose(v, what)?, size_m: [num(&s[0], what)?, num(&s[1], what)?] })
}

fn range(v: &Value, what: &str) -> Result<[f64; 2], String> {
    let a = v.as_array().filter(|a| a.len() == 2).ok_or_else(|| format!("{what}: expected 2 numbers"))?;
    Ok([num(&a[0], what)?, num(&a[1], what)?])
}

fn field<'a>(v: &'a Value, key: &str) -> Result<&'a Value, String> {
    v.get(key).ok_or_else(|| format!("{key}: missing"))
}

fn list<'a>(v: &'a Value, key: &str) -> Result<&'a Vec<Value>, String> {
    field(v, key)?.as_array().ok_or_else(|| format!("{key}: expected a list"))
}

fn parse_common(v: &Value) -> Result<(Vec<Piece>, Vec<BoxCollider>), String> {
    let mut pieces = Vec::new();
    for (i, p) in list(v, "pieces")?.iter().enumerate() {
        pieces.push(Piece {
            model: p["model"].as_str().ok_or_else(|| format!("pieces[{i}].model: expected text"))?.to_string(),
            at: vec3(&p["at"], &format!("pieces[{i}].at"))?,
            turn_deg: num(&p["turn_deg"], &format!("pieces[{i}].turn_deg"))?,
        });
    }
    let mut colliders = Vec::new();
    for (i, c) in list(v, "colliders")?.iter().enumerate() {
        colliders.push(BoxCollider {
            centre: vec3(&c["centre"], &format!("colliders[{i}].centre"))?,
            half: vec3(&c["half"], &format!("colliders[{i}].half"))?,
            turn_deg: num(&c["turn_deg"], &format!("colliders[{i}].turn_deg"))?,
        });
    }
    Ok((pieces, colliders))
}

pub fn parse_port(text: &str) -> Result<Layout<PortAnchors>, String> {
    let v: Value = serde_json::from_str(text).map_err(|e| e.to_string())?;
    let (pieces, colliders) = parse_common(&v)?;
    let a = field(&v, "anchors")?;
    let pk = list(a, "pickups")?;
    if pk.len() != 2 {
        return Err("anchors.pickups: expected 2 poses".into());
    }
    let anchors = PortAnchors {
        ship_park: pose(field(a, "ship_park")?, "ship_park")?,
        player_start: pose(field(a, "player_start")?, "player_start")?,
        desk: pose(field(a, "desk")?, "desk")?,
        desk_screen: screen(field(a, "desk_screen")?, "desk_screen")?,
        pickups: [pose(&pk[0], "pickups[0]")?, pose(&pk[1], "pickups[1]")?],
        town_exclude: {
            let t = field(a, "town_exclude")?;
            (range(&t["east"], "town_exclude.east")?, range(&t["north"], "town_exclude.north")?)
        },
    };
    Ok(Layout { pieces, colliders, anchors })
}

pub fn parse_relay(text: &str) -> Result<Layout<RelayAnchors>, String> {
    let v: Value = serde_json::from_str(text).map_err(|e| e.to_string())?;
    let (pieces, colliders) = parse_common(&v)?;
    let a = field(&v, "anchors")?;
    let mut landings = Vec::new();
    for (i, l) in list(a, "landings")?.iter().enumerate() {
        landings.push(Landing {
            id: l["id"].as_str().ok_or_else(|| format!("landings[{i}].id: expected text"))?.to_string(),
            // The layout's `ship_heading_deg` names the ramp side (+z of the ship); a pose's heading is
            // the nose, as at the port, so it is turned half a circle.
            pose: SitePose { at: dvec(&l["at"], &format!("landings[{i}].at"))?, heading_deg: (num(&l["ship_heading_deg"], &format!("landings[{i}].ship_heading_deg"))? + 180.0 + 180.0).rem_euclid(360.0) - 180.0 },
            radius_m: num(&l["radius_m"], &format!("landings[{i}].radius_m"))?,
            approach_heading_deg: num(&l["approach_from_deg"], &format!("landings[{i}].approach_from_deg"))?,
        });
    }
    let r = field(a, "receiver")?;
    let m = list(a, "masts")?;
    if m.len() != 2 {
        return Err("anchors.masts: expected 2 positions".into());
    }
    let anchors = RelayAnchors {
        landings,
        receiver: ReceiverVolume { centre: dvec(&r["centre"], "receiver.centre")?, half: dvec(&r["half"], "receiver.half")?, heading_deg: num(&r["heading_deg"], "receiver.heading_deg")? },
        receiver_use: pose(field(a, "receiver_use")?, "receiver_use")?,
        screen: screen(field(a, "screen")?, "screen")?,
        masts: [dvec(&m[0], "masts[0]")?, dvec(&m[1], "masts[1]")?],
        mast_tops: match a.get("mast_tops").and_then(|t| t.as_array()).filter(|t| t.len() == 2) {
            Some(t) => [dvec(&t[0], "mast_tops[0]")?, dvec(&t[1], "mast_tops[1]")?],
            None => [dvec(&m[0], "masts[0]")? + DVec3::Z * 20.0, dvec(&m[1], "masts[1]")? + DVec3::Z * 20.0],
        },
    };
    Ok(Layout { pieces, colliders, anchors })
}

/// Built-in port layout for unit tests (the shipped file is the real one).
pub const PORT_FIXTURE: &str = r#"{
  "pieces": [],
  "colliders": [],
  "anchors": {
    "ship_park": { "at": [0, 0, 0], "heading_deg": 0 },
    "player_start": { "at": [-10, 0, 0], "heading_deg": 90 },
    "desk": { "at": [-30, 12, 0], "heading_deg": 0 },
    "desk_screen": { "at": [-30, 13, 1.6], "heading_deg": 0, "size_m": [1.2, 0.7] },
    "pickups": [ { "at": [-12, -8, 0], "heading_deg": 0 }, { "at": [-12, 8, 0], "heading_deg": 0 } ],
    "town_exclude": { "east": [-20, 80], "north": [-45, 40] }
  }
}"#;

/// Built-in relay layout (positions relative to the relay's own origin).
pub const RELAY_FIXTURE: &str = r#"{
  "pieces": [],
  "colliders": [],
  "anchors": {
    "landings": [
      { "id": "a", "at": [0, 0, 0], "ship_heading_deg": 0, "radius_m": 12, "approach_from_deg": 0 },
      { "id": "b", "at": [40, 0, 0], "ship_heading_deg": 0, "radius_m": 12, "approach_from_deg": 0 }
    ],
    "receiver": { "centre": [-15, 10, 1], "half": [1.5, 1.5, 1.5], "heading_deg": 0 },
    "receiver_use": { "at": [-15, 7, 0], "heading_deg": 0 },
    "screen": { "at": [-15, 12, 2], "heading_deg": 0, "size_m": [2.0, 1.2] },
    "masts": [ [-20, 14, 0], [-10, 14, 0] ]
  }
}"#;

/// The layout file of a site. A missing file is an error in the log (once, each site loads once);
/// the fixture then keeps the run going so the rest of the game still starts.
fn read_or(sub: &str, fixture: &str) -> String {
    let path = format!("{}/home_run/{sub}/layout.json", crate::content_dir());
    std::fs::read_to_string(&path).unwrap_or_else(|e| {
        bevy::log::error!("home run: {path} is missing ({e}); using the built-in fixture");
        fixture.to_string()
    })
}

pub fn load_port() -> Layout<PortAnchors> {
    parse_port(&read_or("port", PORT_FIXTURE)).unwrap_or_else(|e| panic!("content/home_run/port/layout.json: {e}"))
}

pub fn load_relay() -> Layout<RelayAnchors> {
    parse_relay(&read_or("relay", RELAY_FIXTURE)).unwrap_or_else(|e| panic!("content/home_run/relay/layout.json: {e}"))
}

/// A pose in world space: `rot` maps glTF axes (x right, y up, z front) onto the world.
#[derive(Clone, Copy, Debug)]
pub struct WorldSpot {
    pub pos: DVec3,
    pub rot: DQuat,
}

/// A place's frame on its planet: converts site poses to world space.
pub struct PlaceFrame {
    frame: crate::town::Frame,
}

impl PlaceFrame {
    pub fn of(planet: &crate::env::PlanetRes, place_id: &str) -> Option<PlaceFrame> {
        crate::town::Frame::of_place(planet, place_id).map(|frame| PlaceFrame { frame })
    }

    /// World position on the ground below the pose plus its `z` lift.
    pub fn world_pos(&self, planet: &crate::env::PlanetRes, p: SitePose) -> DVec3 {
        self.world_point(planet, p.at)
    }

    pub fn world_point(&self, planet: &crate::env::PlanetRes, at: DVec3) -> DVec3 {
        self.frame.ground(planet, at.x, at.y, at.z).0
    }

    /// Up at the pose (unit, planet space).
    pub fn up_at(&self, planet: &crate::env::PlanetRes, at: DVec3) -> DVec3 {
        self.frame.ground(planet, at.x, at.y, 0.0).1
    }

    /// glTF-axes rotation (x, y up, z front) turned by the pose's heading.
    pub fn world_rot(&self, planet: &crate::env::PlanetRes, p: SitePose) -> DQuat {
        self.frame.rotation(self.up_at(planet, p.at), p.heading_deg)
    }

    /// Position and glTF-axes rotation of a pose (the front, +z, looks along the heading).
    pub fn spot(&self, planet: &crate::env::PlanetRes, p: SitePose) -> WorldSpot {
        WorldSpot { pos: self.world_pos(planet, p), rot: self.world_rot(planet, p) }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn fixtures_parse_with_two_pickups_and_two_masts() {
        let port = parse_port(PORT_FIXTURE).unwrap();
        assert_eq!(port.anchors.pickups.len(), 2);
        assert_eq!(port.anchors.desk.at, DVec3::new(-30.0, 12.0, 0.0));
        let relay = parse_relay(RELAY_FIXTURE).unwrap();
        assert_eq!(relay.anchors.landings.len(), 2);
        assert!(relay.anchors.screen.size_m.iter().all(|s| s.is_finite() && *s > 0.0));
    }

    #[test]
    fn the_shipped_layouts_parse() {
        let port = load_port();
        assert_eq!(port.anchors.pickups.len(), 2);
        assert!(!port.pieces.is_empty() && !port.colliders.is_empty());
        let relay = load_relay();
        assert_eq!(relay.anchors.landings.len(), 2);
        assert!(relay.anchors.screen.size_m.iter().all(|s| *s > 0.0));
    }

    #[test]
    fn a_missing_anchor_names_the_field() {
        let err = parse_port(r#"{"pieces":[],"colliders":[],"anchors":{}}"#).unwrap_err();
        assert!(err.contains("pickups"), "{err}");
    }

    #[test]
    fn receiver_box_follows_its_heading() {
        let v = ReceiverVolume { centre: DVec3::new(10.0, 0.0, 1.0), half: DVec3::new(3.0, 0.5, 1.0), heading_deg: 90.0 };
        // Turned a quarter: the long side (3 m) lies along world y.
        assert!(v.contains(DVec3::new(10.0, 2.5, 1.0)));
        assert!(!v.contains(DVec3::new(12.5, 0.0, 1.0)));
        assert!(!v.contains(DVec3::new(10.0, 0.0, 2.5)));
    }
}
