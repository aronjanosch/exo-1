//! The crew rig (#342): two players work ONE moving ship. The host's own ship is the trial ship;
//! a guest walks in the proxy of it (the cabin frame the co-op already has, `RemoteShip`), so
//! nothing is copied: there is one ship, one `ReactorSim` (the host's), and the guest sees the
//! reactor through `ToClient::Reactor`.
//!
//! Frames. Every station and every pose here is ship-local (m, the cabin frame: x right, y up,
//! z back, floor top at `cargo::FLOOR_Y`), so they hold while the ship accelerates and turns.
//! A guest's walker is already ship-local in its snapshot (`FrameKind::Ship`, `frame_id` = the
//! host's slot); the host reads it through `Net::cabin_pose_of`, which refuses a walker that is
//! outside or aboard another ship. No conversion is needed, and no pose ever comes from a
//! request: `CrewPoses` is rebuilt every fixed tick from the host's walker and the snapshots.
//!
//! Everything is inert without a `CrewTrial` resource.
use crate::precision::Wide;
use super::{CrewPoses, CrewTrial, Denied, StationId, TrialStations};
use crate::items::{Items, Role, LOCAL};
use crate::net_live::Net;
use crate::phases::Fx;
use crate::ship::{in_cabin, CabinShape, RemoteShip, Ship, ShipPart, SEAT_POS};
use crate::walker::Player;
use avian3d::prelude::*;
use bevy::ecs::system::SystemParam;
use bevy::math::DVec3;
use bevy::prelude::*;
use item_core::wire::ReactorAsk;
use std::collections::{HashMap, HashSet};

/// The helm: where the pilot sits (feet), ship-local.
pub const HELM_POS: DVec3 = DVec3::new(SEAT_POS.x, crate::cargo::FLOOR_Y, SEAT_POS.z);
/// The pump panel on the right wall and the pump on the left, a short walk from the helm.
/// TODO(initiator): the layout is temporary (final room: #266); the reach radii are test values.
pub const PUMP_PANEL_POS: DVec3 = DVec3::new(1.5, crate::cargo::FLOOR_Y, -1.4);
pub const PUMP_POS: DVec3 = DVec3::new(-1.5, crate::cargo::FLOOR_Y, 0.0);
pub const HELM_REACH: f64 = 1.2;
pub const PANEL_REACH: f64 = 1.4;
/// The repair aim (#343) reaches the pump box from about 1.8 m plus its half size; the host must
/// not refuse what the aim allows.
pub const PUMP_REACH: f64 = 2.2;
/// Where a guest first stands aboard: clear floor, out of reach of both stations.
pub const GUEST_START: DVec3 = DVec3::new(0.5, crate::cargo::FLOOR_Y + 0.02, 1.5);

/// A pose older than this (s) is not trusted: the peer went quiet.
pub const POSE_MAX_AGE_S: f64 = 1.0;
/// m in one tick: the host ship cannot fly this far (SCM boost tops out near 340 m/s); only a
/// retry moves it so.
pub const RETRY_JUMP_M: f64 = 200.0;
/// Cabin margin (m) a reported position may be outside the box and still count as aboard.
const CABIN_MARGIN: f64 = 0.3;
/// Remembered refusals, newest last (for logs and tests).
const LOG_CAP: usize = 64;

pub fn station_list() -> Vec<(StationId, DVec3, f64)> {
    vec![(StationId::Helm, HELM_POS, HELM_REACH), (StationId::PumpPanel, PUMP_PANEL_POS, PANEL_REACH), (StationId::Pump, PUMP_POS, PUMP_REACH)]
}

/// Marks the ship that carries the stations: the host's own ship on the host, the proxy of the
/// host's ship on a guest.
#[derive(Component)]
pub struct TrialShip;

/// The temporary furniture (a panel and a pump block) is on this ship.
#[derive(Component)]
struct Furnished;

/// One host-side verdict on a guest's request.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Verdict {
    pub slot: u32,
    pub ask: ReactorAsk,
    pub generation: u32,
    pub result: Result<(), Denied>,
}

#[derive(Resource, Default)]
pub struct RigState {
    seated_generation: Option<u32>,
    boarded_generation: Option<u32>,
    /// Guest: where the host's ship was last tick; a jump means the host started a new attempt.
    proxy_last: Option<DVec3>,
    generation: Option<u32>,
    /// Slot -> the snapshot counter at the last retry: only a newer snapshot proves the guest's
    /// place after the retry, until then its requests are `Denied::Stale`.
    floor: HashMap<u32, u32>,
    waiting: HashSet<u32>,
    armed: HashSet<u32>,
    /// Newest last, capped: what the host decided about guests' requests.
    pub log: Vec<Verdict>,
}

