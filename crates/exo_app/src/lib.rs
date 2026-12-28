//! All game values are test values, not designed.
pub mod audio;
pub mod audio_slice;
pub mod avian_crates;
pub mod cargo;
pub mod cargo_motion;
pub mod controls;
pub mod controls_kit;
pub mod crew_hud;
pub mod crew_trial;
pub mod daynight;
pub mod deep_sky;
pub mod dev;
pub mod dev_area;
pub mod effects;
pub mod displays;
pub mod discovery;
pub mod env;
pub mod farmap;
pub mod flight_events;
pub mod frame_cost;
pub mod gameover;
pub mod gameplay;
pub mod hand_lamp;
pub mod grab;
pub mod help;
pub mod home_run;
pub mod hot_reload;
pub mod hud;
pub mod interact;
pub mod interior;
pub mod container_window;
pub mod items;
pub mod living_ship;
pub mod look;
pub mod look_light;
pub mod map;
pub mod named_material;
pub mod menu;
pub mod net;
pub mod net_live;
pub mod health;
pub mod health_view;
pub mod items_net;
pub mod crate_net;
pub mod crate_rails;
pub mod ore_tub;
pub mod notices;
pub mod offscreen;
pub mod render_scale;
pub mod origin;
pub mod perf;
pub mod phases;
pub mod precision;
pub mod record;
pub mod repair;
pub mod rescue;
pub mod public_status;
pub mod repair_hud;
pub mod restraint;
pub mod ring;
pub mod savefile;
pub mod scatter;
pub mod scenario;
pub mod settings;
pub mod sites;
pub mod islands;
pub mod sky;
pub mod surface_show;
pub mod ship;
pub mod terrain;
pub mod terrain_material;
pub mod ship_showcase;
pub mod starter_ship;
mod ridge;
pub mod stream;
pub mod town;
pub mod tuning;
pub mod ui_theme;
pub mod view;
pub mod walker;
pub mod warp;

use avian3d::prelude::*;
use avian3d::physics_transform::PhysicsTransformConfig;
use bevy::app::ScheduleRunnerPlugin;
use bevy::math::DVec3;
use bevy::prelude::*;
use bevy::time::TimeUpdateStrategy;
use std::path::PathBuf;
use std::time::Duration;

#[derive(PhysicsLayer, Default, Clone, Copy, Debug)]
pub enum Layer {
    #[default]
    World,
    Ship,
    Ramp,
    Remote,
    Crate,
}

#[derive(Resource)]
pub struct SpawnOffset(pub f64);

pub const TICK: Duration = Duration::from_nanos(16_666_667);

#[derive(Clone, Debug)]
pub struct Options {
    /// `planet-flight` also flies through the badlands, the needles and a massif.
    pub flight_regions: bool,
    pub scenario: Option<String>,
    pub headless: bool,
    pub hidden: bool,
    /// Draw into an image, without any window (`offscreen`).
    pub offscreen: bool,
    /// Present without vsync (frame time measurements; with vsync a frame takes the display's period).
    pub no_vsync: bool,
    /// Share of the window's pixels per axis the world is drawn with (`render_scale`).
    pub render_scale: f32,
    /// Radius of the first planet in metres (default: `content/system/system.json`).
    pub radius: Option<f64>,
    pub start: Option<String>,
    /// Atmosphere height of the first planet in metres (default: the ceilings rule for the radius
    /// with `--radius`, else the file's).
    pub atmosphere: Option<f64>,
    /// Terrain pieces of the first planet, comma list (spike 15: `relief`).
    pub terrain_pieces: Option<String>,
    /// `--show-surface=<channel>` (spike 15 Q, `surface_show`).
    pub show_surface: Option<surface_show::ShowSurface>,
    /// `--look-light[=parts]`, `--look-ssao`, `--look-tonemap=` (spike 15, `look_light`).
    pub look_light: look_light::LookLight,
    /// Render-origin shift threshold in metres, 0 = off.
    pub origin_shift: f64,
    pub out_dir: PathBuf,
    pub record: Option<PathBuf>,
    pub spawn_offset: f64,
    /// Distance between the planet centres in metres (default: `content/system/system.json`).
    pub distance: Option<f64>,
    /// Headless run paced at 60 physics ticks per wall second (network runs).
    pub realtime: bool,
    pub all_planets: bool,
    /// `--spike-ms=<ms>`: frames slower than this count as spikes (console lines coalesced, `frame_cost`).
    pub spike_ms: f64,
    /// `--frame-meter`: the frame meter (`frame_meter` key) is on from the start.
    pub frame_meter: bool,
    pub mute: bool,
    pub net: Option<net_live::NetConfig>,
    pub perf: Option<perf::PerfOptions>,
    pub tuning_dir: Option<PathBuf>,
    pub settings_dir: Option<PathBuf>,
    /// `--profile=<dir>`: a player's saves (`<dir>/saves`) and settings (`<dir>/settings`) live
    /// there instead of beside the game, e.g. an empty profile for a playtest (#375).
    pub profile: Option<PathBuf>,
    pub force_menu: bool,
    /// `--swap-rounds=<n>`: planet swaps by warp in the `swap` scenario (default and least 3).
    pub swap_rounds: usize,
    pub dev_area: bool,
    pub warm_reactor: bool,
    pub showcase: bool,
    /// `--crew-approach=<healthy|worn>`: the crew flight trial (#339).
    pub crew_approach: Option<crew_trial::TrialStart>,
    pub system_seed: Option<u64>,
    pub system_kind: campaign_core::SystemKind,
    /// `--trial=<name>`: a playable trial with its own plugin (`home_run`).
    pub trial: Option<String>,
    /// Opt-in Living Ship trial mode (#358); `None` keeps all normal starts unchanged.
    pub living_ship: Option<living_ship::LivingShipMode>,
    /// `--airborne`: the starter-ship trial starts hovering with the player in the seat.
    pub airborne: bool,
    /// `--handling=stock|freighter|heavy`: the starter-ship trial's handling profile (#381, A/B).
    pub handling: starter_ship::handling::Handling,
    /// `--delivery`: the starter-ship trial's opt-in delivery variant (#384).
    pub delivery: bool,
    /// `--cold-start`: the starter-ship trial's reactor is off at the start (#394).
    pub cold_start: bool,
    /// `--planet=cinder`: begin there, at the rim of the rift. Flying and walking only.
    pub cinder: bool,
}

