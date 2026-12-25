//! Window only: inside the mini ship the world's light stays out (#328 follow-up). The sky's ambient light and the
//! sun (its shadows are off, so it shines through the roofs) would fill a room whose lamps are out, so the
//! camera's ambient and the sun and night lights follow where the view stands: outside the world's values;
//! inside a room a low interior ambient times that room's lamp level. The lamps are point lights and stay
//! as they are, so a lit room seen through a doorway stays bright.
//!
//! Aboard a ship with rooms (`CabinShape`, #400) a warm fill light replaces the sky's ambient light, the same on the
//! ground and in space (`content/tuning/cabin_light.json`). The sun stays: it comes in through the windows.
use crate::dev_area::layout::*;
use crate::dev_area::{DevArea, Zone};
use crate::env::PlanetRes;
use crate::origin::{BodyInterp, RenderOrigin};
use crate::ship::CabinShape;
use bevy::light::GlobalAmbientLight;
use bevy::prelude::*;

/// Ambient brightness inside a room whose lamps are fully on. TODO(initiator): look and feel (the world's is about 400).
const INTERIOR_AMBIENT: f32 = 80.0;
/// Time constant of the easing (s): about 0.3 s to settle, so a door does not pop.
const EASE_SECS: f32 = 0.1;

/// Every room of the mini ship (the storage room counts as part of the corridor's box, see `box_of_point`).
const ROOMS: [Zone; 9] = [ROOM, CORRIDOR, BRIDGE, TURRET_ROOM, LAB_ROOM, MEDBAY_ROOM, STORAGE_ROOM, EQUIPMENT, AIRLOCK];

#[derive(Resource, Clone, Copy, Debug)]
pub struct Interior {
    /// 0 outside, 1 inside a room (eased).
    pub amount: f32,
    /// The lamp level of the room the view is in, 0..1 (eased).
    pub level: f32,
    /// Each junction box's lamp level now, written by `room_lights`.
    pub levels: [f32; 3],
    /// 0 outside, 1 with the view aboard a ship with rooms (eased).
    pub aboard: f32,
    /// How bright the ship's own lamps burn, 0..1: the fill light aboard goes with them, so a ship without power is
    /// dark. 1 until something with a power state writes it.
    pub lamps: f32,
}

impl Default for Interior {
    fn default() -> Self {
        Interior { amount: 0.0, level: 1.0, levels: [1.0; 3], aboard: 0.0, lamps: 1.0 }
    }
}

/// The area point is in a room (floor plan only; the height is checked by the caller).
pub fn room_at(p: [f64; 2]) -> bool {
    ROOMS.iter().any(|z| z.contains(p))
}

/// The ambient brightness the camera gets: the world's outside, the interior value times the lamp level inside.
pub fn blend_ambient(world: f32, i: &Interior) -> f32 {
    world * (1.0 - i.amount) + INTERIOR_AMBIENT * i.level * i.amount
}

pub fn window_plugin(app: &mut App) {
    app.init_resource::<Interior>();
    app.add_systems(Update, update_interior.after(crate::view::update_camera).in_set(crate::phases::Frame::Camera));
}

#[allow(clippy::too_many_arguments)]
pub(crate) fn update_interior(
    (time, fixed): (Res<Time>, Res<Time<Fixed>>),
    origin: Res<RenderOrigin>,
    planet: Res<PlanetRes>,
    area: Option<Res<DevArea>>,
    light: Res<crate::tuning::Tuning>,
    ships: Query<(&CabinShape, &BodyInterp)>,
    mut interior: ResMut<Interior>,
    mut ambient: ResMut<GlobalAmbientLight>,
) {
    let mut inside = false;
    let mut level = interior.level;
    // A trial has no dev area.
    if let Some(frame) = area.and_then(|a| a.frame) {
        let p = crate::dev_area::area_of(&frame, &planet, origin.view);
        if room_at(p) {
            let (ground, up) = frame.ground(&planet, p[0], p[1], 0.0);
            let h = (origin.view - ground).dot(up);
            if (-0.5..ROOM_HEIGHT).contains(&h) {
                inside = true;
                level = interior.levels[box_of_point(p)];
            }
        }
    }
    let k = 1.0 - (-time.delta_secs() / EASE_SECS).exp();
    let target = if inside { 1.0 } else { 0.0 };
    interior.amount += (target - interior.amount) * k;
    if inside {
        interior.level += (level - interior.level) * k;
    }
    ambient.brightness = blend_ambient(ambient.brightness, &interior);
    let aboard = ships.iter().any(|(cabin, body)| {
        let (pos, rot) = body.at(fixed.overstep_fraction_f64());
        cabin.contains(rot.inverse() * (origin.view - pos), 0.0)
    });
    interior.aboard += (if aboard { 1.0 } else { 0.0 } - interior.aboard) * k;
    let (l, share) = (light.cabin_light, light.cabin_light.share * interior.aboard);
    let world = LinearRgba::from(ambient.color);
    let warm = LinearRgba::from(Color::srgb_from_array(l.color));
    ambient.color = (world * (1.0 - share) + warm * share).into();
    ambient.brightness += (l.brightness * interior.lamps - ambient.brightness) * share;
}
