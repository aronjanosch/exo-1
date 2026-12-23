//! The trial's own systems (#345): start pose, the power link around `reactor_step`, the
//! snapshot, the approach result and the retry. Lane plugins (rig, pump, feedback) are
//! registered next to these in `crew_trial::plugin`.

use crate::precision::Wide;
use super::*;
use crate::dev_area::hull::ShipAir as EngineAir;
use crate::dev_area::ship::{ReactorConfig, ReactorSim, SEED};
use crate::env::PlanetRes;
use crate::items::{Items, Role};
use crate::origin::WorldPos;
use crate::ship::Ship;
use avian3d::prelude::*;
use bevy::math::{DQuat, DVec3};
use reactor_core::drive_link::{self, Supply, TrialFixture};

/// The approach, fixed for both starts (#345 "Reproducible setup"). Distances m, speeds m/s.
/// TODO(initiator): playtest guesses.
pub mod approach {
    /// Height of the start above the planet's minimum jump altitude: open space, weak gravity.
    pub const ABOVE_JUMP_ALTITUDE: f64 = 500.0;
    /// Approach speed at the start, below the SCM cruise cap (150).
    pub const SPEED: f64 = 100.0;
    /// Preparation flight before the stopping distance: v × 30 s (#345).
    pub const PREP_S: f64 = 30.0;
    /// Stopping distance at `SPEED` (decoupled, firm brake, G-safe on), measured: 135 m at full
    /// authority, 136 m on the reactor after a glide, 172 m right after a fresh start (#345). The start lies `STOP_DISTANCE + SPEED × PREP_S` before the marker.
    pub const STOP_DISTANCE: f64 = 160.0;
    /// Goal: within this of the marker …
    pub const GOAL_RADIUS: f64 = 100.0;
    /// … below this speed …
    pub const GOAL_SPEED: f64 = 5.0;
    /// … for this long.
    pub const GOAL_HOLD_S: f64 = 3.0;
    /// Passing the plane this far beyond the marker records an overshoot.
    pub const OVERSHOOT: f64 = 100.0;

    pub fn start_distance() -> f64 {
        STOP_DISTANCE + SPEED * PREP_S
    }
}

/// The fixed geometry of one trial, in world space (planet centre included).
#[derive(Resource, Clone, Copy, Debug)]
pub struct Approach {
    pub start: DVec3,
    pub rot: DQuat,
    /// Unit vector from the start to the marker.
    pub axis: DVec3,
    pub target: DVec3,
}

/// A retry asked for (host key, scenario or the first start). `start` switches A/B on the way.
#[derive(Resource, Clone, Copy, Debug)]
pub struct RetryAsk {
    pub pending: bool,
    pub start: Option<TrialStart>,
}

impl Default for RetryAsk {
    /// The first attempt starts as soon as the ship exists.
    fn default() -> Self {
        RetryAsk { pending: true, start: None }
    }
}

/// Running result of the attempt.
#[derive(Resource, Clone, Copy, Debug, Default)]
pub struct Result {
    pub hold_s: f64,
    pub overshot: bool,
    pub temp_prev: Option<f64>,
    pub trend: f64,
    pub last_supply: Option<Supply>,
    pub tick: u64,
    pub reported: bool,
}

#[derive(Component)]
pub struct Marker;

pub fn fixture_of(s: TrialStart) -> TrialFixture {
    match s {
        TrialStart::Healthy => TrialFixture::Healthy,
        TrialStart::Worn => TrialFixture::Worn,
    }
}

pub fn is_host(items: &Items) -> bool {
    items.role != Role::Client
}

/// The trial ship: the rig's choice once it has made one, else this process's own ship.
pub fn trial_ship(stations: &TrialStations, ships: &Query<Entity, With<Ship>>) -> Option<Entity> {
    stations.ship.or_else(|| ships.iter().next())
}

pub fn approach_of(planet: &PlanetRes, sys: &warp_core::System) -> Approach {
    let p = sys.planet(warp_core::PlanetId(0));
    let start = planet.centre + DVec3::Y * (planet.radius + p.min_jump_altitude() + approach::ABOVE_JUMP_ALTITUDE);
    // Level flight along +X at the pole: the marker is ahead of the nose (ship forward is -Z).
    let axis = DVec3::X;
    let rot = DQuat::from_rotation_arc(DVec3::NEG_Z, axis);
    Approach { start, rot, axis, target: start + axis * approach::start_distance() }
}

