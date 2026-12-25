//! `--offscreen`: the whole picture without a window. Look runs drew nothing in a covered window
//! (macOS stops it) and took the focus from whoever worked at the machine. Here winit stays out,
//! a plain loop drives the app and the main camera draws into an image that the shots read.
use crate::view::MainCamera;
use bevy::app::ScheduleRunnerPlugin;
use bevy::camera::{ImageRenderTarget, RenderTarget};
use bevy::prelude::*;
use bevy::render::render_resource::TextureFormat;
use bevy::render::view::screenshot::Screenshot;
use std::time::Duration;

/// Pixels per logical unit, as on the Retina displays earlier shots were taken on.
const SCALE: u32 = 2;

#[derive(Resource)]
struct Canvas(ImageRenderTarget);

/// The next frame of what the player sees, with or without a window. The shot takes the camera's
/// own target: Bevy matches the two including the scale factor, and a mismatch comes out black.
pub fn screenshot(w: &World) -> Screenshot {
    w.get_resource::<Canvas>().map_or_else(Screenshot::primary_window, |c| Screenshot(RenderTarget::Image(c.0.clone())))
}

fn aim(mut commands: Commands, canvas: Res<Canvas>, cams: Query<Entity, Added<MainCamera>>) {
    for e in &cams {
        commands.entity(e).insert((RenderTarget::Image(canvas.0.clone()), IsDefaultUiCamera));
    }
}

pub fn plugin(app: &mut App) {
    app.add_plugins(ScheduleRunnerPlugin::run_loop(Duration::from_secs_f64(1.0 / 60.0)));
    let (w, h) = crate::window_size();
    let image = Image::new_target_texture(w * SCALE, h * SCALE, TextureFormat::Rgba8UnormSrgb, None);
    let handle = app.world_mut().resource_mut::<Assets<Image>>().add(image);
    app.insert_resource(Canvas(ImageRenderTarget { handle, scale_factor: SCALE as f32 })).add_systems(PostStartup, aim).add_systems(First, aim);
}
