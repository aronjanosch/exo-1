//! Deck rails and case condition in co-op (#391). The host runs the rail rules
//! (`grab_core::rails`) for a guest's ask, with the guest as the actor and everybody's walkers and
//! hands in the way, and tells every change of a spot (`crate_net`). A guest's bay, `Secured` and
//! `SecuredAt` mirror that, so prompt, latch, lamp and latch sound work as they do alone. A
//! guest's own F shows at once and goes back if the host says no.
use crate::cargo::{Crate, CrateInterp};
use crate::crate_net::{rot_of, send, CrateId, CrateNet, Mine};
use crate::grab::Grab;
use crate::items::{Items, Role};
use item_core::PlayerId;
use crate::net_live::Net;
use crate::restraint::{lock_case, rail_obstacles, rail_refusal_text, unlock_case, CaseImpact, Fragile, SecureRequest, SecureResult, Secured, SecuredAt, ShipRails};
use crate::ship::{RemoteShip, Ship};
use crate::walker::Player;
use bevy::math::DVec3;
use bevy::prelude::*;
use device_core::operate::{reach_margin, POSE_MAX_AGE_S};
use grab_core::rails::{DeckCase, RailRefusal, SpotState, UnlatchRefusal};
use item_core::cargo_wire::{CrateAsk, CrateNetId, CrateNews, CratePose, RailNo, SpotWire};
use item_core::wire::{self, ToHost};

/// A guest waits this long for the answer to a rail ask (s), then shows the host's state again.
const PENDING_S: f64 = 3.0;

/// Host: how long a secure that fails only because the case still moves is tried again (s). A case
/// just set down is let go to the host's physics and takes a few ticks to come to rest.
const SETTLE_WAIT_S: f64 = 0.6;

/// Host: a guest's secure waiting for its case to come to rest.
#[derive(Clone, Copy, Debug)]
struct Settling {
    slot: PlayerId,
    id: CrateNetId,
    since: f64,
}

/// A guest's own F the host has not answered yet.
#[derive(Clone, Copy, Debug)]
struct Pending {
    id: CrateNetId,
    spot: usize,
    want: SpotWire,
    /// Where the case was, for the way back.
    pos: DVec3,
    forward: DVec3,
    since: f64,
}

/// Guest: the spots as the host last said and the asks under way.
#[derive(Resource, Default)]
struct GuestRails {
    host: Vec<(SpotWire, Option<CratePose>)>,
    pending: Vec<Pending>,
}

pub fn plugin(app: &mut App) {
    use crate::phases::Fx;
    app.init_resource::<GuestRails>();
    app.add_systems(
        FixedUpdate,
        (host_asks, guest_rails).run_if(resource_exists::<Net>).after(crate::restraint::rails_step).before(crate::grab::grab_step).in_set(Fx::Cargo),
    );
}

fn refusal_of(r: RailRefusal) -> RailNo {
    match r {
        RailRefusal::NotInThisShip => RailNo::NotInThisShip,
        RailRefusal::InHands => RailNo::InHands,
        RailRefusal::AlreadySecured => RailNo::AlreadySecured,
        RailRefusal::Moving => RailNo::Moving,
        RailRefusal::NotOnDeck => RailNo::NotOnDeck,
        RailRefusal::NoSpot => RailNo::NoSpot,
        RailRefusal::Occupied => RailNo::Occupied,
        RailRefusal::JustReleased => RailNo::JustReleased,
        RailRefusal::TooBig => RailNo::TooBig,
        RailRefusal::TooFarOff => RailNo::TooFarOff,
        RailRefusal::OutOfReach => RailNo::OutOfReach,
        RailRefusal::Blocked => RailNo::Blocked,
    }
}