/// Host: puts everything of the attempt back (ship, room, asks, result) and bumps the
/// generation. Crew positions, inventories and repair attempts follow the generation in the rig
/// and pump lanes.
#[allow(clippy::too_many_arguments)]
pub fn retry(
    mut ask: ResMut<RetryAsk>,
    mut trial: ResMut<CrewTrial>,
    approach: Option<Res<Approach>>,
    planet: Res<PlanetRes>,
    sys: Res<crate::warp::SystemRes>,
    stations: Res<TrialStations>,
    (cfg, sim, air): (Option<Res<ReactorConfig>>, Option<ResMut<ReactorSim>>, Option<ResMut<EngineAir>>),
    mut items: ResMut<Items>,
    (mut power, mut snap, mut result): (ResMut<TrialPower>, ResMut<TrialSnapshot>, ResMut<Result>),
    mut commands: Commands,
    ships: Query<Entity, With<Ship>>,
    mut bodies: Query<(&mut Ship, &mut Position, &mut Rotation, &mut LinearVelocity, &mut AngularVelocity)>,
    marker: Query<Entity, With<Marker>>,
) {
    if !ask.pending || !is_host(&items) {
        return;
    }
    let Some(e) = trial_ship(&stations, &ships) else { return };
    ask.pending = false;
    let a = match approach {
        Some(a) => *a,
        None => {
            let a = approach_of(&planet, &sys.0);
            commands.insert_resource(a);
            a
        }
    };
    if let Some(s) = ask.start.take() {
        trial.start = s;
    }
    trial.generation += 1;
    if let Ok((mut ship, mut pos, mut rot, mut lv, mut av)) = bodies.get_mut(e) {
        pos.0 = a.start;
        rot.0 = a.rot.as_quat();
        lv.0 = (a.axis * approach::SPEED).as_vec3();
        av.0 = Vec3::ZERO;
        // A parked ship is a static body; the attempt flies.
        ship.parked = false;
        commands.entity(e).insert(RigidBody::Dynamic);
        ship.sc.reset_state();
        // A glide: decoupled, so the ship keeps its speed until the pilot brakes (#345: no
        // automatic brake). Gravity compensation holds the height. TODO(initiator): start mode.
        ship.sc.modes.coupled = false;
        ship.sc.modes.coupling = 0.0;
        ship.test_input = Default::default();
    }
    // A fresh attempt's air starts as every start's does (`dev_asks`' reset).
    let cfg_airlock = cfg.as_ref().map(|c| c.0.airlock.clone());
    if let (Some(cfg), Some(mut sim)) = (cfg, sim) {
        sim.room = drive_link::trial_room(&cfg.0, fixture_of(trial.start), SEED);
        sim.manual = false;
    }
    if let Some(mut air) = air {
        // Fires belong to the air: a fresh attempt starts with fresh air.
        *air = cfg_airlock.map_or_else(EngineAir::new, |a| EngineAir::at_start(&a));
    }
    // Queued controls of the earlier attempt are not replayed.
    items.reactor_asks.clear();
    *power = TrialPower { linked: power.linked, ..TrialPower::default() };
    *snap = TrialSnapshot { generation: trial.generation, ..Default::default() };
    *result = Result::default();
    for m in &marker {
        commands.entity(m).despawn();
    }
    commands.spawn((Marker, WorldPos(a.target), Transform::default(), Visibility::default(), Name::new("trial marker")));
    info!("crew trial: attempt {} ({:?}), start {:.0} m before the marker at {:.0} m/s", trial.generation, trial.start, approach::start_distance(), approach::SPEED);
}

/// Host, before the asks' owners: a reset ask would rebuild the room from the global tuning and
/// drop the trial regulation; the trial's own retry replaces it.
pub fn drop_reset(mut items: ResMut<Items>) {
    if is_host(&items) {
        items.reactor_asks.retain(|a| *a != item_core::wire::ReactorAsk::Reset);
    }
}

/// Host, after the asks and before `ship_step`: the effort the ship asked for last tick goes into
/// the room once.
pub fn power_feed(items: Res<Items>, power: Res<TrialPower>, sim: Option<ResMut<ReactorSim>>) {
    if !is_host(&items) {
        return;
    }
    if let Some(mut sim) = sim {
        drive_link::feed(&mut sim.room, power.effort);
    }
}

/// Host, after `ship_step`: the room's answer for the next flight step.
pub fn power_read(items: Res<Items>, mut power: ResMut<TrialPower>, mut result: ResMut<Result>, sim: Option<Res<ReactorSim>>) {
    if !is_host(&items) {
        return;
    }
    let Some(sim) = sim else { return };
    let s = drive_link::supply(&sim.room);
    power.fraction = if s.fraction.is_finite() { s.fraction.clamp(0.0, 1.0) } else { 0.0 };
    power.constraint = match s.cut {
        Some(c) if c.is_outage() => Constraint::Cut,
        Some(_) => Constraint::Limited,
        None if power.fraction < 0.9 => Constraint::Limited,
        None => Constraint::None,
    };
    result.last_supply = Some(s);
}

