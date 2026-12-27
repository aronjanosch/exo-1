//! Spike 15 `--look-light`: what Bevy already has for light that shows depth. Each part is a
//! switch of its own so its cost can be measured alone; with everything off nothing here touches
//! the scene.
//!
//! - `shadows`: cascaded sun shadows out to `SHADOW_M`, far enough for a wall to shade the floor
//!   of a canyon several km long (no horizon term needed).
//! - `sky`: a cool fill from the sky and a weak warm one off the ground, that differs by which
//!   way a face looks, less of it deep down in the badlands; the exposure follows the sun.
//! - `bloom`: mild bloom (the camera is HDR already, for the atmosphere).
//! - `haze`: one haze, the atmosphere's: the game's distance fog is off, the aerial view is fine
//!   enough near the ground to tell ridges apart, and there is more low haze to warm the horizon.
//! - `cinematic` (explicit only): warmer sunlight, cooler fill and a thinner cloud horizon.
//! - `astra` (explicit only, with `cinematic`): thin air, a black hole for a sun (`deep_sky`), low
//!   gold light on dark volcanic ground. `EXO_ASTRA` overrides its numbers while tuning.
//! - `--look-ssao` (not part of `--look-light`): screen-space occlusion; turns MSAA off.

use crate::env::PlanetRes;
use flight_core::PlanetEnv;
use crate::origin::RenderOrigin;
use crate::view::MainCamera;
use bevy::camera::Exposure;
use bevy::core_pipeline::tonemapping::Tonemapping;
use bevy::light::atmosphere::ScatteringMedium;
use bevy::light::Atmosphere;
use bevy::pbr::AtmosphereSettings;
use bevy::light::{CascadeShadowConfigBuilder, GlobalAmbientLight};
use bevy::pbr::{DistanceFog, FogFalloff, ScreenSpaceAmbientOcclusion};
use bevy::post_process::bloom::Bloom;
use bevy::prelude::*;

pub const SHADOWS: u8 = 1;
pub const SKY: u8 = 2;
pub const BLOOM: u8 = 4;
pub const HAZE: u8 = 8;
const CINEMATIC: u8 = 16;
const ASTRA: u8 = 32;
// Keep the no-list baseline identical for matched captures.
pub const ALL: u8 = SHADOWS | SKY | BLOOM | HAZE;

/// How far the sun's shadows reach from the camera (m), and the far bound of the finest cascade.
const SHADOW_M: f32 = 6000.0;
const FIRST_CASCADE_M: f32 = 30.0;
/// How much the ambient grows with the sky part on, outdoors.
const SKY_GAIN: f32 = 3.4;
/// How far the aerial view reaches near the ground (m), up to what height over it, and the low
/// haze's factor.
const AERIAL_NEAR_M: f32 = 32_000.0;
const AERIAL_NEAR_BELOW_M: f64 = 3_000.0;
const HAZE_MIE: f32 = 3.0;
/// Exposure (EV100) with a low sun and at noon: sunlit rock keeps its colour.
const EV_LOW: f32 = 9.5;
const EV_NOON: f32 = 10.7;

#[derive(Resource, Clone, Copy, Debug, Default, PartialEq)]
pub struct LookLight {
    pub parts: u8,
    pub ssao: bool,
    pub tonemap: Tonemap,
}

/// The `astra` part's numbers. TODO(initiator): every value is a starting point.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Astra {
    pub ev: f32,
    pub lux: f32,
    /// Factor on the fill light.
    pub fill: f32,
    /// Factors on the blue air and on the low dust.
    pub air: f32,
    pub mie: f32,
}

/// `EXO_ASTRA=ev,lux,fill,air,mie` replaces the numbers from the front.
pub(crate) fn astra_numbers() -> Astra {
    static N: std::sync::OnceLock<Astra> = std::sync::OnceLock::new();
    *N.get_or_init(|| {
        let mut n = [9.3, 9000.0, 0.80, 0.10, 0.12];
        for (slot, v) in n.iter_mut().zip(std::env::var("EXO_ASTRA").unwrap_or_default().split(',')) {
            *slot = v.trim().parse().unwrap_or(*slot);
        }
        Astra { ev: n[0], lux: n[1], fill: n[2], air: n[3], mie: n[4] }
    })
}

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub enum Tonemap {
    #[default]
    Default,
    AgX,
    Aces,
}

impl LookLight {
    /// Bare `--look-light` enables shadows, sky, bloom and haze.
    pub fn parts(list: &str) -> Result<u8, String> {
        if list.is_empty() {
            return Ok(ALL);
        }
        list.split(',').try_fold(0, |all, name| {
            Ok(all
                | match name {
                    "shadows" => SHADOWS,
                    "sky" => SKY,
                    "bloom" => BLOOM,
                    "haze" => HAZE,
                    "cinematic" => CINEMATIC,
                    "astra" => CINEMATIC | ASTRA,
                    _ => return Err(format!("--look-light: unknown part '{name}' (shadows, sky, bloom, haze, cinematic, astra)")),
                })
        })
    }

