//! Camera, light, sky, HUD and ship visuals. Nothing here feeds back into the simulation.
use crate::precision::Wide;
use crate::env::PlanetRes;
use crate::origin::{BodyInterp, RenderOrigin, WorldPose};
use crate::ring::Ring;
use crate::ship::{Ship, ShipPart};
use crate::terrain::Terrain;
use crate::walker::{Player, WalkStats, EYE_HEIGHT};
use crate::controls::{Actions, Tap};
use crate::hud::{speed_text, BADGE_SLOTS};
use bevy::camera::PerspectiveProjection;
use bevy::light::GlobalAmbientLight;
use bevy::math::{DQuat, DVec3};
use bevy::pbr::{DistanceFog, FogFalloff};
use bevy::prelude::*;
use flight_core::PlanetEnv;
use warp_core::PlanetId;

pub fn plugin(app: &mut App) {
    use crate::phases::{Frame, Fx};
    app.init_resource::<ViewState>().init_resource::<crate::starter_ship::hands::Hands>().insert_resource(ClearColor(Color::BLACK));
    app.add_systems(Startup, setup_view);
    app.add_systems(Startup, setup_warp_view.after(setup_view));
    app.add_systems(FixedLast, record_player_view);
    // Tap consumers: after the clicks are counted (disjoint taps, no order among them).
    app.add_systems(FixedUpdate, (orbit_toggle, debug_hud_toggle, exterior_input).after(crate::audio::count_clicks).after(crate::controls::resolve_actions).in_set(Fx::Input));
    app.add_systems(Update, (add_ship_visuals, add_remote_walker_visuals).in_set(Frame::Sync));
    app.add_systems(Update, update_camera.in_set(Frame::Camera));
    // After the camera (Frame::Camera): the tunnel and the camera both write `ClearColor`, the tunnel wins.
    app.add_systems(Update, (update_impostors, update_nav_markers, update_aim_marker, update_tunnel, update_speed_dust).in_set(Frame::World));
    app.add_systems(Update, (update_hud, update_flight_hud, update_flight_panel, update_flight_visuals, update_name_tags).in_set(Frame::Hud));
}

#[derive(Component)]
pub struct MainCamera;

#[derive(Component)]
pub struct Hud;

#[derive(Component)]
pub struct Impostor(pub PlanetId);

#[derive(Component)]
pub struct NavMarker(pub PlanetId);

#[derive(Component)]
pub struct NavLabel;

#[derive(Component)]
pub struct AimMarker;

#[derive(Component)]
pub struct Streak {
    angle: f32,
    radius: f32,
    phase: f32,
}

/// Distance from a planet's centre beyond which its impostor replaces the terrain (m). The
/// terrain is culled by the camera's far plane at about this distance.
pub const IMPOSTOR_FROM: f64 = 100_000.0;
const STREAKS: usize = 160;

#[derive(Component, Default)]
pub struct PlayerInterp {
    pub prev: (DVec3, DVec3, DVec3),
    pub curr: (DVec3, DVec3, DVec3),
}

#[derive(Resource, Default)]
pub struct ViewState {
    /// Live mouse turn in world space this render frame, excluded from horizon transitions.
    pub(crate) mouse_rotation: DQuat,
    pub orbit: bool,
    /// A fixed camera pose (world), set by the planet-look scenario; wins over every other mode.
    pub look: Option<(DVec3, DQuat)>,
    pub debug_hud: bool,
    pub orbit_yaw: f64,
    pub orbit_pitch: f64,
    /// #378: the seated pilot's third-person view around the own hull (L); first person when off.
    pub exterior: flight_core::exterior::ExteriorView,
    /// Cabin, weightless body frame, seated in a first-person helm (#369): a change blends the view.
    cabin: (Option<Entity>, bool, bool),
    last_rot: DQuat,
    last_pos: DVec3,
    /// its age (s). The eye sits on "up", so a turned up moves it too.
    horizon: Option<(DQuat, DVec3, f64)>,
    /// #369: the last camera pose in the own ship's space, and the sit/stand blend at a
    /// first-person helm (turn and eye offsets in ship space, age): a moving ship carries it.
    last_local: (DVec3, DQuat),
    helm_blend: Option<(DQuat, DVec3, f64)>,
}

/// Time the horizon takes to turn into the new frame. Start value, tune by feel.
const HORIZON_BLEND_SECS: f64 = 0.4;

fn horizon_weight(age: f64) -> f64 {
    let x = (age / HORIZON_BLEND_SECS).clamp(0.0, 1.0);
    1.0 - x * x * (3.0 - 2.0 * x)
}

fn horizon_offset(offset: DQuat, age: f64) -> DQuat {
    DQuat::IDENTITY.slerp(offset, horizon_weight(age))
}

/// Far plane of the camera: the larger of today's 120 km and 2.5 radii of the biggest planet, so a
/// planet seen from orbit is not cut.
pub fn far_plane(sys: Option<&crate::warp::SystemRes>) -> f32 {
    let r = sys.map_or(0.0, |s| s.0.planets.iter().map(|p| p.radius).fold(0.0, f64::max));
    (r * 2.5).max(120_000.0) as f32
}

/// `--hidden`: the picture the main camera and the UI draw into. The window's own would stay black:
/// macOS gives no frame to a window nobody can see.
#[derive(Resource)]
pub struct HiddenPicture(pub bevy::camera::RenderTarget);

const HIDDEN_SCALE: f32 = 1.2;

fn draw_hidden(mut commands: Commands, windows: Query<&Window>, cam: Query<Entity, With<MainCamera>>, mut images: ResMut<Assets<Image>>) {
    use bevy::render::render_resource::{TextureFormat, TextureUsages};
    let (Some(win), Ok(cam)) = (windows.iter().find(|w| !w.visible), cam.single()) else { return };
    let size = (win.size() * HIDDEN_SCALE).as_uvec2();
    let mut image = Image::new_target_texture(size.x, size.y, TextureFormat::Bgra8UnormSrgb, None);
    image.texture_descriptor.usage |= TextureUsages::COPY_SRC;
    let target = bevy::camera::RenderTarget::Image(bevy::camera::ImageRenderTarget { handle: images.add(image), scale_factor: HIDDEN_SCALE });
    commands.entity(cam).insert((target.clone(), IsDefaultUiCamera));
    commands.insert_resource(HiddenPicture(target));
}

