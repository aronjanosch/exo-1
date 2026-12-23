//! The local surface map (M, #383): the ground around the player, north up, with the player's
//! position and heading, the destination with its range, its landing options close in, the
//! places worth knowing, north and a scale. Geometry and bookkeeping live in
//! `display_core::map`; this is the glue: input, the terrain picture on a worker thread, drawing.
//!
//! Lane #384 (or any job) shows a destination by setting [`MapRoute`]; without one the tracked
//! job's next stop is the destination. While the map is open it owns the mouse wheel
//! ([`owns_wheel`]).
use crate::precision::Wide;
use std::sync::atomic::{AtomicU32, AtomicU64, Ordering};
use std::sync::{mpsc, Arc, Mutex};
use std::time::Instant;

use bevy::math::{DVec2, DVec3};
use bevy::prelude::*;
use display_core::map::{self as mcore, Landing, MapFrame, Mark, MarkKind, Pictures, Window};
use gameplay_core::ClientId;
use jobs_core::map::{Pin, PinKind, PlacePos, PlayerPos};

use crate::controls::{Actions, Tap};
use crate::env::{to_v3, PlanetRes};
use crate::gameplay::{Gameplay, HOST};

/// Pixels across of the terrain picture's fine pass; a coarse pass of `COARSE_PX` comes first.
pub const MAP_PX: usize = 256;
pub const COARSE_PX: usize = 64;
/// Places shown in the starter trial without a destination (the port beside the plot), besides
/// the home plot. The older jobs' places (the flight school among them) stay off this map.
/// TODO(initiator): which landmarks the trial shows.
pub const TRIAL_LANDMARKS: [&str; 1] = ["drip_rock"];
/// The trial's home plot (the ship's parking spot).
pub const HOME_PLACE: &str = "start_plot";

/// Where the route leads, for the map (#384 sets it; `None` hides it). Positions are world space
/// (`f64`, the physics frame), never render space.
#[derive(Resource, Default, Clone, Debug, PartialEq)]
pub struct MapRoute {
    pub destination: Option<RouteTarget>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct RouteTarget {
    pub name: String,
    pub at: DVec3,
    /// Ways to land there, drawn apart when the map is zoomed in (`display_core::map::LANDING_DETAIL_M`).
    pub landings: Vec<LandingOption>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct LandingOption {
    pub kind: Landing,
    pub label: String,
    pub at: DVec3,
}

/// Whether the open map owns the mouse wheel: then it zooms the map and nothing else (flight's
/// limiter, the exterior camera) may react to it.
pub fn owns_wheel(map: &MapView) -> bool {
    map.open
}

/// How the view is chosen: the whole route (player and destination), or around the player
/// (it follows when the player nears the edge).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Fit {
    Route,
    Follow,
}

/// Timings of the terrain pictures, for the report and the log.
#[derive(Clone, Debug, Default)]
pub struct MapStats {
    pub requests: u32,
    pub shown: u32,
    /// Pictures that arrived for a request that was no longer wanted.
    pub stale: u32,
    /// Worker passes that stopped early because their request went stale.
    pub cancelled: Arc<AtomicU32>,
    /// Workers running now.
    pub busy: Arc<AtomicU32>,
    pub last_request: Option<Instant>,
    /// Request to the first (coarse) and the full picture, wall ms, of the latest request.
    pub first_ms: Option<f64>,
    pub full_ms: Option<f64>,
}

struct Made {
    generation: u64,
    px: usize,
    window: Window,
    rgb: Vec<u8>,
    ms: f64,
}

#[derive(Resource)]
pub struct MapView {
    pub open: bool,
    /// The projection, chosen when the map opens (at the player; the pole itself on a pole).
    pub frame: Option<MapFrame>,
    pub planet: Option<warp_core::PlanetId>,
    /// What the map shows now.
    pub view: Window,
    pub fit: Fit,
    /// The part of the plane the shown picture covers; it may differ from `view` until the new
    /// picture lands (the old one stays in place, the marks are already right).
    pub picture: Option<Window>,
    pub picture_px: usize,
    /// Counts the pictures shown; the window redraws when it changes.
    pub generation: u32,
    pub made_ms: f64,
    /// The picture (RGB8, `picture_px` across).
    pub rgb: Vec<u8>,
    /// The marks of this step in plane metres, and the player's heading on the map (radians
    /// clockwise from up).
    pub marks: Vec<Mark>,
    pub own_bearing: Option<f64>,
    /// "Ridge Relay  4.3 km  112°", or empty.
    pub readout: String,
    pub stats: MapStats,
    wheel: f32,
    pics: Pictures,
    wanted: Arc<AtomicU64>,
    tx: mpsc::Sender<Made>,
    rx: Mutex<mpsc::Receiver<Made>>,
}

impl Default for MapView {
    fn default() -> Self {
        let (tx, rx) = mpsc::channel();
        MapView {
            open: false,
            frame: None,
            planet: None,
            view: Window { centre: DVec2::ZERO, half_m: mcore::AREA_M },
            fit: Fit::Follow,
            picture: None,
            picture_px: 0,
            generation: 0,
            made_ms: 0.0,
            rgb: Vec::new(),
            marks: Vec::new(),
            own_bearing: None,
            readout: String::new(),
            stats: MapStats::default(),
            wheel: 0.0,
            pics: Pictures::default(),
            wanted: Arc::new(AtomicU64::new(0)),
            tx,
            rx: Mutex::new(rx),
        }
    }
}

impl MapView {
    /// The generation of the picture wanted now (0: none).
    pub fn wanted_generation(&self) -> u64 {
        self.pics.wanted()
    }

