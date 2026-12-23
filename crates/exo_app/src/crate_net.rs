//! Cargo crates on the network (#332), the same model as loose items: the host owns them.
//!
//! - Every crate on the host gets a stable `CrateId` (`grab_core::holders` hands them out, never
//!   twice). The host tells the clients: `Spawn` (kind, tub rack, pose, holder), `Despawn`, a
//!   pose datagram stream while a crate moves (ids tagged with `CRATE_KEY`, at the snapshot rate)
//!   and one `Rest` when it stops. A late joiner gets a `Spawn` for each crate.
//! - A client's copy is a picture (`LooseView`, no physics here): `crate_views` poses it from the
//!   track of the host's stream, in the frame the host named (a planet, or a ship's cabin).
//! - Carrying: whoever holds a crate drives it. The host's own hold runs as before; a client asks
//!   (`CrateAsk::Take`), starts carrying at once (its copy becomes a simulated body again, hold
//!   force and all) and streams the pose to the host. The host's book (`Holders`) lets one
//!   player hold at a time, first ask wins; a refusal rolls the client back. On the host a crate
//!   a client holds is a view too (`RemoteHeld`), posed from the client's stream and relayed to the
//!   others. Letting go sends the last pose and velocity (`Release`); the host's physics takes
//!   over, and the client keeps the crate where it let go until the host's word (`Held` with no
//!   holder, at host time `t`) is past the playout time (`Handback`).
//! - A copy is solid where the host's crate is: a kinematic collider (`ViewCollider`, a separate entity
//!   so the crate's own physics parts are never touched) follows the posed copy while it is near the
//!   walker and outside. A crate this process carries has none (it is a body itself, and the walker
//!   ignores the one in its hands).
//! - A holder who leaves frees the crate.
//! - No request is its own proof (#391): the host checks a take, the carried poses and the release
//!   against where it knows the asker to be (`grab_core::crew`). A crate released in the host's own
//!   cabin goes on there under the host's physics. Cases also carry their look, condition and rail
//!   spot (`crate_rails`).
//!
//! Not covered: crates in a client's own cabin (the host cannot simulate another ship's frame:
//! a crate set down there stays where it was set), and a client holding a crate in another
//! player's cabin (the grab does not work there anyway).
use crate::precision::Wide;
use crate::avian_crates::BodyParts;
use crate::restraint::{CaseKind, CaseLook, Fragile, Secured, ShipRails, Sturdy, SETDOWN_WINDOW_S};
use crate::starter_ship::cargo::TrialCase;
use crate::cargo::{crate_bundle, Crate, Crates};
use crate::env::PlanetRes;
use crate::grab::Grab;
use crate::items::{Items, LooseItem, Role};
use crate::items_net::{body_frame, LooseView, RemoteBodies};
use avian3d::prelude::*;
use crate::net_live::Net;
use crate::ore_tub::Tub;
use crate::ship::{RemoteShip, Ship};
use crate::walker::EYE_HEIGHT;
use bevy::ecs::system::SystemParam;
use device_core::operate::{reach_margin, POSE_MAX_AGE_S};
use grab_core::crew::{self, Denial};
use grab_core::fragility::ImpactMeter;
use bevy::math::{DQuat, DVec2, DVec3};
use bevy::prelude::*;
use grab_core::holders::Holders;
use grab_core::rails::SpotState;
use item_core::cargo_wire::{key, unkey, CaseClass, CaseInfo, CrateAsk, CrateNetId, CrateNews, CratePose, SpotWire, TakeNo};
use item_core::wire::{self, ToClient, ToHost};
use item_core::{FrameRef, Placement, PlayerId};
use net_core::loose::{BodyState, Pose};
use std::collections::{HashMap, HashSet};

/// The host's slot.
const HOST: PlayerId = crate::items::LOCAL;
/// A client gives up waiting for the host's word after a let-go (s).
const HANDBACK_TIMEOUT: f64 = 3.0;

pub fn plugin(app: &mut App) {
    use crate::phases::Fx;
    app.init_resource::<CrateNet>();
    app.add_systems(FixedUpdate, crate_ids.in_set(Fx::Input));
    app.add_systems(FixedUpdate, crate_net_in.run_if(resource_exists::<Net>).after(crate::items_net::items_net_in).in_set(Fx::Input));
    // Before the restraint: it takes `Grab::set_down`, and the rails must see this tick's holds.
    app.add_systems(FixedUpdate, crate_holds.run_if(resource_exists::<Net>).before(crate::restraint::restraint_step).before(crate::grab::grab_step).in_set(Fx::Cargo));
    app.add_systems(FixedUpdate, crate_views.run_if(resource_exists::<Net>).in_set(Fx::Cargo));
    app.add_systems(FixedUpdate, view_colliders.run_if(resource_exists::<Net>).after(crate_views).after(crate_holds).after(crate::grab::grab_step).in_set(Fx::Cargo));
    app.add_systems(FixedUpdate, cabin_solids.in_set(Fx::Effects));
    crate::crate_rails::plugin(app);
    app.add_systems(FixedLast, crate_net_out.run_if(resource_exists::<Net>).after(crate::avian_crates::avian_post).before(crate::net_live::net_channels));
}

/// A cargo crate's id, given by the host.
#[derive(Component, Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct CrateId(pub CrateNetId);

/// Host: a client holds this crate. It is not simulated here; its pose is the client's stream.
#[derive(Component, Clone, Copy, Debug)]
pub struct RemoteHeld(pub PlayerId);

/// Client: let go of this crate; it stays where it was let go until the host's word is past.
#[derive(Component, Clone, Copy, Debug)]
pub struct Handback {
    /// Host time of the host's word (`Held` with no holder), once it came.
    pub until: Option<f64>,
    pub since: f64,
}

