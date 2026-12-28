//! The Kackfass delivery (#384): an opt-in variant of the starter trial
//! (`--trial=starter_ship --delivery`). A dispatch counter (the Home Run's counter piece) stands
//! on the apron beside the parked ship; F there takes one freight order for the relay on the
//! ridge. The order's cases are the apron's own two cases (the same entities the deck rails hold),
//! bound to the order's crate ids; nothing is spawned while they exist. The pilot carries them
//! aboard, flies, lands at one of the relay's landing options (`delivery_site`), carries each
//! case into the receiver bay and hands it in with F. The Home Run's flow (`home_run::flow`)
//! runs the desk, the receiver and the receipt; this module only places the sites and binds the
//! cases. The plain starter trial and the Home Run never register it.
use super::cargo::TrialCase as ApronCase;
use super::delivery_site::{relay_blocks, Site, SITES};
use super::order_net;
use super::{on_ground, StarterShip};
use crate::cargo_motion::{CaseCaught, ShipMotion};
use crate::cargo::{crate_bundle, Crates};
use crate::displays::{DisplayPanel, Panels};
use crate::env::PlanetRes;
use crate::gameplay::{gameplay_step, Gameplay, Goods};
use crate::home_run::anchors::{load_port, load_relay, PlaceFrame, SitePose, WorldSpot};
use crate::home_run::flow::{self, Flow};
use crate::home_run::port::DISPATCH_PANEL;
use crate::home_run::relay::{RelayWorld, RECEIVER_PANEL};
use crate::home_run::{Relay, RELAY_PLACE};
use crate::map::{LandingOption, MapRoute, RouteTarget};
use crate::origin::WorldPos;
use crate::restraint::{CaseKind, CaseLook, Fragile, Sturdy};
use crate::terrain::PlanetScene;
use crate::Layer;
use avian3d::prelude::*;
use bevy::math::{DQuat, DVec2, DVec3};
use bevy::prelude::*;
use bevy::world_serialization::WorldAssetRoot;
use display_core::map::Landing;
use grab_core::fragility::ImpactMeter;

/// The counter piece's origin in the parked ship's frame (x starboard, z aft): starboard of the
/// apron cases, open towards the ship. Starting value. TODO(initiator).
pub const COUNTER_AT: DVec3 = DVec3::new(13.0, 0.0, 26.0);
/// The Home Run's counter piece and where it stands in its port (`art/home_run/port.py`:
/// placed at (22, -10), footprint east 16.5..27, north -14.5..-5.5).
const COUNTER_MODEL: &str = "home_run/port/port_counter.glb";
const COUNTER_PIECE_AT: DVec2 = DVec2::new(22.0, -10.0);
const COUNTER_REGION: [f64; 4] = [16.5, -14.5, 27.0, -5.5];
/// The receipt's way home.
pub const HOME_NAME: &str = "Home plot";