    /// Asks for a picture of the current view; any earlier request goes stale and its worker
    /// stops at its next row.
    fn request(&mut self, planet: &PlanetRes) {
        let Some(frame) = self.frame else { return };
        let generation = self.pics.request();
        self.wanted.store(generation, Ordering::Relaxed);
        self.stats.requests += 1;
        self.stats.last_request = Some(Instant::now());
        self.stats.first_ms = None;
        self.stats.full_ms = None;
        let (window, pgen, wanted, tx) = (self.view, planet.pgen.clone(), self.wanted.clone(), self.tx.clone());
        let (busy, cancelled) = (self.stats.busy.clone(), self.stats.cancelled.clone());
        busy.fetch_add(1, Ordering::Relaxed);
        std::thread::spawn(move || {
            'passes: for px in [COARSE_PX, MAP_PX] {
                let t0 = Instant::now();
                let mut rgb = Vec::with_capacity(px * px * 3);
                for y in 0..px {
                    if wanted.load(Ordering::Relaxed) != generation {
                        cancelled.fetch_add(1, Ordering::Relaxed);
                        break 'passes;
                    }
                    for x in 0..px {
                        rgb.extend(pgen.map_colour(to_v3(frame.dir(window.pixel(px, x, y)))));
                    }
                }
                if tx.send(Made { generation, px, window, rgb, ms: t0.elapsed().as_secs_f64() * 1e3 }).is_err() {
                    break;
                }
            }
            busy.fetch_sub(1, Ordering::Relaxed);
        });
    }

    fn close(&mut self) {
        self.open = false;
        self.marks.clear();
        self.readout.clear();
        self.own_bearing = None;
        self.pics.cancel();
        self.wanted.store(0, Ordering::Relaxed);
    }

    /// Takes finished pictures: the wanted one lands, stale ones are dropped.
    fn receive(&mut self) {
        let made: Vec<Made> = self.rx.lock().map(|rx| rx.try_iter().collect()).unwrap_or_default();
        for m in made {
            if !self.pics.accept(m.generation, m.px) {
                self.stats.stale += 1;
                continue;
            }
            let since = self.stats.last_request.map(|t| t.elapsed().as_secs_f64() * 1e3);
            if m.px == MAP_PX {
                self.stats.full_ms = since;
                println!("map: {px}x{px} px of {:.0} m made in {:.0} ms ({:.0} ms after the request)", 2.0 * m.window.half_m, m.ms, since.unwrap_or(f64::NAN), px = m.px);
            } else {
                self.stats.first_ms = since;
            }
            self.rgb = m.rgb;
            self.picture = Some(m.window);
            self.picture_px = m.px;
            self.made_ms = m.ms;
            self.generation += 1;
            self.stats.shown += 1;
        }
    }
}

