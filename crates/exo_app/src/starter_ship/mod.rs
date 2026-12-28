//! The starter-ship trial (#365): the Kackfass-1 as a walkable two-deck freighter, parked on the
//! Hearth pole plot. `--trial=starter_ship` registers this plugin; a normal start never touches it.
//! Geometry and anchors come from `content/ship/starter_trial/geometry.json` (ship body frame,
//! README there).
pub mod box_blows;
pub mod bridge_furniture;
pub mod cargo;
pub mod crew;
pub mod delivery;
pub mod delivery_site;
pub mod desk;
pub mod discovery_bridge;
pub mod command_chair;
pub mod receiver_bench;
mod order_net;
pub mod dressing;
pub mod gear;
pub mod geometry;
pub mod hands;
pub mod handling;
pub mod helm;
pub mod hold_fire;
mod hold_fire_view;
pub mod hold_spray;
pub mod hull;
pub mod hung;
pub mod junction_box;
mod junction_box_view;
pub mod landing_aid;
pub mod machines;
mod machines_view;
pub mod reactor_screens;
pub mod helm_power;
pub mod mechanisms;
pub mod model_smoke;
pub mod shared;
mod shove;
pub mod sound;
pub mod support;
pub mod terrain_table;
pub mod wreck;

use crate::cargo::{crate_bundle, Crates};
use crate::env::PlanetRes;
use crate::ship::{basis_for_up, spawn_ship_body, Helm, Ship};
use crate::walker::Player;
use avian3d::prelude::*;
use bevy::math::{DQuat, DVec3};
use bevy::prelude::*;
use geometry::Geometry;
use walker_core::Walker;

pub const TRIAL: &str = "starter_ship";

/// Height of the airborne start above the plot (m): clear of the plot's edge and the school's pad.
pub const AIRBORNE_HEIGHT: f64 = 40.0;

#[derive(Resource, Clone)]
pub struct StarterShip {
    pub geo: Geometry,
    /// `--airborne`: the ship hovers above the plot with the player in the seat.
    pub airborne: bool,
    /// The trial's ship, once spawned.
    pub ship: Option<Entity>,
    /// Heading of the parked ship, degrees about the local up (0: bow to -z). Scenarios turn the
    /// ship to test that nothing assumes the ship frame is the world's (`scenario_heading`).
    pub heading_deg: f64,
    /// Where the ship was parked at the start (ground under the feet, rotation): the apron stays
    /// there while the ship flies (#384).
    pub park: Option<(DVec3, DQuat)>,
}

/// Scenarios named `starter_ship…_turned` park the ship turned by this much (#367 fixture).
pub const TURNED_HEADING_DEG: f64 = 135.0;

/// The heading a scenario asks for by its name.
pub fn scenario_heading(scenario: Option<&str>) -> f64 {
    if scenario.is_some_and(|n| n.starts_with(TRIAL) && n.ends_with("_turned")) { TURNED_HEADING_DEG } else { 0.0 }
}

pub struct StarterShipPlugin {
    pub airborne: bool,
    pub heading_deg: f64,
    /// `--delivery` (#384): the opt-in delivery variant (shed, order, relay); off keeps the plain trial.
    pub delivery: bool,
    /// `--cold-start` (#394): the reactor is off and the crew starts it by hand.
    pub cold_start: bool,
}

impl Plugin for StarterShipPlugin {
    fn build(&self, app: &mut App) {
        let (geo, text) = Geometry::load_with_text();
        crew::plugin(app, &text, self.delivery);
        println!("starter_ship: geometry '{}' with {} boxes, {} volumes, {} anchors", geo.source, geo.boxes.len(), geo.volumes.len(), geo.anchors.len());
        app.insert_resource(StarterShip { geo, airborne: self.airborne, ship: None, heading_deg: self.heading_deg, park: None });
        app.add_systems(Startup, (spawn, enter_trial));
        app.add_plugins((helm::plugin, handling::plugin));
        app.add_plugins(landing_aid::plugin);
        app.add_plugins(terrain_table::plugin);
        cargo::plugin(app);
        app.add_plugins(mechanisms::plugin);
        app.add_plugins(support::plugin);
        dressing::plugin(app);
        bridge_furniture::plugin(app);
        machines::plugin(app, self.cold_start);
        gear::plugin(app, self.cold_start);
        desk::plugin(app);
        hands::plugin(app);
        reactor_screens::plugin(app);
        box_blows::plugin(app);
        junction_box::plugin(app);
        hold_spray::plugin(app);
        hung::plugin(app);
        hold_fire::plugin(app);
        app.add_plugins((sound::plugin, shove::plugin));
        if self.delivery {
            delivery::plugin(app);
        }
    }
}

/// The trial lends its ship and leaves the older jobs out (#375).
pub fn enter_trial(mut gp: ResMut<crate::gameplay::Gameplay>) {
    gp.enter_starter_trial();
}

/// Window runs: the hull model.
pub fn window_plugin(app: &mut App) {
    app.add_systems(PostStartup, add_model);
    helm::window(app);
    landing_aid::window_plugin(app);
    terrain_table::window_plugin(app);
    gear::window_plugin(app);
    hands::window_plugin(app);
    cargo::window_plugin(app);
    mechanisms::window_plugin(app);
    dressing::window_plugin(app);
    bridge_furniture::window_plugin(app);
    machines_view::window_plugin(app);
    helm_power::window_plugin(app);
    model_smoke::window_plugin(app);
    hold_fire_view::window_plugin(app);
    junction_box_view::window_plugin(app);
    delivery::window_plugin(app);
    wreck::window_plugin(app);
    sound::window_plugin(app);
}