impl RigState {
    pub fn admitted(&self) -> usize {
        self.log.iter().filter(|v| v.result.is_ok()).count()
    }

    pub fn denied(&self, why: Denied) -> usize {
        self.log.iter().filter(|v| v.result == Err(why)).count()
    }

    fn record(&mut self, v: Verdict) {
        if self.log.len() >= LOG_CAP {
            self.log.remove(0);
        }
        self.log.push(v);
    }
}

/// The station a guest may use for this ask, `None` when a guest may not send it at all. Only
/// the trial's controls pass: pump mode and E-COOL at the panel. Debug faults, reset, eject,
/// breakers, set points and the rest stay with the host.
pub fn station_for(ask: &ReactorAsk) -> Option<StationId> {
    match ask {
        ReactorAsk::SetPumpMode(_) | ReactorAsk::EmergencyCool => Some(StationId::PumpPanel),
        _ => None,
    }
}

/// What `items_net_in` asks before it forwards a guest's reactor request.
#[derive(SystemParam)]
pub struct GuestGate<'w> {
    trial: Option<Res<'w, CrewTrial>>,
    stations: Option<Res<'w, TrialStations>>,
    poses: Option<Res<'w, CrewPoses>>,
    state: Option<ResMut<'w, RigState>>,
}

impl GuestGate<'_> {
    /// True when the host should forward `ask`. `slot` is the authenticated sender. Outside the
    /// trial (no `CrewTrial`) everything passes as before; inside it, a missing rig fails closed.
    pub fn reactor(&mut self, slot: u32, ask: &ReactorAsk) -> bool {
        let Some(trial) = self.trial.as_deref() else { return true };
        let result = match (&self.stations, &self.poses, &self.state) {
            (Some(stations), Some(poses), Some(state)) => judge(trial, stations, poses, state, slot, ask),
            _ => Err(Denied::NotPermitted),
        };
        let generation = trial.generation;
        if let Err(why) = result {
            info!("crew trial: slot {slot}'s {ask:?} refused: {why:?}");
        }
        if let Some(state) = self.state.as_deref_mut() {
            state.record(Verdict { slot, ask: *ask, generation, result });
        }
        result.is_ok()
    }

    /// The canister brake pull changes the reactor: during the trial only the host pulls it.
    pub fn pull(&mut self, slot: u32, host: u32) -> bool {
        let ok = self.trial.is_none() || slot == host;
        if !ok {
            info!("crew trial: slot {slot}'s canister pull refused: {:?}", Denied::NotPermitted);
        }
        ok
    }
}

/// The host's decision, pure: permitted control first, then retry staleness, then membership,
/// ship and reach through `TrialStations::authorize`.
pub fn judge(_trial: &CrewTrial, stations: &TrialStations, poses: &CrewPoses, state: &RigState, slot: u32, ask: &ReactorAsk) -> Result<(), Denied> {
    let station = station_for(ask).ok_or(Denied::NotPermitted)?;
    if state.waiting.contains(&slot) {
        return Err(Denied::Stale);
    }
    stations.authorize(poses, slot, station)
}

pub fn plugin(app: &mut App) {
    app.init_resource::<TrialStations>().init_resource::<CrewPoses>().init_resource::<RigState>();
    // After the network has read its packets (the snapshots are in), before the requests of this
    // tick are decided, so a request is judged against this tick's poses.
    app.add_systems(
        FixedUpdate,
        (host_tick, guest_tick)
            .run_if(resource_exists::<CrewTrial>)
            .after(crate::net_live::net_pre)
            .before(crate::items_net::items_net_in)
            .in_set(Fx::Input),
    );
}

fn is_client(net: &Option<Res<Net>>) -> bool {
    net.as_ref().is_some_and(|n| !n.cfg.host)
}

/// Child boxes only (no colliders: the standing room stays clear), drawn in a window.
fn furnish(commands: &mut Commands, ship: Entity) {
    let panel = Color::srgb(0.2, 0.55, 0.9);
    let pump = Color::srgb(0.9, 0.7, 0.15);
    commands.entity(ship).insert(Furnished).with_children(|c| {
        for (size, at, color) in [
            (Vec3::new(0.2, 0.9, 0.9), Vec3::new(1.85, 1.1, -1.4), panel),
            (Vec3::new(0.6, 0.7, 0.6), Vec3::new(-1.6, 0.65, 0.0), pump),
        ] {
            c.spawn((Transform::from_translation(at), Visibility::default(), ShipPart { size, color }));
        }
    });
}

