//! The starter ship's interior dressing (#370): furniture colliders (every run, so headless walks
//! bump into the same table the eye sees), and in window runs the dressing model and the local
//! lights. Data: `content/ship/starter_trial/interior_colliders.json`, written by
//! `art/starter_ship/interior.py` (ship body frame, README there).
use super::StarterShip;
use crate::Layer;
use avian3d::prelude::*;
use bevy::math::{DQuat, DVec3};
use bevy::prelude::*;
use bevy::world_serialization::WorldAssetRoot;
use serde_json::Value;

pub const PATH: &str = "ship/starter_trial/interior_colliders.json";

/// Warm work light, the Home Run's (`home_run::WORK_LIGHT`), and the bridge's cool white.
const WARM: Color = Color::srgb(1.0, 0.70, 0.36);
const COOL: Color = Color::srgb(0.85, 0.92, 1.0);

#[derive(Clone, Debug, PartialEq)]
pub struct Furniture {
    pub name: String,
    pub centre: DVec3,
    pub size: DVec3,
    pub rot: DQuat,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Lamp {
    pub name: String,
    pub at: DVec3,
    pub warm: bool,
    pub lumens: f32,
    pub range: f32,
    pub shadows: bool,
}

#[derive(Resource, Clone, Debug, Default)]
pub struct Dressing {
    pub boxes: Vec<Furniture>,
    pub lights: Vec<Lamp>,
    /// GLB path (relative to `content/`), placed like the hull's model.
    pub model: Option<(String, DVec3, f64)>,
}

/// Marks the dressing's GLB root (window runs), a child of the ship.
#[derive(Component)]
pub struct DressingModel;

/// A cabin light as the dressing file has it: the mains dim it from here (`machines_view`).
#[derive(Component, Clone, Copy, Debug)]
pub struct CabinLight {
    pub lumens: f32,
    pub colour: Color,
}

fn v3(v: &Value, what: &str) -> Result<DVec3, String> {
    let a = v.as_array().filter(|a| a.len() == 3).ok_or_else(|| format!("{what}: expected [x, y, z]"))?;
    let f = |i: usize| a[i].as_f64().ok_or_else(|| format!("{what}: not a number"));
    let p = DVec3::new(f(0)?, f(1)?, f(2)?);
    if !p.is_finite() {
        return Err(format!("{what}: not finite"));
    }
    Ok(p)
}

impl Dressing {
    pub fn parse(text: &str) -> Result<Dressing, String> {
        let v: Value = serde_json::from_str(text).map_err(|e| e.to_string())?;
        if v["version"].as_u64() != Some(1) {
            return Err("version: expected 1".into());
        }
        let mut boxes = Vec::new();
        for b in v["boxes"].as_array().ok_or("boxes: expected a list")? {
            let name = b["name"].as_str().ok_or("box name")?.to_string();
            let size = v3(&b["size"], &name)?;
            if size.min_element() <= 0.0 {
                return Err(format!("{name}: size must be positive"));
            }
            let rot = match &b["rot"] {
                Value::Null => DQuat::IDENTITY,
                r => {
                    let a = r.as_array().filter(|a| a.len() == 4).ok_or_else(|| format!("{name}: rot [x, y, z, w]"))?;
                    let f = |i: usize| a[i].as_f64().ok_or_else(|| format!("{name}: rot"));
                    DQuat::from_xyzw(f(0)?, f(1)?, f(2)?, f(3)?).normalize()
                }
            };
            boxes.push(Furniture { centre: v3(&b["centre"], &name)?, size, rot, name });
        }
        let mut lights = Vec::new();
        for l in v["lights"].as_array().map(|a| a.as_slice()).unwrap_or(&[]) {
            let name = l["name"].as_str().ok_or("light name")?.to_string();
            let lumens = l["lumens"].as_f64().ok_or_else(|| format!("{name}: lumens"))? as f32;
            let range = l["range"].as_f64().ok_or_else(|| format!("{name}: range"))? as f32;
            if !(lumens >= 0.0 && range > 0.0) {
                return Err(format!("{name}: lumens >= 0 and range > 0"));
            }
            lights.push(Lamp { at: v3(&l["at"], &name)?, warm: l["colour"].as_str() != Some("cool"), lumens, range, shadows: l["shadows"].as_bool().unwrap_or(false), name });
        }
        let model = match &v["model"] {
            Value::Null => None,
            m => Some((m["path"].as_str().ok_or("model.path")?.to_string(), v3(&m["offset"], "model.offset")?, m["turn_y_deg"].as_f64().ok_or("model.turn_y_deg")?)),
        };
        Ok(Dressing { boxes, lights, model })
    }