/// The text the host's own prompt would give for the same refusal.
pub fn rail_no_text(r: RailNo) -> &'static str {
    let rule = match r {
        RailNo::NotInThisShip => RailRefusal::NotInThisShip,
        RailNo::InHands => RailRefusal::InHands,
        RailNo::AlreadySecured => RailRefusal::AlreadySecured,
        RailNo::Moving => RailRefusal::Moving,
        RailNo::NotOnDeck => RailRefusal::NotOnDeck,
        RailNo::NoSpot => RailRefusal::NoSpot,
        RailNo::Occupied => RailRefusal::Occupied,
        RailNo::JustReleased => RailRefusal::JustReleased,
        RailNo::TooBig => RailRefusal::TooBig,
        RailNo::TooFarOff => RailRefusal::TooFarOff,
        RailNo::OutOfReach => RailRefusal::OutOfReach,
        RailNo::Blocked => RailRefusal::Blocked,
        RailNo::NotSecured => return "Not secured",
        RailNo::Unknown => return "The host does not see you there",
    };
    rail_refusal_text(rule)
}

/// Host: the clients' secure and release asks.
#[allow(clippy::too_many_arguments, clippy::type_complexity)]
fn host_asks(
    mut commands: Commands,
    time: Res<Time>,
    mut settling: Local<Vec<Settling>>,
    tuning: Res<crate::tuning::Tuning>,
    items: Res<Items>,
    grab: Res<Grab>,
    mut net: ResMut<Net>,
    mut cn: ResMut<CrateNet>,
    players: Query<&Player>,
    mut ships: Query<(Entity, &mut ShipRails), (With<Ship>, Without<RemoteShip>)>,
    mut crates: Query<(Entity, &CrateId, &mut Crate, &mut CrateInterp, Option<&mut Fragile>)>,
    mut results: MessageWriter<SecureResult>,
) {
    if items.role != Role::Host || (cn.rail_asks.is_empty() && settling.is_empty()) {
        return;
    }
    let now = time.elapsed_secs_f64();
    let new = std::mem::take(&mut cn.rail_asks);
    // Another ask for a case, or somebody's grab, ends the wait for it: answered first.
    let mut asks: Vec<(PlayerId, CrateAsk, Option<f64>)> = Vec::new();
    for w in std::mem::take(&mut *settling) {
        let held = cn.book.holder(w.id).is_some();
        let asked = new.iter().any(|(_, a)| matches!(a, CrateAsk::Secure { id } | CrateAsk::Unsecure { id } if *id == w.id));
        if held || asked {
            send(&mut net, Some(w.slot), CrateNews::RailRefused { id: w.id, why: if held { RailNo::InHands } else { RailNo::Moving } });
        } else {
            asks.push((w.slot, CrateAsk::Secure { id: w.id }, Some(w.since)));
        }
    }
    asks.extend(new.into_iter().map(|(slot, a)| (slot, a, None)));
    let Ok(pl) = players.single() else { return };
    let ship = ships.iter_mut().next();
    let Some((ship_e, mut rails)) = ship else {
        for (slot, ask, _) in asks {
            if let CrateAsk::Secure { id } | CrateAsk::Unsecure { id } = ask {
                send(&mut net, Some(slot), CrateNews::RailRefused { id, why: RailNo::Unknown });
            }
        }
        return;
    };
    for (slot, ask, waiting_since) in asks {
        let (CrateAsk::Secure { id } | CrateAsk::Unsecure { id }) = ask else { continue };
        let securing = matches!(ask, CrateAsk::Secure { .. });
        let found = crates.iter().find(|(_, i, ..)| i.0 == id).map(|(e, ..)| e);
        // The asker's feet as the host last heard them; outside the cabin it reaches nothing.
        let pose = net.walker_pose_of(slot).filter(|p| p.age_s <= POSE_MAX_AGE_S);
        let (Some(e), Some(pose)) = (found, pose) else {
            send(&mut net, Some(slot), CrateNews::RailRefused { id, why: RailNo::Unknown });
            continue;
        };
        let actor = if pose.aboard { pose.pos } else { DVec3::splat(f64::INFINITY) };
        let mut bay = rails.bay.clone();
        bay.reach_m += reach_margin(pose.age_s, tuning.walker.walk_speed);
        let held = grab.held.is_some_and(|h| h.crate_e == e) || cn.book.holder(id).is_some();
        let outcome = {
            let Ok((_, _, c, ..)) = crates.get(e) else { continue };
            if securing {
                let mut walkers: Vec<DVec3> = (pl.ship == Some(ship_e)).then_some(pl.w.pos).into_iter().collect();
                walkers.extend(net.peer_slots().into_iter().filter_map(|s| net.walker_pose_of(s)).filter(|p| p.aboard).map(|p| p.pos));
                let case = DeckCase { key: e.to_bits(), in_ship: c.ship == Some(ship_e), held, pos: c.body.pos, forward: c.body.forward, up: c.body.up, half: c.body.half, vel: c.body.vel };
                let obstacles = rail_obstacles(ship_e, e, &walkers, crates.iter().map(|(o, _, c, ..)| (o, c)));
                match bay.try_secure(case, actor, &obstacles) {
                    Ok(a) if rails.bay.apply_secure(&a) => Ok(Some(a)),
                    Ok(_) => Err(RailNo::AlreadySecured),
                    // Only the motion is in the way: tried again while the time lasts.
                    Err(RailRefusal::Moving) if now - waiting_since.unwrap_or(now) < SETTLE_WAIT_S && bay.try_secure(DeckCase { vel: DVec3::ZERO, ..case }, actor, &obstacles).is_ok() => {
                        if waiting_since.is_none() {
                            println!("crates: slot {slot}'s secure of {id} waits for it to rest");
                        }
                        settling.push(Settling { slot, id, since: waiting_since.unwrap_or(now) });
                        continue;
                    }
                    Err(r) => Err(refusal_of(r)),
                }
            } else {
                match bay.try_release(e.to_bits(), c.body.pos, actor) {
                    Ok(r) if rails.bay.apply_release(&r) => Ok(None),
                    Ok(_) | Err(UnlatchRefusal::NotSecured) => Err(RailNo::NotSecured),
                    Err(UnlatchRefusal::OutOfReach) => Err(RailNo::OutOfReach),
                }
            }
        };
        println!("crates: slot {slot} {} {id} -> {:?}", if securing { "secures" } else { "releases" }, outcome.as_ref().map(|_| "done"));
        match outcome {
            Err(why) => send(&mut net, Some(slot), CrateNews::RailRefused { id, why }),
            Ok(done) => {
                let Ok((_, _, mut c, mut interp, frag)) = crates.get_mut(e) else { continue };
                match done {
                    Some(a) => {
                        lock_case(&mut c, &mut interp, frag, a.pos, a.forward);
                        commands.entity(e).insert((Secured, SecuredAt { spot: a.spot, id: rails.bay.spots[a.spot].id.clone() }));
                        results.write(SecureResult::Secured(e));
                    }
                    None => {
                        unlock_case(&mut c, frag);
                        commands.entity(e).remove::<(Secured, SecuredAt)>();
                        results.write(SecureResult::Released(e));
                    }
                }
            }
        }
    }
}

