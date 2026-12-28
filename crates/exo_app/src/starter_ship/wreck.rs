//! Ridge Run landmarks. The wreck has no pad or permanent map icon.
mod sites;
mod landmarks;
pub(crate) use sites::resolve_sites;
pub use sites::{Site, SiteKind, beacon, clear_sight, sites};
use crate::env::{PlanetRes, from_v3};
use crate::home_run::anchors::{PlaceFrame, SitePose, WorldSpot};
use crate::origin::WorldPos;
use crate::terrain::PlanetScene;
use crate::Layer;
use avian3d::prelude::*;
use bevy::math::{DQuat, DVec3};
use bevy::prelude::*;
use planet_core::{Place, Planet, recipe::Edit};

const TOWER: &str = "ridge_watch";
const WRECK: &str = "ridge_hulk";

/// The relay is relative to Drip Rock but the trial starts at the pole. Take the midpoint
/// after resolving the relay so that both planet sizes put the gun beside the flight path.
pub fn place_sites(p: &mut Planet) {
    let Some(relay) = p.places.iter().find(|place| place.id == crate::home_run::RELAY_PLACE) else { return };
    let end = from_v3(relay.dir());
    let mid = (DVec3::Y + end).normalize();
    let side = mid.cross(end).normalize();
    for (id, centre, offset, radius) in [
        (TOWER, mid, 55.0, 22.0),
        (WRECK, mid, 240.0, 65.0),
    ].into_iter().chain(sites::clearings(p.recipe.seed, end)) {
        let dir = (centre * p.radius + side * offset).normalize();
        p.places.push(Place {
            id: id.into(),
            planet: "hearth".into(),
            lat_deg: Some(dir.y.asin().to_degrees()),
            lon_deg: Some(dir.z.atan2(dir.x).to_degrees()),
            near: None,
            turn_deg: 0.0,
            edits: vec![Edit::Flatten { order: 0, radius_m: Some(radius), half_extent_m: None, rolloff_m: 42.0, dish_m: 0.0 }],
            pads: vec![],
        });
    }
}

fn centre(p: &PlanetRes, id: &str) -> Option<WorldSpot> {
    Some(PlaceFrame::of(p, id)?.spot(p, SitePose { at: DVec3::ZERO, heading_deg: 0.0 }))
}

pub fn tower(p: &PlanetRes) -> Option<WorldSpot> {
    centre(p, TOWER)
}

pub fn wreck(p: &PlanetRes) -> Option<WorldSpot> {
    centre(p, WRECK)
}

pub fn plugin(app: &mut App) {
    app.add_systems(FixedUpdate, build.run_if(playing).run_if(not(resource_exists::<crate::savefile::PendingLoad>)));
}

pub fn window_plugin(app: &mut App) {
    app.add_systems(Update, (draw.run_if(playing), drift));
}

fn playing(menu: Option<Res<crate::menu::Menu>>) -> bool {
    menu.is_none_or(|m| !m.open())
}

// The freighter ran aground nose first, rolled onto its side and shed panels behind it.
// The open side (positive z) is clear for a second ship, its ramp and the two loose cases.
fn hulk(site: WorldSpot) -> WorldSpot {
    WorldSpot {
        pos: site.pos + site.rot * DVec3::new(0., -2.4, -15.),
        rot: site.rot * DQuat::from_rotation_y(1.35) * DQuat::from_rotation_x(-0.18) * DQuat::from_rotation_z(0.53),
    }
}

fn panels() -> [(DVec3, DVec3, DQuat); 4] {
    [
        (DVec3::new(14., 0.25, -8.), DVec3::new(3., 0.4, 1.8), DQuat::from_rotation_z(0.35)),
        (DVec3::new(18., 0.5, -7.), DVec3::new(1.8, 1.6, 1.), DQuat::from_rotation_x(-0.63)),
        (DVec3::new(21., 0., -11.), DVec3::new(6., 0.45, 2.4), DQuat::from_rotation_y(0.65) * DQuat::from_rotation_z(0.35)),
        (DVec3::new(10., 0., -4.), DVec3::new(1.6, 0.3, 0.85), DQuat::from_rotation_y(-0.5)),
    ]
}