#[derive(Clone, Copy, Debug)]
pub struct Mine {
    pub id: CrateNetId,
    pub entity: Entity,
    /// The host said yes.
    pub confirmed: bool,
}

#[derive(Resource, Default)]
pub struct CrateNet {
    /// Host: the book. Client: what the host last said about each crate.
    pub book: Holders,
    /// Asks from the clients (host) and news from the host (client), put here by `items_net_in`.
    pub asks: Vec<(PlayerId, CrateAsk)>,
    pub news: Vec<CrateNews>,
    pub new_peers: Vec<PlayerId>,
    pub left_peers: Vec<PlayerId>,
    /// Client: the crate this client carries (or has asked for).
    pub mine: Option<Mine>,
    /// Client: the crates the host refused (for tests and the log).
    pub refused: Vec<CrateNetId>,
    announced: HashSet<CrateNetId>,
    moving: HashSet<CrateNetId>,
    client_ready: bool,
    /// Host: the clients' secure and release asks, for `crate_rails`.
    pub rail_asks: Vec<(PlayerId, CrateAsk)>,
    /// Client: the host's word on the spots and refusals, for `crate_rails`.
    pub(crate) spot_news: Vec<CrateNews>,
    /// Client: the condition the host last said per crate.
    pub(crate) conditions: HashMap<CrateNetId, f64>,
    /// Client: hits to emit once the picture is there: (id, speed, frame, pos, host time, condition).
    /// Host: hits to tell.
    pub(crate) impacts: Vec<(CrateNetId, f64, FrameRef, [f64; 3], f64, f64)>,
    /// Cases somebody else set down, not yet shown: (id, host time).
    pub(crate) set_downs: Vec<(CrateNetId, f64)>,
    /// Client: the host's catches (`CrateNews::CaseCaught`) not yet shown.
    pub(crate) catches: Vec<CrateNews>,
    /// Client: own catches told with the key press, whose news from the host is still to come.
    pub(crate) own_caught: Vec<CrateNetId>,
    /// Client: touchdowns of the host's ship not yet shown: (sink m/s, host time).
    pub(crate) touchdowns: Vec<(f64, f64)>,
    /// Host: what was last told about the rail spots and the conditions.
    told_spots: Vec<SpotWire>,
    told_condition: HashMap<CrateNetId, f64>,
}

pub(crate) fn rot_of(q: [f64; 4]) -> DQuat {
    let q = DQuat::from_xyzw(q[0], q[1], q[2], q[3]);
    if q.is_finite() && q.length_squared() > 0.5 { q.normalize() } else { DQuat::IDENTITY }
}

pub(crate) fn pose_of(c: &Crate, frame: FrameRef) -> CratePose {
    let r = c.body.rot();
    CratePose { frame, pos: c.body.pos.to_array(), vel: c.body.vel.to_array(), rot: [r.x, r.y, r.z, r.w] }
}

fn placement_of(p: &CratePose) -> Placement {
    let fwd = rot_of(p.rot) * DVec3::NEG_Z;
    Placement { frame: p.frame, pos: p.pos, vel: p.vel, forward: fwd.to_array() }
}

/// The frame a crate of this process is posed in on the wire.
pub(crate) fn frame_of(c: &Crate, own: u32, planet: &PlanetRes, remotes: &Query<&RemoteShip>) -> FrameRef {
    match c.ship {
        Some(e) => FrameRef::Ship(remotes.get(e).map_or(own, |r| r.owner)),
        None => FrameRef::Planet(planet.id.0 as u32),
    }
}

/// The host numbers every crate that appears (a client's copies come with the host's number).
pub fn crate_ids(mut commands: Commands, mut cn: ResMut<CrateNet>, items: Res<Items>, new: Query<Entity, (Added<Crate>, Without<CrateId>, Without<LooseItem>)>) {
    if items.role == Role::Client {
        return;
    }
    for e in &new {
        commands.entity(e).insert(CrateId(cn.book.register()));
    }
}

pub(crate) fn send(net: &mut Net, to: Option<PlayerId>, n: CrateNews) {
    net.send_reliable(to, &wire::encode(&ToClient::Crate(n)));
}

/// Takes a crate back from a client's hold on the host: resumes its physics at `at` on the
/// planet or in the host's own cabin (`own`), or leaves it where it is when it is posed in a
/// client's cabin (the host cannot simulate that). Returns the pose it now has.
fn host_let_go(commands: &mut Commands, e: Entity, c: &mut Crate, at: CratePose, planet: &PlanetRes, own: Option<Entity>, now: f64, bodies: &mut RemoteBodies, id: CrateNetId, t: f64) -> CratePose {
    commands.entity(e).remove::<RemoteHeld>();
    let ship = match at.frame {
        FrameRef::Planet(n) if n == planet.id.0 as u32 => Some(None),
        FrameRef::Ship(n) if n == HOST => own.map(Some),
        _ => None,
    };
    let Some(ship) = ship else {
        c.body.vel = DVec3::ZERO;
        c.body.asleep = true;
        let rot = c.body.rot();
        let at = CratePose { vel: [0.0; 3], rot: [rot.x, rot.y, rot.z, rot.w], ..at };
        bodies.tracks.entry(key(id)).or_default().push(Pose { t, frame: crate::items_net::body_frame(at.frame), pos: DVec3::from_array(at.pos), vel: DVec3::ZERO, rot });
        return at;
    };
    let rot = rot_of(at.rot);
    c.ship = ship;
    c.planet = None;
    c.body.pos = DVec3::from_array(at.pos);
    c.body.vel = DVec3::from_array(at.vel);
    c.body.forward = rot * DVec3::NEG_Z;
    c.body.up = rot * DVec3::Y;
    c.body.wake();
    // A flag from before the take would count it as at rest until the first physics step.
    c.body.grounded = false;
    c.touched = Some(now);
    commands.entity(e).remove::<LooseView>();
    at
}