    pub fn tonemap(name: &str) -> Result<Tonemap, String> {
        match name {
            "tony" => Ok(Tonemap::Default),
            "agx" => Ok(Tonemap::AgX),
            "aces" => Ok(Tonemap::Aces),
            _ => Err(format!("--look-tonemap: tony, agx or aces, not '{name}'")),
        }
    }

    pub(crate) fn cinematic(&self) -> bool {
        self.has(CINEMATIC)
    }

    pub(crate) fn astra(&self) -> bool {
        self.has(ASTRA)
    }

    fn has(&self, part: u8) -> bool {
        self.parts & part != 0
    }
}

pub fn plugin(app: &mut App) {
    app.init_resource::<LookLight>();
    app.add_systems(Update, apply.in_set(crate::phases::Frame::Sync));
    // After the camera wrote fog and ambient, before the ship's rooms blend their lamps in.
    app.add_systems(Update, (sky_and_haze, haze_air, exposure, shadow_eye).after(crate::view::update_camera).before(crate::interior::update_interior).in_set(crate::phases::Frame::Camera));
}

/// The parts that are set once: added or removed when the switch changes.
fn apply(
    mut commands: Commands,
    look: Res<LookLight>,
    mut suns: Query<(Entity, &mut DirectionalLight), With<crate::daynight::SunLight>>,
    cams: Query<Entity, With<MainCamera>>,
    mut done: Local<Option<LookLight>>,
) {
    let before = done.unwrap_or_default();
    if *look == before {
        *done = Some(*look);
        return;
    }
    let (Ok((sun, mut light)), Ok(cam)) = (suns.single_mut(), cams.single()) else { return };
    light.shadow_maps_enabled = look.has(SHADOWS);
    if look.has(SHADOWS) {
        if look.astra() {
            // The black hole stands there (`deep_sky`).
            commands.entity(sun).insert(bevy::light::SunDisk::OFF);
        }
        commands.entity(sun).insert(
            CascadeShadowConfigBuilder { num_cascades: 4, minimum_distance: 0.1, maximum_distance: SHADOW_M, first_cascade_far_bound: FIRST_CASCADE_M, overlap_proportion: 0.2 }.build(),
        );
    }
    let mut cam = commands.entity(cam);
    if look.has(BLOOM) {
        cam.insert(Bloom { intensity: if look.astra() { 0.16 } else { 0.08 }, ..Bloom::NATURAL });
    } else if before.has(BLOOM) {
        cam.remove::<Bloom>();
    }
    if look.ssao {
        cam.insert((ScreenSpaceAmbientOcclusion::default(), Msaa::Off));
    } else if before.ssao {
        cam.remove::<(ScreenSpaceAmbientOcclusion, bevy::core_pipeline::prepass::DepthPrepass, bevy::core_pipeline::prepass::NormalPrepass)>();
        cam.insert(Msaa::default());
    }
    cam.insert(match look.tonemap {
        Tonemap::Default => Tonemapping::default(),
        Tonemap::AgX => Tonemapping::AgX,
        Tonemap::Aces => Tonemapping::AcesFitted,
    });
    *done = Some(*look);
}

fn sky_and_haze(
    look: Res<LookLight>,
    planet: Res<PlanetRes>,
    origin: Res<RenderOrigin>,
    interior: Res<crate::interior::Interior>,
    sun: Res<crate::daynight::Sun>,
    mut cams: Query<&mut DistanceFog, With<MainCamera>>,
    mut ambient: ResMut<GlobalAmbientLight>,
    terrain: Option<Res<crate::terrain::Terrain>>,
    mut mats: ResMut<Assets<crate::terrain_material::TerrainMaterial>>,
    mut waters: ResMut<Assets<crate::sky::WaterMaterial>>,
) {
    let Ok(mut fog) = cams.single_mut() else { return };
    if look.has(HAZE) {
        // The atmosphere's aerial view does the haze; two of them added up to mud.
        fog.falloff = FogFalloff::Exponential { density: 0.0 };
    }
    if look.has(SKY) {
        // The terrain shader tints it by which way a face looks. (An environment map did this
        // properly and doubled the frame time on a small GPU.)
        ambient.brightness *= SKY_GAIN + (1.0 - SKY_GAIN) * interior.amount;
        ambient.color = ambient.color.mix(&Color::srgb(0.78, 0.82, 0.92), 0.5 * (1.0 - interior.amount));
    }
    if look.cinematic() {
        // Leave the night palette and the interior lamp blend alone.
        let day = (sun.elevation_deg as f32 / 12.0).clamp(0.0, 1.0) * (1.0 - interior.amount);
        ambient.brightness *= 1.0 - 0.27 * day;
        ambient.color = ambient.color.mix(&Color::srgb(0.58, 0.74, 0.98), 0.55 * day);
    }
    if look.astra() {
        let outside = 1.0 - interior.amount;
        ambient.brightness *= 1.0 + (astra_numbers().fill - 1.0) * outside;
        ambient.color = ambient.color.mix(&Color::srgb(0.62, 0.68, 0.86), 0.7 * outside);
    }
    let Some(t) = terrain else { return };
    let astra = f32::from(look.astra());
    let clouds = crate::sky::cloud_shadow(&planet, &look);
    let evening = if look.cinematic() && !look.astra() && planet.field.atmosphere_height > 0.0 {
        sun.dir.as_vec3().extend(crate::sky::warmth(&planet))
    } else {
        Vec4::ZERO
    };
    if waters.get(&t.water).is_some_and(|m| {
        let w = &m.extension.look;
        w.ripple.w != astra || w.clouds != clouds || (w.evening - evening).abs().max_element() > 0.001
    })
        && let Some(mut m) = waters.get_mut(&t.water)
    {
        m.extension.look.ripple.w = astra;
        m.extension.look.clouds = clouds;
        m.extension.look.evening = evening;
    }
    if mats.get(&t.material).is_some_and(|m| m.extension.badlands.shape.z != astra || m.extension.badlands.clouds != clouds)
        && let Some(mut m) = mats.get_mut(&t.material)
    {
        m.extension.badlands.shape.z = astra;
        m.extension.badlands.clouds = clouds;
    }
    // Towards the sun, and how much of the fill's tint applies.
    let want = sun.dir.as_vec3().extend(if look.has(SKY) { 1.0 - interior.amount } else { 0.0 });
    if mats.get(&t.material).is_some_and(|m| (m.extension.sky - want).abs().max_element() > 0.01)
        && let Some(mut m) = mats.get_mut(&t.material)
    {
        m.extension.sky = want;
    }
}