pub fn plugin(app: &mut App) {
    app.init_resource::<MapView>().init_resource::<MapRoute>();
    app.add_systems(FixedUpdate, map_step.after(crate::gameplay::gameplay_step).in_set(crate::phases::Fx::Cargo));
}

/// The player's world position and the way they look (the bow when seated).
fn player_pose(players: &Query<&crate::walker::Player>, ships: &Query<(&avian3d::prelude::Position, &avian3d::prelude::Rotation), With<crate::ship::Ship>>) -> Option<(DVec3, DVec3)> {
    let pl = players.single().ok()?;
    let (p, r) = ships.iter().next()?;
    let f = crate::walker::ship_frame(p, r);
    let look = if pl.seated { r.0.wide() * DVec3::NEG_Z } else { pl.world_look(f) };
    Some((pl.world_pos(f), look))
}

/// Where the route leads: what #384 set, else the tracked job's next stop.
fn destination(route: &MapRoute, pins: &[Pin], gp: &Gameplay, planet: &PlanetRes) -> Option<RouteTarget> {
    if let Some(d) = &route.destination {
        return Some(d.clone());
    }
    pins.iter().find(|p| matches!(p.kind, PinKind::Target(_))).map(|p| RouteTarget { name: gp.text(&p.label), at: planet.centre + DVec3::from_array(p.dir) * planet.radius, landings: Vec::new() })
}

/// Distance along the ground (m).
fn arc_m(planet: &PlanetRes, a: DVec3, b: DVec3) -> f64 {
    let (ua, ub) = ((a - planet.centre).normalize_or_zero(), (b - planet.centre).normalize_or_zero());
    planet.radius * ua.dot(ub).clamp(-1.0, 1.0).acos()
}

/// A distance as the map writes it: "4.3 km", "350 m".
pub fn range_text(m: f64) -> String {
    if m >= 1000.0 { format!("{:.1} km", m / 1000.0) } else { format!("{:.0} m", (m / 10.0).round() * 10.0) }
}

fn scale_text(m: f64) -> String {
    if m >= 1000.0 { format!("{} km", m / 1000.0) } else { format!("{m:.0} m") }
}