/// The ships of this process, to compare places given in different frames.
#[derive(SystemParam)]
pub struct Frames<'w, 's> {
    planet: Res<'w, PlanetRes>,
    ships: Query<'w, 's, (Entity, &'static Position, &'static Rotation, Option<&'static RemoteShip>), Or<(With<Ship>, With<RemoteShip>)>>,
}

impl Frames<'_, '_> {
    pub fn own(&self) -> Option<Entity> {
        self.ships.iter().find(|s| s.3.is_none()).map(|s| s.0)
    }

    /// Host: `pos` of `frame` in the world.
    fn world(&self, net: &Net, frame: FrameRef, pos: DVec3) -> Option<DVec3> {
        match frame {
            FrameRef::Planet(n) => (n == self.planet.id.0 as u32).then_some(pos),
            FrameRef::Ship(n) => {
                let e = if n == HOST { self.own() } else { net.proxy_of(n) };
                e.and_then(|e| self.ships.get(e).ok()).map(|(_, p, r, _)| p.0 + r.0.wide() * pos)
            }
        }
    }

    /// Host: the eye of `slot` in the world as the host knows it, and the margin its age is
    /// worth. None when it does not know.
    fn eye(&self, net: &Net, slot: PlayerId, walk_speed: f64) -> Option<(DVec3, f64)> {
        let (ship, p) = net.walker_frame_of(slot)?;
        if p.age_s > POSE_MAX_AGE_S {
            return None;
        }
        let frame = ship.map_or(FrameRef::Planet(self.planet.id.0 as u32), FrameRef::Ship);
        Some((self.world(net, frame, p.pos + p.up * EYE_HEIGHT)?, reach_margin(p.age_s, walk_speed)))
    }
}

pub(crate) fn case_kind(c: CaseClass) -> CaseKind {
    match c {
        CaseClass::Instrument => CaseKind::Instrument,
        CaseClass::Hardware => CaseKind::Hardware,
    }
}

fn take_text(why: TakeNo) -> &'static str {
    match why {
        TakeNo::Gone => "It is gone",
        TakeNo::Secured => "Release it first",
        TakeNo::Taken => "Somebody else has it",
        TakeNo::HandsFull => "Your hands are full",
        TakeNo::OutOfReach => "Too far away",
        TakeNo::Unknown => "The host does not see you there",
    }
}