/// Host (or solo): the trial ship, its stations, the seat, the wrench, and this tick's poses.
#[allow(clippy::too_many_arguments)]
fn host_tick(
    mut commands: Commands,
    trial: Res<CrewTrial>,
    time: Res<Time>,
    net: Option<Res<Net>>,
    mut items: ResMut<Items>,
    mut state: ResMut<RigState>,
    mut stations: ResMut<TrialStations>,
    mut poses: ResMut<CrewPoses>,
    mut players: Query<&mut Player>,
    mut ships: Query<(Entity, &mut Ship, &Rotation, Has<Furnished>, Option<&CabinShape>), Without<RemoteShip>>,
) {
    if is_client(&net) {
        return;
    }
    let (Ok(mut pl), Ok((ship_e, mut ship, rot, furnished, shape))) = (players.single_mut(), ships.single_mut()) else { return };
    let net = net.as_deref();
    if !furnished {
        furnish(&mut commands, ship_e);
        commands.entity(ship_e).insert(TrialShip);
    }
    if stations.ship != Some(ship_e) || stations.stations != station_list() {
        stations.ship = Some(ship_e);
        stations.stations = station_list();
    }

    // A retry (the integration bumps the generation): everything a guest did before it is
    // stale until its next snapshot proves where it stands now.
    let generation = trial.generation;
    if state.generation != Some(generation) {
        if state.generation.is_some() {
            state.floor.clear();
            state.waiting.clear();
            for slot in net.map(|n| n.peer_slots()).unwrap_or_default() {
                if let Some(cp) = net.and_then(|n| n.cabin_pose_of(slot)) {
                    state.floor.insert(slot, cp.seq);
                    state.waiting.insert(slot);
                }
            }
        }
        state.generation = Some(generation);
    }

    // The pilot starts seated at the helm, also solo (same steps as using the seat).
    if state.seated_generation != Some(generation) {
        state.seated_generation = Some(generation);
        pl.ship = Some(ship_e);
        pl.seated = true;
        pl.w.pos = HELM_POS;
        pl.w.halt();
        pl.cabin_up = DVec3::Y;
        pl.view_up = rot.0.wide() * DVec3::Y;
        ship.piloted = true;
        if ship.parked {
            ship.parked = false;
            commands.entity(ship_e).insert(RigidBody::Dynamic);
        }
    }

    let peers = net.map(|n| n.peer_slots()).unwrap_or_default();

    // Disconnect cleanup: what the rig keeps per slot goes when the slot leaves.
    state.floor.retain(|s, _| peers.contains(s));
    state.waiting.retain(|s| peers.contains(s));
    state.armed.retain(|s| peers.contains(s) || *s == host_slot(net));

    // Poses: the host's own walker and every guest's last snapshot, never a request's claim.
    let mut aboard = Vec::new();
    if pl.ship == Some(ship_e) && pl.w.pos.is_finite() {
        aboard.push((host_slot(net), pl.w.pos));
    }
    for &slot in &peers {
        let Some(cp) = net.and_then(|n| n.cabin_pose_of(slot)) else { continue };
        if !cp.pos.is_finite() || cp.age_s > POSE_MAX_AGE_S || !in_cabin(shape, cp.pos, CABIN_MARGIN) {
            continue;
        }
        if state.waiting.contains(&slot) {
            if state.floor.get(&slot).is_some_and(|f| cp.seq > *f) {
                state.waiting.remove(&slot);
                state.floor.remove(&slot);
            } else {
                continue;
            }
        }
        aboard.push((slot, cp.pos));
    }
    if poses.aboard != aboard {
        poses.aboard = aboard;
    }

    // A wrench for every crew member aboard (the host's inventory is the item authority).
    if net.is_none() || items.role == Role::Host {
        let now = time.elapsed_secs_f64();
        for slot in std::iter::once(host_slot(net)).chain(peers.iter().copied()) {
            if state.armed.contains(&slot) {
                continue;
            }
            if items.host.inventory(slot).count("wrench") == 0 {
                let Some(def) = items.defs.get("wrench").cloned() else { continue };
                if items.give(now, slot, def.stack_of(1)).is_err() {
                    continue; // no room yet: tried again next tick
                }
            }
            state.armed.insert(slot);
        }
    }
}

fn host_slot(net: Option<&Net>) -> u32 {
    net.map_or(LOCAL, |n| n.cfg.slot)
}

