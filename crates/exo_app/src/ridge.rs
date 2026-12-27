//! Ridge Run: the sentry and its local disconnect are a solo encounter.
use crate::env::PlanetRes;
use crate::gameplay::{Gameplay, ShownLine};
use crate::home_run::anchors::WorldSpot;
use crate::origin::WorldPose;
use crate::ship::Ship;
use crate::starter_ship::StarterShip;
use crate::terrain::PlanetScene;
use crate::walker::Player;
use crate::Layer;
use avian3d::prelude::*;
use bevy::math::{DQuat, DVec3};
use bevy::prelude::*;
use flight_core::ridge::Battery;
use gameplay_core::notice::NoticeKind;

#[derive(Resource, Default)]
pub(crate) struct Defense {
    site: Option<(warp_core::PlanetId, WorldSpot)>,
    gun: Battery,
    near: bool,
    sweep: f64,
    aim: DQuat,
}

#[derive(Component)]
enum Moving {
    Radar,
    Barrel,
    Lamp,
    Lever,
    Bolt,
}

const HUB: DVec3 = DVec3::new(0., 26., 0.);
const PANEL: DVec3 = DVec3::new(0., 1.2, 7.);

pub fn plugin(app: &mut App) {
    app.init_resource::<Defense>();
    app.add_systems(Update, (build, disconnect, animate).chain().in_set(crate::phases::Frame::World));
    app.add_systems(FixedUpdate, track.in_set(crate::phases::Fx::Effects));
}

fn build(
    mut commands: Commands, mut state: ResMut<Defense>, planet: Res<PlanetRes>,
    net: Option<Res<crate::net_live::Net>>, menu: Option<Res<crate::menu::Menu>>,
    mut meshes: ResMut<Assets<Mesh>>, mut mats: ResMut<Assets<StandardMaterial>>,
    mut tried: Local<Option<warp_core::PlanetId>>,
) {
    if *tried == Some(planet.id) || net.is_some() || menu.is_some_and(|m| m.open()) {
        return;
    }
    *tried = Some(planet.id);
    state.site = None;
    let Some(frame) = crate::home_run::anchors::PlaceFrame::of(&planet, "ridge_watch") else { return };
    let site = frame.spot(&planet, crate::home_run::anchors::SitePose { at: DVec3::ZERO, heading_deg: 0.0 });
    state.site = Some((planet.id, site));
    state.aim = site.rot;
    let iron = mats.add(Color::srgb(0.16, 0.2, 0.24));
    let paint = mats.add(Color::srgb(0.92, 0.35, 0.055));
    let ivory = mats.add(Color::srgb(0.86, 0.83, 0.68));
    let hot = mats.add(StandardMaterial { base_color: Color::srgb(1., 0.15, 0.04), emissive: LinearRgba::rgb(18., 1.3, 0.1), ..default() });
    let mut block = |at: DVec3, size: Vec3, mat: &Handle<StandardMaterial>, moving: Option<Moving>, solid: bool| {
        let pos = site.pos + site.rot * at;
        let mut e = commands.spawn((PlanetScene(planet.id), Mesh3d(meshes.add(Cuboid::from_size(size))), MeshMaterial3d(mat.clone())));
        if solid {
            e.insert((RigidBody::Static, Collider::cuboid(size.x, size.y, size.z), Position(pos), Rotation(site.rot.as_quat()), CollisionLayers::new(Layer::World, LayerMask::ALL)));
        } else {
            e.insert(WorldPose { pos, rot: site.rot });
        }
        if let Some(part) = moving {
            e.insert(part);
        }
    };
    block(DVec3::ZERO, Vec3::new(10., 2., 10.), &iron, None, true);
    block(DVec3::Y * 12., Vec3::new(5., 24., 5.), &paint, None, true);
    for y in [6., 13., 20.] {
        block(DVec3::Y * y, Vec3::new(5.15, 2., 5.15), &ivory, None, false);
    }
    block(DVec3::Y * 23., Vec3::new(12., 2., 12.), &iron, None, true);
    block(HUB, Vec3::new(6., 6., 6.), &paint, None, true);
    block(HUB, Vec3::new(2., 2., 14.), &iron, Some(Moving::Barrel), false);
    block(DVec3::Y * 31., Vec3::new(1., 5., 1.), &iron, None, true);
    block(DVec3::Y * 34., Vec3::new(15., 4., 1.5), &ivory, Some(Moving::Radar), false);
    block(DVec3::Y * 37., Vec3::splat(2.), &hot, Some(Moving::Lamp), false);
    block(PANEL - DVec3::Z, Vec3::new(3., 2.6, 2.), &paint, None, true);
    block(PANEL, Vec3::new(1.1, 1.55, 0.1), &iron, None, false);
    block(PANEL, Vec3::new(0.75, 0.24, 0.78), &ivory, Some(Moving::Lever), false);
    block(PANEL + DVec3::Y * 0.54 + DVec3::Z * 0.08, Vec3::new(0.7, 0.16, 0.12), &hot, Some(Moving::Lamp), false);
    block(HUB, Vec3::new(2.5, 2.5, 15.), &hot, Some(Moving::Bolt), false);
}