pub fn setup_view(mut commands: Commands, sys: Option<Res<crate::warp::SystemRes>>) {
    let far = far_plane(sys.as_deref());
    commands.spawn((
        MainCamera,
        Camera3d::default(),
        Projection::Perspective(PerspectiveProjection { fov: 75f32.to_radians(), near: 0.05, far, ..default() }),
        Transform::default(),
        WorldPose::default(),
        DistanceFog { color: Color::srgb(0.72, 0.82, 0.95), falloff: FogFalloff::Exponential { density: 0.00025 }, ..default() },
    ));
    commands.queue(|w: &mut World| {
        let _ = w.run_system_cached(draw_hidden);
    });
    commands.spawn((
        crate::daynight::SunLight,
        bevy::camera::visibility::RenderLayers::from_layers(&[0, crate::scatter::SHADOW_ONLY_LAYER]),
        DirectionalLight { illuminance: 9000.0, shadow_maps_enabled: false, ..default() },
        Transform::from_rotation(Quat::from_euler(EulerRot::YXZ, 30f32.to_radians(), -50f32.to_radians(), 0.0)),
    ));
    commands.insert_resource(GlobalAmbientLight { color: Color::srgb(0.55, 0.65, 0.8), brightness: 400.0, ..default() });
    // TODO(initiator): placement, size and colours are placeholders.
    // Crew HUD v3: this row (mode, speed, altitude, boost) shows only while seated or in the F3
    // debug view (`crew_hud::update_readout_row`).
    commands
        .spawn((ReadoutRow, Node { position_type: PositionType::Absolute, top: px(8), left: px(8), column_gap: px(28), align_items: AlignItems::Center, display: Display::None, ..default() }))
        .with_children(|c| {
            c.spawn((HudItem(0), Text::new(""), TextFont { font_size: FontSize::Px(20.0), ..default() }));
            c.spawn((HudItem(1), Text::new(""), TextFont { font_size: FontSize::Px(20.0), ..default() }));
            c.spawn((HudItem(CAP_ITEM), Text::new(""), TextFont { font_size: FontSize::Px(14.0), ..default() }, TextColor(Color::srgba(0.9, 0.95, 1.0, 0.7))));
            c.spawn((HudItem(G_ITEM), Text::new(""), TextFont { font_size: FontSize::Px(14.0), ..default() }, TextColor(Color::srgba(0.9, 0.95, 1.0, 0.7))));
            c.spawn((HudItem(2), Text::new(""), TextFont { font_size: FontSize::Px(20.0), ..default() }));
            c.spawn((HudItem(3), Text::new(""), TextFont { font_size: FontSize::Px(20.0), ..default() }));
            c.spawn((
                BoostBar,
                Node { width: px(BOOST_BAR_PX), height: px(8), border: UiRect::all(px(1)), ..default() },
                BorderColor::all(Color::srgba(0.9, 0.95, 1.0, 0.6)),
                Visibility::Hidden,
            ))
            .with_children(|b| {
                b.spawn((BoostFill, Node { width: percent(100), height: percent(100), ..default() }, BackgroundColor(BOOST_READY)));
            });
            c.spawn((HudItem(BOOST_MODE_ITEM), Text::new(""), TextFont { font_size: FontSize::Px(14.0), ..default() }, TextColor(Color::srgba(0.9, 0.95, 1.0, 0.7))));
            c.spawn((HudItem(LANDING_ITEM), Text::new(""), TextFont { font_size: FontSize::Px(14.0), ..default() }, TextColor(Color::srgba(0.9, 0.95, 1.0, 0.7))));
        });
    // TODO(initiator): the position, size and colours are placeholders.
    commands
        .spawn((crate::hud::SeatOverlayPart, Node { position_type: PositionType::Absolute, top: px(36), left: px(8), column_gap: px(6), ..default() }))
        .with_children(|c| {
            for i in 0..BADGE_SLOTS {
                c.spawn((
                    BadgeSlot(i),
                    Node { flex_direction: FlexDirection::Column, padding: UiRect::axes(px(8), px(3)), border: UiRect::all(px(1)), row_gap: px(2), border_radius: BorderRadius::all(px(3)), ..default() },
                    BorderColor::all(BADGE_BORDER),
                    Visibility::Hidden,
                ))
                .with_children(|s| {
                    s.spawn((BadgeText(i), Text::new(""), TextFont { font_size: FontSize::Px(13.0), ..default() }, TextColor(BADGE_OFF)));
                    s.spawn((BlendBar(i), Node { width: px(56), height: px(3), ..default() }, BackgroundColor(BADGE_BORDER), Visibility::Hidden))
                        .with_children(|b| {
                            b.spawn((BlendFill(i), Node { width: percent(0), height: percent(100), ..default() }, BackgroundColor(BLEND)));
                        });
                });
            }
        });
    commands.spawn((
        ToastLine,
        Text::new(""),
        TextFont { font_size: FontSize::Px(44.0), ..default() },
        TextColor(TOAST),
        Node { position_type: PositionType::Absolute, top: percent(30), width: percent(100), justify_content: JustifyContent::Center, ..default() },
        TextLayout::justify(Justify::Center),
    ));
    commands.spawn((
        QuantumLine,
        crate::hud::SeatOverlayPart,
        Text::new(""),
        TextFont { font_size: FontSize::Px(16.0), ..default() },
        TextColor(Color::srgb(0.55, 0.95, 1.0)),
        Node { position_type: PositionType::Absolute, top: px(68), left: px(8), ..default() },
    ));
    commands.spawn((
        Hud,
        Text::new(""),
        TextFont { font_size: FontSize::Px(14.0), ..default() },
        Node { position_type: PositionType::Absolute, top: px(92), left: px(8), ..default() },
        Visibility::Hidden,
    ));
    let mark = Color::srgba(0.9, 0.95, 1.0, 0.85);
    commands
        .spawn((StickHud, Node { position_type: PositionType::Absolute, left: percent(50), top: percent(50), ..default() }, Visibility::Hidden))
        .with_children(|c| {
            c.spawn((StickDeadzone, Node { position_type: PositionType::Absolute, border: UiRect::all(px(1)), border_radius: BorderRadius::MAX, ..default() }, BorderColor::all(mark)));
            for i in 0..STICK_DOTS {
                c.spawn((StickDot(i), Node { position_type: PositionType::Absolute, width: px(3), height: px(3), border_radius: BorderRadius::MAX, ..default() }, BackgroundColor(mark)));
            }
            c.spawn((StickMarker, Node { position_type: PositionType::Absolute, width: px(12), height: px(12), border: UiRect::all(px(2)), border_radius: BorderRadius::MAX, ..default() }, BorderColor::all(mark)));
        });
    spawn_flight_hud(&mut commands);
}

/// The flight HUD's sizes and colours. TODO(initiator): every value is a placeholder.
const FL_TAPE_PX: f32 = 200.0;
const FL_TAPE_W: f32 = 10.0;
/// From the screen centre to the speed tape's and the G bar's edge (px).
const FL_SIDE_GAP: f32 = 90.0;
const FL_THRUST_PX: f32 = 40.0;
const FL_THRUST_GAP: f32 = 12.0;
const FL_THRUST_THICK: f32 = 2.0;
const FL_HORIZON_PX: f32 = 240.0;
/// Screen px per degree of pitch, for the horizon's offset from the nose.
const FL_HORIZON_PX_PER_DEG: f64 = 6.0;
const FL_VELOCITY_PX: f32 = 14.0;
const FL_LINE: Color = Color::srgba(0.9, 0.95, 1.0, 0.7);
const FL_FILL: Color = Color::srgb(0.55, 0.95, 1.0);
const FL_OVER: Color = Color::srgb(1.0, 0.3, 0.3);
const FL_MARK: Color = Color::srgb(1.0, 0.85, 0.35);
const FL_LEVEL: Color = Color::srgb(0.35, 1.0, 0.45);
const FL_NEAR_LEVEL: Color = Color::srgb(1.0, 0.85, 0.35);

#[derive(Component)]
pub struct FlightLayer;

/// The flight HUD's parts (`HudReadout::flight`); the thrust bars carry their index (right, left,
/// up, down, forward, back).
#[derive(Component, Clone, Copy, Debug, PartialEq)]
pub enum FlightPart {
    Velocity,
    TapeFill,
    TapeCruise,
    TapeLimiter,
    TapeNumber,
    Thrust(u8),
    Horizon,
    /// The tilt against the planet's up in degrees, beside the nose.
    Tilt,
    GFill,
    GMark,
}

fn spawn_flight_hud(commands: &mut Commands) {
    let line = |w: f32, h: f32| Node { position_type: PositionType::Absolute, width: px(w), height: px(h), ..default() };
    commands
        .spawn((FlightLayer, Node { position_type: PositionType::Absolute, left: px(0), top: px(0), width: percent(100), height: percent(100), ..default() }, Visibility::Hidden))
        .with_children(|c| {
            c.spawn((FlightPart::Velocity, Node { position_type: PositionType::Absolute, width: px(FL_VELOCITY_PX), height: px(FL_VELOCITY_PX), border: UiRect::all(px(1)), border_radius: BorderRadius::MAX, display: Display::None, ..default() }, BorderColor::all(FL_LINE)))
                .with_children(|v| {
                    v.spawn((Node { left: px(-8), top: px(6), ..line(6.0, 1.0) }, BackgroundColor(FL_LINE)));
                    v.spawn((Node { left: px(FL_VELOCITY_PX + 2.0), top: px(6), ..line(6.0, 1.0) }, BackgroundColor(FL_LINE)));
                    v.spawn((Node { left: px(6), top: px(-8), ..line(1.0, 6.0) }, BackgroundColor(FL_LINE)));
                });
            let frame = |left: f32| Node {
                position_type: PositionType::Absolute,
                left: percent(50),
                top: percent(50),
                width: px(FL_TAPE_W),
                height: px(FL_TAPE_PX),
                border: UiRect::all(px(1)),
                margin: UiRect { left: px(left), top: px(-FL_TAPE_PX / 2.0), ..default() },
                ..default()
            };
            c.spawn((crate::hud::SeatOverlayPart, frame(-FL_SIDE_GAP - FL_TAPE_W), BorderColor::all(FL_LINE)))
                .with_children(|t| {
                    t.spawn((FlightPart::TapeFill, Node { position_type: PositionType::Absolute, left: px(0), bottom: px(0), width: percent(100), height: percent(0), ..default() }, BackgroundColor(FL_FILL)));
                    t.spawn((Node { position_type: PositionType::Absolute, left: px(-6), top: px(-1), ..line(FL_TAPE_W + 12.0, 1.0) }, BackgroundColor(FL_LINE)));
                    t.spawn((FlightPart::TapeCruise, Node { position_type: PositionType::Absolute, left: px(-6), bottom: percent(0), ..line(FL_TAPE_W + 12.0, 1.0) }, BackgroundColor(FL_LINE)));
                    t.spawn((FlightPart::TapeLimiter, Node { position_type: PositionType::Absolute, left: px(-6), bottom: percent(0), display: Display::None, ..line(FL_TAPE_W + 12.0, 1.0) }, BackgroundColor(FL_MARK)));
                    t.spawn((FlightPart::TapeNumber, Text::new(""), TextFont { font_size: FontSize::Px(14.0), ..default() }, TextColor(FL_LINE), Node { position_type: PositionType::Absolute, left: px(-46), bottom: percent(0), ..default() }));
                });
            c.spawn((crate::hud::SeatOverlayPart, frame(FL_SIDE_GAP), BorderColor::all(FL_LINE)))
                .with_children(|g| {
                    g.spawn((FlightPart::GFill, Node { position_type: PositionType::Absolute, left: px(0), bottom: px(0), width: percent(100), height: percent(0), ..default() }, BackgroundColor(FL_FILL)));
                    g.spawn((FlightPart::GMark, Node { position_type: PositionType::Absolute, left: px(-6), bottom: percent(0), ..line(FL_TAPE_W + 12.0, 1.0) }, BackgroundColor(FL_MARK)));
                });
            for i in 0..6u8 {
                c.spawn((FlightPart::Thrust(i), Node { position_type: PositionType::Absolute, ..default() }, BackgroundColor(FL_FILL)));
            }
            c.spawn((FlightPart::Horizon, Node { position_type: PositionType::Absolute, display: Display::None, ..line(FL_HORIZON_PX, 1.0) }, BackgroundColor(FL_LINE), UiTransform::default()));
            c.spawn((FlightPart::Tilt, Text::new(""), TextFont { font_size: FontSize::Px(14.0), ..default() }, TextColor(FL_LINE), Node { position_type: PositionType::Absolute, display: Display::None, ..default() }));
        });
}