#[allow(clippy::too_many_arguments)]
fn map_step(
    mut actions: ResMut<Actions>,
    mut map: ResMut<MapView>,
    mut gp: ResMut<Gameplay>,
    route: Res<MapRoute>,
    planet: Res<PlanetRes>,
    players: Query<&crate::walker::Player>,
    ships: Query<(&avian3d::prelude::Position, &avian3d::prelude::Rotation), With<crate::ship::Ship>>,
) {
    if actions.take_tap(Tap::TrackJob) {
        gp.track_next();
    }
    map.receive();
    if actions.take_tap(Tap::Map) {
        if map.open {
            map.close();
        } else {
            map.open = true;
            map.frame = None;
        }
    }
    if !map.open {
        // Zoom keys mean nothing with the map shut; the wheel stays for whoever else uses it.
        actions.take_tap(Tap::MapZoomIn);
        actions.take_tap(Tap::MapZoomOut);
        actions.take_tap(Tap::MapFit);
        return;
    }
    let wheel = std::mem::take(&mut actions.wheel);
    let Some((own, look)) = player_pose(&players, &ships) else { return };
    let pins = current_pins(&gp, &planet, Some(own));
    let dest = destination(&route, &pins, &gp, &planet);

    let mut changed = false;
    if map.frame.is_none() || map.planet != Some(planet.id) {
        map.frame = Some(MapFrame::at(own - planet.centre, planet.radius));
        map.planet = Some(planet.id);
        map.picture = None;
        map.picture_px = 0;
        map.rgb.clear();
        map.fit = if dest.is_some() { Fit::Route } else { Fit::Follow };
        map.view = Window { centre: DVec2::ZERO, half_m: mcore::AREA_M };
        map.wheel = 0.0;
        changed = true;
    }
    let frame = map.frame.expect("set above");
    let own_m = frame.offset(own - planet.centre);
    let dest_m = dest.as_ref().map(|d| frame.offset(d.at - planet.centre));

    // Input: wheel notches and keys step the zoom (around the player); fit swaps route and nearby.
    map.wheel += wheel;
    let mut zoom = 0i32;
    while map.wheel >= 1.0 {
        map.wheel -= 1.0;
        zoom -= 1;
    }
    while map.wheel <= -1.0 {
        map.wheel += 1.0;
        zoom += 1;
    }
    zoom += actions.take_tap(Tap::MapZoomOut) as i32 - actions.take_tap(Tap::MapZoomIn) as i32;
    if zoom != 0 {
        let half = (0..zoom.abs()).fold(map.view.half_m, |h, _| mcore::zoom_step(h, zoom.signum()));
        if half != map.view.half_m || map.fit == Fit::Route {
            map.fit = Fit::Follow;
            map.view = Window { centre: own_m, half_m: half };
            changed = true;
        }
    }
    if actions.take_tap(Tap::MapFit) {
        changed = true;
        match dest_m {
            Some(d) if map.fit == Fit::Follow => {
                map.fit = Fit::Route;
                map.view = mcore::fit(own_m, d);
            }
            _ => {
                map.fit = Fit::Follow;
                map.view = Window { centre: own_m, half_m: mcore::ZOOM_STEPS_M[0] };
            }
        }
    }
    // Keep the player (and on a route the destination) inside: refit, or follow near the edge.
    match (map.fit, dest_m) {
        (Fit::Route, Some(d)) => {
            let margin = map.view.half_m * 0.1;
            if changed || !map.view.contains(own_m, margin) || !map.view.contains(d, margin) {
                let w = mcore::fit(own_m, d);
                changed |= w != map.view;
                map.view = w;
            }
        }
        (Fit::Route, None) => {
            map.fit = Fit::Follow;
            map.view = Window { centre: own_m, half_m: mcore::AREA_M };
            changed = true;
        }
        (Fit::Follow, _) => {
            if changed {
                map.view.centre = own_m;
            } else if !map.view.contains(own_m, map.view.half_m * 0.4) {
                map.view.centre = own_m;
                changed = true;
            }
        }
    }
    if changed {
        map.request(&planet);
    }

    // The marks of this step.
    let mut marks = vec![Mark { kind: MarkKind::Own, label: String::new(), at: own_m }];
    map.readout.clear();
    if let (Some(d), Some(at)) = (&dest, dest_m) {
        marks.push(Mark { kind: MarkKind::Destination, label: d.name.clone(), at });
        for l in &d.landings {
            marks.push(Mark { kind: MarkKind::Landing(l.kind), label: l.label.clone(), at: frame.offset(l.at - planet.centre) });
        }
        // The bearing as the map draws it (from map north). Off a pole it is the compass's;
        // on the polar plot the compass's north spins within a few steps and the map's does not.
        let v = at - own_m;
        let bearing = if v.length() > 1.0 { display_core::hud::heading_text(v.x.atan2(v.y).to_degrees()) } else { String::new() };
        map.readout = format!("{}  {}  {bearing}", d.name, range_text(arc_m(&planet, own, d.at)));
    }
    if gp.starter_trial
        && let Some(f) = crate::home_run::anchors::PlaceFrame::of(&planet, HOME_PLACE)
    {
        marks.push(Mark { kind: MarkKind::Home, label: "Home plot".into(), at: frame.offset(f.world_point(&planet, DVec3::ZERO) - planet.centre) });
    }
    for p in &pins {
        let kind = match p.kind {
            PinKind::Place => MarkKind::Landmark,
            PinKind::Player { own: false } => MarkKind::Crew,
            _ => continue,
        };
        if kind == MarkKind::Landmark && gp.starter_trial && !TRIAL_LANDMARKS.iter().any(|l| p.label.as_str() == format!("location.{l}.name")) {
            continue;
        }
        let label = if kind == MarkKind::Crew { String::new() } else { gp.text(&p.label) };
        marks.push(Mark { kind, label, at: frame.offset(DVec3::from_array(p.dir)) });
    }
    map.own_bearing = frame.bearing_on_map(own - planet.centre, look);
    map.marks = marks;
}

