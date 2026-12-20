//! The starter-ship trial (#365): the Kackfass-1 as a walkable two-deck freighter, parked on the
//! Hearth pole plot. `--trial=starter_ship` registers this plugin; a normal start never touches it.
//! Geometry and anchors come from `content/ship/starter_trial/geometry.json` (ship body frame,
//! README there).
pub mod cargo;
pub mod dressing;
pub mod geometry;
pub mod helm;
pub mod hull;

use crate::cargo::{crate_bundle, Crates};
use crate::env::PlanetRes;
use crate::ship::{basis_for_up, spawn_ship_body, Helm, Ship};
use crate::walker::Player;
use crate::Layer;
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
}

/// Scenarios named `starter_ship…_turned` park the ship turned by this much (#367 fixture).
pub const TURNED_HEADING_DEG: f64 = 135.0;

/// The heading a scenario asks for by its name.
pub fn scenario_heading(scenario: Option<&str>) -> f64 {
    if scenario.is_some_and(|n| n.starts_with(TRIAL) && n.ends_with("_turned")) { TURNED_HEADING_DEG } else { 0.0 }
}

/// The walker-only ramp of checkpoint 1 (a static wedge at the lowered pose). The mechanism lane
/// replaces it with the moving leaf.
#[derive(Component)]
pub struct ProxyRamp;

pub struct StarterShipPlugin {
    pub airborne: bool,
    pub heading_deg: f64,
}

impl Plugin for StarterShipPlugin {
    fn build(&self, app: &mut App) {
        let geo = Geometry::load();
        println!("starter_ship: geometry '{}' with {} boxes, {} volumes, {} anchors", geo.source, geo.boxes.len(), geo.volumes.len(), geo.anchors.len());
        app.insert_resource(StarterShip { geo, airborne: self.airborne, ship: None, heading_deg: self.heading_deg });
        app.add_systems(Startup, spawn);
        app.add_plugins(helm::plugin);
        cargo::plugin(app);
        dressing::plugin(app);
    }
}

/// Window runs: the hull model.
pub fn window_plugin(app: &mut App) {
    app.add_systems(PostStartup, add_model);
    helm::window(app);
    cargo::window_plugin(app);
    dressing::window_plugin(app);
}

fn add_model(mut commands: Commands, trial: Res<StarterShip>, assets: Res<AssetServer>) {
    if let Some(ship) = trial.ship {
        hull::add_model(&mut commands, ship, &trial.geo, &assets);
    }
}

/// Ship frame point `p` to the world, projected on the terrain (+ `lift`).
fn on_ground(planet: &PlanetRes, pos: DVec3, rot: DQuat, p: DVec3, lift: f64) -> DVec3 {
    let dir = (pos + rot * p - planet.centre).normalize();
    planet.centre + dir * (planet.surface(dir) + lift)
}

pub fn spawn(mut commands: Commands, planet: Res<PlanetRes>, tuning: Res<crate::tuning::Tuning>, crates: Res<Crates>, mut trial: ResMut<StarterShip>) {
    let up = DVec3::Y;
    let rot = basis_for_up(up) * DQuat::from_rotation_y(trial.heading_deg.to_radians());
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
    let ship = spawn_ship_body(&mut commands, &tuning, pos, rot, hull::centre_of_mass(&geo).as_vec3());
    hull::add_hull(&mut commands, ship, &geo);
    trial.ship = Some(ship);
    if !trial.airborne {
        add_proxy_ramp(&mut commands, ship, &geo);
    }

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

/// A walker-only wedge from the ramp hinge down to the ground at the lowered angle.
fn add_proxy_ramp(commands: &mut Commands, ship: Entity, geo: &Geometry) {
    let h = geo.anchor("ramp_hinge");
    let drop = geo.anchor("ramp_lowered_deg").at.x.to_radians();
    let (w, len) = (h.size.x, h.size.y);
    let out = DVec3::new(h.forward.x, 0.0, h.forward.z).normalize();
    let foot = h.at + out * (len * drop.cos()) - DVec3::Y * (len * drop.sin());
    let mut pts = Vec::new();
    for x in [-w / 2.0, w / 2.0] {
        let side = DVec3::X * x;
        pts.extend([h.at + side, foot + side, DVec3::new(foot.x, -0.3, foot.z) + side, DVec3::new(h.at.x, -0.3, h.at.z) + side]);
    }
    let mid = (h.at + foot) * 0.5;
    let pitch = drop as f32;
    commands.entity(ship).with_children(|c| {
        c.spawn((Transform::default(), Collider::convex_hull(pts).expect("ramp hull"), CollisionLayers::new(Layer::Ramp, LayerMask::NONE), ProxyRamp, Name::new("hull:proxy_ramp")));
        c.spawn((
            Transform::from_translation(mid.as_vec3()).with_rotation(Quat::from_rotation_x(pitch * out.z.signum() as f32)),
            crate::ship::ShipPart { size: Vec3::new(w as f32, 0.1, len as f32), color: hull::colour("inner") },
            Visibility::default(),
            ProxyRamp,
        ));
    });
}