#[derive(Component)]
pub struct HudItem(u8);
#[derive(Component)]
pub struct ReadoutRow;
#[derive(Component)]
pub struct BoostBar;
#[derive(Component)]
pub struct BoostFill;
const BOOST_BAR_PX: f32 = 120.0;
const BOOST_MODE_ITEM: u8 = 4;
const LANDING_ITEM: u8 = 5;
const CAP_ITEM: u8 = 6;
const G_ITEM: u8 = 7;

#[derive(Component)]
pub struct BadgeSlot(pub usize);
#[derive(Component)]
pub struct BadgeText(pub usize);
#[derive(Component)]
pub struct BlendBar(pub usize);
#[derive(Component)]
pub struct BlendFill(pub usize);
#[derive(Component)]
pub struct ToastLine;
const BADGE_ON: Color = Color::srgb(0.55, 0.95, 1.0);
const BADGE_OFF: Color = Color::srgba(0.55, 0.6, 0.7, 0.6);
const BADGE_BORDER: Color = Color::srgba(0.9, 0.95, 1.0, 0.35);
const BLEND: Color = Color::srgb(1.0, 0.85, 0.35);
const TOAST: Color = Color::srgb(1.0, 0.92, 0.55);
const BOOST_READY: Color = Color::srgb(0.55, 0.95, 1.0);
const BOOST_ACTIVE: Color = Color::srgb(1.0, 0.85, 0.35);
const BOOST_LOW: Color = Color::srgba(0.55, 0.6, 0.7, 0.6);
#[derive(Component)]
pub struct QuantumLine;

#[derive(Component)]
pub struct StickHud;
#[derive(Component)]
pub struct StickDeadzone;
#[derive(Component)]
pub struct StickMarker;
#[derive(Component)]
pub struct StickDot(u8);
const STICK_DOTS: u8 = 6;
/// Screen radius of the stick's max angle, logical pixels.
const STICK_RADIUS_PX: f32 = 120.0;

pub fn debug_hud_toggle(mut actions: ResMut<Actions>, mut view: ResMut<ViewState>) {
    if actions.take_tap(Tap::DebugHud) {
        view.debug_hud = !view.debug_hud;
    }
}

#[allow(clippy::too_many_arguments)]
pub fn update_flight_hud(
    readout: Res<crate::hud::HudReadout>,
    bindings: Res<crate::controls::Bindings>,
    view: Res<ViewState>,
    wd: Res<crate::warp::WarpDrive>,
    players: Query<&Player>,
    ships: Query<(&Ship, &avian3d::prelude::Position, &BodyInterp)>,
    mut items: Query<(&HudItem, &mut Text), Without<QuantumLine>>,
    (mut bar, mut fill): (
        Query<&mut Visibility, (With<BoostBar>, Without<Hud>, Without<StickHud>)>,
        Query<(&mut Node, &mut BackgroundColor), (With<BoostFill>, Without<StickDeadzone>, Without<StickMarker>, Without<StickDot>, Without<StickHud>)>,
    ),
    mut quantum: Query<&mut Text, With<QuantumLine>>,
    sys: Res<crate::warp::SystemRes>,
    mut debug: Query<&mut Visibility, (With<Hud>, Without<StickHud>)>,
    mut stick: Query<&mut Visibility, (With<StickHud>, Without<Hud>)>,
    mut nodes: Query<(&mut Node, Option<&StickDeadzone>, Option<&StickMarker>, Option<&StickDot>), Or<(With<StickDeadzone>, With<StickMarker>, With<StickDot>)>>,
    mut stick_root: Query<&mut Node, (With<StickHud>, Without<StickDeadzone>, Without<StickMarker>, Without<StickDot>)>,
    cam: Query<(&Camera, &WorldPose), With<MainCamera>>,
    (origin, fixed): (Res<RenderOrigin>, Res<Time<Fixed>>),
) {
    let (Ok(pl), Ok((ship, sp, si))) = (players.single(), ships.single()) else { return };
    for (item, mut t) in &mut items {
        let want = match item.0 {
            BOOST_MODE_ITEM => readout.boost_mode,
            LANDING_ITEM => readout.landing,
            CAP_ITEM => readout.cap_text.as_str(),
            G_ITEM => readout.g_text.as_str(),
            i => readout.texts[i as usize].as_str(),
        };
        if **t != *want {
            **t = want.to_string();
        }
    }
    if let Ok(mut vis) = bar.single_mut() {
        let want = if readout.gauge.is_some() { Visibility::Inherited } else { Visibility::Hidden };
        vis.set_if_neq(want);
    }
    if let (Some(charge), Ok((mut n, mut bg))) = (readout.gauge, fill.single_mut()) {
        n.width = percent(charge as f32 * 100.0);
        bg.0 = if readout.boosting { BOOST_ACTIVE } else if readout.ready { BOOST_READY } else { BOOST_LOW };
    }
    if let Ok(mut t) = quantum.single_mut() {
        **t = if pl.seated { warp_line(&wd, &sys.0, sp.0) } else { String::new() };
    }
    if let Ok(mut vis) = debug.single_mut() {
        *vis = if view.debug_hud { Visibility::Inherited } else { Visibility::Hidden };
    }
    let mb = &bindings.mouse;
    // Centred on where the nose points, not on the screen centre: the chase camera looks 10 deg
    // below the nose, so the screen centre was 10 deg off the drive's aim.
    // Both from this frame's render poses: the interpolated ship (as the chase camera follows it)
    // and the camera's WorldPose; the raw physics pose and last frame's GlobalTransform made the
    // marker jitter in hard turns.
    let (ip, ir) = si.at(fixed.overstep_fraction_f64());
    let nose = cam.single().ok().and_then(|(c, wp)| {
        let gt = GlobalTransform::from(Transform::from_translation((wp.pos - origin.origin).as_vec3()).with_rotation(wp.rot.as_quat()));
        c.world_to_viewport(&gt, (ip + ir * DVec3::NEG_Z * 5000.0 - origin.origin).as_vec3()).ok()
    });
    let show = pl.seated && !view.orbit && nose.is_some();
    if let Ok(mut vis) = stick.single_mut() {
        *vis = if show { Visibility::Inherited } else { Visibility::Hidden };
    }
    let Some(nose) = nose.filter(|_| show) else { return };
    if let Ok(mut n) = stick_root.single_mut() {
        n.left = px(nose.x);
        n.top = px(nose.y);
    }
    let scale = STICK_RADIUS_PX / mb.vjoy_max_angle as f32;
    let off = if mb.ship_mode == crate::controls::ShipMouse::Vjoy { ship.stick.offset.as_vec2() * scale } else { Vec2::ZERO };
    let dz = mb.vjoy_deadzone as f32 * scale;
    for (mut n, dead, marker, dot) in &mut nodes {
        let (centre, size) = if dead.is_some() {
            (Vec2::ZERO, dz * 2.0)
        } else if marker.is_some() {
            (off, 12.0)
        } else {
            let i = dot.map_or(0, |d| d.0) as f32;
            (off * (i + 1.0) / (STICK_DOTS as f32 + 1.0), 3.0)
        };
        n.left = px(centre.x - size * 0.5);
        n.top = px(centre.y - size * 0.5);
        if dead.is_some() {
            n.width = px(size);
            n.height = px(size);
        }
    }
}