impl Default for Options {
    fn default() -> Self {
        Options {
            flight_regions: false,
            scenario: None,
            headless: false,
            hidden: false,
            offscreen: false,
            no_vsync: false,
            render_scale: 1.0,
            radius: None,
            start: None,
            atmosphere: None,
            terrain_pieces: None,
            show_surface: None,
            look_light: Default::default(),
            // 4 km keeps f32 render positions within about 0.5 mm and shifts a quarter as
            // often as 1 km did (each shift touches every mesh instance on the render side).
            origin_shift: 4000.0,
            out_dir: PathBuf::from("target/scenario"),
            record: None,
            spawn_offset: 0.0,
            distance: None,
            realtime: false,
            all_planets: false,
            spike_ms: frame_cost::DEFAULT_THRESHOLD_MS,
            frame_meter: false,
            mute: false,
            net: None,
            perf: None,
            tuning_dir: None,
            settings_dir: None,
            profile: None,
            force_menu: false,
            swap_rounds: 3,
            dev_area: false,
            warm_reactor: false,
            showcase: false,
            crew_approach: None,
            system_seed: None,
            system_kind: campaign_core::SystemKind::Normal,
            trial: None,
            living_ship: None,
            airborne: false,
            handling: Default::default(),
            delivery: false,
            cinder: false,
            cold_start: false,
        }
    }
}