/// The shadow pass draws the terrain from the light's view, where the vertex shader cannot see
/// the camera: it gets the camera's place for the geomorph, or shadows would not fit the ground.
fn shadow_eye(
    look: Res<LookLight>,
    cams: Query<&Transform, With<MainCamera>>,
    terrain: Option<Res<crate::terrain::Terrain>>,
    mut mats: ResMut<Assets<crate::terrain_material::TerrainMaterial>>,
) {
    let (Ok(cam), Some(t)) = (cams.single(), terrain) else { return };
    let want = if look.has(SHADOWS) { cam.translation.extend(1.0) } else { Vec4::ZERO };
    let stale = mats.get(&t.material).is_some_and(|m| {
        let eye = m.extension.morph.eye;
        eye.w != want.w || eye.truncate().distance(want.truncate()) > 1.0
    });
    if stale && let Some(mut m) = mats.get_mut(&t.material) {
        m.extension.morph.eye = want;
    }
}

/// The `haze` part's atmosphere: more low haze, and near the ground an aerial view whose slices
/// are a kilometre apart, not five.
fn haze_air(
    look: Res<LookLight>,
    planet: Res<PlanetRes>,
    origin: Res<RenderOrigin>,
    mut airs: Query<&mut Atmosphere>,
    mut cams: Query<&mut AtmosphereSettings, With<MainCamera>>,
    mut media: ResMut<Assets<ScatteringMedium>>,
    mut made: Local<Option<(warp_core::PlanetId, bool, Handle<ScatteringMedium>)>>,
) {
    let on = look.has(HAZE);
    if !on && made.is_none() {
        return;
    }
    if made.as_ref().is_none_or(|(id, was, _)| *id != planet.id || *was != on) {
        *made = Some((planet.id, on, media.add(if look.astra() {
            crate::sky::medium(&planet, astra_numbers().mie, astra_numbers().air, 1.0)
        } else {
            crate::sky::medium(&planet, if on { HAZE_MIE } else { 1.0 }, 1.0, if on && look.cinematic() { 0.54 } else { 1.0 })
        })));
    }
    let Some((_, _, medium)) = made.as_ref() else { return };
    for mut a in &mut airs {
        if a.medium != *medium {
            a.medium = medium.clone();
        }
    }
    let over = (origin.view - planet.centre).length() - planet.radius - planet.sea;
    let reach = if on && over < AERIAL_NEAR_BELOW_M { AERIAL_NEAR_M } else { crate::sky::aerial_distance(&planet) };
    for mut c in &mut cams {
        if c.aerial_view_lut_max_distance != reach {
            c.aerial_view_lut_max_distance = reach;
        }
    }
}

/// With the `sky` part the exposure follows the sun's height.
fn exposure(look: Res<LookLight>, sun: Res<crate::daynight::Sun>, mut cams: Query<&mut Exposure, With<MainCamera>>) {
    let ev = if look.astra() {
        astra_numbers().ev
    } else if look.has(SKY) {
        let high = ((sun.elevation_deg as f32 - 15.0) / 40.0).clamp(0.0, 1.0);
        let night = if look.cinematic() { (-sun.elevation_deg as f32 / 16.0).clamp(0.0, 1.0) } else { 0.0 };
        EV_LOW + (EV_NOON - EV_LOW) * high - 0.48 * night
    } else {
        Exposure::default().ev100
    };
    for mut e in &mut cams {
        if e.ev100 != ev {
            e.ev100 = ev;
        }
    }
}