pub fn current_pins(gp: &Gameplay, planet: &PlanetRes, player: Option<DVec3>) -> Vec<Pin> {
    let id = planet.id.0 as u32;
    let places: Vec<PlacePos> = gp.pads.iter().map(|p| PlacePos { location: p.location.clone(), planet: id, dir: dir_of(planet, p.centre) }).collect();
    let players: Vec<PlayerPos> = player.map(|pos| PlayerPos { who: HOST, planet: id, dir: dir_of(planet, pos) }).into_iter().collect();
    jobs_core::map::pins(&gp.kernel, &gp.progress, &gp.jobs, gp.tracked, &places, &players, own(), id)
}

fn own() -> ClientId {
    HOST
}

fn dir_of(planet: &PlanetRes, world: DVec3) -> [f64; 3] {
    let d = (world - planet.centre).normalize_or_zero();
    [d.x, d.y, d.z]
}

// ---- Drawing (window runs) ----

pub const DRAW_PX: f64 = 600.0;
const OWN_PX: f32 = 24.0;
const POOL: usize = 24;

#[derive(Component)]
struct MapRoot;
#[derive(Component)]
struct MapImage;
#[derive(Component)]
struct MapDot(usize);
#[derive(Component)]
struct MapLabel(usize);
#[derive(Component)]
struct OwnArrow;
#[derive(Component)]
enum MapText {
    Title,
    Readout,
    Hints,
    Scale,
}
#[derive(Component)]
struct ScaleBar;

#[derive(Resource, Default)]
struct Drawn(u32);

pub fn window_plugin(app: &mut App) {
    app.init_resource::<Drawn>();
    app.add_systems(Startup, spawn_map);
    app.add_systems(Update, draw_map.in_set(crate::phases::Frame::Hud));
}

/// A map text in the HUD's font (`font`: None keeps Bevy's own).
fn text(font: Option<&Handle<Font>>, s: &str, size: f32, colour: Color) -> impl Bundle {
    let font = font.map(|f| bevy::text::FontSource::Handle(f.clone())).unwrap_or_default();
    (Text::new(s), TextFont { font, font_size: FontSize::Px(size), ..default() }, TextColor(colour), TextShadow { offset: Vec2::splat(1.0), color: crate::ui_theme::SHADOW }, TextLayout::no_wrap())
}

/// A triangle pointing up, `w` by `h` px, from one-pixel rows (as the compass pointer).
fn triangle(p: &mut ChildSpawnerCommands, left: f32, top: f32, w: f32, h: f32, colour: Color) {
    let rows = h.round().max(1.0) as i32;
    for i in 0..rows {
        let rw = (w * (i as f32 + 1.0) / rows as f32).max(1.0);
        p.spawn((Node { position_type: PositionType::Absolute, left: px(left + (w - rw) * 0.5), top: px(top + i as f32), width: px(rw), height: px(1), ..default() }, BackgroundColor(colour)));
    }
}