impl Options {
    pub fn from_args(args: impl Iterator<Item = String>) -> Options {
        let mut o = Options::default();
        let mut net_args: Vec<(String, String)> = Vec::new();
        for a in args {
            let (k, v) = a.split_once('=').unwrap_or((a.as_str(), ""));
            match k {
                "--net-host" | "--net-connect" | "--bind" | "--port" | "--slot" | "--rate" | "--buffer" | "--extrapolate" | "--bot" | "--sim-delay" | "--sim-jitter" | "--sim-loss" => {
                    net_args.push((k.to_string(), v.to_string()))
                }
                "--scenario" => o.scenario = Some(v.to_string()),
                "--crew-approach" => {
                    o.crew_approach = Some(match v {
                        "healthy" | "" => crew_trial::TrialStart::Healthy,
                        "worn" => crew_trial::TrialStart::Worn,
                        _ => panic!("--crew-approach: healthy or worn, not '{v}'"),
                    })
                }
                "--headless" => o.headless = true,
                "--flight-regions" => o.flight_regions = true,
                "--hidden" => o.hidden = true,
                "--offscreen" => o.offscreen = true,
                "--no-vsync" => o.no_vsync = true,
                "--render-scale" => o.render_scale = v.parse().expect("--render-scale=0.25..1"),
                "--mute" => o.mute = true,
                "--spike-ms" => o.spike_ms = v.parse().expect("spike-ms: milliseconds"),
                "--frame-meter" => o.frame_meter = true,
                "--radius" => o.radius = Some(v.parse().expect("radius")),
                "--start" => o.start = Some(v.to_string()),
                "--atmosphere" => o.atmosphere = Some(v.parse().expect("atmosphere")),
                "--terrain-pieces" => o.terrain_pieces = Some(v.to_string()),
                "--look-light" => o.look_light.parts = look_light::LookLight::parts(v).unwrap_or_else(|e| panic!("{e}")),
                "--show-surface" => o.show_surface = Some(surface_show::ShowSurface::parse(v).unwrap_or_else(|e| panic!("{e}"))),
                "--look-ssao" => o.look_light.ssao = true,
                "--look-tonemap" => o.look_light.tonemap = look_light::LookLight::tonemap(v).unwrap_or_else(|e| panic!("{e}")),
                "--out" => o.out_dir = PathBuf::from(v),
                "--record" => o.record = Some(PathBuf::from(v)),
                "--tuning-dir" => o.tuning_dir = Some(PathBuf::from(v)),
                "--settings-dir" => o.settings_dir = Some(PathBuf::from(v)),
                "--profile" => o.profile = Some(PathBuf::from(v)),
                "--menu" => o.force_menu = true,
                "--perf" => o.perf = Some(o.perf.take().unwrap_or_default()),
                "--system-seed" => o.system_seed = Some(v.parse().expect("system-seed")),
                "--system-kind" => {
                    o.system_kind = match v {
                        "harbour" => campaign_core::SystemKind::Harbour,
                        "normal" => campaign_core::SystemKind::Normal,
                        "hostile" => campaign_core::SystemKind::Hostile,
                        _ => panic!("--system-kind: harbour, normal or hostile, not '{v}'"),
                    }
                }
                "--trial" => {
                    if v != home_run::TRIAL && v != starter_ship::TRIAL {
                        panic!("--trial: unknown trial '{v}' (known: {}, {})", home_run::TRIAL, starter_ship::TRIAL);
                    }
                    if o.trial.as_deref().is_some_and(|t| t != v) {
                        panic!("--trial: one trial per run, not '{}' and '{v}'", o.trial.as_deref().unwrap_or(""));
                    }
                    o.trial = Some(v.to_string());
                }
                "--airborne" => o.airborne = true,
                "--handling" => o.handling = starter_ship::handling::Handling::parse(v).unwrap_or_else(|| panic!("--handling: stock, freighter or heavy, not '{v}'")),
                "--delivery" => o.delivery = true,
                "--planet" => match v {
                    "cinder" => o.cinder = true,
                    _ => panic!("--planet: cinder, not '{v}' (without it the game begins on Hearth)"),
                },
                "--cold-start" => o.cold_start = true,
                "--perf-baseline" => o.perf.get_or_insert_default().baseline = PathBuf::from(v),
                "--perf-save-baseline" => o.perf.get_or_insert_default().save_baseline = true,
                "--perf-tolerance" => o.perf.get_or_insert_default().tolerance = v.parse().expect("perf-tolerance"),
                "--perf-slow" => o.perf.get_or_insert_default().slow_ms = v.parse().expect("perf-slow"),
                "--living-ship" => {
                    o.living_ship = Some(
                        living_ship::LivingShipMode::parse(v)
                            .unwrap_or_else(|| panic!("--living-ship: calm, stalled, fire, playback or ab_flight, not '{v}'")),
                    );
                }
                _ => panic!("unknown argument {a}"),
            }
        }
        o.net = net_live::NetConfig::parse(&net_args);
        if let Some(p) = &o.profile && o.settings_dir.is_none() {
            o.settings_dir = Some(p.join("settings"));
        }
        if matches!(o.scenario.as_deref(), Some("dev_area" | "displays" | "items" | "health")) && o.start.is_none() {
            o.start = Some(dev_area::PLACE.into());
        }
        if o.trial.as_deref() == Some(home_run::TRIAL) && o.start.is_none() {
            o.start = Some(home_run::PORT_PLACE.into());
        }
        // The trial's own scenarios bring the trial with them.
        if o.scenario.as_deref().is_some_and(|n| n.starts_with(starter_ship::TRIAL)) && o.trial.is_none() {
            o.trial = Some(starter_ship::TRIAL.into());
        }
        o.delivery |= o.scenario.as_deref().is_some_and(|n| n.starts_with("starter_ship_delivery") || n.starts_with("starter_ship_crew_delivery"));
        if o.delivery && o.trial.as_deref() != Some(starter_ship::TRIAL) {
            panic!("--delivery: only with --trial={}", starter_ship::TRIAL);
        }
        if o.cinder && (o.delivery || o.start.is_some() || o.system_seed.is_some()) {
            panic!("--planet=cinder: flying and walking only; drop --delivery, --start and --system-seed");
        }
        o.airborne |= matches!(o.scenario.as_deref(), Some("starter_ship_reactor_fall" | "starter_ship_reactor_shots"));
        o.cold_start |= o.scenario.as_deref().is_some_and(|n| n.starts_with("starter_ship_crew_reactor"));
        if o.cold_start && o.trial.as_deref() != Some(starter_ship::TRIAL) {
            panic!("--cold-start: only with --trial={}", starter_ship::TRIAL);
        }
        if o.airborne && o.trial.as_deref() != Some(starter_ship::TRIAL) {
            panic!("--airborne: only with --trial={}", starter_ship::TRIAL);
        }
        if o.handling != Default::default() && o.trial.as_deref() != Some(starter_ship::TRIAL) {
            panic!("--handling: only with --trial={}", starter_ship::TRIAL);
        }
        if o.trial.as_deref() == Some(starter_ship::TRIAL) {
            if o.living_ship.is_some() || o.start.is_some() {
                panic!("--trial={}: starts on its own plot; drop --living-ship and --start", starter_ship::TRIAL);
            }
            // The plot at the pole (`start_plot`): no dev area, no showcase beside the ship.
            o.start = None;
        }
        if o.living_ship.is_some()
            || o.scenario.as_deref().is_some_and(|s| s.starts_with("living_ship"))
        {
            if o.start.is_none() {
                o.start = Some(dev_area::PLACE.into());
            }
            o.warm_reactor = true;
        }
        // The planet run measures streaming: unpaced headless frames would outrun the chunk jobs.
        o.realtime |= o.scenario.as_deref() == Some("planet-flight");
        if let Some(p) = &mut o.perf {
            // Under vsync a frame takes the display's period, not the game's time.
            o.no_vsync = true;
            if p.baseline.as_os_str().is_empty() {
                p.baseline = PathBuf::from(format!("target/perf/baseline-{}-{}.json", o.scenario.as_deref().unwrap_or("none"), if o.headless { "headless" } else { "window" }));
            }
        }
        if let Some(n) = &mut o.net {
            n.headless = o.headless;
            o.spawn_offset = (n.slot as f64 - 1.0) * 20.0;
            o.realtime = true;
            if n.bot {
                o.scenario = Some("net".into());
            }
        }
        // The crew trial flies in open space; it needs the one reactor (the dev area's) and its
        // scenario runs the trial.
        if o.scenario.as_deref() == Some("crew_approach") && o.crew_approach.is_none() {
            o.crew_approach = Some(crew_trial::TrialStart::Healthy);
        }
        if o.crew_approach.is_some() {
            o.dev_area = true;
            o.warm_reactor = true;
        }
        // A run without a scenario starts on the dev area, with its reactor warm and the ship models beside it.
        if o.scenario.is_none() && o.start.is_none() && o.trial.as_deref() != Some(starter_ship::TRIAL) && o.crew_approach.is_none() {
            o.start = Some(dev_area::PLACE.into());
            o.warm_reactor = true;
            o.showcase = true;
        }
        o
    }
}

impl Options {
    pub fn dev_area(&self) -> bool {
        self.dev_area || self.start.as_deref() == Some(dev_area::PLACE)
    }
    pub fn menu(&self) -> bool {
        !self.headless && (self.force_menu || self.scenario.is_none() && self.net.is_none() && self.living_ship.is_none() && self.crew_approach.is_none())
    }
    pub fn living_ship_active(&self) -> Option<living_ship::LivingShipMode> {
        self.living_ship.or_else(|| {
            let name = self.scenario.as_deref()?;
            if name.starts_with("living_ship") && name != "living_ship_perf_base" {
                Some(match name {
                    "living_ship_stalled" => living_ship::LivingShipMode::Stalled,
                    "living_ship_fire" => living_ship::LivingShipMode::Fire,
                    "living_ship_playback" | "living_ship_motion" => living_ship::LivingShipMode::Playback,
                    _ => living_ship::LivingShipMode::Calm,
                })
            } else {
                None
            }
        })
    }
}