fn add_model(mut commands: Commands, trial: Res<StarterShip>, assets: Res<AssetServer>) {
    if let Some(ship) = trial.ship {
        hull::add_model(&mut commands, ship, &trial.geo, &assets);
    }
}

/// Ship frame point `p` to the world, projected on the terrain (+ `lift`).
pub(crate) fn on_ground(planet: &PlanetRes, pos: DVec3, rot: DQuat, p: DVec3, lift: f64) -> DVec3 {
    let dir = (pos + rot * p - planet.centre).normalize();
    planet.centre + dir * (planet.surface(dir) + lift)
}

/// Where on the planet the trial's plot lies (from its centre): the pole, or the start of
/// `--planet=cinder`.
#[derive(Resource)]
pub struct StartUp {
    pub up: DVec3,
    /// Where the ship's nose points (level), else as the trial parks it.
    pub facing: Option<DVec3>,
}

pub fn spawn(mut commands: Commands, start: Option<Res<StartUp>>, planet: Res<PlanetRes>, tuning: Res<crate::tuning::Tuning>, handling: Option<Res<handling::Handling>>, crates: Res<Crates>, mut trial: ResMut<StarterShip>) {
    let up = start.as_ref().map_or(DVec3::Y, |s| s.up);
    let level = basis_for_up(up);
    // (A turn about the ship's up: its nose is -Z, and a positive turn goes left.)
    let turn = start.and_then(|s| s.facing).map(|f| {
        let f = level.inverse() * f;
        (-f.x).atan2(-f.z)
    });
    let rot = level * DQuat::from_rotation_y(turn.unwrap_or(trial.heading_deg.to_radians()));
    let geo = trial.geo.clone();
    // Support plane on the highest ground under the feet.
    let ground = geo
        .footprint()
        .into_iter()
        .map(|p| {
            let d = (up * planet.radius + rot * p).normalize();
            planet.surface(d) - planet.radius
        })
        .fold(f64::MIN, f64::max);
    let lift = if trial.airborne { AIRBORNE_HEIGHT } else { 0.02 };
    let pos = planet.centre + up * (planet.radius + ground + lift);
    // Centre of mass of the hull's structure (contact response and the turning point; flight uses the type's mass and inertia).
    // The handling profile (#381) changes this ship's flight values only, not the type's.
    let handling = handling.map(|h| *h).unwrap_or_default();
    let mut flown = tuning.clone();
    handling.apply(&mut flown.ship_type.flight).unwrap_or_else(|e| panic!("starter_ship: handling '{}': {e}", handling.name()));
    println!("starter_ship: handling '{}'", handling.name());
    let ship = spawn_ship_body(&mut commands, &flown, pos, rot, hull::centre_of_mass(&geo).as_vec3());
    hull::add_hull(&mut commands, ship, &geo);
    trial.ship = Some(ship);
    trial.park = Some((planet.centre + up * (planet.radius + ground), rot));

    let cfg = &tuning.walker;
    let player = if trial.airborne {
        let seat = geo.anchor("seat");
        commands.entity(ship).insert(RigidBody::Dynamic);
        let mut w = Walker::new(seat.at + DVec3::Y * 0.02, seat.forward);
        w.cfg = *cfg;
        Player { w, ship: Some(ship), seated: true, pitch: 0.0, fly: false, noclip: false, body: None, cabin_up: DVec3::Y, up, view_up: rot * DVec3::Y }
    } else {
        let start = geo.anchor("player_start");
        let feet = on_ground(&planet, pos, rot, start.at, 0.05);
        let pup = (feet - planet.centre).normalize();
        let fwd = rot * start.forward;
        let fwd = (fwd - pup * fwd.dot(pup)).normalize();
        let mut w = Walker::new(feet, fwd);
        w.cfg = *cfg;
        Player { w, ship: None, seated: false, pitch: -0.08, fly: false, noclip: false, body: None, cabin_up: DVec3::Y, up: pup, view_up: pup }
    };
    let airborne = trial.airborne;
    commands.spawn(player);
    if airborne {
        // Seated at spawn: the ship flies from the first step (ship_control reads `piloted`).
        commands.queue(move |w: &mut World| {
            if let Some(mut s) = w.get_mut::<Ship>(ship) {
                s.parked = false;
                s.piloted = true;
            }
        });
    }

    // The two cases on the apron, standing on the terrain.
    let t = &crates.0;
    for (anchor, size) in [("case_small", "small"), ("case_medium", "medium")] {
        let a = geo.anchor(anchor);
        let half = t.get(size).expect("crate size").extents[1] * 0.5;
        let at = on_ground(&planet, pos, rot, a.at, half + 0.01);
        commands.spawn(crate_bundle(t, size, None, at, rot * a.forward));
    }
    let helm = Helm { seat: geo.anchor("seat").at, stand: geo.anchor("seat_stand").at, forward: geo.anchor("seat").forward };
    println!("starter_ship: ship at {pos:?} ({}), seat {:?}", if airborne { "airborne" } else { "parked" }, helm.seat);
}