#[allow(clippy::too_many_arguments, clippy::type_complexity)]
pub fn crate_net_in(
    mut commands: Commands,
    time: Res<Time>,
    mut net: ResMut<Net>,
    mut cn: ResMut<CrateNet>,
    items: Res<Items>,
    table: Res<Crates>,
    planet: Res<PlanetRes>,
    mut bodies: ResMut<RemoteBodies>,
    mut grab: ResMut<Grab>,
    mut crates: Query<(Entity, &CrateId, &mut Crate, Option<&Handback>, Has<Secured>, Option<&mut Fragile>), Without<LooseItem>>,
    remotes: Query<&RemoteShip>,
    frames: Frames,
    rails: Query<&ShipRails>,
    tuning: Res<crate::tuning::Tuning>,
    mut gp: ResMut<crate::gameplay::Gameplay>,
) {
    let cfg = &tuning.grab;
    let walk = tuning.walker.walk_speed;
    let now = time.elapsed_secs_f64();
    let cn = &mut *cn;
    match items.role {
        Role::Host => {
            for slot in std::mem::take(&mut cn.left_peers) {
                let t = net.server_now();
                for id in cn.book.player_left(slot) {
                    let Some((e, _, mut c, ..)) = crates.iter_mut().find(|(_, i, ..)| i.0 == id) else { continue };
                    // Where it was, at rest. A crate in the leaver's cabin goes with the ship.
                    let frame = frame_of(&c, HOST, &planet, &remotes);
                    let at = CratePose { vel: [0.0; 3], ..pose_of(&c, frame) };
                    if matches!(at.frame, FrameRef::Ship(n) if n != HOST) {
                        commands.entity(e).despawn();
                        continue;
                    }
                    let at = host_let_go(&mut commands, e, &mut c, at, &planet, frames.own(), now, &mut bodies, id, t);
                    send(&mut net, None, CrateNews::Held { id, by: None, at, t, set_down: false });
                }
            }
            for (slot, d) in net.take_peer_bodies() {
                let server = net.server_now();
                // Only the holder's poses count; the stamp is the client's estimate of host time, trusted within reason.
                let t = if (d.t - server).abs() < 2.0 { d.t } else { server };
                for s in &d.bodies {
                    let Some(id) = unkey(s.id).filter(|id| cn.book.holder(*id) == Some(slot)) else { continue };
                    // A carried case is in its holder's reach; a pose elsewhere is not taken.
                    let Some((_, _, c, ..)) = crates.iter().find(|(_, i, ..)| i.0 == id) else { continue };
                    let frame = match s.frame {
                        net_core::loose::BodyFrame::Planet(n) => FrameRef::Planet(n),
                        net_core::loose::BodyFrame::Ship(n) => FrameRef::Ship(n),
                    };
                    let near = frames.eye(&net, slot, walk).zip(frames.world(&net, frame, s.pos)).is_some_and(|((eye, margin), at)| crew::within(Some(eye), at, crew::hold_reach(cfg, c.body.half) + margin));
                    if near {
                        bodies.tracks.entry(s.id).or_default().push(Pose { t, ..Pose::of(t, s) });
                    }
                }
            }
            // A rail ask is decided later in the tick (`crate_rails`): what the same player asked
            // after it waits for the next one, so their asks are decided in the order made.
            let mut waiting: HashSet<PlayerId> = HashSet::new();
            for (slot, ask) in std::mem::take(&mut cn.asks) {
                if waiting.contains(&slot) {
                    cn.asks.push((slot, ask));
                    continue;
                }
                match ask {
                    CrateAsk::Take { id } => {
                        let Some((e, _, mut c, _, secured, _)) = crates.iter_mut().find(|(_, i, ..)| i.0 == id) else {
                            send(&mut net, Some(slot), CrateNews::Refused { id, why: TakeNo::Gone });
                            continue;
                        };
                        let secured = secured || rails.iter().any(|r| r.bay.spot_of(e.to_bits()).is_some());
                        let frame = frame_of(&c, HOST, &planet, &remotes);
                        let at = pose_of(&c, frame);
                        let eye = frames.eye(&net, slot, walk);
                        let pos = frames.world(&net, frame, c.body.pos);
                        let reach = crew::take_reach(cfg, c.body.half) + eye.map_or(0.0, |x| x.1);
                        if let Err(why) = crew::take(&mut cn.book, id, slot, secured, eye.map(|x| x.0).filter(|_| pos.is_some()), pos.unwrap_or(DVec3::ZERO), reach) {
                            println!("crates: slot {slot} may not take {id}: {why:?}");
                            let why = match why {
                                Denial::Gone => TakeNo::Gone,
                                Denial::Secured => TakeNo::Secured,
                                Denial::Taken(_) => TakeNo::Taken,
                                Denial::HandsFull => TakeNo::HandsFull,
                                Denial::OutOfReach => TakeNo::OutOfReach,
                                Denial::Unknown => TakeNo::Unknown,
                            };
                            send(&mut net, Some(slot), CrateNews::Refused { id, why });
                            continue;
                        }
                        c.body.asleep = false;
                        c.body.grounded = false;
                        c.touched = Some(now);
                        // Poses of an earlier carry would show it where it was then.
                        bodies.tracks.remove(&key(id));
                        commands.entity(e).remove::<BodyParts>().insert((RemoteHeld(slot), LooseView::new(placement_of(&at))));
                        let t = net.server_now();
                        send(&mut net, None, CrateNews::Held { id, by: Some(slot), at, t, set_down: false });
                    }
                    CrateAsk::Release { id, at, set_down } => {
                        if cn.book.holder(id) != Some(slot) {
                            continue;
                        }
                        cn.book.release(id, slot);
                        let Some((e, _, mut c, _, _, frag)) = crates.iter_mut().find(|(_, i, ..)| i.0 == id) else { continue };
                        let t = net.server_now();
                        // Where the holder's stream left it.
                        let stream = bodies.tracks.get(&key(id)).and_then(|tr| tr.last()).map(|p| {
                            let frame = match p.frame {
                                net_core::loose::BodyFrame::Planet(n) => FrameRef::Planet(n),
                                net_core::loose::BodyFrame::Ship(n) => FrameRef::Ship(n),
                            };
                            CratePose { frame, pos: p.pos.to_array(), vel: [0.0; 3], rot: [p.rot.x, p.rot.y, p.rot.z, p.rot.w] }
                        });
                        let last = stream.unwrap_or_else(|| CratePose { vel: [0.0; 3], ..pose_of(&c, frame_of(&c, HOST, &planet, &remotes)) });
                        let believed = at.sane()
                            && frames.eye(&net, slot, walk).zip(frames.world(&net, at.frame, DVec3::from_array(at.pos))).zip(frames.world(&net, last.frame, DVec3::from_array(last.pos)))
                                .is_some_and(|(((eye, margin), p), l)| crew::release_ok(Some(eye), p, l, crew::hold_reach(cfg, c.body.half) + margin));
                        if !believed {
                            println!("crates: slot {slot}'s release pose of {id} is not believed");
                        }
                        let at = if believed { at } else { last };
                        if set_down && let Some(mut f) = frag {
                            f.0.arm_setdown(SETDOWN_WINDOW_S);
                        }
                        let at = host_let_go(&mut commands, e, &mut c, at, &planet, frames.own(), now, &mut bodies, id, t);
                        send(&mut net, None, CrateNews::Held { id, by: None, at, t, set_down });
                        if set_down {
                            cn.set_downs.push((id, t));
                        }
                    }
                    ask @ (CrateAsk::Secure { .. } | CrateAsk::Unsecure { .. }) => {
                        waiting.insert(slot);
                        cn.rail_asks.push((slot, ask));
                    }
                }
            }
        }
        Role::Client => {
            if !cn.client_ready {
                // The crates this process made itself (level content) are the host's to put there.
                cn.client_ready = true;
                for (e, ..) in &crates {
                    commands.entity(e).despawn();
                }
                cn.book = Holders::default();
                cn.announced.clear();
            }
            let me = items.me();
            let mut have: HashMap<CrateNetId, Entity> = crates.iter().map(|(e, i, ..)| (i.0, e)).collect();
            for n in std::mem::take(&mut cn.news) {
                match n {
                    CrateNews::Spawn { id, size, rack, at, by, condition, case } => {
                        cn.book.learn(id, by);
                        cn.conditions.insert(id, condition);
                        if have.contains_key(&id) || table.0.get(&size).is_none() {
                            continue; // told twice (a rejoin), or a crate kind this build does not know
                        }
                        let p = placement_of(&at);
                        let mut e = commands.spawn((crate_bundle(&table.0, &size, None, DVec3::from_array(at.pos), DVec3::from_array(p.forward)), CrateId(id), LooseView::new(p)));
                        if let Some(rack) = rack {
                            e.insert(Tub { rack });
                        }
                        if let Some(case) = case {
                            e.insert(CaseLook { kind: case_kind(case.class) });
                            if case.fragile {
                                e.insert(Fragile(ImpactMeter::new(cfg.fragile)));
                            } else {
                                e.insert(Sturdy);
                            }
                            if let Some(name) = ["case_small", "case_medium"].into_iter().find(|n| *n == case.name) {
                                e.insert(TrialCase(name));
                            }
                        }
                        have.insert(id, e.id());
                    }
                    CrateNews::Despawn { id } => {
                        cn.book.forget(id);
                        cn.conditions.remove(&id);
                        bodies.tracks.remove(&key(id));
                        if let Some(e) = have.remove(&id) {
                            commands.entity(e).despawn();
                        }
                        if cn.mine.is_some_and(|m| m.id == id) {
                            cn.mine = None;
                            grab.release();
                        }
                    }
                    CrateNews::Rest { id, at, t } => {
                        bodies.tracks.entry(key(id)).or_default().push(Pose { t, frame: body_frame(at.frame), pos: DVec3::from_array(at.pos), vel: DVec3::ZERO, rot: rot_of(at.rot) });
                    }
                    CrateNews::Held { id, by, at, t, set_down } => {
                        // The own one was told when F was pressed.
                        if by.is_none() && set_down && cn.book.holder(id) != Some(me) {
                            cn.set_downs.push((id, t));
                        }
                        cn.book.learn(id, by);
                        match by {
                            Some(p) if p == me => {
                                if let Some(m) = cn.mine.as_mut().filter(|m| m.id == id) {
                                    m.confirmed = true;
                                }
                            }
                            Some(_) => {
                                // Someone else has it: if this client believed it had it, it did not.
                                if cn.mine.is_some_and(|m| m.id == id) {
                                    rollback(&mut commands, &mut cn.mine, &mut grab, &crates, me, &planet, &remotes);
                                }
                            }
                            None => {
                                bodies.tracks.entry(key(id)).or_default().push(Pose { t, frame: body_frame(at.frame), pos: DVec3::from_array(at.pos), vel: DVec3::from_array(at.vel), rot: rot_of(at.rot) });
                                if let Some(e) = have.get(&id)
                                    && let Ok((_, _, _, Some(h), ..)) = crates.get(*e)
                                {
                                    commands.entity(*e).insert(Handback { until: Some(t), since: h.since });
                                }
                            }
                        }
                    }
                    CrateNews::Refused { id, why } => {
                        cn.refused.push(id);
                        crate::starter_ship::mechanisms::toast(&mut gp, "crates.refused", take_text(why).into());
                        if cn.mine.is_some_and(|m| m.id == id) {
                            rollback(&mut commands, &mut cn.mine, &mut grab, &crates, me, &planet, &remotes);
                        }
                    }
                    CrateNews::Spot { state, at, t, spot } => {
                        // A secured or released case is shown where the host has it from then on.
                        if let (SpotWire::Secured(id) | SpotWire::Released(id), Some(at)) = (state, at) {
                            bodies.tracks.entry(key(id)).or_default().push(Pose { t, frame: body_frame(at.frame), pos: DVec3::from_array(at.pos), vel: DVec3::ZERO, rot: rot_of(at.rot) });
                        }
                        cn.spot_news.push(CrateNews::Spot { spot, state, at, t });
                    }
                    n @ CrateNews::RailRefused { .. } => cn.spot_news.push(n),
                    CrateNews::Impact { id, speed, frame, pos, t, condition } => {
                        cn.conditions.insert(id, condition);
                        cn.impacts.push((id, speed, frame, pos, t, condition));
                    }
                    CrateNews::Condition { id, condition } => {
                        cn.conditions.insert(id, condition);
                    }
                    n @ CrateNews::CaseCaught { .. } => cn.catches.push(n),
                    CrateNews::Touchdown { sink, t } => {
                        if sink.is_finite() && t.is_finite() {
                            cn.touchdowns.push((sink, t));
                        }
                    }
                }
            }
            // The handback is over once the host's word is past the playout time (or it never came).
            if net.connected() {
                let playout = net.playout_time();
                for (e, _, _, h, ..) in &crates {
                    if let Some(h) = h
                        && (h.until.is_some_and(|t| playout >= t) || now - h.since > HANDBACK_TIMEOUT)
                    {
                        commands.entity(e).remove::<Handback>();
                    }
                }
            }
        }
        Role::Local => {
            cn.asks.clear();
            cn.news.clear();
        }
    }
}

