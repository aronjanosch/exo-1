//! The hull is a solid obstacle for bodies; the ramp counts as ship: a crate on or over it stays a `CrateBody`.
use crate::precision::Wide;
use crate::cargo::{bottom_world, CargoHull, CargoStats, Crate};
use crate::env::PlanetRes;
use crate::restraint::{Fragile, Impacts, Sturdy};
use crate::ring::Ring;
use crate::ship::{in_cabin, CabinShape, Ship};
use crate::walker::{cabin_frame, CabinFloor, Player};
use crate::Layer;
use avian3d::prelude::*;
use bevy::math::DVec3;
use bevy::prelude::*;
use walker_core::Frame;

#[derive(Component)]
pub struct AvianCrate {
    v_pre: DVec3,
    /// An impact under way: its direction, the speed going in and the speed along it after the last step.
    hit: Option<(DVec3, f64, f64)>,
}

pub fn plugin(app: &mut App) {
    app.init_resource::<AvianStats>();
    app.add_systems(FixedUpdate, avian_pre.after(crate::grab::grab_step).before(crate::cargo::crate_step).in_set(crate::phases::Fx::Cargo));
    app.add_systems(FixedLast, avian_post.before(crate::cargo::record_crate_interp));
}

#[derive(Resource, Default, Debug)]
pub struct AvianStats {
    /// Crates that became bodies, and that went back to a `CrateBody` (cabin, ramp, far, no patch).
    pub wakes: u32,
    pub sleeps: u32,
    /// Tilt (rad) a body had when it entered the cabin and was set upright again.
    pub cabin_snaps: Vec<f64>,
    pub bodies: u32,
    /// Largest drop of a body below the CPU ground (m) seen.
    pub worst_sink: f64,
    /// Height of a crate's bottom above the CPU ground at waking (m).
    pub wake_heights: Vec<(Entity, f64)>,
}

/// Within this distance of the walker a crate outside becomes a body (m).
const WAKE_RADIUS: f64 = 40.0;
/// Friction of the crate's collider (`grab.json` friction).
const FRICTION: f64 = 0.8;
/// How hard a held body is turned upright (1/s).
const UPRIGHT_GAIN: f64 = 6.0;
/// Below this speed (m/s) a body far from the walker goes back to a frozen `CrateBody`.
const FREEZE_SPEED: f64 = 0.05;
/// Speed (m/s) a body must lose in one step to count as hitting something; friction and the hold
/// slow it by much less (0.8 g is 0.1 m/s a step).
const IMPACT_STEP: f64 = 1.0;
/// A hit is over when a step takes away less than this (m/s) along its direction.
const IMPACT_SETTLED: f64 = 0.3;
/// Extra distance (m) a crate must be clear of the ramp before it becomes a body, so one held at
/// the edge does not flip every tick.
const RAMP_MARGIN: f64 = 0.4;

pub(crate) type BodyParts = (AvianCrate, RigidBody, Collider, ColliderDensity, LinearVelocity, AngularVelocity, CollisionLayers, Friction, Restitution, SweptCcd);

/// True if a crate centre `p` (ship space) is on, over or at the ramp (the wedge of `add_hull`, or
/// the hull's `CargoHull` box) or at the cabin's open end, within `margin` of it; `r` is the crate's
/// largest half extent.
fn over_ramp(hull: Option<&CargoHull>, p: DVec3, r: f64, margin: f64) -> bool {
    let m = r + margin;
    match hull {
        None => p.x.abs() < 1.5 + m && p.z > 3.0 && p.z < 6.6 + m && p.y > -1.5 - m && p.y < 3.5 + m,
        Some(h) => p.cmpgt(h.ramp_min - DVec3::splat(m)).all() && p.cmplt(h.ramp_max + DVec3::splat(m)).all(),
    }
}

