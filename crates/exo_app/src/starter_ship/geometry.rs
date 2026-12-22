//! The starter ship's geometry manifest (`content/ship/starter_trial/geometry.json`, format in the
//! folder's README): colliders, cabin volumes and named anchors in the ship body frame (x starboard,
//! y up, z aft, origin on the support plane). No Bevy types except glam maths, so the file can be
//! checked without a window.
use bevy::math::{DQuat, DVec3};
use serde_json::Value;
use std::collections::BTreeMap;

pub const PATH: &str = "ship/starter_trial/geometry.json";

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    Floor,
    Stair,
    Wall,
    Roof,
    Rail,
    Glass,
    Foot,
    Furniture,
}

impl Kind {
    fn parse(s: &str) -> Result<Kind, String> {
        Ok(match s {
            "floor" => Kind::Floor,
            "stair" => Kind::Stair,
            "wall" => Kind::Wall,
            "roof" => Kind::Roof,
            "rail" => Kind::Rail,
            "glass" => Kind::Glass,
            "foot" => Kind::Foot,
            "furniture" => Kind::Furniture,
            _ => return Err(format!("unknown kind '{s}'")),
        })
    }
    /// Something to stand on.
    pub fn walkable(self) -> bool {
        matches!(self, Kind::Floor | Kind::Stair)
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct GeoBox {
    pub name: String,
    pub centre: DVec3,
    /// Full extents.
    pub size: DVec3,
    pub rot: DQuat,
    pub kind: Kind,
    pub colour: String,
    pub draw: bool,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Anchor {
    pub at: DVec3,
    pub forward: DVec3,
    pub size: DVec3,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Model {
    /// Asset path below `content/`.
    pub path: String,
    pub offset: DVec3,
    pub turn_y_deg: f64,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Volume {
    pub name: String,
    pub min: DVec3,
    pub max: DVec3,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Geometry {
    pub source: String,
    pub main_deck: f64,
    pub lower_deck: f64,
    pub model: Option<Model>,
    pub boxes: Vec<GeoBox>,
    pub volumes: Vec<Volume>,
    pub anchors: BTreeMap<String, Anchor>,
}

/// Anchors every manifest must have (README, "Anchors").
pub const REQUIRED: [&str; 12] = [
    "player_start",
    "case_small",
    "case_medium",
    "seat",
    "seat_stand",
    "ramp_hinge",
    "ramp_lowered_deg",
    "ramp_control_outside",
    "ramp_control_inside",
    "door_service",
    "clamp",
    "window_mess",
];

fn v3(v: &Value, what: &str) -> Result<DVec3, String> {
    let a = v.as_array().filter(|a| a.len() == 3).ok_or_else(|| format!("{what}: expected [x, y, z]"))?;
    let f = |i: usize| a[i].as_f64().ok_or_else(|| format!("{what}: not a number"));
    let p = DVec3::new(f(0)?, f(1)?, f(2)?);
    if !p.is_finite() {
        return Err(format!("{what}: not finite"));
    }
    Ok(p)
}

impl Geometry {
    pub fn parse(text: &str) -> Result<Geometry, String> {
        let v: Value = serde_json::from_str(text).map_err(|e| e.to_string())?;
        if v["version"].as_u64() != Some(1) {
            return Err("version: expected 1".into());
        }
        let num = |k: &str| v[k].as_f64().ok_or_else(|| format!("{k}: expected a number"));
        let model = match &v["model"] {
            Value::Null => None,
            m => Some(Model {
                path: m["path"].as_str().ok_or("model.path")?.to_string(),
                offset: v3(&m["offset"], "model.offset")?,
                turn_y_deg: m["turn_y_deg"].as_f64().ok_or("model.turn_y_deg")?,
            }),
        };
        let mut boxes = Vec::new();
        for b in v["boxes"].as_array().ok_or("boxes: expected a list")? {
            let name = b["name"].as_str().ok_or("box name")?.to_string();
            let rot = match &b["rot"] {
                Value::Null => DQuat::IDENTITY,
                r => {
                    let a = r.as_array().filter(|a| a.len() == 4).ok_or_else(|| format!("{name}: rot [x, y, z, w]"))?;
                    let f = |i: usize| a[i].as_f64().ok_or_else(|| format!("{name}: rot"));
                    DQuat::from_xyzw(f(0)?, f(1)?, f(2)?, f(3)?).normalize()
                }
            };
            let size = v3(&b["size"], &name)?;
            if size.min_element() <= 0.0 {
                return Err(format!("{name}: size must be positive"));
            }
            boxes.push(GeoBox {
                centre: v3(&b["centre"], &name)?,
                size,
                rot,
                kind: Kind::parse(b["kind"].as_str().unwrap_or(""))?,
                colour: b["colour"].as_str().unwrap_or("hull").to_string(),
                draw: b["draw"].as_bool().unwrap_or(true),
                name,
            });
        }
        let mut volumes = Vec::new();
        for x in v["volumes"].as_array().ok_or("volumes: expected a list")? {
            let name = x["name"].as_str().ok_or("volume name")?.to_string();
            let (min, max) = (v3(&x["min"], &name)?, v3(&x["max"], &name)?);
            if !min.cmplt(max).all() {
                return Err(format!("volume {name}: min must be below max"));
            }
            volumes.push(Volume { name, min, max });
        }
        let mut anchors = BTreeMap::new();
        for (k, a) in v["anchors"].as_object().ok_or("anchors: expected an object")? {
            let at = v3(&a["at"], k)?;
            let forward = if a["forward"].is_null() { DVec3::NEG_Z } else { v3(&a["forward"], k)?.normalize_or(DVec3::NEG_Z) };
            let size = if a["size"].is_null() { DVec3::ZERO } else { v3(&a["size"], k)? };
            anchors.insert(k.clone(), Anchor { at, forward, size });
        }
        for r in REQUIRED {
            if !anchors.contains_key(r) {
                return Err(format!("anchor '{r}' missing"));
            }
        }
        if volumes.is_empty() {
            return Err("no volumes".into());
        }
        Ok(Geometry { source: v["source"].as_str().unwrap_or("?").to_string(), main_deck: num("main_deck")?, lower_deck: num("lower_deck")?, model, boxes, volumes, anchors })
    }

    pub fn load() -> Geometry {
        Geometry::load_with_text().0
    }

    /// The manifest and the text it was read from (its fingerprint names the hull to other players).
    pub fn load_with_text() -> (Geometry, String) {
        let path = std::path::Path::new(&crate::content_dir()).join(PATH);
        let text = std::fs::read_to_string(&path).unwrap_or_else(|e| panic!("{}: {e}", path.display()));
        let geo = Geometry::parse(&text).unwrap_or_else(|e| panic!("{}: {e}", path.display()));
        (geo, text)
    }

    pub fn anchor(&self, name: &str) -> Anchor {
        *self.anchors.get(name).unwrap_or_else(|| panic!("starter ship: no anchor '{name}'"))
    }

    pub fn cabin(&self) -> crate::ship::CabinShape {
        crate::ship::CabinShape { volumes: self.volumes.iter().map(|v| crate::ship::CabinVolume { name: v.name.clone(), min: v.min, max: v.max }).collect() }
    }

    /// Ground points under the hull, ship frame (y 0): the landing feet's centres, or the volumes' corners.
    pub fn footprint(&self) -> Vec<DVec3> {
        let feet: Vec<DVec3> = self.boxes.iter().filter(|b| b.kind == Kind::Foot).map(|b| DVec3::new(b.centre.x, 0.0, b.centre.z)).collect();
        if !feet.is_empty() {
            return feet;
        }
        self.volumes.iter().flat_map(|v| [DVec3::new(v.min.x, 0.0, v.min.z), DVec3::new(v.max.x, 0.0, v.max.z)]).collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn shipped() -> Geometry {
        let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../content").join(PATH);
        Geometry::parse(&std::fs::read_to_string(path).unwrap()).unwrap()
    }

    #[test]
    fn the_shipped_manifest_parses_with_every_anchor() {
        let g = shipped();
        assert!(g.boxes.iter().any(|b| b.kind == Kind::Floor));
        assert!(g.boxes.iter().any(|b| b.kind == Kind::Foot), "the ship stands on feet");
    }

    #[test]
    fn anchors_on_decks_are_inside_the_cabin() {
        // A seat or clamp outside every volume would put the walker or the case outside the ship.
        let g = shipped();
        let cabin = g.cabin();
        for name in ["seat", "seat_stand", "clamp", "ramp_control_inside"] {
            let a = g.anchor(name);
            assert!(cabin.contains(a.at + DVec3::Y * 0.05, 0.0), "{name} at {:?} is outside the cabin", a.at);
        }
        for name in ["player_start", "case_small", "case_medium"] {
            let a = g.anchor(name);
            assert!(!cabin.contains(a.at, 0.5), "{name} must be outside the cabin");
        }
        // The outside ramp panel sits on the stern plating (#376): outside, reachable from the ground.
        let a = g.anchor("ramp_control_outside");
        assert!(!cabin.contains(a.at, 0.05) && (0.8..2.0).contains(&a.at.y), "ramp_control_outside at {:?}", a.at);
    }

    #[test]
    fn a_broken_manifest_is_refused() {
        assert!(Geometry::parse("{}").is_err());
        let text = std::fs::read_to_string(std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../content").join(PATH)).unwrap();
        assert!(Geometry::parse(&text.replace("\"seat_stand\"", "\"seat_stnad\"")).unwrap_err().contains("seat_stand"));
    }
}