fn cue(gp: &mut Gameplay, kind: NoticeKind, text: &str) {
    gp.shown.push(ShownLine { kind, key: "ridge".into(), text: text.into(), banner: false, seconds: 3., money: None, at: gp.clock() });
}

fn disconnect(mut state: ResMut<Defense>, player: Query<&Player>, keys: Res<ButtonInput<KeyCode>>, menu: Option<Res<crate::menu::Menu>>, mut gp: ResMut<Gameplay>) {
    let Some((_, site)) = state.site else { return };
    if state.gun.offline || menu.is_some_and(|m| m.open()) {
        return;
    }
    let Ok(p) = player.single() else { return };
    let local = site.rot.inverse() * (p.w.pos - site.pos) - PANEL;
    let near = p.ship.is_none() && !p.seated && local.z > 0. && local.length() < 3.;
    if near && !state.near {
        cue(&mut gp, NoticeKind::Updated, "[E]  Cut power to the sentry");
    }
    state.near = near;
    if near && keys.just_pressed(KeyCode::KeyE) {
        state.gun.cut_power();
        cue(&mut gp, NoticeKind::Updated, "Sentry generator disconnected");
    }
}

fn track(
    mut state: ResMut<Defense>, trial: Res<StarterShip>, planet: Res<PlanetRes>,
    mut ships: Query<(&mut Ship, &Position, &LinearVelocity)>, time: Res<Time>, mut gp: ResMut<Gameplay>,
) {
    let Some((id, site)) = state.site else { return };
    if id != planet.id { return; }
    let Some(entity) = trial.ship else { return };
    let Ok((mut ship, position, velocity)) = ships.get_mut(entity) else { return };
    let dt = time.delta_secs_f64();
    let origin = site.pos + site.rot * HUB;
    let delta = position.0 - origin;
    let up = site.rot * DVec3::Y;
    // The mount cannot depress into the clearing below it.
    let flying = !ship.parked && !ship.grounded && delta.dot(up) > 0.;
    let events = state.gun.step(dt, origin, position.0, velocity.0.as_dvec3(), flying, |p| planet.above_ground(p) > 0.);
    if !state.gun.offline {
        state.sweep += dt * 1.5;
        let aim = if state.gun.locked {
            DQuat::from_rotation_arc(DVec3::Z, delta.normalize_or_zero())
        } else {
            site.rot * DQuat::from_rotation_y(state.sweep * 0.25)
        };
        state.aim = state.aim.slerp(aim, (dt * 3.).min(1.));
    }
    if events.warning {
        cue(&mut gp, NoticeKind::Warning, "Radar lock  /  Break sight or fly below the gun");
    }
    if events.fired {
        cue(&mut gp, NoticeKind::Warning, "Incoming  /  Change course");
    }
    if events.hit {
        let message = if ship.sc.strike(17.) { "Hit  /  Engines restarting" } else { "Hull hit" };
        ship.blow = ship.blow.max(17.);
        cue(&mut gp, NoticeKind::Warning, message);
    }
}

fn animate(state: Res<Defense>, mut parts: Query<(&Moving, &mut WorldPose, &mut Visibility)>) {
    let Some((_, site)) = state.site else { return };
    for (part, mut pose, mut visible) in &mut parts {
        let online = !state.gun.offline;
        match part {
            Moving::Lamp => *visible = if online { Visibility::Inherited } else { Visibility::Hidden },
            Moving::Radar => pose.rot = site.rot * DQuat::from_rotation_y(state.sweep),
            Moving::Barrel => {
                pose.rot = state.aim;
                pose.pos = site.pos + site.rot * HUB + state.aim * DVec3::Z * 7.;
            }
            Moving::Lever => {
                pose.rot = site.rot * DQuat::from_rotation_x(if online { -0.85 } else { 0.85 });
                pose.pos = site.pos + site.rot * PANEL + pose.rot * DVec3::Z * 0.36;
            }
            Moving::Bolt => {
                if let Some(b) = &state.gun.bolt {
                    *visible = Visibility::Inherited;
                    pose.pos = b.pos;
                    pose.rot = DQuat::from_rotation_arc(DVec3::Z, b.dir);
                } else {
                    *visible = Visibility::Hidden;
                }
            }
        }
    }
}