/// Guest: the host's ship is the cabin to start in. The own ship stays parked where it is.
#[allow(clippy::too_many_arguments)]
fn guest_tick(
    mut commands: Commands,
    trial: Res<CrewTrial>,
    net: Option<Res<Net>>,
    mut state: ResMut<RigState>,
    mut stations: ResMut<TrialStations>,
    mut players: Query<&mut Player>,
    ships: Query<(&Position, &Rotation, Has<Furnished>), With<RemoteShip>>,
) {
    let Some(net) = net.as_deref().filter(|n| !n.cfg.host && n.connected()) else { return };
    let (Ok(mut pl), Some(proxy)) = (players.single_mut(), net.proxy_of(1)) else { return };
    let Ok((pos, rot, furnished)) = ships.get(proxy) else { return };
    // The guest does not hear of the host's retry (no wire change), but it sees the ship jump
    // back to the start: board again at the start spot, before the walker steps in the moved
    // cabin (a jump of kilometres would throw it out).
    let jumped = state.proxy_last.is_some_and(|p| p.distance(pos.0) > RETRY_JUMP_M);
    state.proxy_last = Some(pos.0);
    if jumped {
        state.boarded_generation = None;
    }
    if !furnished {
        furnish(&mut commands, proxy);
        commands.entity(proxy).insert(TrialShip);
    }
    // The guest's own aim (panel, pump) needs the stations on the proxy; the host still decides.
    if stations.ship != Some(proxy) || stations.stations != station_list() {
        stations.ship = Some(proxy);
        stations.stations = station_list();
    }
    if state.boarded_generation != Some(trial.generation) {
        state.boarded_generation = Some(trial.generation);
        pl.ship = Some(proxy);
        pl.seated = false;
        pl.w.pos = GUEST_START;
        pl.w.halt();
        pl.w.forward = DVec3::NEG_Z;
        pl.pitch = 0.0;
        pl.cabin_up = DVec3::Y;
        pl.view_up = rot.0.wide() * DVec3::Y;
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ship::cabin_contains;
    use item_core::wire::{PumpMode, ReactorFault};

    fn world(at: Option<(u32, DVec3)>) -> (CrewTrial, TrialStations, CrewPoses, RigState) {
        let st = TrialStations { ship: None, stations: station_list() };
        let poses = CrewPoses { aboard: at.into_iter().collect() };
        (CrewTrial::default(), st, poses, RigState::default())
    }

    #[test]
    fn only_the_panels_controls_are_a_guests() {
        for a in [ReactorAsk::Trigger(ReactorFault::PumpBreak), ReactorAsk::Trigger(ReactorFault::Fire), ReactorAsk::Reset, ReactorAsk::Press(0), ReactorAsk::Press(1), ReactorAsk::SetPower(false), ReactorAsk::SetThrottle(0.0), ReactorAsk::SetBreaker(item_core::wire::BreakerGroup::Engines, false), ReactorAsk::SetManual(true)] {
            assert_eq!(station_for(&a), None, "{a:?}");
        }
        assert_eq!(station_for(&ReactorAsk::SetPumpMode(PumpMode::Low)), Some(StationId::PumpPanel));
        assert_eq!(station_for(&ReactorAsk::EmergencyCool), Some(StationId::PumpPanel));
    }

    #[test]
    fn a_verdict_follows_the_ask_then_the_place() {
        let ask = ReactorAsk::SetPumpMode(PumpMode::Low);
        let (t, s, p, st) = world(Some((2, PUMP_PANEL_POS + DVec3::new(0.2, 0.0, 0.0))));
        assert_eq!(judge(&t, &s, &p, &st, 2, &ask), Ok(()));
        assert_eq!(judge(&t, &s, &p, &st, 3, &ask), Err(Denied::NotAboard));
        assert_eq!(judge(&t, &s, &p, &st, 2, &ReactorAsk::Reset), Err(Denied::NotPermitted));
        let (t, s, p, st) = world(Some((2, GUEST_START)));
        assert_eq!(judge(&t, &s, &p, &st, 2, &ask), Err(Denied::OutOfReach), "the start is out of reach");
        let (t, s, p, st) = world(Some((2, DVec3::new(f64::NAN, 0.0, 0.0))));
        assert_eq!(judge(&t, &s, &p, &st, 2, &ask), Err(Denied::OutOfReach));
    }

    #[test]
    fn a_guest_waiting_for_its_first_snapshot_after_a_retry_is_stale() {
        let ask = ReactorAsk::EmergencyCool;
        let (t, s, p, mut st) = world(Some((2, PUMP_PANEL_POS)));
        st.waiting.insert(2);
        assert_eq!(judge(&t, &s, &p, &st, 2, &ask), Err(Denied::Stale));
        st.waiting.clear();
        assert_eq!(judge(&t, &s, &p, &st, 2, &ask), Ok(()));
    }

    #[test]
    fn the_stations_are_a_short_walk_from_the_helm_and_the_start_is_clear() {
        for (id, at, reach) in station_list() {
            assert!(HELM_POS.distance(at) < 4.0, "{id:?} is a short walk from the helm");
            assert!(cabin_contains(at, 0.0), "{id:?} is inside the cabin");
            if id != StationId::Helm {
                assert!(GUEST_START.distance(at) > reach, "{id:?}: the guest starts out of reach");
            }
        }
    }
}