    /// The shipped file; a missing file means an undressed ship (the trial still runs).
    pub fn load() -> Dressing {
        let path = std::path::Path::new(&crate::content_dir()).join(PATH);
        match std::fs::read_to_string(&path) {
            Ok(text) => Dressing::parse(&text).unwrap_or_else(|e| panic!("{}: {e}", path.display())),
            Err(e) => {
                println!("starter_ship: no dressing ({}: {e})", path.display());
                Dressing::default()
            }
        }
    }
}

pub fn plugin(app: &mut App) {
    app.insert_resource(Dressing::load());
    app.add_systems(Startup, add_colliders.after(super::spawn));
}

/// Window runs: the dressing model and the lights.
pub fn window_plugin(app: &mut App) {
    app.add_systems(PostStartup, add_visuals);
}

fn add_colliders(mut commands: Commands, trial: Res<StarterShip>, dressing: Res<Dressing>) {
    let Some(ship) = trial.ship else { return };
    commands.entity(ship).with_children(|c| {
        for b in &dressing.boxes {
            c.spawn((
                Transform::from_translation(b.centre.as_vec3()).with_rotation(b.rot.as_quat()),
                Name::new(format!("dressing:{}", b.name)),
                Collider::cuboid(b.size.x as f32, b.size.y as f32, b.size.z as f32),
                // Like the hull's boxes: the walker, the world and the crates all meet furniture.
                CollisionLayers::new(Layer::Ship, [Layer::World, Layer::Ship, Layer::Crate]),
            ));
        }
    });
    println!("starter_ship: dressing with {} furniture colliders, {} lights", dressing.boxes.len(), dressing.lights.len());
}

pub(super) fn add_visuals(mut commands: Commands, trial: Res<StarterShip>, dressing: Res<Dressing>, assets: Res<AssetServer>) {
    let Some(ship) = trial.ship else { return };
    commands.entity(ship).with_children(|c| {
        if let Some((path, offset, turn)) = &dressing.model {
            c.spawn((
                WorldAssetRoot(assets.load(GltfAssetLabel::Scene(0).from_asset(path.clone()))),
                Transform::from_translation(offset.as_vec3()).with_rotation(Quat::from_rotation_y((*turn as f32).to_radians())),
                Visibility::default(),
                DressingModel,
            ));
        }
        for l in &dressing.lights {
            c.spawn((
                CabinLight { lumens: l.lumens, colour: if l.warm { WARM } else { COOL } },
                PointLight { color: if l.warm { WARM } else { COOL }, intensity: l.lumens, range: l.range, shadow_maps_enabled: l.shadows, ..default() },
                Transform::from_translation(l.at.as_vec3()),
                Visibility::default(),
                Name::new(format!("dressing:light:{}", l.name)),
            ));
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_shipped_dressing_parses() {
        let text = std::fs::read_to_string(std::path::Path::new(&crate::content_dir()).join(PATH)).expect("interior_colliders.json");
        let d = Dressing::parse(&text).expect("parses");
        assert!(!d.boxes.is_empty() && !d.lights.is_empty());
        assert!(d.lights.iter().filter(|l| l.shadows).count() <= 1, "one shadowed light at most");
    }

    #[test]
    fn a_broken_dressing_is_refused() {
        assert!(Dressing::parse(r#"{"version": 1, "boxes": [{"name": "t", "centre": [0,0,0], "size": [0,1,1]}]}"#).is_err());
        assert!(Dressing::parse(r#"{"version": 2, "boxes": []}"#).is_err());
        assert!(Dressing::parse(r#"{"version": 1, "boxes": [], "lights": [{"name": "l", "at": [0,0,0], "lumens": 1.0, "range": 0.0}]}"#).is_err());
    }
}
