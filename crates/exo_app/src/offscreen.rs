//! `--offscreen`: the whole picture without a window. Look runs drew nothing in a covered window
//! (macOS stops it) and took the focus from whoever worked at the machine. Here winit stays out,
//! a plain loop drives the app and the main camera draws into an image that the shots read.
//! With `--no-vsync` it measures: frames run unpaced and each waits for its GPU work. Without a
//! swapchain nothing else holds the frames back to what the GPU manages, and Metal has no
//! timestamps for Bevy's own GPU diagnostics.
use crate::view::MainCamera;
use bevy::app::ScheduleRunnerPlugin;
use bevy::camera::{ImageRenderTarget, RenderTarget};
use bevy::prelude::*;
use bevy::render::render_resource::TextureFormat;
use bevy::render::view::screenshot::Screenshot;
use bevy::render::render_resource::PollType;
use bevy::render::renderer::RenderDevice;
use bevy::render::{Render, RenderApp, RenderSystems};
use std::sync::atomic::{AtomicU32, Ordering};
use std::time::{Duration, Instant};

/// Pixels per logical unit, as on the Retina displays earlier shots were taken on.
const SCALE: u32 = 2;

/// From the frame's submission to the end of its GPU work (µs), last frame measured.
static GPU_US: AtomicU32 = AtomicU32::new(0);

pub fn gpu_ms() -> f64 {
    GPU_US.load(Ordering::Relaxed) as f64 / 1000.0
}

fn wait_for_gpu(device: Res<RenderDevice>) {
    let t0 = Instant::now();
    if device.poll(PollType::wait_indefinitely()).is_ok() {
        GPU_US.store(t0.elapsed().as_micros() as u32, Ordering::Relaxed);
    }
}

#[derive(Resource)]
pub struct Canvas(pub ImageRenderTarget);

/// The next frame of what the player sees, with or without a window. The shot takes the camera's
/// own target: Bevy matches the two including the scale factor, and a mismatch comes out black.
pub fn screenshot(w: &World) -> Screenshot {
    if let Some(c) = w.get_resource::<Canvas>() {
        return Screenshot(RenderTarget::Image(c.0.clone()));
    }
    // `--hidden` draws into a picture of its own.
    w.get_resource::<crate::view::HiddenPicture>().map_or_else(Screenshot::primary_window, |p| Screenshot(p.0.clone()))
}

fn aim(mut commands: Commands, canvas: Res<Canvas>, cams: Query<Entity, Added<MainCamera>>) {
    for e in &cams {
        commands.entity(e).insert((RenderTarget::Image(canvas.0.clone()), IsDefaultUiCamera));
    }
}

pub fn plugin(app: &mut App, measure: bool) {
    app.add_plugins(ScheduleRunnerPlugin::run_loop(if measure { Duration::ZERO } else { Duration::from_secs_f64(1.0 / 60.0) }));
    if measure && let Some(render) = app.get_sub_app_mut(RenderApp) {
        render.add_systems(Render, wait_for_gpu.after(RenderSystems::Render).before(RenderSystems::Cleanup));
    }
    let (w, h) = crate::window_size();
    let image = Image::new_target_texture(w * SCALE, h * SCALE, TextureFormat::Rgba8UnormSrgb, None);
    let handle = app.world_mut().resource_mut::<Assets<Image>>().add(image);
    app.insert_resource(Canvas(ImageRenderTarget { handle, scale_factor: SCALE as f32 })).add_systems(PostStartup, aim).add_systems(First, aim);
}