/// The host did not give the crate: the client lets go and shows the host's picture again.
#[allow(clippy::type_complexity)]
fn rollback(commands: &mut Commands, mine: &mut Option<Mine>, grab: &mut Grab, crates: &Query<(Entity, &CrateId, &mut Crate, Option<&Handback>, Has<Secured>, Option<&mut Fragile>), Without<LooseItem>>, me: u32, planet: &PlanetRes, remotes: &Query<&RemoteShip>) {
    let Some(m) = mine.take() else { return };
    if grab.held.is_some_and(|h| h.crate_e == m.entity) {
        grab.release();
    }
    if let Ok((_, _, c, ..)) = crates.get(m.entity) {
        let at = pose_of(c, frame_of(c, me, planet, remotes));
        commands.entity(m.entity).remove::<BodyParts>().insert(LooseView::new(placement_of(&at)));
    }
}

/// Keeps the hold of this process and the book in step. Host: the own hold goes into the book (a
/// refusal ends it, as a client's does); client: a hold starts an ask, a let-go a release.
#[allow(clippy::too_many_arguments)]
pub fn crate_holds(
    mut commands: Commands,
    time: Res<Time>,
    mut net: ResMut<Net>,
    mut cn: ResMut<CrateNet>,
    items: Res<Items>,
    planet: Res<PlanetRes>,
    mut bodies: ResMut<RemoteBodies>,
    mut grab: ResMut<Grab>,
    mut crates: Query<(Entity, &CrateId, &mut Crate), Without<LooseItem>>,
    remotes: Query<&RemoteShip>,
) {
    let now = time.elapsed_secs_f64();
    let cn = &mut *cn;
    let held = grab.held.and_then(|h| crates.get(h.crate_e).ok().map(|(e, i, _)| (e, i.0)));
    match items.role {
        Role::Host => {
            let in_book = cn.book.held_by(HOST);
            if held.map(|h| h.1) == in_book {
                return;
            }
            let t = net.server_now();
            if let Some(id) = in_book {
                cn.book.release(id, HOST);
                if let Some((e, _, c)) = crates.iter().find(|(_, i, _)| i.0 == id) {
                    let at = pose_of(c, frame_of(c, HOST, &planet, &remotes));
                    send(&mut net, None, CrateNews::Held { id, by: None, at, t, set_down: grab.set_down.contains(&e) });
                }
            }
            if let Some((e, id)) = held {
                match cn.book.ask(id, HOST) {
                    Ok(()) => {
                        let (_, _, c) = crates.get(e).unwrap();
                        let at = pose_of(c, frame_of(c, HOST, &planet, &remotes));
                        send(&mut net, None, CrateNews::Held { id, by: Some(HOST), at, t, set_down: false });
                    }
                    Err(_) => grab.release(),
                }
            }
        }
        Role::Client if net.connected() => {
            let me = items.me();
            match (cn.mine, held) {
                (None, Some((e, id))) => {
                    if cn.book.holder(id).is_some() {
                        grab.release(); // somebody has it already
                        return;
                    }
                    let Ok((_, _, mut c)) = crates.get_mut(e) else { return };
                    // Where the host's picture has it now, as the oldest pose of its track: a rollback shows it again (a crate that never moved has no other).
                    let at = pose_of(&c, frame_of(&c, me, &planet, &remotes));
                    bodies.tracks.entry(key(id)).or_default().push(Pose { t: 0.0, frame: body_frame(at.frame), pos: DVec3::from_array(at.pos), vel: DVec3::ZERO, rot: rot_of(at.rot) });
                    c.body.wake();
                    c.body.vel = DVec3::ZERO;
                    c.touched = Some(now);
                    // The copy is a body again: this process carries it.
                    commands.entity(e).remove::<(LooseView, Handback)>();
                    cn.mine = Some(Mine { id, entity: e, confirmed: false });
                    net.send_reliable(None, &wire::encode(&ToHost::Crate(CrateAsk::Take { id })));
                }
                (Some(m), h) if h.map(|h| h.1) != Some(m.id) => {
                    // Let go (set down, thrown, the hold broke): the last pose goes to the host.
                    cn.mine = None;
                    let Ok((_, _, c)) = crates.get(m.entity) else { return };
                    let at = pose_of(c, frame_of(c, me, &planet, &remotes));
                    let set_down = grab.set_down.contains(&m.entity);
                    net.send_reliable(None, &wire::encode(&ToHost::Crate(CrateAsk::Release { id: m.id, at, set_down })));
                    // The physics body goes with the hold: from here the host's word poses it.
                    commands.entity(m.entity).remove::<BodyParts>().insert((LooseView::new(placement_of(&at)), Handback { until: None, since: now }));
                }
                _ => {}
            }
        }
        _ => {}
    }
}