/// runs from; release builds expect `content/` next to the executable.
pub fn content_dir() -> String {
    if cfg!(debug_assertions) { concat!(env!("CARGO_MANIFEST_DIR"), "/../../content").to_string() } else { "content".to_string() }
}

pub fn content_files(sub: &str) -> Vec<content_core::File> {
    let root = std::path::Path::new(&content_dir()).join(sub);
    let mut out = Vec::new();
    let mut dirs = vec![root.clone()];
    while let Some(d) = dirs.pop() {
        let Ok(rd) = std::fs::read_dir(&d) else { continue };
        for e in rd.flatten() {
            let p = e.path();
            if p.is_dir() && d == root {
                dirs.push(p);
            } else if p.extension().is_some_and(|x| x == "json") {
                let rel = p.strip_prefix(&root).unwrap().to_string_lossy().replace('\\', "/");
                let text = std::fs::read_to_string(&p).unwrap_or_else(|e| panic!("{}: {e}", p.display()));
                out.push(content_core::File::new(rel, text));
            }
        }
    }
    out.sort_by(|a, b| a.path.cmp(&b.path));
    out
}

/// Spike 15: the planet's spot a `--start` of the spike stands for.
fn spike_start(o: &Options) -> Option<&'static str> {
    match o.start.as_deref()? {
        "canyon" => Some("start_canyon"),
        "canyon_rim" => Some("start_canyon_rim"),
        "chain" => Some("start_chain"),
        "needles" => Some("start_needles"),
        "massif" => Some("start_massif"),
        "basalt" => Some("start_basalt"),
        _ => None,
    }
}

/// Spike 15: the day clock at two hours before the start's highest sun, so the spot is lit.
fn spike_morning(mut clock: ResMut<daynight::DayClock>, dn: Res<daynight::DayNightRes>, sys: Res<warp::SystemRes>, planet: Res<env::PlanetRes>, players: Query<&walker::Player>) {
    let Ok(p) = players.single() else { return };
    let Ok((ps, _)) = dn.0.planet(&sys.0.planet(planet.id).recipe) else { return };
    let up = (p.w.pos - planet.centre).normalize();
    let to_star = daynight_core::to_star(sys.0.star.position(), planet.centre);
    let day = ps.day_length_s;
    let noon = (0..240).map(|i| day * i as f64 / 240.0).max_by(|&a, &b| ps.elevation_deg(up, to_star, a).total_cmp(&ps.elevation_deg(up, to_star, b))).unwrap_or(0.0);
    // Far from the equator that is still dark or dusk: then noon.
    let morning = (noon - day / 12.0).rem_euclid(day);
    clock.t = if ps.elevation_deg(up, to_star, morning) > 20.0 { morning } else { noon };
    println!("--start: sun {:.0} deg up (noon {:.0})", ps.elevation_deg(up, to_star, clock.t), ps.elevation_deg(up, to_star, noon));
}

/// Spike 15: how high the first system's sun gets over `up` of planet `id`.
fn noon_elevation_deg(id: warp_core::PlanetId, up: DVec3) -> f64 {
    let dn = daynight_core::DayNight::from_json(daynight::DAYNIGHT).unwrap_or_else(|e| panic!("{e}"));
    let sys = warp_core::System::from_json(warp::SYSTEM).expect("system.json");
    let def = sys.planet(id);
    let (ps, _) = dn.planet(&def.recipe).unwrap_or_else(|e| panic!("{e}"));
    let latitude = up.dot(ps.axis()).clamp(-1.0, 1.0).asin().to_degrees();
    90.0 - (latitude - ps.declination_deg(daynight_core::to_star(sys.star.position(), def.centre()))).abs()
}

/// Where this run keeps its save. Players keep `saves/`; scripted and headless runs keep theirs in
/// the output. A trial gets a subfolder of its own: it raises content flags that must never be
/// loaded into a normal game, nor a normal save into the trial.
pub fn save_dir(o: &Options, player_run: bool) -> std::path::PathBuf {
    let base = match &o.profile {
        _ if !player_run => o.out_dir.join("saves"),
        Some(p) => p.join("saves"),
        None => savefile::SaveDir::default_dir(),
    };
    // Spike 15: a planet with terrain pieces is another planet, and must not overwrite the
    // player's save.
    let base = match &o.terrain_pieces {
        _ if !player_run => base,
        Some(p) if p.is_empty() => base.join("spike15-off"),
        Some(_) => base.join("spike15"),
        None if spike_start(o).is_some() => base.join("spike15"),
        None => base,
    };
    // (Another planet: its save is its own.)
    let base = if o.cinder && player_run { base.join("cinder") } else { base };
    match o.trial.as_deref() {
        Some(t) => base.join(format!("trial-{t}{}", if o.delivery { "-delivery" } else { "" })),
        None => base,
    }
}

/// The planet runs measure the streaming with the game's pools.
fn task_pools_for(o: &Options) -> bevy::app::TaskPoolOptions {
    if o.scenario.as_deref() == Some("planet-flight") { terrain::task_pools() } else { default() }
}

