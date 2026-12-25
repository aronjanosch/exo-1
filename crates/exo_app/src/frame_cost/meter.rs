//! The frame meter (#377): a small corner readout of frames per second, the mean frame interval
//! and its p95 over the last few seconds, on demand (`frame_meter`, `.` by default). Frame
//! intervals are wall time between frames, as the player sees them (`FrameReport::meter`). The
//! text changes four times a second so it can be read and costs nothing. F3 keeps the detail.
use super::FrameReport;
use crate::controls::{Actions, Tap};
use crate::crew_hud::HudFonts;
use crate::phases::{Frame, Fx};
use crate::ui_theme;
use bevy::prelude::*;

/// Text updates per second.
const RATE_HZ: f64 = 4.0;
/// p95 above these turns the text gold, then red (ms: 30 fps, 20 fps).
const WARN_MS: f64 = 1000.0 / 30.0;
const BAD_MS: f64 = 1000.0 / 20.0;

#[derive(Resource, Default)]
pub struct FrameMeterOn(pub bool);

#[derive(Component)]
struct MeterText;

#[derive(Component)]
struct MeterRoot;

pub(super) fn plugin(app: &mut App) {
    app.init_resource::<FrameMeterOn>();
    app.add_systems(FixedUpdate, toggle.after(crate::controls::resolve_actions).in_set(Fx::Input));
    app.add_systems(Update, show.in_set(Frame::Hud));
}

fn toggle(mut actions: ResMut<Actions>, mut on: ResMut<FrameMeterOn>) {
    if actions.take_tap(Tap::FrameMeter) {
        on.0 = !on.0;
    }
}

#[allow(clippy::too_many_arguments)]
fn show(
    mut commands: Commands,
    on: Res<FrameMeterOn>,
    report: Res<FrameReport>,
    gpu: Res<super::gpu::GpuTimes>,
    time: Res<Time<Real>>,
    fonts: Option<Res<HudFonts>>,
    mut root: Query<&mut Visibility, With<MeterRoot>>,
    mut text: Query<(&mut Text, &mut TextColor), With<MeterText>>,
    mut next: Local<f64>,
) {
    let Ok(mut vis) = root.single_mut() else {
        if on.0 {
            spawn(&mut commands, fonts.as_deref());
            *next = 0.0;
        }
        return;
    };
    let want = if on.0 { Visibility::Inherited } else { Visibility::Hidden };
    if *vis != want {
        *vis = want;
        *next = 0.0;
    }
    let now = time.elapsed_secs_f64();
    if !on.0 || now < *next {
        return;
    }
    *next = now + 1.0 / RATE_HZ;
    let m = report.meter.stats();
    let Ok((mut t, mut c)) = text.single_mut() else { return };
    let mut s = diag_core::meter_text(m);
    if gpu.last_ms > 0.0 {
        s += &format!("  gpu {:.1}", gpu.last_ms);
    }
    if t.0 != s {
        t.0 = s;
    }
    let colour = match m {
        Some(m) if m.p95_ms > BAD_MS => ui_theme::BAD,
        Some(m) if m.p95_ms > WARN_MS => ui_theme::GOLD,
        _ => ui_theme::INK,
    };
    if c.0 != colour {
        c.0 = colour;
    }
}

fn spawn(commands: &mut Commands, fonts: Option<&HudFonts>) {
    // The HUD's mono face keeps the digits from jittering; before the HUD has loaded it, Bevy's own.
    let font = fonts.map(|f| bevy::text::FontSource::Handle(f.mono.clone())).unwrap_or_default();
    commands
        .spawn((
            MeterRoot,
            Node {
                position_type: PositionType::Absolute,
                // Top right, above the credits (they start at the HUD margin).
                top: Val::Px(2.0),
                right: Val::Px(4.0),
                padding: UiRect::axes(Val::Px(6.0), Val::Px(2.0)),
                ..default()
            },
            BackgroundColor(ui_theme::PANEL),
            GlobalZIndex(50),
        ))
        .with_children(|c| {
            c.spawn((
                MeterText,
                Text::new(diag_core::meter_text(None)),
                TextFont { font, font_size: FontSize::Px(ui_theme::SMALL), ..default() },
                TextColor(ui_theme::INK),
                TextShadow { offset: Vec2::splat(1.0), color: ui_theme::SHADOW },
                TextLayout::no_wrap(),
            ));
        });
}