/// Poses the crates that are pictures here from the tracks of the stream: on a client every
/// crate it does not carry, on the host the ones a client carries.
#[allow(clippy::too_many_arguments, clippy::type_complexity)]
pub fn crate_views(
    net: Res<Net>,
    items: Res<Items>,
    bodies: Res<RemoteBodies>,
    ships: Query<Entity, (With<Ship>, Without<RemoteShip>)>,
    mut q: Query<(&CrateId, &mut LooseView, &mut Crate, &mut Visibility, Option<&RemoteHeld>, Option<&Handback>, Has<Secured>), Without<LooseItem>>,
) {
    if items.role == Role::Local || !net.connected() {
        return;
    }
    // A guest aboard the host's starter ship has no own one; its crates are still posed.
    let own = ships.iter().next();
    let (t, extrapolate, me) = (net.playout_time(), net.extrapolation(), items.me());
    for (id, mut view, mut c, mut vis, held, handback, secured) in &mut q {
        if handback.is_some() {
            continue; // stays where it was let go until the host's word is past
        }
        if secured && items.role == Role::Client {
            view.placed = true;
            continue; // fixed to the ship where `crate_rails` locked it
        }
        let pose = bodies.tracks.get(&key(id.0)).and_then(|tr| tr.sample_extrapolated(t, extrapolate)).map(|(p, _)| p);
        let (frame, pos, vel, rot) = match pose {
            Some(p) => (p.frame, p.pos, p.vel, p.rot),
            None => {
                let at = view.spawn;
                (body_frame(at.frame), DVec3::from_array(at.pos), DVec3::ZERO, DQuat::from_mat3(&bevy::math::DMat3::from_cols(DVec3::from_array(at.forward).cross(DVec3::Y).normalize_or(DVec3::X), DVec3::Y, -DVec3::from_array(at.forward).normalize_or(DVec3::NEG_Z))))
            }
        };
        let ship = match frame {
            net_core::loose::BodyFrame::Planet(_) => Some(None),
            net_core::loose::BodyFrame::Ship(n) if n == me => own.map(Some),
            net_core::loose::BodyFrame::Ship(n) => net.proxy_of(n).map(Some),
        };
        let Some(ship) = ship else {
            view.placed = false;
            continue;
        };
        view.placed = true;
        c.ship = ship;
        c.body.pos = pos;
        c.body.vel = vel;
        c.body.forward = rot * DVec3::NEG_Z;
        c.body.up = rot * DVec3::Y;
        // A crate a client carries is awake on the host, so the host streams it on to the others.
        c.body.asleep = held.is_none();
        let want = if view.placed { Visibility::Inherited } else { Visibility::Hidden };
        if *vis != want {
            *vis = want;
        }
    }
}