fn spawn_map(mut commands: Commands, look: Option<Res<crate::displays::DisplayLook>>, assets: Res<AssetServer>) {
    use crate::ui_theme::*;
    let side = DRAW_PX as f32;
    let fonts = look.map(|l| crate::crew_hud::HudFonts::load(&l.0, &assets));
    let (label, mono) = (fonts.as_ref().map(|f| &f.semibold), fonts.as_ref().map(|f| &f.mono));
    commands
        .spawn((
            MapRoot,
            Node {
                position_type: PositionType::Absolute,
                // Under the compass, above the action bar.
                left: percent(50),
                top: px(100),
                margin: UiRect { left: px(-side / 2.0 - 8.0), ..default() },
                padding: UiRect::all(px(8)),
                flex_direction: FlexDirection::Column,
                row_gap: px(4),
                display: Display::None,
                ..default()
            },
            BackgroundColor(PANEL),
            GlobalZIndex(5),
        ))
        .with_children(|root| {
            root.spawn(Node { width: px(side), justify_content: JustifyContent::SpaceBetween, ..default() }).with_children(|row| {
                row.spawn((MapText::Title, text(label, "MAP", BODY, INK)));
                row.spawn((MapText::Readout, text(mono, "", BODY, GOLD)));
            });
            root.spawn((Node { width: px(side), height: px(side), overflow: Overflow::clip(), ..default() }, BackgroundColor(Color::srgb(0.05, 0.06, 0.08)))).with_children(|pic| {
                pic.spawn((MapImage, ImageNode::default(), Node { position_type: PositionType::Absolute, width: px(side), height: px(side), display: Display::None, ..default() }));
                for i in 0..POOL {
                    pic.spawn((MapDot(i), Node { position_type: PositionType::Absolute, display: Display::None, border: UiRect::all(px(2)), ..default() }, BackgroundColor(INK), BorderColor::all(SHADOW)));
                    pic.spawn((MapLabel(i), text(label, "", SMALL, INK), Node { position_type: PositionType::Absolute, display: Display::None, ..default() }));
                }
                // The player: an arrow turned to the heading.
                // The player: an arrow on a dark disc, turned to the heading.
                pic.spawn((
                    OwnArrow,
                    Node { position_type: PositionType::Absolute, width: px(OWN_PX), height: px(OWN_PX), display: Display::None, border_radius: BorderRadius::MAX, ..default() },
                    BackgroundColor(faded(Color::BLACK, 0.55)),
                    UiTransform::default(),
                ))
                .with_children(|a| {
                    triangle(a, 5.0, 3.0, 14.0, 14.0, INFO);
                    a.spawn((Node { position_type: PositionType::Absolute, left: px(9), top: px(16), width: px(6), height: px(5), ..default() }, BackgroundColor(INFO)));
                });
                // North: the map is north up.
                pic.spawn(Node { position_type: PositionType::Absolute, left: px(side / 2.0 - 8.0), top: px(4), width: px(16), height: px(30), ..default() }).with_children(|n| {
                    triangle(n, 2.0, 0.0, 12.0, 10.0, INK);
                    n.spawn((text(label, "N", SMALL, INK), Node { position_type: PositionType::Absolute, left: px(3), top: px(10), ..default() }));
                });
                pic.spawn(Node { position_type: PositionType::Absolute, left: px(10), bottom: px(10), flex_direction: FlexDirection::Column, row_gap: px(2), ..default() }).with_children(|s| {
                    s.spawn((MapText::Scale, text(mono, "", SMALL, INK)));
                    s.spawn((ScaleBar, Node { width: px(100), height: px(5), border: UiRect::all(px(1)), ..default() }, BackgroundColor(INK), BorderColor::all(SHADOW)));
                });
            });
            root.spawn((MapText::Hints, text(label, "", SMALL, DIM)));
        });
}

/// Colour, size (px), and whether it is a ring (dark centre) rather than a filled dot.
fn mark_look(kind: MarkKind) -> (Color, f32, bool) {
    use crate::ui_theme::*;
    match kind {
        MarkKind::Own => (INFO, 12.0, false),
        MarkKind::Destination => (GOLD, 20.0, true),
        MarkKind::Landing(Landing::Pad) => (INFO, 16.0, true),
        MarkKind::Landing(Landing::Receiver) => (GOOD, 10.0, false),
        MarkKind::Landing(Landing::RampApproach) => (GOLD, 8.0, false),
        MarkKind::Home => (INK, 12.0, true),
        MarkKind::Crew => (GOOD, 10.0, false),
        MarkKind::Landmark => (DIM, 8.0, false),
    }
}