#[allow(clippy::type_complexity, clippy::too_many_arguments)]
pub fn avian_pre(
    mut commands: Commands,
    planet: Res<PlanetRes>,
    ring: Res<Ring>,
    mut stats: ResMut<AvianStats>,
    players: Query<&Player>,
    net: Option<Res<crate::net_live::Net>>,
    ships: Query<(Entity, &Position, &Rotation, Option<&CargoHull>), With<Ship>>,
    floors: Query<(&ChildOf, &Position, &Rotation, &ColliderTransform), With<CabinFloor>>,
    mut crates: Query<(Entity, &mut Crate, Option<&mut AvianCrate>, Option<Forces>), (Without<crate::items_net::LooseView>, Without<crate::cargo::Hung>)>,
) {
    let Ok(pl) = players.single() else { return };
    let Some((ship_e, sp, sr, hull)) = ships.iter().next() else { return };
    let ship = cabin_frame(ship_e, (sp, sr), &floors);
    let wf = if pl.ship.is_some() { ship } else { Frame::IDENTITY };
    let walker = pl.world_pos(wf);
    // The host simulates for its crew too: a case set down far from this walker still falls.
    let crew: Vec<DVec3> = net.iter().flat_map(|n| n.peer_slots().into_iter().filter_map(|s| n.walker_pose_of(s))).map(|p| if p.aboard { ship.to_world(p.pos) } else { p.pos }).collect();
    stats.bodies = 0;
    for (e, mut c, marker, forces) in &mut crates {
        let outside = c.ship.is_none() && c.planet.is_none_or(|p| p == planet.id) && !c.locked;
        let near = std::iter::once(&walker).chain(&crew).any(|w| c.body.pos.distance(*w) < WAKE_RADIUS);
        let patch = ring.has_patch_near(c.body.pos);
        let r = c.body.half.max_element();
        let at_ramp = |margin| over_ramp(hull, ship.to_local(c.body.pos), r, margin);
        let up = planet.up(c.body.pos);
        let g = flight_core::PlanetEnv::gravity_at(planet.as_ref(), c.body.pos).length();
        match (marker, forces) {
            (None, _) if outside && near && patch && !at_ramp(RAMP_MARGIN) => {
                let rot = c.body.rot();
                commands.entity(e).insert((
                    AvianCrate { v_pre: c.body.vel, hit: None },
                    RigidBody::Dynamic,
                    c.collider(),
                    // Density so the box's own volume gives the crate's mass (and its inertia).
                    ColliderDensity((c.body.mass / (8.0 * c.body.half.x * c.body.half.y * c.body.half.z)) as f32),
                    Position(c.body.pos),
                    Rotation(rot.as_quat()),
                    LinearVelocity(c.body.vel.as_vec3()),
                    AngularVelocity::ZERO,
                    CollisionLayers::new(Layer::Crate, [Layer::World, Layer::Ship, Layer::Crate]),
                    Friction::new(FRICTION as f32),
                    Restitution::new(0.0),
                    // Against the ship too, a dynamic body: the default filter leaves those out.
                    SweptCcd::default().with_filter(CcdFilter::DEFAULT.union(CcdFilter::DYNAMIC)),
                ));
                c.body.wake();
                c.g = g;
                // The hold of this tick goes with the sweep model; the next one is a body's.
                c.push = DVec3::ZERO;
                c.turn = 0.0;
                stats.wakes += 1;
                stats.wake_heights.push((e, planet.above_ground(c.body.pos) - c.body.half.y));
            }
            (Some(mut m), Some(mut f)) => {
                let moving = f.linear_velocity().length().wide() > FREEZE_SPEED;
                if !outside || !patch || at_ramp(0.0) || (!near && !moving && c.push == DVec3::ZERO) {
                    commands.entity(e).remove::<BodyParts>();
                    stats.sleeps += 1;
                    continue;
                }
                stats.bodies += 1;
                c.g = g;
                // Game code that placed the crate or set its velocity since avian_post (a scenario
                // hook, a throw) wins.
                if f.position().distance(c.body.pos) > 1e-6 {
                    commands.entity(e).insert(Position(c.body.pos)).remove::<Sleeping>();
                }
                // Compared in Avian's `f32`: the write wakes the body, so rounding must not count as a change.
                let vel = c.body.vel.as_vec3();
                if vel != f.linear_velocity() {
                    *f.linear_velocity_mut() = vel;
                }
                m.v_pre = f.linear_velocity().wide();
                // Planet gravity (does not wake a sleeping body), then the hold (wakes it).
                f.non_waking().apply_linear_acceleration((-up * g).as_vec3());
                let (push, turn) = (std::mem::take(&mut c.push), std::mem::take(&mut c.turn));
                if push != DVec3::ZERO || turn != 0.0 {
                    f.apply_linear_acceleration(push.as_vec3());
                    *f.angular_velocity_mut() = (c.body.up.cross(up) * UPRIGHT_GAIN + up * turn).as_vec3();
                }
            }
            _ => {}
        }
    }
}