/// The solid stand-in of a crate copy (a picture otherwise): a kinematic body in world space that
/// follows the posed copy. Its own entity, so the crate's dynamic parts (when this process
/// carries it) never meet it.
#[derive(Component)]
pub struct ViewCollider(pub Entity);

/// Within this distance of the walker a copy gets its collider (m), as the host wakes crates (`avian_crates`).
const VIEW_SOLID_RADIUS: f64 = 40.0;

#[allow(clippy::too_many_arguments, clippy::type_complexity)]
pub fn view_colliders(
    mut commands: Commands,
    grab: Res<Grab>,
    players: Query<&crate::walker::Player>,
    ships: Query<(Entity, &Position, &Rotation), With<Ship>>,
    floors: Query<(&ChildOf, &Position, &Rotation, &ColliderTransform), With<crate::walker::CabinFloor>>,
    views: Query<(Entity, &Crate, &LooseView), (With<CrateId>, Without<LooseItem>)>,
    mut colliders: Query<(Entity, &ViewCollider, &mut Position, &mut Rotation, &mut LinearVelocity), (With<ViewCollider>, Without<Crate>, Without<Ship>, Without<crate::walker::CabinFloor>)>,
) {
    let Ok(pl) = players.single() else { return };
    let Some((ship_e, sp, sr)) = ships.iter().next() else { return };
    let wf = if pl.ship.is_some() { crate::walker::cabin_frame(ship_e, (sp, sr), &floors) } else { walker_core::Frame::IDENTITY };
    let walker = pl.world_pos(wf);
    let mut have: HashSet<Entity> = HashSet::new();
    for (e, vc, mut pos, mut rot, mut vel) in &mut colliders {
        let live = views.get(vc.0).ok().filter(|(ce, c, v)| v.placed && c.ship.is_none() && grab.held.is_none_or(|h| h.crate_e != *ce) && c.body.pos.distance(walker) < VIEW_SOLID_RADIUS);
        match live {
            Some((_, c, _)) => {
                have.insert(vc.0);
                pos.0 = c.body.pos;
                rot.0 = c.body.rot().as_quat();
                vel.0 = c.body.vel.as_vec3();
            }
            None => commands.entity(e).despawn(),
        }
    }
    for (e, c, v) in &views {
        if have.contains(&e) || !v.placed || c.ship.is_some() || grab.held.is_some_and(|h| h.crate_e == e) || c.body.pos.distance(walker) >= VIEW_SOLID_RADIUS {
            continue;
        }
        commands.spawn((
            ViewCollider(e),
            RigidBody::Kinematic,
            c.collider(),
            Position(c.body.pos),
            Rotation(c.body.rot().as_quat()),
            LinearVelocity(c.body.vel.as_vec3()),
            CollisionLayers::new(crate::Layer::Crate, [crate::Layer::World, crate::Layer::Ship, crate::Layer::Crate]),
        ));
    }
}

/// The solid stand-in of a crate in the shared cabin, which has no collider of its own: for the
/// walkers only (it touches no body).
#[derive(Component)]
pub struct CabinSolid(pub Entity);

/// Does a player with these feet (ship frame, upright) stand in the case?
fn stands_in(feet: DVec3, cfg: &walker_core::WalkerConfig, c: &Crate) -> bool {
    let (b, d) = (&c.body, c.body.rot().inverse() * (feet - c.body.pos));
    let out = DVec2::new((d.x.abs() - b.half.x).max(0.0), (d.z.abs() - b.half.z).max(0.0));
    out.length() < cfg.radius && d.y < b.half.y && d.y + cfg.height > -b.half.y
}

/// On the starter ship players meet the cabin's cases, alone as in co-op. Kinematic bodies posed in the
/// ship's body pose, which is where the walker finds the cabin's own colliders next tick. A case that
/// leaves the hands inside the player gets solid once the player is clear of it: solid at once it
/// would throw them half a metre in one tick.
#[allow(clippy::type_complexity)]
pub fn cabin_solids(
    mut commands: Commands,
    grab: Res<Grab>,
    players: Query<&crate::walker::Player>,
    ships: Query<(Entity, &Position, &Rotation), (With<Ship>, With<crate::cargo::CargoHull>)>,
    crates: Query<(Entity, &Crate), (With<CrateId>, Without<LooseItem>)>,
    mut solids: Query<(Entity, &CabinSolid, &mut Position, &mut Rotation), (Without<Ship>, Without<Crate>)>,
) {
    let Some((ship_e, sp, sr)) = ships.iter().next() else { return };
    let held = grab.held.map(|h| h.crate_e);
    let live = |e: Entity, c: &Crate| c.ship == Some(ship_e) && !c.item && held != Some(e);
    let pose = |c: &Crate| (sp.0 + sr.0.wide() * c.body.pos, sr.0.wide() * c.body.rot());
    let mut have: HashSet<Entity> = HashSet::new();
    for (e, solid, mut p, mut r) in &mut solids {
        match crates.get(solid.0).ok().filter(|(ce, c)| live(*ce, c)) {
            Some((_, c)) => {
                have.insert(solid.0);
                let (at, turned) = pose(c);
                (p.0, r.0) = (at, turned.as_quat());
            }
            None => commands.entity(e).despawn(),
        }
    }
    let own = players.single().ok().filter(|p| p.ship == Some(ship_e));
    let clear = |c: &Crate| own.is_none_or(|p| !stands_in(p.w.pos, &p.w.cfg, c));
    for (e, c) in crates.iter().filter(|(e, c)| live(*e, c) && !have.contains(e) && clear(c)) {
        let (p, r) = pose(c);
        commands.spawn((CabinSolid(e), RigidBody::Kinematic, c.collider(), Position(p), Rotation(r.as_quat()), CollisionLayers::new(crate::Layer::Crate, LayerMask::NONE)));
    }
}