/// Guest: its own F (at once, then asked), the host's word, conditions and hits.
#[allow(clippy::too_many_arguments, clippy::type_complexity)]
fn guest_rails(
    mut commands: Commands,
    time: Res<Time>,
    items: Res<Items>,
    grab: Res<Grab>,
    mut net: ResMut<Net>,
    mut cn: ResMut<CrateNet>,
    mut state: ResMut<GuestRails>,
    players: Query<&Player>,
    mut ships: Query<(Entity, &mut ShipRails), With<Ship>>,
    mut crates: Query<(Entity, &CrateId, &mut Crate, &mut CrateInterp, Option<&mut Fragile>, Has<Secured>)>,
    mut requests: MessageReader<SecureRequest>,
    mut results: MessageWriter<SecureResult>,
    mut hits: MessageWriter<CaseImpact>,
    mut gp: ResMut<crate::gameplay::Gameplay>,
) {
    if items.role != Role::Client {
        requests.clear();
        return;
    }
    let now = time.elapsed_secs_f64();
    // A hit is emitted when the picture gets there, and the damage shows with it.
    let playout = net.connected().then(|| net.playout_time());
    cn.impacts.retain(|&(id, speed, frame, pos, t, condition)| {
        if !playout.is_some_and(|p| p >= t) {
            return playout.is_some();
        }
        if let Some((case, _, mut c, ..)) = crates.iter_mut().find(|(_, i, ..)| i.0 == id) {
            c.condition = condition;
            hits.write(CaseImpact { case, id: Some(id), speed, mass: c.body.mass, frame, pos: DVec3::from_array(pos), condition });
        }
        false
    });
    // The condition is the host's; its latest word already counts the hits still to come.
    for (_, id, mut c, ..) in &mut crates {
        if let Some(cond) = cn.conditions.get(&id.0)
            && c.condition != *cond
            && !cn.impacts.iter().any(|i| i.0 == id.0)
        {
            c.condition = *cond;
        }
    }

    let Some((ship_e, mut rails)) = ships.iter_mut().next() else {
        requests.clear();
        cn.spot_news.clear();
        return;
    };
    state.host.resize(rails.bay.spots.len(), (SpotWire::Free, None));
    let state = &mut *state;

    // --- The host's word.
    for n in std::mem::take(&mut cn.spot_news) {
        match n {
            CrateNews::Spot { spot, state: s, at, .. } => {
                let i = spot as usize;
                if i < state.host.len() {
                    state.host[i] = (s, at);
                    state.pending.retain(|p| !(p.spot == i && p.want == s));
                }
            }
            CrateNews::RailRefused { id, why } => {
                crate::starter_ship::mechanisms::toast(&mut gp, "crates.rail_refused", rail_no_text(why).into());
                let Some(k) = state.pending.iter().position(|p| p.id == id) else { continue };
                let p = state.pending.remove(k);
                if let Some((e, _, mut c, mut interp, _, _)) = crates.iter_mut().find(|(_, i, ..)| i.0 == id)
                    && matches!(p.want, SpotWire::Secured(_))
                {
                    // Back where it was before it squared up.
                    c.body.pos = p.pos;
                    c.body.forward = p.forward;
                    c.locked = false;
                    interp.prev = (c.body.pos, c.body.rot());
                    interp.curr = interp.prev;
                    if rails.bay.state[p.spot] == SpotState::Secured(e.to_bits()) {
                        rails.bay.state[p.spot] = SpotState::Free;
                        commands.entity(e).remove::<(Secured, SecuredAt)>();
                        results.write(SecureResult::Released(e));
                    }
                }
            }
            _ => {}
        }
    }
    state.pending.retain(|p| now - p.since <= PENDING_S);

    // --- Own F: shown now, asked, decided by the host.
    let walker = players.single().ok().and_then(|pl| (pl.ship == Some(ship_e)).then_some(pl.w.pos));
    let actor = walker.unwrap_or(DVec3::splat(f64::INFINITY));
    let own_held = grab.held.map(|h| h.crate_e);
    let carried = cn.mine.map(|m: Mine| m.id);
    for req in requests.read().copied().collect::<Vec<_>>() {
        match req {
            SecureRequest::Secure(e) => {
                let verdict = {
                    let Ok((_, id, c, ..)) = crates.get(e) else { continue };
                    // What this player has just let go is free, whatever the host has said so far.
                    let held = own_held == Some(e) || (carried != Some(id.0) && cn.book.holder(id.0).is_some_and(|p| p != items.me()));
                    let case = DeckCase { key: e.to_bits(), in_ship: c.ship == Some(ship_e), held, pos: c.body.pos, forward: c.body.forward, up: c.body.up, half: c.body.half, vel: c.body.vel };
                    let obstacles = rail_obstacles(ship_e, e, walker.as_slice(), crates.iter().map(|(o, _, c, ..)| (o, c)));
                    rails.bay.try_secure(case, actor, &obstacles).map(|a| (a, id.0, c.body.pos, c.body.forward))
                };
                let (a, id, pos, forward) = match verdict {
                    Err(r) => {
                        results.write(SecureResult::RailRefused(e, r));
                        continue;
                    }
                    Ok(v) => v,
                };
                if !rails.bay.apply_secure(&a) {
                    continue;
                }
                let Ok((_, _, mut c, mut interp, frag, _)) = crates.get_mut(e) else { continue };
                lock_case(&mut c, &mut interp, frag, a.pos, a.forward);
                commands.entity(e).insert((Secured, SecuredAt { spot: a.spot, id: rails.bay.spots[a.spot].id.clone() }));
                results.write(SecureResult::Secured(e));
                state.pending.push(Pending { id, spot: a.spot, want: SpotWire::Secured(id), pos, forward, since: now });
                net.send_reliable(None, &wire::encode(&ToHost::Crate(CrateAsk::Secure { id })));
            }
            SecureRequest::Release(e) => {
                let Ok((_, id, mut c, _, frag, _)) = crates.get_mut(e) else { continue };
                let r = match rails.bay.try_release(e.to_bits(), c.body.pos, actor) {
                    Err(r) => {
                        results.write(SecureResult::UnlatchRefused(e, r));
                        continue;
                    }
                    Ok(r) => r,
                };
                if !rails.bay.apply_release(&r) {
                    continue;
                }
                let (id, pos, forward) = (id.0, c.body.pos, c.body.forward);
                unlock_case(&mut c, frag);
                commands.entity(e).remove::<(Secured, SecuredAt)>();
                results.write(SecureResult::Released(e));
                state.pending.push(Pending { id, spot: r.spot, want: SpotWire::Released(id), pos, forward, since: now });
                net.send_reliable(None, &wire::encode(&ToHost::Crate(CrateAsk::Unsecure { id })));
            }
        }
    }

    // --- Spots with nothing of this player's under way show what the host said.
    for i in 0..state.host.len() {
        if state.pending.iter().any(|p| p.spot == i) {
            continue;
        }
        let (want, at) = state.host[i];
        let shown = rails.bay.state[i];
        let find = |id: CrateNetId| crates.iter().find(|(_, x, ..)| x.0 == id).map(|(e, .., secured)| (e, secured));
        let (next, entity) = match want {
            SpotWire::Free => (SpotState::Free, None),
            SpotWire::Secured(id) => match find(id) {
                Some(x) => (SpotState::Secured(x.0.to_bits()), Some(x)),
                None => continue, // not spawned yet
            },
            SpotWire::Released(id) => match find(id) {
                Some(x) => (SpotState::Released(x.0.to_bits()), Some(x)),
                None => (SpotState::Free, None),
            },
        };
        let settled = matches!(next, SpotState::Secured(_)) && entity.is_some_and(|x| x.1);
        if shown == next && (settled || !matches!(next, SpotState::Secured(_))) {
            continue;
        }
        // Whatever the spot showed as locked and is not to be, lets go.
        if let SpotState::Secured(k) = shown
            && shown != next
        {
            let e = Entity::from_bits(k);
            if let Ok((_, _, mut c, _, frag, _)) = crates.get_mut(e) {
                unlock_case(&mut c, frag);
                commands.entity(e).remove::<(Secured, SecuredAt)>();
                results.write(SecureResult::Released(e));
            }
        }
        if let (SpotState::Secured(_), Some((e, _)), Some(at)) = (next, entity, at)
            && let Ok((_, _, mut c, mut interp, frag, _)) = crates.get_mut(e)
        {
            let rot = rot_of(at.rot);
            c.ship = Some(ship_e);
            c.planet = None;
            lock_case(&mut c, &mut interp, frag, DVec3::from_array(at.pos), rot * DVec3::NEG_Z);
            commands.entity(e).insert((Secured, SecuredAt { spot: i, id: rails.bay.spots[i].id.clone() }));
            if shown != next {
                results.write(SecureResult::Secured(e));
            }
        }
        rails.bay.state[i] = next;
    }
}