#[allow(clippy::type_complexity, clippy::too_many_arguments)]
pub fn avian_post(
    mut commands: Commands,
    planet: Res<PlanetRes>,
    tuning: Res<crate::tuning::Tuning>,
    mut stats: ResMut<AvianStats>,
    mut cargo: ResMut<CargoStats>,
    ships: Query<(Entity, &Position, &Rotation, &LinearVelocity, Option<&CabinShape>), With<Ship>>,
    floors: Query<(&ChildOf, &Position, &Rotation, &ColliderTransform), With<CabinFloor>>,
    time: Res<Time>,
    mut impacts: Impacts,
    grab: Res<crate::grab::Grab>,
    mut crates: Query<(Entity, &mut Crate, &mut AvianCrate, &Position, &Rotation, &LinearVelocity, Has<Sleeping>, Option<&mut Fragile>, Has<Sturdy>)>,
) {
    let Some((ship_e, sp, sr, sv, shape)) = ships.iter().next() else { return };
    let ship = cabin_frame(ship_e, (sp, sr), &floors);
    for (e, mut c, mut m, p, r, v, sleeping, mut fragile, sturdy) in &mut crates {
        c.body.pos = p.0;
        c.body.forward = r.0.wide() * DVec3::NEG_Z;
        c.body.up = r.0.wide() * DVec3::Y;
        c.body.vel = v.0.wide();
        c.body.asleep = sleeping;
        c.body.grounded = false;
        // The speed lost along the way it was going: a hit starts when a step takes away more than
        // `IMPACT_STEP` and ends when the slowing stops (a landing is braked over a few steps by the
        // contact margin). Impact speed is what it lost in between; sliding and the hold lose less.
        c.body.impact = 0.0;
        let held = grab.held.is_some_and(|h| h.crate_e == e);
        let speed = m.v_pre.length();
        match m.hit {
            // Held: the hold may drive the crate into geometry; no hit is tracked.
            _ if held => m.hit = None,
            None if speed > 1e-6 && speed - v.0.wide().dot(m.v_pre / speed) > IMPACT_STEP => m.hit = Some((m.v_pre / speed, speed, v.0.wide().dot(m.v_pre / speed))),
            Some((dir, into, along)) => {
                let now = v.0.wide().dot(dir);
                if along - now < IMPACT_SETTLED {
                    c.body.impact = (into - now.max(0.0)).max(0.0);
                    m.hit = None;
                } else {
                    m.hit = Some((dir, into, now));
                }
            }
            None => {}
        }
        impacts.apply(e, &mut c, held, fragile.as_deref_mut(), sturdy, &tuning.grab, time.delta_secs_f64(), time.elapsed_secs_f64());
        // Count sinking below the CPU height (no patch, tunnelling).
        stats.worst_sink = stats.worst_sink.max(-(planet.above_ground(p.0) - c.body.half.y * 0.5));
        if in_cabin(shape, bottom_world(&ship, &c.body), -0.2) {
            stats.cabin_snaps.push(c.body.up.angle_between(ship.rot * DVec3::Y));
            let before = c.body.vel;
            c.body.change_frame(&Frame::IDENTITY, &ship, -sv.0.wide());
            if let Some(f) = fragile.as_deref_mut() {
                f.0.note_frame_change();
            }
            c.body.up = DVec3::Y;
            c.ship = Some(ship_e);
            c.planet = None;
            cargo.handovers.push(crate::cargo::Handover { crate_e: e, out: false, before, after: sv.0.wide() + ship.rot * c.body.vel, ship_vel: sv.0.wide() });
            commands.entity(e).remove::<BodyParts>();
        }
    }
}