pub fn update_flight_panel(
    readout: Res<crate::hud::HudReadout>,
    mut slots: Query<(&BadgeSlot, &mut Visibility), (Without<BlendBar>, Without<ToastLine>)>,
    mut texts: Query<(&BadgeText, &mut Text, &mut TextColor), Without<ToastLine>>,
    mut bars: Query<(&BlendBar, &mut Visibility), (Without<BadgeSlot>, Without<ToastLine>)>,
    mut fills: Query<(&BlendFill, &mut Node)>,
    mut toast: Query<&mut Text, (With<ToastLine>, Without<BadgeText>)>,
) {
    let badges = &readout.badges;
    for (slot, mut vis) in &mut slots {
        vis.set_if_neq(if slot.0 < badges.len() { Visibility::Inherited } else { Visibility::Hidden });
    }
    for (t, mut text, mut color) in &mut texts {
        let (label, on) = badges.get(t.0).map_or(("", false), |b| (b.label.as_str(), b.on));
        if **text != *label {
            **text = label.to_string();
        }
        let want = if on { BADGE_ON } else { BADGE_OFF };
        if color.0 != want {
            color.0 = want;
        }
    }
    let coupled_slot = |i: usize| badges.get(i).is_some_and(|b| b.key == "COUPLED");
    for (bar, mut vis) in &mut bars {
        vis.set_if_neq(if readout.blend.is_some() && coupled_slot(bar.0) { Visibility::Inherited } else { Visibility::Hidden });
    }
    let width = percent(readout.blend.unwrap_or(0.0) as f32 * 100.0);
    for (_, mut n) in &mut fills {
        if n.width != width {
            n.width = width;
        }
    }
    if let Ok(mut t) = toast.single_mut() {
        let want = readout.toast.as_deref().unwrap_or("");
        if **t != *want {
            **t = want.to_string();
        }
    }
}

#[allow(clippy::too_many_arguments)]
pub fn update_flight_visuals(
    readout: Res<crate::hud::HudReadout>,
    (view, off): (Res<ViewState>, Option<Res<crate::hud::SeatOverlayOff>>),
    ships: Query<&BodyInterp, With<Ship>>,
    cam: Query<(&Camera, &WorldPose), With<MainCamera>>,
    (origin, fixed): (Res<RenderOrigin>, Res<Time<Fixed>>),
    mut layer: Query<&mut Visibility, With<FlightLayer>>,
    mut nodes: Query<(&FlightPart, &mut Node)>,
    mut colours: Query<(&FlightPart, &mut BackgroundColor)>,
    mut texts: Query<(&FlightPart, &mut Text, &mut TextColor)>,
    mut transforms: Query<(&FlightPart, &mut UiTransform)>,
) {
    let Ok(mut vis) = layer.single_mut() else { return };
    let (Some(f), Ok(si), Ok((c, wp))) = (readout.flight.as_ref(), ships.single(), cam.single()) else {
        vis.set_if_neq(Visibility::Hidden);
        return;
    };
    let (ip, ir) = si.at(fixed.overstep_fraction_f64());
    let gt = GlobalTransform::from(Transform::from_translation((wp.pos - origin.origin).as_vec3()).with_rotation(wp.rot.as_quat()));
    let screen = |p: DVec3| c.world_to_viewport(&gt, (p - origin.origin).as_vec3()).ok();
    let nose = screen(ip + ir * DVec3::NEG_Z * 5000.0);
    let Some(nose) = nose.filter(|_| !view.orbit && !off.is_some_and(|o| o.flight)) else {
        vis.set_if_neq(Visibility::Hidden);
        return;
    };
    vis.set_if_neq(Visibility::Inherited);
    // The flight path marker: on the ship's velocity, not behind the camera.
    let cam_fwd = wp.rot * DVec3::NEG_Z;
    let velocity = f.velocity_dir.and_then(|d| {
        let p = ip + ir * d * 5000.0;
        ((p - wp.pos).dot(cam_fwd) > 0.0).then(|| screen(p)).flatten()
    });
    let tape = &f.speed_tape;
    let g = &f.g_bar;
    for (part, mut n) in &mut nodes {
        match *part {
            FlightPart::Velocity => {
                let at = velocity.unwrap_or(Vec2::ZERO);
                n.display = if velocity.is_some() { Display::Flex } else { Display::None };
                n.left = px(at.x - FL_VELOCITY_PX / 2.0);
                n.top = px(at.y - FL_VELOCITY_PX / 2.0);
            }
            FlightPart::TapeFill => n.height = percent(tape.fill as f32 * 100.0),
            FlightPart::TapeCruise => n.bottom = percent(tape.cruise as f32 * 100.0),
            FlightPart::TapeLimiter => {
                n.display = if tape.limiter.is_some() { Display::Flex } else { Display::None };
                n.bottom = percent(tape.limiter.unwrap_or(0.0) as f32 * 100.0);
            }
            FlightPart::TapeNumber => n.bottom = percent(tape.fill as f32 * 100.0),
            FlightPart::GFill => n.height = percent(g.fill as f32 * 100.0),
            FlightPart::GMark => n.bottom = percent(g.mark as f32 * 100.0),
            FlightPart::Thrust(i) => {
                let len = f.thrust[i as usize] as f32 * FL_THRUST_PX;
                let (gap, t) = (FL_THRUST_GAP, FL_THRUST_THICK);
                let (l, top, w, h) = match i {
                    0 => (nose.x + gap, nose.y - t / 2.0, len, t),
                    1 => (nose.x - gap - len, nose.y - t / 2.0, len, t),
                    2 => (nose.x - t / 2.0, nose.y - gap - len, t, len),
                    3 => (nose.x - t / 2.0, nose.y + gap, t, len),
                    4 => (nose.x - gap - len, nose.y + 3.0 * gap, len, t),
                    _ => (nose.x + gap, nose.y + 3.0 * gap, len, t),
                };
                (n.left, n.top, n.width, n.height) = (px(l), px(top), px(w), px(h));
            }
            FlightPart::Horizon => match f.horizon {
                Some((pitch, roll)) => {
                    let d = pitch * FL_HORIZON_PX_PER_DEG;
                    let r = roll.to_radians();
                    let (x, y) = (nose.x as f64 - r.sin() * d, nose.y as f64 + r.cos() * d);
                    n.display = Display::Flex;
                    n.left = px(x as f32 - FL_HORIZON_PX / 2.0);
                    n.top = px(y as f32 - 0.5);
                }
                None => n.display = Display::None,
            },
            FlightPart::Tilt => {
                n.display = if f.tilt.is_some() { Display::Flex } else { Display::None };
                n.left = px(nose.x + FL_HORIZON_PX / 2.0 + 10.0);
                n.top = px(nose.y - 9.0);
            }
        }
    }
    let level_colour = match f.tilt.map(|(_, l)| l) {
        Some(crate::hud::Level::Level) => FL_LEVEL,
        Some(crate::hud::Level::Near) => FL_NEAR_LEVEL,
        _ => FL_LINE,
    };
    for (part, mut bg) in &mut colours {
        let want = match *part {
            FlightPart::GFill if g.over => FL_OVER,
            FlightPart::GFill | FlightPart::TapeFill | FlightPart::Thrust(_) => FL_FILL,
            FlightPart::Horizon => level_colour,
            _ => continue,
        };
        if bg.0 != want {
            bg.0 = want;
        }
    }
    for (part, mut t, mut colour) in &mut texts {
        if *part == FlightPart::Tilt && colour.0 != level_colour {
            colour.0 = level_colour;
        }
        if *part == FlightPart::TapeNumber && **t != *tape.number {
            **t = tape.number.clone();
        }
        if *part == FlightPart::Tilt {
            let want = f.tilt.map_or(String::new(), |(d, _)| format!("{d:.1} deg"));
            if **t != *want {
                **t = want;
            }
        }
    }
    for (part, mut tr) in &mut transforms {
        if *part == FlightPart::Horizon {
            let roll = f.horizon.map_or(0.0, |(_, r)| r);
            tr.rotation = Rot2::degrees(roll as f32);
        }
    }
}