fn build(mut commands: Commands, p: Res<PlanetRes>, table: Res<crate::cargo::Crates>, gp: Res<crate::gameplay::Gameplay>, guest: Option<Res<crate::net_live::Net>>, mut built: Local<bool>) {
    if *built { return }
    *built = true;
    let Some(site) = wreck(&p) else { return };
    // Static scenery is local. CrateNet sends the host's remaining finds to each joiner.
    let multiplayer = guest.is_some();
    if !super::order_net::crewmate(guest) {
        super::delivery::spawn_salvage(&mut commands, &p, site, &table, &gp);
    }
    let body = hulk(site);
    let mut block = |pos: DVec3, rot: DQuat, size: DVec3| {
        commands.spawn((RigidBody::Static, Collider::cuboid(size.x as f32, size.y as f32, size.z as f32),
            Position(pos), Rotation(rot.as_quat()), CollisionLayers::new(Layer::World, LayerMask::ALL), PlanetScene(p.id)));
    };
    landmarks::parts(&p, multiplayer, |pos, rot, size, _| block(pos, rot, size));
    block(body.pos + body.rot * DVec3::Y * 4.1, body.rot, DVec3::new(7.6, 6.1, 28.5));
    block(body.pos + body.rot * DVec3::new(-5., 5.5, -5.5), body.rot, DVec3::new(3., 3., 6.4));
    for (at, size, rot) in panels() {
        block(site.pos + site.rot * at, site.rot * rot, size);
    }
}

#[derive(Component)]
struct Plume(f32);

fn draw(mut commands: Commands, p: Res<PlanetRes>, net: Option<Res<crate::net_live::Net>>, trial: Res<super::StarterShip>, assets: Res<AssetServer>,
        mut meshes: ResMut<Assets<Mesh>>, mut mats: ResMut<Assets<StandardMaterial>>, mut built: Local<bool>) {
    if *built { return }
    *built = true;
    let Some(site) = wreck(&p) else { return };
    landmarks::draw(&mut commands, &p, net.is_some(), &mut meshes, &mut mats);
    let body = hulk(site);
    let root = commands.spawn((Transform::from_rotation(body.rot.as_quat()), WorldPos(body.pos), Visibility::default(), PlanetScene(p.id))).id();
    super::hull::add_model(&mut commands, root, &trial.geo, &assets);
    let orange = mats.add(Color::srgb(0.78, 0.23, 0.04));
    let iron = mats.add(Color::srgb(0.14, 0.13, 0.13));
    for (i, (at, size, rot)) in panels().into_iter().enumerate() {
        commands.spawn((Mesh3d(meshes.add(Cuboid::from_size(size.as_vec3()))), MeshMaterial3d(if i % 2 == 0 { orange.clone() } else { iron.clone() }),
            Transform::from_rotation((site.rot * rot).as_quat()), WorldPos(site.pos + site.rot * at), PlanetScene(p.id)));
    }
    let ball = meshes.add(Sphere::new(1.0).mesh().ico(1).unwrap());
    let smoke = mats.add(StandardMaterial { base_color: Color::srgba(0.12, 0.105, 0.11, 0.55), alpha_mode: AlphaMode::Blend, ..default() });
    let fire = mats.add(StandardMaterial { base_color: Color::srgb(1., 0.4, 0.06), emissive: LinearRgba::rgb(8., 1.5, 0.05), ..default() });
    let at = body.pos + body.rot * DVec3::new(1.0, 7., 6.);
    commands.spawn((WorldPos(at), Transform::from_rotation(site.rot.as_quat()), Visibility::default(), PlanetScene(p.id))).with_children(|c| {
        c.spawn((Mesh3d(ball.clone()), MeshMaterial3d(fire), Transform::from_scale(Vec3::new(1.2, 1.7, 1.2))));
        for i in 0..32 {
            c.spawn((Plume(i as f32 / 32.), Mesh3d(ball.clone()), MeshMaterial3d(smoke.clone()), bevy::light::NotShadowCaster));
        }
    });
}

fn drift(time: Res<Time>, mut q: Query<(&Plume, &mut Transform)>) {
    for (phase, mut t) in &mut q {
        let age = (phase.0 + time.elapsed_secs() / 21.).fract();
        let width = (1.1 + age * 23.) * ((1. - age) * 5.).min(1.);
        let angle = phase.0 * 49. + age * 4.;
        t.translation = Vec3::new(age * age * 55. + angle.sin() * width * 0.4, age * (40. + age * 130.), angle.cos() * width * 0.6);
        t.scale = Vec3::new(1., 1.2, 1.) * width;
    }
}