/// The variant's places in world space, for the flow, the map and scenarios.
#[derive(Resource, Clone, Debug)]
pub struct Delivery {
    /// Where F takes the order (on the ground in front of the counter).
    pub desk: DVec3,
    pub screen: WorldSpot,
    pub counter: WorldSpot,
    /// The apron spots of `case_small` and `case_medium` (world, on the ground + half height).
    pub cases: Vec<(&'static str, DVec3, DVec3)>,
    pub landings: Vec<WorldLanding>,
    pub route: RouteTarget,
}

#[derive(Clone, Debug)]
pub struct WorldLanding {
    pub site: Site,
    /// Ship origin on the ground.
    pub centre: DVec3,
    /// Where the nose should point (unit, horizontal there).
    pub nose: DVec3,
}

pub fn plugin(app: &mut App) {
    app.insert_resource(Relay(load_relay()));
    app.init_resource::<Flow>();
    app.add_systems(Startup, (build.after(super::spawn), enter.after(super::enter_trial)));
    // A crewmate runs none of the order's rules: the host owns it (`order_net`).
    app.add_systems(FixedUpdate, flow::flow_requests.run_if(not(order_net::crewmate)).before(gameplay_step).in_set(crate::phases::Fx::Cargo));
    app.add_systems(FixedUpdate, (bind_cases, note_catches, flow::flow_events, flow::flow_views, route).chain().run_if(not(order_net::crewmate)).after(gameplay_step).in_set(crate::phases::Fx::Cargo));
    order_net::plugin(app);
}

/// Load only unsold finds when the wreck enters play.
pub(super) fn spawn_salvage(commands: &mut Commands, planet: &PlanetRes, spot: WorldSpot, table: &Crates, gp: &Gameplay) {
    let half = table.0.get("small").expect("crate size").extents[1] * 0.5;
    for ((site, x), key) in [(Some(spot), -1.5), (Some(spot), 1.5), (super::wreck::beacon(planet), 2.5)].into_iter().zip(flow::RIDGE_FINDS) {
        let Some(spot) = site else { continue };
        let sold = gameplay_core::Flag::new(key);
        if gp.progress.has_flag(&sold) {
            continue;
        }
        let at = on_ground(planet, spot.pos, spot.rot, DVec3::X * x, half + 0.02);
        commands.spawn((
            crate_bundle(&table.0, "small", None, at, spot.rot * DVec3::Z),
            CaseLook { kind: CaseKind::Hardware },
            Sturdy,
            flow::Salvage(sold),
        ));
    }
}

/// Window runs: the counter, the relay, the apron ring and the work lights.
pub fn window_plugin(app: &mut App) {
    app.add_systems(Startup, build_window.after(build).run_if(resource_exists::<Delivery>));
}

/// Catches of the order's cases while the ship flies go onto the receipt (#398).
fn note_catches(mut catches: MessageReader<CaseCaught>, motion: Res<ShipMotion>, goods: Query<&Goods>, mut flow: ResMut<Flow>) {
    for c in catches.read() {
        if let Some(g) = goods.get(c.case).ok().filter(|_| !motion.resting) {
            flow.saved.insert(g.id, c.by);
        }
    }
}

fn enter(mut gp: ResMut<Gameplay>, mut flow: ResMut<Flow>) {
    gp.enter_delivery_trial();
    flow.home_name = Some(HOME_NAME.into());
}

/// glTF axes of the counter piece (x east, y up, z south) sit on the ship frame's axes
/// (x starboard, y up, z aft): a piece point (east, north, up) is ship (east, up, -north).
fn piece_to_ship(p: DVec3) -> DVec3 {
    COUNTER_AT + DVec3::new(p.x - COUNTER_PIECE_AT.x, p.z, -(p.y - COUNTER_PIECE_AT.y))
}

#[allow(clippy::too_many_arguments)]
fn build(mut commands: Commands, planet: Res<PlanetRes>, trial: Res<StarterShip>, relay: Res<Relay>, mut panels: ResMut<Panels>, table: Res<Crates>, mut flow: ResMut<Flow>) {
    let Some((pos, rot)) = trial.park else { return };
    let port = load_port();
    // --- Apron: the counter's colliders, its screen and the desk spot.
    let [e0, n0, e1, n1] = COUNTER_REGION;
    for c in port.colliders.iter().filter(|c| (e0..=e1).contains(&c.centre[0]) && (n0..=n1).contains(&c.centre[1])) {
        let local = piece_to_ship(DVec3::from_array(c.centre));
        let at = on_ground(&planet, pos, rot, DVec3::new(local.x, 0.0, local.z), local.y);
        commands.spawn((
            RigidBody::Static,
            Collider::cuboid((c.half[0] * 2.0) as f32, (c.half[2] * 2.0) as f32, (c.half[1] * 2.0) as f32),
            Position(at),
            Rotation((rot * DQuat::from_rotation_y(c.turn_deg.to_radians())).as_quat()),
            CollisionLayers::new(Layer::World, LayerMask::ALL),
        ));
    }
    let a = &port.anchors;
    let desk_l = piece_to_ship(a.desk.at);
    let desk = on_ground(&planet, pos, rot, DVec3::new(desk_l.x, 0.0, desk_l.z), 0.0);
    let scr_l = piece_to_ship(a.desk_screen.at.at);
    // The screen faces the piece's north (heading 180): the ship's -z.
    let scr_rot = rot * DQuat::from_rotation_y(std::f64::consts::PI);
    let scr_pos = on_ground(&planet, pos, rot, DVec3::new(scr_l.x, 0.0, scr_l.z), scr_l.y);
    let screen = WorldSpot { pos: scr_pos, rot: scr_rot };
    commands.spawn(DisplayPanel { id: DISPATCH_PANEL, name: "Dispatch".into(), size_m: DVec2::from(a.desk_screen.size_m), centre: scr_pos + scr_rot * DVec3::Z * crate::home_run::PORT_SCREEN_LIFT, rot: scr_rot });
    panels.set(DISPATCH_PANEL, display_core::home_run::dispatch_panel(&display_core::home_run::DispatchView::Empty));
    let counter = WorldSpot { pos: on_ground(&planet, pos, rot, COUNTER_AT, 0.0), rot };
    flow.desk_spot = Some(desk);
    let t = &table.0;
    let cases = [("case_small", "small"), ("case_medium", "medium")]
        .into_iter()
        .map(|(anchor, size)| {
            let an = trial.geo.anchor(anchor);
            let half = t.get(size).expect("crate size").extents[1] * 0.5;
            (anchor, on_ground(&planet, pos, rot, an.at, half + 0.01), rot * an.forward)
        })
        .collect();

    // --- Relay: the relay's own colliders and screen; the Home Run's pads stay out.
    let Some(frame) = PlaceFrame::of(&planet, RELAY_PLACE) else {
        warn!("delivery: place '{RELAY_PLACE}' is not on this planet");
        return;
    };
    let ra = &relay.0.anchors;
    for b in relay_blocks(&relay.0.colliders) {
        let at = frame.world_point(&planet, b.centre);
        let r = frame.world_rot(&planet, SitePose { at: b.centre, heading_deg: b.turn_deg });
        commands.spawn((RigidBody::Static, Collider::cuboid((b.half.x * 2.0) as f32, (b.half.z * 2.0) as f32, (b.half.y * 2.0) as f32), Position(at), Rotation(r.as_quat()), CollisionLayers::new(Layer::World, LayerMask::ALL)));
    }
    let (panel, rscreen) = crate::home_run::display_at(&planet, &frame, ra.screen, crate::home_run::RELAY_SCREEN_LIFT, RECEIVER_PANEL, "Receiver");
    commands.spawn(panel);
    panels.set(RECEIVER_PANEL, display_core::home_run::receiver_panel(&display_core::home_run::ReceiverView::Idle));
    let landings: Vec<WorldLanding> = SITES
        .iter()
        .map(|s| {
            let p = DVec3::new(s.at[0], s.at[1], 0.0);
            let centre = frame.world_point(&planet, p);
            // Hull rotation of the layout: the model's front (+z) is the ramp end.
            let hull = frame.world_rot(&planet, SitePose { at: p, heading_deg: s.nose_heading_deg + 180.0 });
            WorldLanding { site: *s, centre, nose: hull * DVec3::NEG_Z }
        })
        .collect();
    let receiver_pos = frame.world_point(&planet, ra.receiver.centre);
    commands.insert_resource(RelayWorld {
        anchors: ra.clone(),
        receiver: frame.spot(&planet, SitePose { at: ra.receiver.centre, heading_deg: ra.receiver.heading_deg }),
        receiver_use: frame.spot(&planet, ra.receiver_use),
        screen: rscreen,
        landings: landings.iter().map(|l| WorldSpot { pos: l.centre, rot: frame.world_rot(&planet, SitePose { at: DVec3::new(l.site.at[0], l.site.at[1], 0.0), heading_deg: l.site.nose_heading_deg + 180.0 }) }).collect(),
    });
    // The map: both landing options, the receiver and where the apron's ramp comes down.
    let ramp_foot = super::delivery_site::ramp_foot_aft(&trial.geo);
    let apron = landings.iter().find(|l| l.site.id == "apron").map(|l| l.centre - l.nose * ramp_foot);
    let mut opts: Vec<LandingOption> = landings.iter().map(|l| LandingOption { kind: l.site.kind, label: l.site.label.into(), at: l.centre }).collect();
    opts.push(LandingOption { kind: Landing::Receiver, label: "receiver".into(), at: receiver_pos });
    if let Some(r) = apron {
        opts.push(LandingOption { kind: Landing::RampApproach, label: "ramp side".into(), at: r });
    }
    let route = RouteTarget { name: "Ridge Relay".into(), at: receiver_pos, landings: opts };
    println!("delivery: desk {desk:?}; relay receiver {receiver_pos:?}; landings {}", landings.iter().map(|l| format!("{} {:.0} m from the desk", l.site.id, l.centre.distance(desk))).collect::<Vec<_>>().join(", "));
    commands.insert_resource(Delivery { desk, screen, counter, cases, landings, route });
}

/// The order's legs take the apron's cases: the one that is still unbound, wherever it stands; a
/// case that is gone (handed in on an earlier run, or taken away when a run ended) comes back
/// fresh on its apron spot. So there are never two of either case.
fn bind_cases(mut commands: Commands, mut gp: ResMut<Gameplay>, d: Option<Res<Delivery>>, cases: Query<(Entity, &ApronCase, Has<Goods>)>, table: Res<Crates>, tuning: Res<crate::tuning::Tuning>) {
    if gp.trial_binds.is_empty() {
        return;
    }
    let Some(d) = d else { return };
    let mut used: Vec<Entity> = Vec::new();
    for b in std::mem::take(&mut gp.trial_binds) {
        let name = if b.fragile { "case_small" } else { "case_medium" };
        for id in &b.ids {
            let found = cases.iter().find(|(e, t, bound)| t.0 == name && !bound && !used.contains(e)).map(|(e, ..)| e);
            let e = match found {
                Some(e) => e,
                None => {
                    let Some((anchor, at, fwd)) = d.cases.iter().find(|c| c.0 == name).copied() else { continue };
                    let size = if b.fragile { "small" } else { "medium" };
                    let mut ec = commands.spawn((crate_bundle(&table.0, size, None, at, fwd), ApronCase(anchor)));
                    if b.fragile {
                        ec.insert((CaseLook { kind: CaseKind::Instrument }, Fragile(ImpactMeter::new(tuning.grab.fragile))));
                    } else {
                        ec.insert((CaseLook { kind: CaseKind::Hardware }, Sturdy));
                    }
                    gp.log.push(format!("delivery: {name} back on the apron for job {}", b.job.0));
                    ec.id()
                }
            };
            used.push(e);
            commands.entity(e).insert((Goods { id: *id, commodity: b.commodity.clone(), job: b.job, on_pad: None }, flow::TrialCase { job: b.job, picked: false }));
        }
    }
}

/// The map shows the relay and its landing options while an order runs, nothing after.
pub(super) fn route(gp: Res<Gameplay>, d: Option<Res<Delivery>>, mut route: ResMut<MapRoute>) {
    let running = gp.jobs.active().any(|j| gp.is_trial_job(j.id));
    let want = d.filter(|_| running).map(|d| d.route.clone());
    if route.destination != want {
        route.destination = want;
    }
}

#[allow(clippy::too_many_arguments)]
fn build_window(mut commands: Commands, planet: Res<PlanetRes>, d: Res<Delivery>, relay: Res<Relay>, assets: Res<AssetServer>, mut meshes: ResMut<Assets<Mesh>>, mut mats: ResMut<Assets<StandardMaterial>>) {
    commands.spawn((WorldAssetRoot(assets.load(GltfAssetLabel::Scene(0).from_asset(COUNTER_MODEL))), Transform::from_rotation(d.counter.rot.as_quat()), WorldPos(d.counter.pos), PlanetScene(planet.id)));
    let up = planet.up(d.counter.pos);
    commands.spawn((PointLight { color: crate::home_run::WORK_LIGHT, intensity: 600_000.0, range: 16.0, shadow_maps_enabled: false, ..default() }, Transform::default(), WorldPos(d.desk + up * 3.2), PlanetScene(planet.id)));
    let Some(frame) = PlaceFrame::of(&planet, RELAY_PLACE) else { return };
    let pieces: Vec<_> = relay.0.pieces.iter().filter(|p| p.model == "relay").cloned().collect();
    crate::home_run::spawn_pieces(&mut commands, &planet, &assets, &frame, "home_run/relay", &pieces);
    let a = &relay.0.anchors;
    crate::home_run::spawn_light(&mut commands, &planet, &frame, a.receiver.centre + DVec3::new(0.0, -2.2, 2.2), 450_000.0, 14.0, false);
    for top in a.mast_tops {
        crate::home_run::spawn_bead(&mut commands, &planet, &frame, top + DVec3::Z * 0.4, 0.35, LinearRgba::rgb(12.0, 7.0, 2.5), &mut meshes, &mut mats);
    }
    // The apron's ring (the broad pad has the game's pad ring already).
    let mat = mats.add(StandardMaterial { base_color: Color::srgb(1.0, 0.85, 0.3), emissive: LinearRgba::rgb(4.0, 2.6, 0.6), ..default() });
    let pad_model = assets.load(GltfAssetLabel::Scene(0).from_asset("props/landing_pad.glb"));
    for l in d.landings.iter().filter(|l| l.site.id != "pad") {
        let up = planet.up(l.centre);
        let r = l.site.ring_m;
        commands.spawn((WorldAssetRoot(pad_model.clone()), Transform { rotation: Quat::from_rotation_arc(Vec3::Y, up.as_vec3()), scale: Vec3::splat(r as f32 / 10.0), ..default() }, WorldPos(l.centre - up * 0.3), PlanetScene(planet.id)));
        commands.spawn((Mesh3d(meshes.add(Torus { minor_radius: 0.12, major_radius: r as f32 })), MeshMaterial3d(mat.clone()), Transform { rotation: Quat::from_rotation_arc(Vec3::Y, up.as_vec3()), ..default() }, WorldPos(l.centre + up * 0.08), PlanetScene(planet.id)));
    }
}
