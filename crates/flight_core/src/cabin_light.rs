//! The fill light aboard a ship with rooms (#400). No render: the glue hands it to the camera.
use serde::Deserialize;

/// The fill light aboard (`content/tuning/cabin_light.json`, hot-reloaded).
#[derive(Deserialize, Clone, Copy, Debug, PartialEq)]
#[serde(deny_unknown_fields)]
pub struct CabinLight {
    pub color: [f32; 3],
    pub brightness: f32,
    /// How much of the world's ambient light it replaces, 0..1.
    pub share: f32,
}

impl CabinLight {
    pub fn from_json(s: &str) -> Result<CabinLight, String> {
        let l: CabinLight = content_core::parse_strict("cabin_light.json", s)?;
        let unit = |x: f32| (0.0..=1.0).contains(&x);
        if !l.color.into_iter().all(unit) || !unit(l.share) {
            return Err(format!("cabin_light.json: color {:?} or share {} not within 0 to 1", l.color, l.share));
        }
        if !(0.0..=10_000.0).contains(&l.brightness) {
            return Err(format!("cabin_light.json: brightness {} out of range", l.brightness));
        }
        Ok(l)
    }
}