pub fn setup_warp_view(
    mut commands: Commands,
    sys: Res<crate::warp::SystemRes>,
    mut meshes: ResMut<Assets<Mesh>>,
    mut materials: ResMut<Assets<StandardMaterial>>,
) {
    let sphere = meshes.add(Sphere::new(1.0).mesh().uv(48, 24));
    for (i, p) in sys.0.ids().zip(&sys.0.planets) {
        let c = p.color;
        commands.spawn((
            NavMarker(i),
            Node { position_type: PositionType::Absolute, ..default() },
            Visibility::Hidden,
            children![
                (Node { width: px(14), height: px(14), border: UiRect::all(px(2)), ..default() }, BorderColor::all(Color::WHITE)),
                (NavLabel, Text::new(p.name.clone()), TextLayout::no_wrap(), TextFont { font_size: FontSize::Px(13.0), ..default() }, Node { margin: UiRect::left(px(6)), ..default() }),
            ],
        ));
        commands.spawn((
            Impostor(i),
            Mesh3d(sphere.clone()),
            MeshMaterial3d(materials.add(StandardMaterial { base_color: Color::srgb(c[0], c[1], c[2]), perceptual_roughness: 0.9, ..default() })),
            Transform::default(),
            WorldPose::default(),
            Visibility::Hidden,
        ));
    }
    commands.spawn((
        AimMarker,
        Mesh3d(meshes.add(Torus::new(0.8, 1.0))),
        MeshMaterial3d(materials.add(StandardMaterial { base_color: Color::WHITE, emissive: LinearRgba::new(0.4, 3.0, 4.0, 1.0), unlit: true, ..default() })),
        Transform::default(),
        WorldPose::default(),
        Visibility::Hidden,
    ));
    let dust = meshes.add(Cuboid::new(0.05, 0.05, 1.0));
    let dust_mat = materials.add(StandardMaterial { base_color: Color::srgba(0.9, 0.95, 1.0, 0.5), unlit: true, alpha_mode: AlphaMode::Blend, ..default() });
    for i in 0..DUST {
        let h = |k: f32| ((i as f32 * 12.9898 + k * 78.233).sin() * 43758.547).fract().abs() as f64 - 0.5;
        commands.spawn((
            Dust(DVec3::new(h(1.0), h(2.0), h(3.0)) * DUST_BOX),
            Mesh3d(dust.clone()),
            MeshMaterial3d(dust_mat.clone()),
            Transform::default(),
            WorldPose::default(),
            Visibility::Hidden,
        ));
    }
    let streak = meshes.add(Cuboid::new(0.04, 0.04, 1.0));
    let mat = materials.add(StandardMaterial { base_color: Color::WHITE, emissive: LinearRgba::new(6.0, 8.0, 12.0, 1.0), unlit: true, ..default() });
    for i in 0..STREAKS {
        let h = |k: f32| ((i as f32 * 12.9898 + k * 78.233).sin() * 43758.547).fract().abs();
        commands.spawn((
            Streak { angle: h(1.0) * std::f32::consts::TAU, radius: 3.0 + h(2.0) * 30.0, phase: h(3.0) },
            Mesh3d(streak.clone()),
            MeshMaterial3d(mat.clone()),
            Transform::default(),
            WorldPose::default(),
            Visibility::Hidden,
        ));
    }
}

pub fn update_nav_markers(
    view: Res<ViewState>,
    sys: Res<crate::warp::SystemRes>,
    wd: Res<crate::warp::WarpDrive>,
    origin: Res<RenderOrigin>,
    cam: Query<(&Camera, &GlobalTransform), With<MainCamera>>,
    mut markers: Query<(&NavMarker, &mut Node, &mut Visibility, &Children)>,
    mut boxes: Query<(&mut Node, &mut BorderColor), Without<NavMarker>>,
    mut labels: Query<(&mut Text, &mut TextColor), With<NavLabel>>,
) {
    let Ok((camera, cam_t)) = cam.single() else { return };
    // Crew HUD v3: no target markers on the HUD, only in the F3 debug view.
    if !view.debug_hud {
        for (_, _, mut vis, _) in &mut markers {
            vis.set_if_neq(Visibility::Hidden);
        }
        return;
    }
    let sys = &sys.0;
    let target = wd.drive.target.unwrap_or_else(|| sys.effective_target(wd.selected, origin.view));
    for (m, mut node, mut vis, children) in &mut markers {
        let p = sys.planet(m.0);
        let to = p.centre() - origin.view;
        let dist = to.length();
        // A point 1 km along the direction from where the camera was drawn (render space).
        let at = cam_t.translation() + (to / dist * 1000.0).as_vec3();
        let screen = camera.world_to_viewport(cam_t, at).ok().filter(|_| cam_t.forward().dot(to.as_vec3()) > 0.0);
        let Some(xy) = screen.filter(|_| dist > crate::sky::impostor_from(p.radius, planet_core::Ceilings::atmosphere_for(p.radius))) else {
            *vis = Visibility::Hidden;
            continue;
        };
        let is_target = m.0 == target;
        let size = if is_target { 22.0 } else { 14.0 };
        let colour = if is_target { Color::srgb(0.4, 1.0, 0.9) } else { Color::srgba(1.0, 1.0, 1.0, 0.7) };
        node.left = px(xy.x - size * 0.5);
        node.top = px(xy.y - size * 0.5);
        *vis = Visibility::Inherited;
        for c in children.iter() {
            if let Ok((mut b, mut bc)) = boxes.get_mut(c) {
                b.width = px(size);
                b.height = px(size);
                *bc = BorderColor::all(colour);
            }
            if let Ok((mut t, mut tc)) = labels.get_mut(c) {
                t.0 = format!("{}{}  {}", if is_target { "> " } else { "" }, p.name, km_text(dist));
                tc.0 = colour;
            }
        }
    }
}

fn km_text(d: f64) -> String {
    if d < 10_000.0 {
        return format!("{d:.0} m");
    }
    let km = format!("{:.0}", d / 1000.0);
    let mut out = String::new();
    for (i, c) in km.chars().enumerate() {
        if i > 0 && (km.len() - i) % 3 == 0 {
            out.push(',');
        }
        out.push(c);
    }
    out + " km"
}

/// Things placed around the camera get a world pose, not a Transform: the render origin may still
/// move after this system (at 1000 km/s by several km a frame), `WorldPose` follows it.
pub fn update_impostors(
    sys: Res<crate::warp::SystemRes>,
    planet: Res<PlanetRes>,
    origin: Res<RenderOrigin>,
    mut q: Query<(&Impostor, &mut WorldPose, &mut Transform, &mut Visibility)>,
) {
    for (imp, mut pose, mut t, mut vis) in &mut q {
        let p = sys.0.planet(imp.0);
        let to = p.centre() - origin.view;
        let dist = to.length();
        // The planet in play brings the terrain as far as two atmospheres up; every other
        let atm = if imp.0 == planet.id { planet.field.atmosphere_height } else { planet_core::Ceilings::atmosphere_for(p.radius) };
        if dist < crate::sky::impostor_from(p.radius, atm) {
            *vis = Visibility::Hidden;
            continue;
        }
        let shown = IMPOSTOR_FROM;
        pose.pos = origin.view + to / dist * shown;
        t.scale = Vec3::splat((p.radius * shown / dist) as f32);
        *vis = Visibility::Inherited;
    }
}

pub fn update_aim_marker(
    wd: Res<crate::warp::WarpDrive>,
    origin: Res<RenderOrigin>,
    mut q: Query<(&mut WorldPose, &mut Transform, &mut Visibility), With<AimMarker>>,
) {
    use warp_core::Phase;
    let Ok((mut pose, mut t, mut vis)) = q.single_mut() else { return };
    let dir = match (wd.drive.phase, wd.drive.path()) {
        (Phase::Spooling | Phase::Calibrating, Some(path)) => path.start_dir(),
        _ => {
            *vis = Visibility::Hidden;
            return;
        }
    };
    pose.pos = origin.view + dir * 1000.0;
    pose.rot = DQuat::from_rotation_arc(DVec3::Y, dir);
    t.scale = Vec3::splat(if wd.drive.warning { 14.0 } else { 10.0 });
    *vis = Visibility::Inherited;
}

pub fn update_tunnel(
    time: Res<Time>,
    wd: Res<crate::warp::WarpDrive>,
    origin: Res<RenderOrigin>,
    mut q: Query<(&Streak, &mut WorldPose, &mut Transform, &mut Visibility)>,
    mut clear: ResMut<ClearColor>,
) {
    let warp = wd.drive.tunnel() as f32;
    let level = warp;
    let t = time.elapsed_secs();
    let course = wd.drive.pose().map(|(_, v)| v.normalize_or_zero()).filter(|d| *d != DVec3::ZERO);
    let (Some(dir), true) = (course, level > 0.0) else {
        for (_, _, _, mut vis) in &mut q {
            *vis = Visibility::Hidden;
        }
        return;
    };
    let rot = DQuat::from_rotation_arc(DVec3::NEG_Z, dir);
    for (s, mut pose, mut tf, mut vis) in &mut q {
        *vis = Visibility::Inherited;
        let z = 60.0 - ((s.phase + t * (0.6 + level)) % 1.0) * 180.0;
        let len = 2.0 + 60.0 * level;
        pose.pos = origin.view + rot * DVec3::new((s.angle.cos() * s.radius) as f64, (s.angle.sin() * s.radius) as f64, z as f64);
        pose.rot = rot;
        tf.scale = Vec3::new(1.0, 1.0, len);
    }
    if warp > 0.0 {
        clear.0 = clear.0.mix(&Color::srgb(0.05, 0.10, 0.30), warp * 0.8);
    }
}

#[derive(Component)]
pub struct Dust(DVec3);
const DUST: usize = 160;
/// Edge of the box around the camera the dust fills (m).
const DUST_BOX: f64 = 120.0;