pub fn build_app(o: &Options) -> App {
    let _ = frame_cost::LAUNCH.set(std::time::Instant::now());
    let mut app = App::new();
    if o.headless {
        app.add_plugins((
            MinimalPlugins.set(ScheduleRunnerPlugin::run_loop(if o.realtime { TICK } else { Duration::ZERO })).set(bevy::app::TaskPoolPlugin { task_pool_options: task_pools_for(o) }),
            TransformPlugin,
            bevy::asset::AssetPlugin::default(),
            bevy::mesh::MeshPlugin,
        ));
        // Each update is exactly one physics tick, independent of wall time.
        app.insert_resource(TimeUpdateStrategy::ManualDuration(TICK));
    } else {
        let plugins = DefaultPlugins.set(bevy::log::LogPlugin { custom_layer: frame_cost::log_layer, ..default() }).set(bevy::asset::AssetPlugin { file_path: content_dir(), ..default() }).set(bevy::app::TaskPoolPlugin { task_pool_options: terrain::task_pools() }).set(WindowPlugin {
            primary_window: Some(Window { title: "EXO-1".into(), resolution: window_size().into(), visible: !o.hidden || o.offscreen,
                present_mode: if o.no_vsync { bevy::window::PresentMode::AutoNoVsync } else { bevy::window::PresentMode::AutoVsync },
                ..default()
            }),
            ..default()
        });
        if o.offscreen {
            app.add_plugins(plugins.disable::<bevy::winit::WinitPlugin>());
            offscreen::plugin(&mut app, o.no_vsync);
        } else {
            app.add_plugins(plugins);
        }
        if o.render_scale < 1.0 && !o.hidden {
            render_scale::plugin(&mut app, o.render_scale);
        }
        if o.hidden {
            // Nothing is presented, so no vsync paces it: unpaced frames have wedged the macOS
            // graphics driver (every command buffer in flight, the submit never returned).
            let paced = bevy::winit::UpdateMode::reactive(TICK);
            app.insert_resource(bevy::winit::WinitSettings { focused_mode: paced, unfocused_mode: paced });
        }
    }
    app.insert_resource(Time::<Fixed>::from_duration(TICK));
    app.add_plugins(PhysicsPlugins::default())
        .insert_resource(Gravity(Vec3::ZERO))
        // The collider trees are tiny; Avian's async optimise task waits behind terrain and scatter
        // jobs in the compute pool, and the end of the step blocks on it (fixed steps of 20 to 800 ms
        // on a 100 km planet).
        .insert_resource(ColliderTreeOptimization { use_compute_task: false, ..default() })
        .insert_resource(PhysicsTransformConfig { transform_to_position: false, position_to_transform: false, ..default() });

    let mut sys = warp::build_system(o);
    if let Some(d) = o.distance {
        match sys.set_distance(d) {
            Ok(notes) => notes.iter().for_each(|n| println!("--distance: {n}")),
            Err(e) => panic!("--distance refused: {e}"),
        }
    }
    // (obstruction and arrival radius) with it, or the warp checks refuse the planet.
    // `--planet=cinder`: Cinder takes the home slot, and all that goes with it (`--radius`,
    // `--atmosphere`, `--terrain-pieces`); Hearth takes its place in the system.
    if o.cinder {
        let at = sys.planets.iter().position(|p| p.recipe == "cinder").expect("system.json has Cinder");
        sys.planets.swap(0, at);
    }
    let n_planets = if o.all_planets { sys.planets.len() } else { 1 };
    for p in sys.planets.iter_mut().take(n_planets).filter(|_| o.radius.is_some() || o.atmosphere.is_some()) {
        let r = o.radius.unwrap_or(p.radius);
        let c = match o.atmosphere {
            Some(a) => planet_core::Ceilings::with_atmosphere(r, a),
            None => planet_core::Ceilings::for_radius(r),
        };
        println!("ceilings: radius {r} m, atmosphere {:.0} m, tallest terrain {:.0} m, obstruction {:.0} m, arrival {:.0} m", c.atmosphere_height, c.terrain_max, c.obstruction_radius, c.arrival_radius);
        p.radius = r;
        p.atmosphere_height = c.atmosphere_height;
        p.obstruction_radius = c.obstruction_radius;
        p.arrival_radius = c.arrival_radius;
        p.terrain_ceiling_m = Some(c.terrain_max);
        if let Err(e) = p.validate() {
            panic!("--radius/--atmosphere refused: {e}");
        }
    }
    if let Some(list) = &o.terrain_pieces {
        if let Err(e) = planet_core::Pieces::parse(list) {
            panic!("--terrain-pieces refused: {e}");
        }
        for p in sys.planets.iter_mut().take(n_planets) {
            p.terrain_pieces = list.split(',').map(String::from).collect();
            println!("terrain pieces: {} on {}", list, p.name);
        }
    }
    let home = warp_core::PlanetId(0);
    let ridge = o.delivery && matches!(o.scenario.as_deref(), None | Some("starter_ship_delivery_ridge_shots" | "starter_ship_delivery_free_host" | "starter_ship_delivery_free_guest" | "starter_ship_delivery_discovery_host" | "starter_ship_delivery_discovery_guest"));
    let (planet, st) = env::PlanetRes::load_for_run(home, sys.planet(home), ridge);
    println!("planet: radius {} m, sea {:.2} m, bake {:.0} ms (coarse layer {:.0}{}, sites {:.0}, height range {:.0})", planet.radius, planet.sea, planet.bake_ms, st.coarse_ms, if st.coarse_from_cache { " cached" } else { "" }, st.sites_ms, st.stats_ms);
    // Spike 15: `--start=canyon|canyon_rim|chain` begins at a spot searched on the planet.
    let spike = spike_start(o).map(|kind| {
        let found = if kind == "start_chain" { planet.pgen.chain_foot_start(|d| noon_elevation_deg(planet.id, env::from_v3(d)) > 40.0) } else { planet.pgen.spot(kind) };
        let s = found.unwrap_or_else(|| panic!("--start={}: no such spot on this planet (canyon needs the canyons piece, chain needs plates)", o.start.as_deref().unwrap_or("")));
        let (up, ahead) = (env::from_v3(s.dir), env::from_v3(s.facing));
        println!("--start={}: {:.0} m above sea", o.start.as_deref().unwrap_or(""), planet.surface(up) - planet.radius - planet.sea);
        let lookout = planet.pgen.lookout(&s).filter(|_| kind != "start_chain").map(env::from_v3);
        (up, (ahead - up * ahead.dot(up)).normalize(), lookout)
    });
    // On Cinder the rift's flank, a few hundred metres behind the brink, nose across it (`Cinder::start`).
    // (Without the `cinder` piece there is no rift, and the start is the pole.)
    let by_rift = planet.pgen.cinder.as_ref().filter(|_| o.cinder).and_then(|c| c.start(|d| planet.pgen.height_at(d))).map(|(up, facing)| (env::from_v3(up), env::from_v3(facing)));
    // The start direction: the pole, or 15 m south of a place's main pad, so the ship (parked 15 m
    let start_up = match &o.start {
        _ if spike.is_some() => spike.map_or(DVec3::Y, |s| s.0),
        None => by_rift.map_or(DVec3::Y, |s| s.0),
        Some(place) => {
            let pad = planet.pgen.pad(place, "main").unwrap_or_else(|| panic!("--start: no place '{place}' with a pad 'main' on this planet"));
            (env::from_v3(pad.up) * planet.radius + DVec3::new(0.0, 0.0, 15.0)).normalize()
        }
    };
    let start = planet.centre + start_up * planet.surface(start_up);
    app.insert_resource(origin::RenderOrigin {
        origin: if o.origin_shift > 0.0 { start.round() } else { DVec3::ZERO },
        threshold: o.origin_shift,
        shifts: 0,
        view: start,
    });
    app.insert_resource(ring::Ring::new(planet.radius));
    app.insert_resource(planet);
    let net = o.net.as_ref().map(|cfg| net_live::Net::new(cfg.clone(), &sys));
    app.insert_resource(warp::WarpDrive::new(&sys)).init_resource::<warp::PendingPlanet>().insert_resource(warp::SystemRes(sys));
    app.init_resource::<controls::Controls>().init_resource::<controls::Actions>().init_resource::<controls::Bindings>().init_resource::<walker::WalkStats>();
    app.insert_resource(tuning::Tuning::load());
    // Settings and user bindings belong to players; scripted and headless runs keep the defaults.
    let settings_dir = o.settings_dir.clone().unwrap_or_else(settings::SettingsDir::default_dir);
    if o.scenario.is_none() && !o.headless {
        let (s, b, notes) = settings::load(&settings_dir);
        notes.iter().for_each(|n| println!("settings: {n}"));
        app.insert_resource(s).insert_resource(b);
    } else {
        app.init_resource::<settings::Settings>();
    }
    if o.mute {
        app.world_mut().resource_mut::<settings::Settings>().sound = false;
    }
    app.insert_resource(settings::SettingsDir(settings_dir));
    app.insert_resource(SpawnOffset(o.spawn_offset));
    if let Some(path) = &o.record {
        app.insert_resource(record::Recorder::new(path.clone()));
        app.add_systems(FixedLast, record::record_tick);
    }
    if let Some(net) = net {
        app.insert_resource(net);
    }
    if let Some(name) = &o.scenario {
        app.world_mut().resource_mut::<controls::Controls>().scripted = true;
        if scenario::uses_direct_mouse(name) {
            app.world_mut().resource_mut::<controls::Bindings>().mouse.ship_mode = controls::ShipMouse::Direct;
        }
        app.init_resource::<warp::WarpTelemetry>();
        if let Some(p) = &o.perf {
            app.insert_resource(perf::Perf::new(p.clone(), !o.headless));
            app.add_plugins(perf::plugin);
        }
        app.insert_resource(scenario::Script {
            name: name.clone(),
            steps: scenario::build(name, &o.out_dir, !o.headless, o.swap_rounds, &app.world().resource::<warp::SystemRes>().0),
            i: 0,
            ctx: Default::default(),
            out_dir: o.out_dir.clone(),
            done: false,
        });
    }

    app.insert_resource(frame_cost::FrameSpikes::with_threshold(o.spike_ms));
    app.insert_resource(frame_cost::FrameReport::for_run(o)).insert_resource(frame_cost::FrameMeterOn(o.frame_meter));
    app.add_systems(Startup, cluster_lights_on_cpu);
    // Bevy 0.20.1's GPU-built draw calls read unmapped memory on Metal (page faults near address 0 in
    // the macOS log); the system then drops whole command buffers: missing displays and materials,
    // spikes, at last a black picture. Draw calls from the CPU do not fault and cost less here.
    app.register_required_components::<Camera, bevy::render::view::NoIndirectDrawing>();
    app.add_plugins(frame_cost::plugin);
    app.add_plugins(controls_kit::plugin);
    app.add_plugins((phases::plugin, hot_reload::plugin(o.tuning_dir.clone().unwrap_or_else(hot_reload::HotReload::source_dir)), origin::plugin, daynight::plugin, ring::plugin, islands::plugin));
    app.add_plugins((controls::plugin, warp::plugin, ship::plugin, interact::plugin, walker::plugin, grab::plugin, avian_crates::plugin, cargo::plugin, hud::plugin, net_live::plugin));
    app.add_plugins(ore_tub::plugin);
    app.add_plugins(crate_net::plugin);
    app.add_plugins((gameplay::plugin, town::plugin, displays::plugin, items::plugin, container_window::plugin, crew_hud::plugin, items_net::plugin, health::plugin, repair::plugin, public_status::plugin, health_view::plugin, gameover::plugin, hand_lamp::plugin));
    if o.warm_reactor {
        app.insert_resource(dev_area::ship::WarmAtCreation);
    }
    if o.dev_area() {
        app.add_plugins(dev_area::plugin);
    }
    if o.trial.as_deref() == Some(home_run::TRIAL) {
        app.add_plugins(home_run::HomeRunPlugin);
    }
    let starter = o.trial.as_deref() == Some(starter_ship::TRIAL);
    if starter {
        app.insert_resource(o.handling);
        app.insert_resource(starter_ship::StartUp { up: start_up, facing: by_rift.map(|s| s.1) });
        app.add_plugins(starter_ship::StarterShipPlugin { airborne: o.airborne, heading_deg: starter_ship::scenario_heading(o.scenario.as_deref()), delivery: o.delivery, cold_start: o.cold_start });
    }
    if ridge {
        starter_ship::wreck::plugin(&mut app);
        discovery::plugin(&mut app);
        starter_ship::discovery_bridge::plugin(&mut app);
    }
    if let Some(ls_mode) = o.living_ship_active() {
        let src = if o.scenario.is_some() {
            living_ship::InputSource::ScriptedControls
        } else {
            living_ship::InputSource::Interactive
        };
        app.insert_resource(living_ship::LivingShipTrial::new(ls_mode, src));
        app.add_plugins(living_ship::plugin);
    }
    if let Some(start) = o.crew_approach {
        app.add_plugins(crew_trial::plugin(start));
    }
    // The save belongs to players: scripted and headless runs keep theirs in the output
    let player_run = o.scenario.is_none() && !o.headless;
    // The dev area starts a fresh ship every run: an autosave would bring back the last run's state
    // (an empty coolant tank, a broken pump), not the ready ship the playtest starts from. A trial
    // keeps its own save folder (`save_dir`).
    let load_save = player_run && o.start.as_deref() != Some(dev_area::PLACE) && spike_start(o).is_none();
    savefile::plugin(&mut app, save_dir(o, player_run), load_save);
    app.add_plugins((flight_events::plugin, map::plugin, help::plugin, dev::plugin));
    // Scenarios start with the licences earned (their pilots are not the examinees), except the
    // one about the licence itself, the dev menu's, which grants them, and the starter trial's
    // access run, which takes the player's path (#375).
    if o.scenario.as_deref().is_some_and(|n| n != "licence" && n != "dev-menu" && n != "starter_ship_access") {
        app.add_systems(Startup, gameplay::grant_starting_licences);
    }
    // Spike runs are for flying and looking: nobody sits an exam first, and at a spike start it is
    // morning.
    if o.scenario.is_none() && (o.terrain_pieces.is_some() || spike_start(o).is_some()) {
        app.add_systems(Startup, gameplay::grant_starting_licences);
    }
    if spike_start(o).is_some() || o.cinder {
        app.add_systems(PostStartup, spike_morning);
    }
    if let Some(name) = &o.scenario {
        app.add_plugins(scenario::plugin(name, o.headless));
    }
    let test_crates = (o.scenario.is_none() || o.scenario.as_deref() == Some("full")) && !starter;
    let dev_area_start = o.start.as_deref() == Some(dev_area::PLACE);
    // The starter-ship trial spawns its own ship, player and cases (`starter_ship::spawn`).
    if !starter { app.add_systems(Startup, move |mut commands: Commands, planet: Res<env::PlanetRes>, tuning: Res<tuning::Tuning>, off: Res<SpawnOffset>, crates: Res<cargo::Crates>| {
        // In the dev area the walker starts inside the mini ship; the flight ship parks on the pad.
        let walker_up = if dev_area_start { dev_area::spawn_up(&planet).unwrap_or(start_up) } else { start_up };
        match spike {
            // The player 18 m behind the ship, both looking at what there is to see; at a
            // lookout the player stands there instead and the ship is behind.
            Some((up, ahead, lookout)) => {
                let back = (lookout.unwrap_or(up) * planet.radius - ahead * if lookout.is_some() { 0.0 } else { 18.0 } + ahead.cross(up) * off.0).normalize();
                walker::spawn_player_facing(&mut commands, &planet, &tuning.walker, back, ahead);
            }
            None => {
                walker::spawn_player_at(&mut commands, &planet, &tuning.walker, walker_up, off.0);
            }
        }
        let ship = match spike {
            Some((up, ahead, _)) => {
                let dir = (up * planet.radius + ahead.cross(up) * off.0).normalize();
                let rot = bevy::math::DQuat::from_mat3(&bevy::math::DMat3::from_cols(ahead.cross(dir).normalize(), dir, -ahead));
                ship::spawn_ship_at(&mut commands, &planet, &tuning, dir, rot.normalize())
            }
            None => ship::spawn_ship(&mut commands, &planet, &tuning, start_up, off.0),
        };
        if test_crates {
            let t = &crates.0;
            commands.spawn(cargo::crate_bundle(t, "small", Some(ship), cargo::cabin_floor_pos(t, "small", 1.2, 1.5), DVec3::NEG_Z));
        }
    }); }
    if !o.headless {
        app.add_plugins((view::plugin, controls::window_plugin, settings::window_plugin, terrain::plugin, daynight::window_plugin, interior::window_plugin, grab::window_plugin, cargo::window_plugin, ore_tub::window_plugin));
        app.insert_resource(o.look_light).add_plugins((look_light::plugin, deep_sky::plugin));
        if let Some(show) = o.show_surface {
            app.insert_resource(show).add_plugins(surface_show::plugin);
        }
        app.add_plugins((audio::plugin, scatter::plugin, terrain_material::plugin, sky::plugin, farmap::plugin, sites::plugin, islands::view_plugin, town::window_plugin, named_material::window_plugin, gameplay::window_plugin, notices::window_plugin, map::window_plugin, help::window_plugin, dev::window_plugin));
        app.add_plugins((displays::window_plugin, items::window_plugin, container_window::window_plugin, crew_hud::window_plugin, items_net::window_plugin, health::window_plugin, repair_hud::window_plugin, effects::window_plugin, public_status::window_plugin, health_view::window_plugin, gameover::window_plugin, hand_lamp::window_plugin));
        if o.crew_approach.is_some() {
            app.add_plugins(crew_trial::window_plugin);
        }
        if o.dev_area() {
            app.add_plugins(dev_area::window_plugin);
        }
        if o.trial.as_deref() == Some(home_run::TRIAL) {
            app.add_plugins(home_run::window_plugin);
        }
        if starter {
            app.add_plugins(starter_ship::window_plugin);
            if ridge && o.net.is_none() {
                app.add_plugins(ridge::plugin);
            }
        }
        if o.living_ship_active().is_some() {
            app.add_plugins(living_ship::window_plugin);
        }
        if o.menu() {
            app.add_plugins(menu::plugin);
        }
        if o.showcase {
            app.insert_resource(ship_showcase::ShowcaseStart(start_up));
            app.add_plugins(ship_showcase::plugin);
        }
    } else if o.scenario.as_deref() == Some("swap") {
        app.init_asset::<StandardMaterial>().init_asset::<terrain_material::TerrainMaterial>().init_asset::<sky::WaterMaterial>();
        app.add_plugins(terrain::plugin);
    } else if matches!(o.scenario.as_deref(), Some("planet-flight" | "home_run_flight")) {
        app.init_asset::<StandardMaterial>().init_asset::<terrain_material::TerrainMaterial>().init_asset::<sky::WaterMaterial>();
        app.init_asset::<bevy::world_serialization::WorldAsset>().init_asset::<terrain_material::RockMaterial>();
        app.add_plugins((terrain::plugin, scatter::plugin, sites::plugin, islands::view_plugin));
    }
    if o.flight_regions {
        app.insert_resource(scenario::FlightRegions);
    }
    app
}

