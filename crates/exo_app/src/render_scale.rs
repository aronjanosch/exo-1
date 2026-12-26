//! `--render-scale=0.75`: the world is drawn with fewer pixels than the window has, sharpened and
//! stretched over it; the HUD on top keeps the full resolution. Ground, plants, sky and bloom cost
//! by the pixel, and a Retina window has about four million of them. The world camera keeps the
//! window's logical size (its image carries a smaller scale factor), so everything that places a
//! label with `world_to_viewport` stays right.
use crate::view::MainCamera;
use bevy::anti_alias::contrast_adaptive_sharpening::ContrastAdaptiveSharpening;
use bevy::camera::{visibility::RenderLayers, ImageRenderTarget, RenderTarget};
use bevy::image::{ImageSampler, ImageSamplerDescriptor};
use bevy::prelude::*;
use bevy::render::render_resource::TextureFormat;

/// Edges per axis, 1 = as many pixels as the window.
#[derive(Resource, Clone, Copy)]
pub struct RenderScale(pub f32);

/// Shows the world's picture and carries the HUD.
#[derive(Component)]
struct Presenter;

/// Sees nothing of the world: only the picture and the HUD.
const PRESENTER_LAYER: usize = 30;

pub fn plugin(app: &mut App, scale: f32) {
    app.insert_resource(RenderScale(scale.clamp(0.25, 1.0)));
    app.add_systems(PreUpdate, fit);
}

/// Sets the picture up, and again whenever the window's size or its display's scale changes.
fn fit(
    mut commands: Commands,
    scale: Res<RenderScale>,
    canvas: Option<Res<crate::offscreen::Canvas>>,
    windows: Query<&Window, With<bevy::window::PrimaryWindow>>,
    cam: Query<Entity, With<MainCamera>>,
    presenter: Query<Entity, With<Presenter>>,
    mut pictures: Query<&mut ImageNode, With<Presenter>>,
    mut images: ResMut<Assets<Image>>,
    mut done: Local<(UVec2, f32)>,
) {
    let Ok(cam) = cam.single() else { return };
    let (full, factor, target) = match &canvas {
        Some(c) => {
            let Some(size) = images.get(&c.0.handle).map(|i| i.size()) else { return };
            (size, c.0.scale_factor, RenderTarget::Image(c.0.clone()))
        }
        None => {
            let Ok(w) = windows.single() else { return };
            (w.physical_size(), w.scale_factor(), RenderTarget::default())
        }
    };
    // A minimised window has no pixels.
    if full.x == 0 || full.y == 0 || *done == (full, factor) {
        return;
    }
    *done = (full, factor);
    let size = (full.as_vec2() * scale.0).round().as_uvec2().max(UVec2::ONE);
    let mut image = Image::new_target_texture(size.x, size.y, TextureFormat::Rgba8UnormSrgb, None);
    image.sampler = ImageSampler::Descriptor(ImageSamplerDescriptor::linear());
    let picture = images.add(image);
    commands
        .entity(cam)
        .insert((
            RenderTarget::Image(ImageRenderTarget { handle: picture.clone(), scale_factor: factor * size.x as f32 / full.x as f32 }),
            // Lamps pick their shadows' detail by the distance to the camera of the window, which is
            // the presenter now and stands still.
            bevy::camera::ShadowLodOrigin,
            ContrastAdaptiveSharpening { enabled: true, sharpening_strength: 0.5, denoise: false },
        ))
        .remove::<IsDefaultUiCamera>();
    if presenter.is_empty() {
        let camera = commands
            .spawn((Camera2d, Camera { order: 1, ..default() }, Msaa::Off, target, IsDefaultUiCamera, RenderLayers::layer(PRESENTER_LAYER)))
            .id();
        commands.spawn((
            Presenter,
            ImageNode::new(picture),
            Node { position_type: PositionType::Absolute, width: percent(100), height: percent(100), ..default() },
            GlobalZIndex(i32::MIN),
            // The picture is not a button: clicks and hovers belong to the HUD.
            bevy::picking::Pickable::IGNORE,
            UiTargetCamera(camera),
        ));
    } else {
        for mut p in &mut pictures {
            p.image = picture.clone();
        }
    }
}