/// Usable braking against the motion (m/s²) at full power: the weakest thruster direction along
/// the velocity, as the firm brake uses it, G-safe included.
fn rated_braking(ship: &Ship, lv_local: DVec3) -> Option<f64> {
    let speed = lv_local.length();
    if speed < 1e-6 {
        return None;
    }
    let u = -lv_local / speed;
    let mut b = ship.sc.thrust_box(1.0, 0.0);
    if ship.sc.modes.g_safe {
        b = b.min(&ship.sc.tuning.linear.g_limit.scaled(flight_core::G0));
    }
    let mut k = f64::INFINITY;
    for (c, lo, hi) in [(u.x, b.left, b.right), (u.y, b.down, b.up), (u.z, b.forward, b.backward)] {
        if c > 1e-9 {
            k = k.min(hi / c);
        } else if c < -1e-9 {
            k = k.min(lo / -c);
        }
    }
    k.is_finite().then_some(k)
}

/// Host: one snapshot of the finished tick, and the approach result.
#[allow(clippy::too_many_arguments)]
pub fn snapshot(
    time: Res<Time>,
    items: Res<Items>,
    trial: Res<CrewTrial>,
    approach: Option<Res<Approach>>,
    stations: Res<TrialStations>,
    power: Res<TrialPower>,
    sim: Option<Res<ReactorSim>>,
    mut snap: ResMut<TrialSnapshot>,
    mut result: ResMut<Result>,
    ships: Query<Entity, With<Ship>>,
    bodies: Query<(&Ship, &Position, &Rotation, &LinearVelocity)>,
) {
    if !is_host(&items) {
        return;
    }
    let (Some(a), Some(e)) = (approach, trial_ship(&stations, &ships)) else { return };
    let Ok((ship, pos, rot, lv)) = bodies.get(e) else { return };
    let dt = time.delta_secs_f64();
    result.tick += 1;
    let to = a.target - pos.0;
    let signed = to.dot(a.axis);
    // Towards the marker, wherever the ship is: past it, flying on is receding (negative).
    let closing = if to.length_squared() > 1e-9 { lv.0.wide().dot(to.normalize()) } else { 0.0 };
    let distance = to.length();
    let speed = lv.0.wide().length();
    // Shed (the short self-ending drop after a full command) is not lost authority for the
    // estimate: only a real cut or a lasting shortfall lowers it.
    let authority = if power.constraint == Constraint::Cut { 0.0 } else { power.fraction.max(if result.last_supply.and_then(|s| s.cut).is_some() { 1.0 } else { 0.0 }) };
    let braking = rated_braking(ship, rot.0.wide().inverse() * lv.0.wide()).map(|b| b * authority);

    let mut s = TrialSnapshot { generation: trial.generation, tick: result.tick, closest: snap.closest, peak_temperature: snap.peak_temperature, phase: snap.phase, ..Default::default() };
    if snap.generation != trial.generation || result.tick == 1 {
        s.closest = f64::INFINITY;
        s.peak_temperature = f64::NEG_INFINITY;
        s.phase = Phase::Approach;
    }
    s.signed_range = signed;
    s.closing_speed = closing;
    s.distance = distance;
    s.speed = speed;
    s.braking_accel = braking;
    s.power_fraction = power.fraction;
    s.constraint = power.constraint;
    if let Some(sup) = result.last_supply {
        s.requested_kw = sup.requested_kw;
        s.delivered_kw = sup.delivered_kw;
    }
    if let Some(sim) = sim {
        let room = &sim.room;
        let t = room.reactor().heat();
        if let Some(p) = result.temp_prev
            && dt > 0.0
        {
            // °C/s, smoothed over about 2 s.
            let k = (dt / 2.0).min(1.0);
            result.trend += ((t - p) / dt - result.trend) * k;
        }
        result.temp_prev = Some(t);
        s.temperature = t;
        s.temperature_trend = result.trend;
        s.flow = room.flow();
        s.pump_condition = room.pump().condition().value();
        s.pump_functioning = room.pump().condition().functioning();
        s.tank = room.pump().tank();
        s.ecool_allowed = room.ecool_allowed();
        s.ecool_active_s = room.ecool_left_s();
        s.shed = result.last_supply.and_then(|c| c.cut).is_some_and(|c| !c.is_outage());
        s.ecool_cooldown_s = room.ecool_ready_in_s();
        s.peak_temperature = s.peak_temperature.max(t);
    }
    s.closest = s.closest.min(distance);

    // #339 A: within GOAL_RADIUS below GOAL_SPEED for GOAL_HOLD_S; past the plane OVERSHOOT
    // beyond the marker records an overshoot; recovery is allowed.
    if !matches!(s.phase, Phase::Done { .. }) {
        if signed < -approach::OVERSHOOT && !result.overshot {
            result.overshot = true;
            info!("crew trial: overshoot (attempt {})", trial.generation);
        }
        if distance < approach::GOAL_RADIUS && speed < approach::GOAL_SPEED {
            result.hold_s += dt;
            s.phase = Phase::Holding;
        } else {
            result.hold_s = 0.0;
            s.phase = if result.overshot { Phase::Overshot } else { Phase::Approach };
        }
        if result.hold_s >= approach::GOAL_HOLD_S {
            s.phase = Phase::Done { recovered: result.overshot };
        }
    }
    if let Phase::Done { recovered } = s.phase
        && !result.reported
    {
        result.reported = true;
        info!(
            "crew trial: done (attempt {}, {:?}): {}, closest {:.1} m, peak temperature {:.1}",
            trial.generation,
            trial.start,
            if recovered { "recovery" } else { "first pass" },
            s.closest,
            s.peak_temperature
        );
    }
    *snap = s;
}