/// Bevy 0.20's GPU light clustering on Metal sometimes reads back a nonsense list size (134 million
/// entries for a few dozen lights), then clears and uploads that list every frame: 4 fps until the
/// game restarts. The CPU path has no such lists. Bevy creates the resource only when its plugins
/// finish, so this runs at startup.
fn cluster_lights_on_cpu(settings: Option<ResMut<bevy::light::cluster::GlobalClusterSettings>>) {
    if let Some(mut s) = settings {
        s.gpu_clustering = None;
    }
}

#[cfg(test)]
mod option_tests {
    use super::{save_dir, Options};

    fn parse(list: &[&str]) -> Options {
        Options::from_args(list.iter().map(|s| s.to_string()))
    }

    #[test]
    fn a_run_without_a_scenario_starts_on_the_dev_area() {
        let o = parse(&[]);
        assert_eq!(o.start.as_deref(), Some("dev_area"));
        assert!(o.dev_area() && o.warm_reactor && o.showcase);
    }

    #[test]
    fn a_scenario_or_an_explicit_start_keeps_its_own_place() {
        assert_eq!(parse(&["--scenario=full"]).start, None);
        assert_eq!(parse(&["--start=drip_rock"]).start.as_deref(), Some("drip_rock"));
    }

    #[test]
    fn a_trial_keeps_its_own_save_folder() {
        // The trial raises a content flag that is saved; it must never reach a normal game's slot.
        let normal = save_dir(&parse(&[]), true);
        let trial = save_dir(&parse(&["--trial=home_run"]), true);
        assert_ne!(normal, trial);
        assert_eq!(trial, normal.join("trial-home_run"));
        assert_eq!(save_dir(&parse(&["--trial=starter_ship", "--delivery"]), true), normal.join("trial-starter_ship-delivery"));
        // A profile folder holds the player's saves and settings, the trial's in its subfolder.
        let p = parse(&["--trial=starter_ship", "--profile=/x/empty"]);
        assert_eq!(save_dir(&p, true), std::path::Path::new("/x/empty/saves/trial-starter_ship"));
        assert_eq!(p.settings_dir.as_deref(), Some(std::path::Path::new("/x/empty/settings")));
        let scripted_normal = save_dir(&parse(&["--scenario=full"]), false);
        let scripted_trial = save_dir(&parse(&["--trial=home_run", "--scenario=home_run"]), false);
        assert_ne!(scripted_normal, scripted_trial);
    }