/// with the course): world-fixed specks the ship flies past; leaving the box around the camera a
/// speck comes back on the other side. Each is stretched along the ship's velocity by the distance
pub fn update_speed_dust(
    fx: Res<crate::ship::CameraEffects>,
    origin: Res<RenderOrigin>,
    wd: Res<crate::warp::WarpDrive>,
    players: Query<&Player>,
    ships: Query<&avian3d::prelude::LinearVelocity, With<Ship>>,
    mut q: Query<(&mut Dust, &mut WorldPose, &mut Transform, &mut Visibility)>,
) {
    let seated = players.single().is_ok_and(|p| p.seated);
    let level = if seated && wd.drive.tunnel() == 0.0 { fx.0.streak } else { 0.0 };
    let v = ships.single().map(|v| v.0).unwrap_or_default();
    if level <= 0.0 || v.length_squared() < 1.0 {
        for (.., mut vis) in &mut q {
            *vis = Visibility::Hidden;
        }
        return;
    }
    let cam = origin.view;
    let rot = DQuat::from_rotation_arc(DVec3::NEG_Z, v.normalize().wide());
    let len = (v.length() / 30.0).clamp(0.3, 15.0);
    let thick = (level / 0.2).min(1.0);
    for (mut d, mut pose, mut tf, mut vis) in &mut q {
        let rel = d.0 - cam;
        d.0 -= (rel / DUST_BOX).round() * DUST_BOX;
        pose.pos = d.0;
        pose.rot = rot;
        tf.scale = Vec3::new(thick as f32, thick as f32, len as f32);
        *vis = Visibility::Inherited;
    }
}

pub fn add_ship_visuals(
    mut commands: Commands,
    q: Query<(Entity, &ShipPart), Added<ShipPart>>,
    ships: Query<(Entity, &avian3d::prelude::Position, &avian3d::prelude::Rotation), Added<Ship>>,
    mut meshes: ResMut<Assets<Mesh>>,
    mut materials: ResMut<Assets<StandardMaterial>>,
) {
    for (e, part) in &q {
        commands.entity(e).insert((Mesh3d(meshes.add(Cuboid::from_size(part.size))), MeshMaterial3d(materials.add(part.color))));
    }
    for (e, p, r) in &ships {
        // Where it stands, not the default: the frames before the first tick are drawn from it.
        let at = (p.0, r.0.wide());
        commands.entity(e).insert(BodyInterp { prev: at, curr: at });
    }
}

/// Body colour of each slot's figure: flat, loud, one per player.
pub(crate) const FIGURE_COLOURS: [(f32, f32, f32); 8] = [(0.95, 0.55, 0.15), (0.15, 0.75, 0.7), (0.6, 0.35, 0.85), (0.95, 0.85, 0.2), (0.95, 0.45, 0.65), (0.55, 0.85, 0.25), (0.35, 0.65, 0.95), (0.9, 0.25, 0.25)];

/// and an antenna. No rig, no animation. (size, centre, colour slot: 0 body, 1 dark, 2 white, 3 black)
pub const FIGURE_PARTS: [(Vec3, Vec3, u8); 12] = [
    (Vec3::new(0.22, 0.7, 0.26), Vec3::new(-0.15, 0.35, 0.0), 1),
    (Vec3::new(0.22, 0.7, 0.26), Vec3::new(0.15, 0.35, 0.0), 1),
    (Vec3::new(0.62, 0.68, 0.38), Vec3::new(0.0, 1.04, 0.0), 0),
    (Vec3::new(0.16, 0.6, 0.18), Vec3::new(-0.4, 1.02, 0.0), 0),
    (Vec3::new(0.16, 0.6, 0.18), Vec3::new(0.4, 1.02, 0.0), 0),
    (Vec3::new(0.56, 0.46, 0.5), Vec3::new(0.0, 1.62, 0.0), 0),
    (Vec3::new(0.15, 0.15, 0.03), Vec3::new(-0.12, 1.68, -0.26), 2),
    (Vec3::new(0.15, 0.15, 0.03), Vec3::new(0.12, 1.68, -0.26), 2),
    (Vec3::new(0.07, 0.07, 0.03), Vec3::new(-0.1, 1.66, -0.28), 3),
    (Vec3::new(0.07, 0.07, 0.03), Vec3::new(0.14, 1.7, -0.28), 3),
    (Vec3::new(0.04, 0.3, 0.04), Vec3::new(0.08, 2.0, 0.0), 1),
    (Vec3::new(0.12, 0.12, 0.12), Vec3::new(0.08, 2.18, 0.0), 0),
];

#[derive(Component)]
pub struct NameTag(pub Entity);

/// What the crew reads over the head of the player with this number.
pub fn crew_name(player: u32) -> String {
    format!("Pilot {player}")
}

pub fn add_remote_walker_visuals(
    mut commands: Commands,
    q: Query<(Entity, &crate::net_live::RemoteWalker), Added<crate::net_live::RemoteWalker>>,
    mut meshes: ResMut<Assets<Mesh>>,
    mut materials: ResMut<Assets<StandardMaterial>>,
    trial: Option<Res<crate::living_ship::LivingShipTrial>>,
) {
    for (e, rw) in &q {
        let (r, g, b) = FIGURE_COLOURS[(rw.owner.max(1) as usize - 1) % FIGURE_COLOURS.len()];
        let colours = [Color::srgb(r, g, b), Color::srgb(r * 0.45, g * 0.45, b * 0.45), Color::WHITE, Color::BLACK];
        if trial.is_some() {
            commands.entity(e).insert(crate::living_ship::crew::UpgradeRemoteCrewVisual { owner: rw.owner });
        } else {
            let mats: Vec<_> = colours.iter().map(|c| materials.add(StandardMaterial { base_color: *c, perceptual_roughness: 1.0, ..default() })).collect();
            commands.entity(e).with_children(|c| {
                for (size, at, m) in FIGURE_PARTS {
                    c.spawn((Mesh3d(meshes.add(Cuboid::from_size(size))), MeshMaterial3d(mats[m as usize].clone()), Transform::from_translation(at)));
                }
            });
        }
        commands.spawn((
            NameTag(e),
            Text::new(crew_name(rw.owner)),
            TextFont { font_size: FontSize::Px(15.0), ..default() },
            TextColor(colours[0].lighter(0.25)),
            Node { position_type: PositionType::Absolute, ..default() },
            Visibility::Hidden,
        ));
    }
}

pub fn update_name_tags(
    mut commands: Commands,
    active: Res<crate::displays::ActiveDisplay>,
    cam: Query<(&Camera, &GlobalTransform), With<MainCamera>>,
    walkers: Query<&GlobalTransform, With<crate::net_live::RemoteWalker>>,
    mut tags: Query<(Entity, &NameTag, &mut Node, &mut Visibility, &ComputedNode)>,
) {
    let Ok((camera, cam_gt)) = cam.single() else { return };
    for (tag, NameTag(of), mut node, mut vis, computed) in &mut tags {
        let Ok(gt) = walkers.get(*of) else {
            commands.entity(tag).despawn();
            continue;
        };
        // A crewmate behind an instrument should not be labelled over its buttons.
        // Status warnings are drawn independently and remain visible.
        if active.using().is_some() {
            *vis = Visibility::Hidden;
            continue;
        }
        let head = gt.translation() + gt.up() * 2.5;
        let far = head.distance(cam_gt.translation()) > 150.0;
        match camera.world_to_viewport(cam_gt, head) {
            Ok(p) if !far => {
                let size = computed.size() * computed.inverse_scale_factor();
                node.left = px(p.x - size.x * 0.5);
                node.top = px(p.y - size.y);
                *vis = Visibility::Inherited;
            }
            _ => *vis = Visibility::Hidden,
        }
    }
}

pub fn record_player_view(
    mut players: Query<(&Player, Option<&mut PlayerInterp>, Entity)>,
    ships: Query<(Entity, &avian3d::prelude::Position, &avian3d::prelude::Rotation, Has<crate::starter_ship::helm::HelmView>), With<Ship>>,
    remotes: Query<(&avian3d::prelude::Position, &avian3d::prelude::Rotation), With<crate::ship::RemoteShip>>,
    mut commands: Commands,
    mut last: Local<(bool, Option<walker_core::Frame>)>,
) {
    let Ok((pl, interp, e)) = players.single_mut() else { return };
    let Some((own, p, r, helm_view)) = ships.iter().next() else { return };
    // #369: sitting down and standing up at a first-person helm move the walker; the view does not
    // interpolate across that jump (the camera blends it instead).
    let jumped = helm_view && pl.seated != last.0;
    last.0 = pl.seated;
    // The cabin the walker is in can be a remote ship's proxy.
    let (p, r) = match pl.ship {
        Some(c) if c != own => remotes.get(c).unwrap_or((p, r)),
        _ => (p, r),
    };
    let frame = crate::walker::ship_frame(p, r);
    let now = (pl.world_pos(frame), pl.view_up, pl.world_look(frame));
    // After such a jump the walker starts from its new cabin spot as the cabin stood a tick ago.
    let restart = last.1.map_or(now, |f| (pl.world_pos(f), pl.view_up, pl.world_look(f)));
    last.1 = Some(frame);
    match interp {
        Some(mut i) => {
            i.prev = if jumped { restart } else { i.curr };
            i.curr = now;
        }
        None => {
            commands.entity(e).insert(PlayerInterp { prev: now, curr: now });
        }
    }
}

