//! Spike 15 `--look-light`: what Bevy already has for light that shows depth. Each part is a
//! switch of its own so its cost can be measured alone; with everything off nothing here touches
//! the scene.
//!
//! - `shadows`: cascaded sun shadows out to `SHADOW_M`, far enough for a wall to shade the floor
//!   of a canyon several km long (no horizon term needed).
//! - `sky`: ambient light from a sky tone above and a ground tone below instead of one colour.
//! - `bloom`: mild bloom (the camera is HDR already, for the atmosphere).
//! - `haze`: the distance haze scatters blue and takes the sun's glow, so ridges step apart.
//! - `--look-ssao` (not part of `--look-light`): screen-space occlusion; turns MSAA off.

use crate::env::PlanetRes;
use flight_core::PlanetEnv;
use crate::origin::RenderOrigin;
use crate::view::MainCamera;
use bevy::core_pipeline::tonemapping::Tonemapping;
use bevy::light::{CascadeShadowConfigBuilder, EnvironmentMapLight, GlobalAmbientLight};
use bevy::pbr::{DistanceFog, FogFalloff, ScreenSpaceAmbientOcclusion};
use bevy::post_process::bloom::Bloom;
use bevy::prelude::*;

pub const SHADOWS: u8 = 1;
pub const SKY: u8 = 2;
pub const BLOOM: u8 = 4;
pub const HAZE: u8 = 8;
pub const ALL: u8 = SHADOWS | SKY | BLOOM | HAZE;

/// How far the sun's shadows reach from the camera (m), and the far bound of the finest cascade.
const SHADOW_M: f32 = 6000.0;
const FIRST_CASCADE_M: f32 = 30.0;
/// Share of the flat ambient that stays under the sky's, and the sky's strength against it.
const FLAT_SHARE: f32 = 0.15;
const SKY_GAIN: f32 = 2.8;

#[derive(Resource, Clone, Copy, Debug, Default, PartialEq)]
pub struct LookLight {
    pub parts: u8,
    pub ssao: bool,
    pub tonemap: Tonemap,
}

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub enum Tonemap {
    #[default]
    Default,
    AgX,
    Aces,
}

impl LookLight {
    /// `--look-light[=shadows,sky,bloom,haze]`: all parts without a list.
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
                    _ => return Err(format!("--look-light: unknown part '{name}' (shadows, sky, bloom, haze)")),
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

    fn has(&self, part: u8) -> bool {
        self.parts & part != 0
    }
}

pub fn plugin(app: &mut App) {
    app.init_resource::<LookLight>();
    app.add_systems(Update, apply.in_set(crate::phases::Frame::Sync));
    // After the camera wrote fog and ambient, before the ship's rooms blend their lamps in.
    app.add_systems(Update, (sky_and_haze, shadow_eye).after(crate::view::update_camera).before(crate::interior::update_interior).in_set(crate::phases::Frame::Camera));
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
        commands.entity(sun).insert(
            CascadeShadowConfigBuilder { num_cascades: 4, minimum_distance: 0.1, maximum_distance: SHADOW_M, first_cascade_far_bound: FIRST_CASCADE_M, overlap_proportion: 0.2 }.build(),
        );
    }
    let mut cam = commands.entity(cam);
    if look.has(BLOOM) {
        cam.insert(Bloom { intensity: 0.08, ..Bloom::NATURAL });
    } else if before.has(BLOOM) {
        cam.remove::<Bloom>();
    }
    if !look.has(SKY) && before.has(SKY) {
        cam.remove::<EnvironmentMapLight>();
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

#[allow(clippy::too_many_arguments)]
fn sky_and_haze(
    mut commands: Commands,
    look: Res<LookLight>,
    planet: Res<PlanetRes>,
    origin: Res<RenderOrigin>,
    interior: Res<crate::interior::Interior>,
    mut images: ResMut<Assets<Image>>,
    mut cams: Query<(Entity, &mut DistanceFog, Option<&mut EnvironmentMapLight>), With<MainCamera>>,
    mut ambient: ResMut<GlobalAmbientLight>,
    mut made: Local<Option<(LinearRgba, EnvironmentMapLight)>>,
) {
    let Ok((cam, mut fog, env)) = cams.single_mut() else { return };
    if look.has(HAZE) {
        if let FogFalloff::Exponential { density } = fog.falloff {
            // Blue is scattered in sooner than it is lost: near ridges stay warm, far ones turn
            // blue, so the layers separate.
            fog.falloff = FogFalloff::Atmospheric { extinction: Vec3::new(1.1, 1.5, 1.9) * density, inscattering: Vec3::new(1.0, 1.7, 3.0) * density };
            let air = planet.density_at(origin.view) as f32;
            fog.directional_light_color = Color::srgba(1.0, 0.85, 0.6, 0.5 * air);
            fog.directional_light_exponent = 20.0;
        }
    }
    if look.has(SKY) {
        let sky = ambient.color.to_linear();
        // Rebuilt only when the day has moved the colour.
        let stale = made.as_ref().is_none_or(|(c, _)| (c.red - sky.red).abs() + (c.green - sky.green).abs() + (c.blue - sky.blue).abs() > 0.03);
        if stale {
            let tone = |k: LinearRgba, r: f32, g: f32, b: f32| Color::linear_rgb(k.red * r, k.green * g, k.blue * b);
            let map = EnvironmentMapLight::hemispherical_gradient(&mut images, tone(sky, 0.8, 1.0, 1.35), tone(sky, 1.0, 0.95, 0.95), tone(sky, 0.95, 0.6, 0.4));
            *made = Some((sky, map));
        }
        let Some((_, map)) = made.as_ref() else { return };
        let intensity = ambient.brightness * SKY_GAIN * (1.0 - interior.amount);
        let rotation = Quat::from_rotation_arc(Vec3::Y, planet.up(origin.view).as_vec3());
        match env {
            Some(mut e) if !stale => {
                e.intensity = intensity;
                e.rotation = rotation;
            }
            _ => {
                commands.entity(cam).insert(EnvironmentMapLight { intensity, rotation, ..map.clone() });
            }
        }
        ambient.brightness *= FLAT_SHARE + (1.0 - FLAT_SHARE) * interior.amount;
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