    #[test]
    fn the_home_run_trial_starts_on_its_port_place() {
        let o = parse(&["--trial=home_run", "--scenario=home_run_look"]);
        assert_eq!(o.start.as_deref(), Some("drip_rock"));
        assert_eq!(parse(&["--trial=home_run", "--start=dev_area"]).start.as_deref(), Some("dev_area"));
    }

    #[test]
    #[should_panic(expected = "unknown trial")]
    fn an_unknown_trial_panics() {
        parse(&["--trial=nope"]);
    }

    #[test]
    fn the_starter_ship_trial_starts_on_the_pole_plot_without_the_dev_area() {
        let o = parse(&["--trial=starter_ship"]);
        assert_eq!(o.trial.as_deref(), Some("starter_ship"));
        assert_eq!(o.start, None);
        assert!(!o.dev_area() && !o.showcase && !o.airborne);
        assert!(parse(&["--trial=starter_ship", "--airborne"]).airborne);
        // Home Run keeps its own place.
        assert_eq!(parse(&["--trial=home_run"]).start.as_deref(), Some("drip_rock"));
    }

    #[test]
    #[should_panic(expected = "one trial per run")]
    fn two_trials_panic() {
        parse(&["--trial=home_run", "--trial=starter_ship"]);
    }

    #[test]
    #[should_panic(expected = "only with --trial=starter_ship")]
    fn airborne_without_the_trial_panics() {
        parse(&["--airborne"]);
    }

    #[test]
    #[should_panic(expected = "drop --living-ship")]
    fn the_starter_ship_with_living_ship_panics() {
        parse(&["--trial=starter_ship", "--living-ship=calm"]);
    }

    #[test]
    fn system_seed_and_kind_parse() {
        let o = parse(&["--system-seed=7", "--system-kind=hostile"]);
        assert_eq!(o.system_seed, Some(7));
        assert_eq!(o.system_kind, campaign_core::SystemKind::Hostile);
    }

    #[test]
    fn system_defaults_are_the_file_and_normal() {
        let o = parse(&[]);
        assert_eq!(o.system_seed, None);
        assert_eq!(o.system_kind, campaign_core::SystemKind::Normal);
    }

    #[test]
    #[should_panic(expected = "harbour, normal or hostile")]
    fn a_bad_system_kind_panics() {
        parse(&["--system-kind=tiny"]);
    }
}

/// Window size: 1600x900, or `EXO_WINDOW=WxH` for a smaller-screen review shot.
fn window_size() -> (u32, u32) {
    std::env::var("EXO_WINDOW").ok().and_then(|v| v.split_once('x').and_then(|(w, h)| Some((w.parse().ok()?, h.parse().ok()?)))).unwrap_or((1600, 900))
}