pub(crate) fn first_person_pose(pl: &Player, pi: &PlayerInterp, f: f64, frame: walker_core::Frame) -> (DVec3, DQuat) {
    let feet = pi.prev.0.lerp(pi.curr.0, f);
    let up = if pl.ship.is_some() { frame.rot * pl.cabin_up } else { pl.view_up };
    (feet + up * EYE_HEIGHT, walker_core::look_rot(pl.world_look(frame), up))
}

pub fn orbit_toggle(mut actions: ResMut<Actions>, mut view: ResMut<ViewState>) {
    if actions.take_tap(Tap::OrbitCamera) {
        view.orbit = !view.orbit;
    }
}

/// The hull the exterior view (#378) orbits: pivot in ship space and a bounding radius (m).
#[derive(Component, Clone, Copy, Debug, PartialEq)]
pub struct ExteriorHull {
    pub pivot: DVec3,
    pub radius: f64,
}

impl ExteriorHull {
    /// From the hull's boxes (centre, full size; ship space): the box bound's centre and its
    /// largest half extent, so the camera stays clear of the hull at the default distance.
    pub fn from_boxes(boxes: impl Iterator<Item = (DVec3, DVec3)>) -> ExteriorHull {
        let (lo, hi) = boxes.fold((DVec3::splat(f64::MAX), DVec3::splat(f64::MIN)), |(lo, hi), (c, s)| (lo.min(c - s * 0.5), hi.max(c + s * 0.5)));
        if !(lo.is_finite() && hi.is_finite()) || lo.cmpgt(hi).any() {
            return ExteriorHull { pivot: DVec3::ZERO, radius: EXTERIOR_FALLBACK_RADIUS };
        }
        ExteriorHull { pivot: (lo + hi) * 0.5, radius: ((hi - lo) * 0.5).max_element() }
    }
}

/// Hull radius for a ship without `ExteriorHull` (m).
const EXTERIOR_FALLBACK_RADIUS: f64 = 12.0;

/// #378: the exterior view key, and its free-look. Only a seated pilot switches; standing up returns
/// to first person. While the right mouse button is held in the exterior view, the mouse turns the
/// camera around the hull and is taken from the flight input, so free-look never steers the ship
/// (the stick keeps its deflection; throttle and modes are not touched).
pub fn exterior_input(mut actions: ResMut<Actions>, controls: Res<crate::controls::Controls>, mut view: ResMut<ViewState>, players: Query<&Player>) {
    let seated = players.single().is_ok_and(|p| p.seated);
    if actions.take_tap(Tap::ExteriorView) {
        view.exterior.toggle(seated);
    }
    view.exterior.update(seated);
    if view.exterior.on && controls.secondary_held && !controls.released {
        let m = std::mem::take(&mut actions.look);
        view.exterior.look(bevy::math::DVec2::new(m.x as f64, m.y as f64));
    }
}

#[allow(clippy::too_many_arguments)]
pub fn update_camera(
    time: Res<Time>,
    fixed: Res<Time<Fixed>>,
    planet: Res<PlanetRes>,
    mut origin: ResMut<RenderOrigin>,
    mut view: ResMut<ViewState>,
    players: Query<(&Player, &PlayerInterp)>,
    ships: Query<(&BodyInterp, Option<&crate::starter_ship::helm::HelmView>, Option<&ExteriorHull>), With<Ship>>,
    cabins: Query<(&avian3d::prelude::Position, &avian3d::prelude::Rotation, Option<&BodyInterp>), Or<(With<Ship>, With<crate::ship::RemoteShip>)>>,
    mut cam: Query<(&mut WorldPose, &mut DistanceFog, &mut Projection), With<MainCamera>>,
    mut clear: ResMut<ClearColor>,
    mut ambient: ResMut<GlobalAmbientLight>,
    fx: Res<crate::ship::CameraEffects>,
    tuning: Res<crate::tuning::Tuning>,
    settings: Res<crate::settings::Settings>,
    sun: Res<crate::daynight::Sun>,
    (mut jolt, hands): (ResMut<crate::cargo_motion::CatchJolt>, Res<crate::starter_ship::hands::Hands>),
) {
    let f = fixed.overstep_fraction_f64();
    let Ok((pl, pi)) = players.single() else { return };
    let Ok((si, helm_view, hull)) = ships.single() else { return };
    // #369: a ship with a first-person helm (starter-ship trial) seats the camera at the pilot's eye.
    let helm_view = helm_view.filter(|_| pl.seated);
    let Ok((mut pose, mut fog, mut proj)) = cam.single_mut() else { return };
    let mut shaken = false;
    if let Some((p, r)) = view.look {
        (pose.pos, pose.rot) = (p, r);
    } else if view.orbit {
        let d = DVec3::new(view.orbit_pitch.cos() * view.orbit_yaw.sin(), view.orbit_pitch.sin(), view.orbit_pitch.cos() * view.orbit_yaw.cos());
        pose.pos = planet.centre + d * (planet.radius * 3.0).max(15_000.0);
        let up = if d.y.abs() < 0.99 { DVec3::Y } else { DVec3::X };
        pose.rot = walker_core::look_rot(-d, up);
    } else if view.exterior.on && pl.seated {
        // #378: the exterior view orbits the hull; the ground pulls it in rather than letting it clip.
        let (sp, sr) = si.at(f);
        let hull = hull.copied().unwrap_or(ExteriorHull { pivot: DVec3::ZERO, radius: EXTERIOR_FALLBACK_RADIUS });
        let pivot = sp + sr * hull.pivot;
        let dist = flight_core::exterior::distance(hull.radius);
        (pose.pos, pose.rot) = flight_core::exterior::pose(pivot, sr, planet.up(pivot), &view.exterior, dist, |p| planet.above_ground(p) > flight_core::exterior::GROUND_CLEAR);
    } else if pl.seated && helm_view.is_none() {
        let (sp, sr) = si.at(f);
        let fx = &fx.0;
        let ct = &tuning.camera;
        pose.pos = sp + sr * (DVec3::from_array(ct.chase_offset) + fx.lag - DVec3::Y * fx.bump(ct));
        pose.rot = sr * DQuat::from_rotation_y(fx.look.y) * DQuat::from_rotation_x(ct.chase_pitch_deg.to_radians() + fx.look.x);
        shaken = true;
    } else {
        let frame = pl.ship.and_then(|e| cabins.get(e).ok()).map_or(walker_core::Frame::IDENTITY, |(p, r, interp)| {
            let (origin, rot) = interp.map_or((p.0, r.0.wide()), |i| i.at(f));
            walker_core::Frame { origin, rot }
        });
        let (pos, rot) = match helm_view {
            Some(hv) => {
                let (sp, sr) = si.at(f);
                let (eye, look) = hv.local_pose(fx.0.look, hands.head);
                (sp + sr * eye, sr * look)
            }
            None => first_person_pose(pl, pi, f, frame),
        };
        shaken = pl.ship.is_some();
        // Entering or leaving a cabin or the weightless body frame turns "up": the walker keeps
        // its look direction, the horizon turns over HORIZON_BLEND_SECS from where it was.
        // Sitting down at or standing up from a first-person helm blends the same way.
        let key = (pl.ship, pl.body.is_some(), helm_view.is_some());
        let (sp, sr) = si.at(f);
        if key != view.cabin && key.0 == view.cabin.0 && key.1 == view.cabin.1 && pl.ship.is_some() {
            // At the helm: the blend lives in ship space, so the ship's motion does not leave it behind.
            let (lp, lr) = view.last_local;
            let (pl_, rl) = (sr.inverse() * (pos - sp), sr.inverse() * rot);
            view.helm_blend = Some((lr * rl.inverse(), lp - pl_, 0.0));
            view.horizon = None;
        } else if key != view.cabin && view.last_pos != DVec3::ZERO {
            // (Zero: the first frame, for a player who starts aboard. There is nothing to blend from,
            // and zero is the planet's centre, where the ground has no height.)
            // Keep the frame/up transition smooth, but include fresh mouse movement immediately.
            view.horizon = Some((view.mouse_rotation * view.last_rot * rot.inverse(), view.last_pos - pos, 0.0));
            view.helm_blend = None;
        }
        let (pos, rot) = match view.helm_blend {
            Some((offset, eye, age)) if age < HORIZON_BLEND_SECS => {
                view.helm_blend = Some((offset, eye, age + time.delta_secs_f64()));
                let (lp, lr) = (sr.inverse() * (pos - sp), sr.inverse() * rot);
                (sp + sr * (lp + eye * horizon_weight(age)), sr * horizon_offset(offset, age) * lr)
            }
            _ => {
                view.helm_blend = None;
                (pos, rot)
            }
        };
        (pose.pos, pose.rot) = match view.horizon {
            Some((offset, eye, age)) if age < HORIZON_BLEND_SECS => {
                view.horizon = Some((offset, eye, age + time.delta_secs_f64()));
                (pos + eye * horizon_weight(age), horizon_offset(offset, age) * rot)
            }
            _ => {
                view.horizon = None;
                (pos, rot)
            }
        };
    }
    if let Projection::Perspective(p) = proj.as_mut() {
        let fov = if view.orbit || view.look.is_some() {
            tuning.camera.fov_curve.eval(0.0)
        } else if pl.seated {
            fx.0.fov_deg
        } else {
            settings.fov_deg
        };
        p.fov = (fov as f32).to_radians();
    }
    view.cabin = (pl.ship, pl.body.is_some(), helm_view.is_some());
    view.last_rot = pose.rot;
    view.last_pos = pose.pos;
    let (sp, sr) = si.at(f);
    view.last_local = (sr.inverse() * (pose.pos - sp), sr.inverse() * pose.rot);
    if shaken {
        let (shake, rot) = (&fx.0, pose.rot);
        let offset = rot * shake.shake_offset;
        pose.pos += offset;
        pose.rot = rot * DQuat::from_rotation_y(shake.shake_angle.y) * DQuat::from_rotation_x(shake.shake_angle.x);
    }
    // The catch of a sliding case (#398) pushes the view, not where the player looks.
    jolt.0.step(time.delta_secs_f64());
    if fx.0.enabled && !view.orbit && view.look.is_none() && !pl.seated {
        pose.pos += sr * jolt.0.offset() * settings.camera_shake;
    }
    origin.view = pose.pos;
    // The sky is the planet's atmosphere (sky.rs); the clear colour is space or the night sky's
    let density = planet.density_at(pose.pos) as f32;
    let s = &planet.pgen.recipe.sky;
    let (amb_color, amb, fog_color, fog_density, sky) = crate::daynight::camera_light(&sun, s.haze_color, crate::sky::haze_density(&planet), density);
    clear.0 = sky;
    fog.color = fog_color;
    fog.falloff = FogFalloff::Exponential { density: fog_density };
    ambient.color = amb_color;
    ambient.brightness = amb;
}