/// The host's retry key (F5).
pub fn retry_key(mut actions: ResMut<crate::controls::Actions>, items: Res<Items>, mut ask: ResMut<RetryAsk>) {
    if actions.take_tap(crate::controls::Tap::TrialRetry) && is_host(&items) {
        ask.pending = true;
    }
}

/// Guest: the engineer's half of the snapshot from the host's reactor news (no wire change). The
/// pilot's half (range, braking) stays unknown: the guest does not fly.
pub fn client_snapshot(time: Res<Time>, items: Res<Items>, trial: Res<CrewTrial>, mut snap: ResMut<TrialSnapshot>, mut result: ResMut<Result>) {
    if is_host(&items) {
        return;
    }
    let Some(n) = items.reactor else { return };
    // `Group::ALL` order: Engines first.
    const ENGINES: usize = 0;
    let dt = time.delta_secs_f64();
    let t = n.heat;
    if let Some(p) = result.temp_prev
        && dt > 0.0
    {
        let k = (dt / 2.0).min(1.0);
        result.trend += ((t - p) / dt - result.trend) * k;
    }
    result.temp_prev = Some(t);
    result.tick += 1;
    let (requested, delivered) = (n.demand_kw[ENGINES], n.delivered_kw[ENGINES]);
    let fraction = if requested > 1.0 { (delivered / requested).clamp(0.0, 1.0) } else if n.breakers[ENGINES] && n.powered { 1.0 } else { 0.0 };
    let constraint = if !n.breakers[ENGINES] || !n.powered {
        Constraint::Cut
    } else if fraction < 0.9 {
        Constraint::Limited
    } else {
        Constraint::None
    };
    *snap = TrialSnapshot {
        generation: trial.generation,
        tick: result.tick,
        braking_accel: None,
        requested_kw: requested,
        delivered_kw: delivered,
        power_fraction: fraction,
        constraint,
        temperature: t,
        temperature_trend: result.trend,
        flow: n.flow,
        pump_condition: n.pump.share * 100.0,
        pump_functioning: n.pump.working,
        tank: n.coolant,
        ecool_allowed: n.ecool_ok,
        // The news has no seconds left: 1 only marks "running".
        ecool_active_s: if n.ecool_active { 1.0 } else { 0.0 },
        ecool_cooldown_s: n.ecool_ready_in_s,
        peak_temperature: snap.peak_temperature.max(t),
        closest: f64::INFINITY,
        ..snap.clone()
    };
}

/// Window: the marker as a beacon the pilot sees from the start (a ring of bright blocks, open in
/// the middle so the goal reads as "stop here", and a mast). Sizes m; TODO(initiator): the look.
pub fn dress_marker(mut commands: Commands, mut meshes: ResMut<Assets<Mesh>>, mut materials: ResMut<Assets<StandardMaterial>>, bare: Query<Entity, (With<Marker>, Without<Mesh3d>)>) {
    for e in &bare {
        let mat = materials.add(StandardMaterial { base_color: Color::srgb(1.0, 0.75, 0.1), emissive: LinearRgba::rgb(4.0, 2.5, 0.3), unlit: true, ..default() });
        let block = meshes.add(Cuboid::from_size(Vec3::splat(8.0)));
        commands.entity(e).insert((Mesh3d(meshes.add(Cuboid::new(2.0, 120.0, 2.0))), MeshMaterial3d(mat.clone()))).with_children(|c| {
            for i in 0..8 {
                let a = i as f32 * std::f32::consts::TAU / 8.0;
                c.spawn((Mesh3d(block.clone()), MeshMaterial3d(mat.clone()), Transform::from_xyz(0.0, 30.0 * a.cos(), 30.0 * a.sin())));
            }
        });
    }
}