#[allow(clippy::too_many_arguments, clippy::type_complexity)]
fn draw_map(
    map: Res<MapView>,
    bindings: Res<crate::controls::Bindings>,
    mut drawn: ResMut<Drawn>,
    mut images: ResMut<Assets<Image>>,
    mut root: Query<&mut Node, (With<MapRoot>, Without<MapDot>, Without<MapLabel>, Without<MapImage>, Without<OwnArrow>, Without<ScaleBar>)>,
    mut picture: Query<(&mut ImageNode, &mut Node), (With<MapImage>, Without<MapRoot>, Without<MapDot>, Without<MapLabel>, Without<OwnArrow>, Without<ScaleBar>)>,
    mut dots: Query<(&MapDot, &mut Node, &mut BackgroundColor, &mut BorderColor), (Without<MapRoot>, Without<MapLabel>, Without<MapImage>, Without<OwnArrow>, Without<ScaleBar>)>,
    mut labels: Query<(&MapLabel, &mut Node, &mut Text, &mut TextColor), (Without<MapRoot>, Without<MapDot>, Without<MapImage>, Without<OwnArrow>, Without<ScaleBar>)>,
    mut arrow: Query<(&mut Node, &mut UiTransform), (With<OwnArrow>, Without<MapRoot>, Without<MapDot>, Without<MapLabel>, Without<MapImage>, Without<ScaleBar>)>,
    mut bar: Query<&mut Node, (With<ScaleBar>, Without<MapRoot>, Without<MapDot>, Without<MapLabel>, Without<MapImage>, Without<OwnArrow>)>,
    mut texts: Query<(&MapText, &mut Text), Without<MapLabel>>,
) {
    use crate::crew_hud::edit;
    use bevy::asset::RenderAssetUsages;
    use bevy::render::render_resource::{Extent3d, TextureDimension, TextureFormat};
    let Ok(mut r) = root.single_mut() else { return };
    let want = if map.open { Display::Flex } else { Display::None };
    if r.display != want {
        r.display = want;
    }
    if !map.open {
        return;
    }
    let size = DRAW_PX;
    // The picture sits where its window lies in the current view, so an older picture stays
    // under the right ground while the new one is made.
    if let Ok((mut img, mut node)) = picture.single_mut() {
        if drawn.0 != map.generation && map.picture_px > 0 && map.rgb.len() == map.picture_px * map.picture_px * 3 {
            drawn.0 = map.generation;
            let n = map.picture_px as u32;
            let rgba: Vec<u8> = map.rgb.chunks(3).flat_map(|p| [p[0], p[1], p[2], 255]).collect();
            img.image = images.add(Image::new(Extent3d { width: n, height: n, depth_or_array_layers: 1 }, TextureDimension::D2, rgba, TextureFormat::Rgba8UnormSrgb, RenderAssetUsages::default()));
        }
        match map.picture.filter(|_| map.picture_px > 0) {
            Some(p) => {
                let tl = map.view.to_px(p.centre + DVec2::new(-p.half_m, p.half_m), size);
                let side = (p.half_m / map.view.half_m * size) as f32;
                edit(&mut node, |n| {
                    n.display = Display::Flex;
                    n.left = px(tl.x as f32);
                    n.top = px(tl.y as f32);
                    n.width = px(side);
                    n.height = px(side);
                });
            }
            None => edit(&mut node, |n| n.display = Display::None),
        }
    }
    let placed = mcore::layout(&map.marks, map.view, size);
    let mut slots: Vec<Option<&mcore::Placed>> = vec![None; POOL];
    let mut own_at = None;
    // Drawn bottom up: the pool's later entities lie on top, so the highest priority goes last.
    let others: Vec<&mcore::Placed> = placed.iter().filter(|p| map.marks[p.mark].kind != MarkKind::Own).take(POOL).collect();
    for (k, p) in others.iter().rev().enumerate() {
        slots[k] = Some(p);
    }
    if let Some(p) = placed.iter().find(|p| map.marks[p.mark].kind == MarkKind::Own) {
        own_at = Some(p.px);
    }
    for (d, mut n, mut bg, mut border) in &mut dots {
        match slots[d.0] {
            Some(p) => {
                let kind = map.marks[p.mark].kind;
                let (colour, s, ring) = mark_look(kind);
                let square = matches!(kind, MarkKind::Landing(Landing::Receiver | Landing::RampApproach) | MarkKind::Home);
                edit(&mut n, |n| {
                    n.display = Display::Flex;
                    n.left = px(p.px.x as f32 - s / 2.0);
                    n.top = px(p.px.y as f32 - s / 2.0);
                    n.width = px(s);
                    n.height = px(s);
                    n.border = UiRect::all(px(if ring { 3.0 } else { 1.0 }));
                    n.border_radius = if square { BorderRadius::ZERO } else { BorderRadius::MAX };
                });
                let (fill, edge) = if ring { (crate::ui_theme::faded(Color::BLACK, 0.35), colour) } else { (colour, crate::ui_theme::SHADOW) };
                crate::crew_hud::set_bg(&mut bg, fill);
                crate::crew_hud::set_border(&mut border, edge);
            }
            None => edit(&mut n, |n| n.display = Display::None),
        }
    }
    for (l, mut n, mut t, mut c) in &mut labels {
        match slots[l.0].filter(|p| p.label) {
            Some(p) => {
                let m = &map.marks[p.mark];
                let (colour, s, _) = mark_look(m.kind);
                let txt = if p.edge && m.kind == MarkKind::Destination { format!("{} >", m.label) } else { m.label.clone() };
                // Right of the picture's middle the label goes left of its mark, so it stays inside.
                let left_side = p.px.x > size * 0.6;
                edit(&mut n, |n| {
                    n.display = Display::Flex;
                    if left_side {
                        n.left = Val::Auto;
                        n.right = px((size - p.px.x) as f32 + s / 2.0 + 4.0);
                    } else {
                        n.right = Val::Auto;
                        n.left = px(p.px.x as f32 + s / 2.0 + 4.0);
                    }
                    n.top = px(p.px.y as f32 - 9.0);
                });
                crate::crew_hud::set_text(&mut t, &txt);
                crate::crew_hud::set_text_colour(&mut c, if m.kind == MarkKind::Landmark { crate::ui_theme::INK } else { colour });
            }
            None => edit(&mut n, |n| n.display = Display::None),
        }
    }
    if let Ok((mut n, mut tf)) = arrow.single_mut() {
        match own_at {
            Some(p) => {
                edit(&mut n, |n| {
                    n.display = Display::Flex;
                    n.left = px(p.x as f32 - OWN_PX / 2.0);
                    n.top = px(p.y as f32 - OWN_PX / 2.0);
                });
                let rot = Rot2::radians(map.own_bearing.unwrap_or(0.0) as f32);
                if tf.rotation != rot {
                    tf.rotation = rot;
                }
            }
            None => edit(&mut n, |n| n.display = Display::None),
        }
    }
    let (metres, bar_px) = mcore::scale_bar(2.0 * map.view.half_m / size, 160.0);
    if let Ok(mut n) = bar.single_mut() {
        edit(&mut n, |n| n.width = px(bar_px as f32));
    }
    let key = |t: Tap| crate::interact::key_label(&bindings, t);
    let pending = map.picture.is_none_or(|p| p != map.view) || map.picture_px < MAP_PX;
    for (which, mut t) in &mut texts {
        let s = match which {
            MapText::Title => format!("MAP - {}{}", if map.fit == Fit::Route { "whole route" } else { "around you" }, if pending { " - drawing the ground..." } else { "" }),
            MapText::Readout => {
                if map.readout.is_empty() {
                    "no destination".into()
                } else {
                    format!("to {}", map.readout)
                }
            }
            MapText::Hints => format!("[{}] close   [{}] whole route / nearby   [{}] [{}] or wheel: zoom   [{}] next job", key(Tap::Map), key(Tap::MapFit), key(Tap::MapZoomIn), key(Tap::MapZoomOut), key(Tap::TrackJob)),
            MapText::Scale => scale_text(metres),
        };
        crate::crew_hud::set_text(&mut t, &s);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn tracking_cycles_through_the_active_jobs() {
        let mut gp = Gameplay::load(&crate::cargo::Crates::default());
        assert_eq!(gp.tracked, None);
        gp.track_next();
        assert_eq!(gp.tracked, None, "nothing is active");
    }
}