#[allow(clippy::too_many_arguments, clippy::type_complexity)]
pub fn crate_net_out(
    time: Res<Time>,
    mut net: ResMut<Net>,
    mut cn: ResMut<CrateNet>,
    items: Res<Items>,
    table: Res<Crates>,
    planet: Res<PlanetRes>,
    crates: Query<(&CrateId, &Crate, Option<&Tub>, Option<&CaseLook>, Option<&TrialCase>, Has<Fragile>, Entity), Without<LooseItem>>,
    remotes: Query<&RemoteShip>,
    rails: Query<&ShipRails>,
    mut accum: Local<f64>,
) {
    if !net.connected() || items.role == Role::Local {
        return;
    }
    let cn = &mut *cn;
    *accum += time.delta_secs_f64();
    let period = 1.0 / net.cfg.rate;
    let due = *accum >= period;
    if due {
        *accum %= period;
    }
    let t = net.server_now();
    match items.role {
        Role::Host => {
            let own = HOST;
            let pose = |c: &Crate| pose_of(c, frame_of(c, own, &planet, &remotes));
            let spawn = |id: CrateNetId, c: &Crate, tub: Option<&Tub>, look: Option<&CaseLook>, name: Option<&TrialCase>, fragile: bool, by: Option<PlayerId>| CrateNews::Spawn {
                id,
                size: table.0.sizes[c.size].name.clone(),
                rack: tub.map(|t| t.rack),
                at: pose(c),
                by,
                condition: c.condition,
                // Only the starter trial's cargo: other modes' crates stay plain on a guest.
                case: look.zip(name).map(|(l, n)| CaseInfo { class: if l.kind == CaseKind::Instrument { CaseClass::Instrument } else { CaseClass::Hardware }, fragile, name: n.0.into() }),
            };
            // What each rail spot holds now, and where that case lies.
            let spots: Vec<(SpotWire, Option<CratePose>)> = rails.iter().next().map_or_else(Vec::new, |r| {
                r.bay.state.iter().map(|s| {
                    let (k, secured) = match *s {
                        SpotState::Free => return (SpotWire::Free, None),
                        SpotState::Secured(k) => (k, true),
                        SpotState::Released(k) => (k, false),
                    };
                    match crates.get(Entity::from_bits(k)) {
                        Ok((id, c, ..)) => (if secured { SpotWire::Secured(id.0) } else { SpotWire::Released(id.0) }, Some(pose(c))),
                        Err(_) => (SpotWire::Free, None),
                    }
                }).collect()
            });
            cn.told_spots.resize(spots.len(), SpotWire::Free);
            // A client that joined gets every crate where it is, and what the spots hold.
            for slot in std::mem::take(&mut cn.new_peers) {
                for (id, c, tub, look, name, fragile, _) in &crates {
                    send(&mut net, Some(slot), spawn(id.0, c, tub, look, name, fragile, cn.book.holder(id.0)));
                }
                for (i, (state, at)) in spots.iter().enumerate() {
                    if *state != SpotWire::Free {
                        send(&mut net, Some(slot), CrateNews::Spot { spot: i as u8, state: *state, at: *at, t });
                    }
                }
            }
            let mut seen: HashSet<CrateNetId> = HashSet::new();
            for (id, c, tub, look, name, fragile, _) in &crates {
                seen.insert(id.0);
                if cn.announced.insert(id.0) {
                    cn.told_condition.insert(id.0, c.condition);
                    send(&mut net, None, spawn(id.0, c, tub, look, name, fragile, cn.book.holder(id.0)));
                }
            }
            let gone: Vec<CrateNetId> = cn.announced.iter().copied().filter(|id| !seen.contains(id)).collect();
            for id in gone {
                cn.announced.remove(&id);
                cn.moving.remove(&id);
                cn.told_condition.remove(&id);
                cn.book.forget(id);
                send(&mut net, None, CrateNews::Despawn { id });
            }
            for (i, (state, at)) in spots.iter().enumerate() {
                if cn.told_spots[i] != *state {
                    cn.told_spots[i] = *state;
                    send(&mut net, None, CrateNews::Spot { spot: i as u8, state: *state, at: *at, t });
                }
            }
            for (id, speed, frame, pos, t, condition) in std::mem::take(&mut cn.impacts) {
                cn.told_condition.insert(id, condition);
                send(&mut net, None, CrateNews::Impact { id, speed, frame, pos, t, condition });
            }
            for (id, c, ..) in &crates {
                if cn.told_condition.get(&id.0).is_some_and(|told| *told != c.condition) {
                    cn.told_condition.insert(id.0, c.condition);
                    send(&mut net, None, CrateNews::Condition { id: id.0, condition: c.condition });
                }
            }
            if due {
                let mut states: Vec<BodyState> = Vec::new();
                for (id, c, ..) in &crates {
                    let at = pose_of(c, frame_of(c, own, &planet, &remotes));
                    if !c.body.asleep {
                        states.push(BodyState { id: key(id.0), frame: body_frame(at.frame), pos: c.body.pos, vel: c.body.moving_vel(), rot: c.body.rot() });
                        cn.moving.insert(id.0);
                    } else if cn.moving.remove(&id.0) {
                        send(&mut net, None, CrateNews::Rest { id: id.0, at: CratePose { vel: [0.0; 3], ..at }, t });
                    }
                }
                net.send_bodies(t, states);
            }
        }
        Role::Client => {
            if due && let Some(m) = cn.mine {
                if let Some((_, c, ..)) = crates.iter().find(|(id, ..)| id.0 == m.id) {
                    let at = pose_of(c, frame_of(c, items.me(), &planet, &remotes));
                    net.send_bodies_to_host(t, vec![BodyState { id: key(m.id), frame: body_frame(at.frame), pos: c.body.pos, vel: c.body.vel, rot: c.body.rot() }]);
                }
            }
        }
        Role::Local => {}
    }
}