pub fn camera_fx_text(on: bool) -> &'static str {
    if on { "camera fx on (F9)" } else { "camera fx off (F9)" }
}

fn lag_text(ship: &Ship) -> String {
    let state = if ship.lag.is_on() { "on" } else { "off" };
    let key = if ship.lag.landed { " (G)" } else { "" };
    format!("gravity {state} {:.0} %{key}", ship.lag.level * 100.0)
}


#[allow(clippy::too_many_arguments)]
pub fn update_hud(
    time: Res<Time<Real>>,
    planet: Res<PlanetRes>,
    ring: Res<Ring>,
    terrain: Res<Terrain>,
    stats: Res<WalkStats>,
    players: Query<&Player>,
    ships: Query<(&Ship, &avian3d::prelude::Position, &avian3d::prelude::LinearVelocity, &avian3d::prelude::Rotation)>,
    mut hud: Query<&mut Text, With<Hud>>,
    net: Option<Res<crate::net_live::Net>>,
    wd: Res<crate::warp::WarpDrive>,
    sys: Res<crate::warp::SystemRes>,
    fx: Res<crate::ship::CameraEffects>,
    spikes: Res<crate::frame_cost::FrameSpikes>,
) {
    let (Ok(pl), Ok((ship, sp, sv, sr)), Ok(mut text)) = (players.single(), ships.single(), hud.single_mut()) else { return };
    // Ground and altitude only near the planet (millions of metres during a warp say nothing).
    let near = |p: DVec3| (p - planet.centre).length() < crate::sky::impostor_from(planet.radius, planet.field.atmosphere_height);
    let mode = if pl.seated {
        let height = if near(sp.0) { format!("  ground {:.0} m  alt {:.0} m", planet.above_ground(sp.0), (sp.0 - planet.centre).length() - planet.radius) } else { String::new() };
        let s = &ship.sc.status;
        let flags = format!("{}{}{}", if s.saturated { "  sat" } else { "" }, if s.rate_capped { "  g-cap" } else { "" }, if s.braking { "  BRAKE (X)" } else { "" });
        format!("SHIP {}  {}  {} m/s  cap {:.0}  {:.1} g{flags}{height}", ship.model.name, lag_text(ship), speed_text(sv.0.wide().length()), s.cap, s.felt_g)
    } else {
        // Velocity relative to the planet centre, and its part along "up" (negative = towards the
        // planet): the cabin carries the ship's velocity (own ship), outside it is the walker's own.
        let (v, pos) = if pl.ship.is_some() { (sv.0.wide() + sr.0.wide() * pl.w.vel, sp.0) } else { (pl.w.vel, pl.w.pos) };
        let speed = if near(pos) {
            let radial = v.dot(planet.up(pos));
            format!("speed {} m/s, vertical {:+.2} m/s, altitude {:.0} m", speed_text(v.length()), radial, (pos - planet.centre).length() - planet.radius)
        } else {
            format!("speed {} m/s", speed_text(v.length()))
        };
        if pl.ship.is_some() {
            format!("in cabin  {}  {speed}", lag_text(ship))
        } else if pl.noclip {
            format!("NOCLIP (F10 9)  {speed}")
        } else if pl.fly {
            format!("FLY (V)  {speed}")
        } else if pl.body.is_some() {
            format!("SUIT  WASD Space/Ctrl thrust  Shift boost  Q/E roll  X brake  {speed}")
        } else {
            format!("walk  grounded {}  {speed}", pl.w.grounded)
        }
    };
    let camera = camera_fx_text(fx.0.enabled);
    **text = format!(
        "{mode}\n{:.1} ms | chunks {} pending {} | patches {} pending {} | rescues {} | {camera} | morph {} (F4)",
        time.delta_secs_f64() * 1000.0,
        terrain.visible,
        terrain.pending,
        ring.patches.len(),
        ring.pending(),
        stats.rescues,
        if terrain.morph_on { "on" } else { "off" },
    );
    text.0.push('\n');
    text.0.push_str(&spikes.hud_line());
    text.0.push('\n');
    text.0.push_str(&warp_line(&wd, &sys.0, sp.0));
    if let Some(n) = net {
        text.0.push('\n');
        text.0.push_str(&n.hud_line());
    }
}

/// distance come from one rule: the running jump's target, else `System::effective_target`.
fn abort_text(a: warp_core::Abort) -> String {
    use warp_core::Abort::*;
    match a {
        NoTarget => "no target".into(),
        TooLow => "too low, climb above 1.5 atmosphere heights".into(),
        Obstructed(b) => format!("path blocked ({b:?})"),
        NotReady => "drive not ready".into(),
        Cancelled => "cancelled".into(),
        CalibrationLost => "aim lost while calibrating, keep the nose on the ring".into(),
    }
}

fn warp_line(wd: &crate::warp::WarpDrive, sys: &warp_core::System, ship: DVec3) -> String {
    use warp_core::Phase;
    let d = &wd.drive;
    let id = d.target.unwrap_or_else(|| sys.effective_target(wd.selected, ship));
    let target = sys.planet(id).name.as_str();
    let dist = km_text(sys.planet(id).centre().distance(ship));
    match d.phase {
        Phase::Idle => {
            let refused = wd.last_abort.map(|a| format!("  (last try: {})", abort_text(a))).unwrap_or_default();
            // With two planets there is only one destination: the one you are not at.
            let select = if sys.planets.len() > 2 { "  N: next target" } else { "" };
            format!("QUANTUM  ready  J: warp to {target} ({dist}){select}{refused}")
        }
        Phase::Spooling => format!("QUANTUM  spooling {:.1}/{:.0} s  -> {target} ({dist})  aim {:.1} deg  (J cancels)", d.timer, d.cfg.spool_time, d.angle),
        Phase::Calibrating => format!(
            "QUANTUM  calibrating {:.0} %  nose on the ring: {:.1} deg off (keep under {:.0}, lost at {:.0}){}  -> {target}  (J cancels)",
            d.gauge * 100.0,
            d.angle,
            d.cfg.calibration_angle,
            d.cfg.warning_angle,
            if d.warning { "  HOLD THE COURSE" } else { "" }
        ),
        Phase::PreRamp => format!("QUANTUM  engaging  -> {target} ({dist})"),
        Phase::RampUp | Phase::Cruise | Phase::RampDown => format!(
            "QUANTUM  {:?} stage {}  {:.0} km/s  tunnel {:.0} %  {dist} to {target}  (hold J: emergency exit{})",
            d.phase,
            d.stage(),
            d.speed() / 1000.0,
            d.tunnel() * 100.0,
            if d.exit_hold > 0.0 { format!(" {:.0} %", 100.0 * d.exit_hold / d.cfg.emergency_hold_time) } else { String::new() }
        ),
        Phase::EmergencyDrop => format!("QUANTUM  EMERGENCY EXIT  {:.0} km/s  {dist} to {target}", d.speed() / 1000.0),
        Phase::PostRampDown if d.drop_point().is_some() => "QUANTUM  dropped out".to_string(),
        Phase::PostRampDown => "QUANTUM  arrived".to_string(),
        Phase::Cooldown => format!("QUANTUM  cooldown {:.1} s", (d.cfg.cooldown - d.timer).max(0.0)),
    }
}
