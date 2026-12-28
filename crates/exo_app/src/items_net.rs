//! - A loose item sends its pose (`net_core::loose`, unreliable, at the snapshot rate) only while
//!   it moves; when it comes to rest the host sends one `Event::Rest` with the final pose, and
//!   nothing more until it moves again. Poses are in the item's frame: the planet (world
//!   coordinates) or the host's ship (ship-local, so items in the cabin stay where they lie).
//!   it was let go (TODO(initiator): a client-side flight of a throw before the host's answer).
use crate::cargo::Crate;
use crate::env::PlanetRes;
use crate::dev_area::fire::Sprays;
use crate::health::HealthState;
use crate::items::{Items, LooseItem, NetOut, Role};
use crate::net_live::Net;
use crate::repair::RepairSessions;
use crate::ship::Ship;
use bevy::math::{DQuat, DVec3};
use bevy::prelude::*;
use item_core::box_wire::{BoxAsk, BoxNews};
use item_core::machine_wire::{MachineAsk, MachineNews};
use item_core::order_wire::{OrderAsk, OrderNews};
use item_core::ship_wire::{ShipAsk, ShipNews};
use item_core::wire::{self, ToClient, ToHost};
use item_core::{Event, FrameRef, LooseId, Placement};
use net_core::loose::{BodyFrame, BodyState, Pose, Track};
use std::collections::{HashMap, HashSet};

/// The messages of the ship's shared parts (#391). A session whose ship has none leaves them.
#[derive(Resource, Default)]
pub struct ShipLink {
    /// Host: this tick's asks and the peers that joined or left.
    pub asks: Vec<(u32, ShipAsk)>,
    pub new_peers: Vec<u32>,
    pub left_peers: Vec<u32>,
    /// Client: the host's news not yet taken.
    pub news: Vec<ShipNews>,
    /// The delivery order's messages: the host's asks of this tick, the client's untaken news.
    pub order_asks: Vec<(u32, OrderAsk)>,
    pub order_news: Vec<OrderNews>,
    pub map_asks: Vec<item_core::discovery_wire::Ask>,
    pub map_news: Vec<item_core::discovery_wire::Report>,
    /// The reactor's messages (#394), the same way.
    pub machine_asks: Vec<(u32, MachineAsk)>,
    pub machine_news: Vec<MachineNews>,
    /// The junction box's messages (#395), the same way.
    pub box_asks: Vec<(u32, BoxAsk)>,
    pub box_news: Vec<BoxNews>,
    /// Client: the fire in the hold, the newest state only.
    pub hold_news: Option<item_core::hold_wire::HoldNews>,
}

/// More unread news than this is dropped, oldest first: nobody reads them.
const SHIP_NEWS_CAP: usize = 64;

pub fn plugin(app: &mut App) {
    use crate::phases::Fx;
    app.init_resource::<RemoteBodies>();
    app.init_resource::<ShipLink>();
    app.add_systems(FixedUpdate, items_net_in.run_if(resource_exists::<Net>).after(crate::net_live::net_pre).in_set(Fx::Input));
    app.add_systems(FixedUpdate, loose_views.run_if(resource_exists::<Net>).in_set(Fx::Cargo));
    app.add_systems(
        FixedLast,
        items_net_out.run_if(resource_exists::<Net>).after(crate::avian_crates::avian_post).before(crate::net_live::net_channels),
    );
}

pub fn window_plugin(app: &mut App) {
    use crate::phases::Frame;
    app.add_systems(Update, (remote_held, hide_unplaced.after(crate::items::hide_items)).in_set(Frame::World));
}

/// reads, which `crate_step` leaves alone).
#[derive(Component, Debug, Clone)]
pub struct LooseView {
    /// Where the host first said it was, shown until poses arrive.
    pub spawn: Placement,
    /// A frame to put it in was found at the last update (the proxy of a ship may be missing for a moment).
    pub placed: bool,
}

impl LooseView {
    pub fn new(spawn: Placement) -> LooseView {
        LooseView { spawn, placed: false }
    }
}

/// before or after the item's `Spawned` event, so they live apart from the entities.
#[derive(Resource, Default)]
pub struct RemoteBodies {
    pub tracks: HashMap<LooseId, Track>,
}

pub fn body_frame(f: FrameRef) -> BodyFrame {
    match f {
        FrameRef::Planet(n) => BodyFrame::Planet(n),
        FrameRef::Ship(n) => BodyFrame::Ship(n),
    }
}

impl RemoteBodies {
    fn on_event(&mut self, ev: &Event) {
        match ev {
            // The resting pose is the last pose of the track (and the only one of an item that
            // was never streamed, a dropped item the datagrams missed).
            Event::Rest { item, at, rot, t } => {
                let q = DQuat::from_xyzw(rot[0], rot[1], rot[2], rot[3]);
                let q = if q.is_finite() && q.length_squared() > 0.5 { q.normalize() } else { DQuat::IDENTITY };
                self.tracks.entry(*item).or_default().push(Pose { t: *t, frame: body_frame(at.frame), pos: DVec3::from_array(at.pos), vel: DVec3::ZERO, rot: q });
            }
            Event::Removed { item } => {
                self.tracks.remove(item);
            }
            _ => {}
        }
    }
}

#[allow(clippy::too_many_arguments)]
pub fn items_net_in(mut commands: Commands, time: Res<Time>, mut net: ResMut<Net>, mut crate_net: ResMut<crate::crate_net::CrateNet>, mut items: ResMut<Items>, mut bodies: ResMut<RemoteBodies>, loose: Query<Entity, With<LooseItem>>, mut repairs: Option<ResMut<RepairSessions>>, mut sprays: Option<ResMut<Sprays>>, mut health: Option<ResMut<HealthState>>, mut gate: crate::crew_trial::rig::GuestGate, mut ship: ResMut<ShipLink>) {
    let now = time.elapsed_secs_f64();
    if items.role == Role::Local {
        items.role = if net.cfg.host { Role::Host } else { Role::Client };
        if !net.cfg.host {
            // game had here (level content) is the host's to put there.
            let defs = items.defs.clone();
            items.client = item_core::Client::new(net.cfg.slot, defs.clone());
            items.host = item_core::Host::new(defs);
            for e in &loose {
                commands.entity(e).despawn();
            }
            bodies.tracks.clear();
        }
        println!("ITEMS role={:?} slot={}", items.role, net.cfg.slot);
    }
    match items.role {
        Role::Host => {
            ship.asks.clear();
            ship.order_asks.clear();
            ship.map_asks.clear();
            ship.machine_asks.clear();
            ship.box_asks.clear();
            ship.new_peers.clear();
            ship.left_peers.clear();
            for slot in net.take_left_peers() {
                ship.left_peers.push(slot);
                crate_net.left_peers.push(slot);
                items.note_using(slot, None);
                items.note_refill(slot, false);
                items.release_locks(now, slot);
                items.dig.asks.push((slot, item_core::wire::CutAsk::Stop));
                items.dig.tap_asks.push((slot, item_core::wire::TapAsk::Stop));
                if let Some(r) = repairs.as_mut() {
                    r.forget(slot);
                }
                if let Some(s) = sprays.as_mut() {
                    s.forget(slot);
                }
                if let Some(h) = health.as_mut() {
                    h.forget(slot);
                }
            }
            for slot in net.take_new_peers() {
                crate_net.new_peers.push(slot);
                ship.new_peers.push(slot);
                items.send_state(slot);
                let r = items.room;
                items.net_out.push(NetOut::Room { to: Some(slot), r });
                if let Some(r) = items.reactor {
                    items.net_out.push(NetOut::Reactor { to: Some(slot), r });
                }
                if let Some(f) = items.fire.clone() {
                    items.net_out.push(NetOut::Fire { to: Some(slot), f });
                }
                if let Some(d) = items.dig.news.clone() {
                    items.net_out.push(NetOut::Dig { to: Some(slot), d });
                }
                if let Some(n) = items.dig.pockets.clone() {
                    items.net_out.push(NetOut::Pockets { to: Some(slot), n });
                }
                if let Some(n) = items.fab.news {
                    items.net_out.push(NetOut::Fab { to: Some(slot), n });
                }
                if let Some(n) = items.dispatch.news.clone() {
                    items.net_out.push(NetOut::Dispatch { to: Some(slot), n });
                }
                let s = items.public.clone();
                items.net_out.push(NetOut::Status { to: Some(slot), s });
            }
            for (slot, msg) in net.take_messages() {
                let ok = match wire::decode::<ToHost>(&msg) {
                    Some(ToHost::Action(a)) => items.from_peer(now, slot, a),
                    Some(ToHost::Room(a)) => {
                        items.ask_room(a);
                        true
                    }
                    // `slot` is the authenticated sender (the peer the datagram came from). While the
                    // crew trial runs, a guest's reactor ask must pass the host's checks first; a
                    // refused ask is dropped here, so nothing is charged and nothing changes.
                    Some(ToHost::Reactor(a)) => {
                        if gate.reactor(slot, &a) {
                            items.ask_reactor(a);
                        }
                        true
                    }
                    Some(ToHost::Spray(a)) => {
                        items.spray_asks.push((slot, a));
                        true
                    }
                    Some(ToHost::Cut(a)) => {
                        items.dig.asks.push((slot, a));
                        true
                    }
                    Some(ToHost::Tap(a)) => {
                        items.dig.tap_asks.push((slot, a));
                        true
                    }
                    Some(ToHost::Crate(a)) => {
                        crate_net.asks.push((slot, a));
                        true
                    }
                    Some(ToHost::Discovery(a)) => {
                        if ship.map_asks.len() < SHIP_NEWS_CAP {
                            ship.map_asks.push(a);
                        }
                        true
                    }
                    Some(ToHost::Order(a)) => {
                        ship.order_asks.push((slot, a));
                        true
                    }
                    Some(ToHost::Machine(a)) => {
                        ship.machine_asks.push((slot, a));
                        true
                    }
                    Some(ToHost::Box(a)) => {
                        ship.box_asks.push((slot, a));
                        true
                    }
                    Some(ToHost::Ship(a)) => {
                        ship.asks.push((slot, a));
                        true
                    }
                    Some(ToHost::Fab(a)) => {
                        items.fab.asks.push((slot, a));
                        true
                    }
                    Some(ToHost::Dispatch(a)) => {
                        items.dispatch.asks.push((slot, a));
                        true
                    }
                    Some(ToHost::Repair(a)) => {
                        items.repair_asks.push((slot, a));
                        true
                    }
                    Some(ToHost::Pull(from)) => {
                        if gate.pull(slot, net.cfg.slot) {
                            items.pull_asks.push((slot, from));
                        }
                        true
                    }
                    Some(ToHost::Treat(t)) => {
                        items.treat_asks.push((slot, t));
                        true
                    }
                    Some(ToHost::Rescue(t)) => {
                        items.rescue_asks.push((slot, t));
                        true
                    }
                    Some(ToHost::Refill(on)) => {
                        items.refill_asks.push((slot, on));
                        items.note_refill(slot, on);
                        true
                    }
                    Some(ToHost::Using(s)) => {
                        items.note_using(slot, s);
                        true
                    }
                    None => false,
                };
                if !ok {
                    net.st.invalid += 1;
                }
            }
        }
        Role::Client => {
            for (_, msg) in net.take_messages() {
                match wire::decode::<ToClient>(&msg) {
                    Some(ToClient::Event(ev)) => {
                        bodies.on_event(&ev);
                        items.hear(now, ev);
                    }
                    Some(ToClient::Vitals(v)) => items.vitals_in = Some(v),
                    Some(ToClient::Room(r)) => items.room = r,
                    Some(ToClient::Reactor(r)) => items.reactor = Some(r),
                    Some(ToClient::Fire(f)) => items.fire = Some(f),
                    Some(ToClient::Dig(d)) => items.dig.news = Some(d),
                    Some(ToClient::Pockets(n)) => items.dig.pockets = Some(n),
                    Some(ToClient::Fab(n)) => items.fab.news = Some(n),
                    Some(ToClient::Crate(n)) => crate_net.news.push(n),
                    Some(ToClient::Dispatch(n)) => items.dispatch.news = Some(n),
                    Some(ToClient::Discovery(n)) => {
                        if ship.map_news.len() >= SHIP_NEWS_CAP {
                            ship.map_news.remove(0);
                        }
                        ship.map_news.push(n);
                    }
                    Some(ToClient::Order(n)) => {
                        if ship.order_news.len() >= SHIP_NEWS_CAP {
                            ship.order_news.remove(0);
                        }
                        ship.order_news.push(n);
                    }
                    Some(ToClient::Machine(n)) => {
                        if ship.machine_news.len() >= SHIP_NEWS_CAP {
                            ship.machine_news.remove(0);
                        }
                        ship.machine_news.push(n);
                    }
                    Some(ToClient::Box(n)) => {
                        if ship.box_news.len() >= SHIP_NEWS_CAP {
                            ship.box_news.remove(0);
                        }
                        ship.box_news.push(n);
                    }
                    Some(ToClient::Hold(n)) => ship.hold_news = Some(n),
                    Some(ToClient::Ship(n)) => {
                        if ship.news.len() >= SHIP_NEWS_CAP {
                            ship.news.remove(0);
                        }
                        ship.news.push(n);
                    }
                    Some(ToClient::RepairDone) | Some(ToClient::RepairRefused) => items.repair_done = true,
                    Some(ToClient::Status(s)) => items.public = s,
                    Some(ToClient::GameOver) => items.game_over_seen = true,
                    None => net.st.invalid += 1,
                }
            }
            for d in net.take_bodies() {
                for s in &d.bodies {
                    bodies.tracks.entry(s.id).or_default().push(Pose::of(d.t, s));
                }
            }
        }
        Role::Local => {}
    }
}

#[allow(clippy::too_many_arguments)]
pub fn loose_views(
    net: Res<Net>,
    items: Res<Items>,
    planet: Res<PlanetRes>,
    bodies: Res<RemoteBodies>,
    ships: Query<Entity, With<Ship>>,
    mut q: Query<(&LooseItem, &mut LooseView, &mut Crate)>,
) {
    if items.role != Role::Client || !net.connected() {
        return;
    }
    let Some(own) = ships.iter().next() else { return };
    let (t, extrapolate, me) = (net.playout_time(), net.extrapolation(), items.me());
    for (li, mut view, mut c) in &mut q {
        let pose = li.id.and_then(|id| bodies.tracks.get(&id)).and_then(|tr| tr.sample_extrapolated(t, extrapolate)).map(|(p, _)| p);
        let (frame, pos, vel, rot) = match pose {
            Some(p) => (p.frame, p.pos, p.vel, p.rot),
            None => {
                let at = &view.spawn;
                let pos = DVec3::from_array(at.pos);
                let up = match at.frame {
                    FrameRef::Planet(_) => planet.up(pos),
                    FrameRef::Ship(_) => DVec3::Y,
                };
                let fwd = DVec3::from_array(at.forward);
                let fwd = (fwd - up * fwd.dot(up)).try_normalize().unwrap_or(up.any_orthonormal_vector());
                (body_frame(at.frame), pos, DVec3::ZERO, DQuat::from_mat3(&bevy::math::DMat3::from_cols(fwd.cross(up), up, -fwd)))
            }
        };
        let ship = match frame {
            BodyFrame::Planet(_) => Some(None),
            BodyFrame::Ship(n) if n == me => Some(Some(own)),
            BodyFrame::Ship(n) => net.proxy_of(n).map(Some),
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
        c.body.asleep = true;
    }
}

#[allow(clippy::too_many_arguments)]
pub fn items_net_out(
    time: Res<Time>,
    mut net: ResMut<Net>,
    mut items: ResMut<Items>,
    planet: Res<PlanetRes>,
    loose: Query<(&LooseItem, &Crate), Without<LooseView>>,
    mut moving: Local<HashSet<LooseId>>,
    mut accum: Local<f64>,
) {
    if items.role == Role::Host && net.connected() {
        *accum += time.delta_secs_f64();
        let period = 1.0 / net.cfg.rate;
        if *accum >= period {
            *accum %= period;
            let (t, now) = (net.server_now(), time.elapsed_secs_f64());
            let mut states: Vec<BodyState> = Vec::new();
            let mut seen: HashSet<LooseId> = HashSet::new();
            for (li, c) in &loose {
                let Some(id) = li.id else { continue };
                seen.insert(id);
                let (frame, fref) = match c.ship {
                    Some(_) => (BodyFrame::Ship(crate::items::LOCAL), FrameRef::Ship(crate::items::LOCAL)),
                    None => (BodyFrame::Planet(planet.id.0 as u32), FrameRef::Planet(planet.id.0 as u32)),
                };
                let rot = c.body.rot();
                let at = |vel: DVec3| Placement { frame: fref, pos: c.body.pos.to_array(), vel: vel.to_array(), forward: c.body.forward.to_array() };
                if !c.body.asleep {
                    states.push(BodyState { id, frame, pos: c.body.pos, vel: c.body.vel, rot });
                    items.host.track(id, at(c.body.vel));
                    moving.insert(id);
                } else if moving.remove(&id) {
                    items.rest(now, id, at(DVec3::ZERO), [rot.x, rot.y, rot.z, rot.w], t);
                }
            }
            moving.retain(|id| seen.contains(id));
            net.send_bodies(t, states);
        }
    }
    for out in std::mem::take(&mut items.net_out) {
        match out {
            NetOut::Action(a) => {
                net.send_reliable(None, &wire::encode(&ToHost::Action(a)));
            }
            NetOut::Event { to, ev } => {
                net.send_reliable(to, &wire::encode(&ToClient::Event(ev)));
            }
            NetOut::Vitals { to, v } => {
                net.send_reliable(Some(to), &wire::encode(&ToClient::Vitals(v)));
            }
            NetOut::Room { to, r } => {
                net.send_reliable(to, &wire::encode(&ToClient::Room(r)));
            }
            NetOut::Ask(a) => {
                net.send_reliable(None, &wire::encode(&ToHost::Room(a)));
            }
            NetOut::Reactor { to, r } => {
                net.send_reliable(to, &wire::encode(&ToClient::Reactor(r)));
            }
            NetOut::ReactorAsk(a) => {
                net.send_reliable(None, &wire::encode(&ToHost::Reactor(a)));
            }
            NetOut::Fire { to, f } => {
                net.send_reliable(to, &wire::encode(&ToClient::Fire(f)));
            }
            NetOut::SprayAsk(a) => {
                net.send_reliable(None, &wire::encode(&ToHost::Spray(a)));
            }
            NetOut::CutAsk(a) => {
                net.send_reliable(None, &wire::encode(&ToHost::Cut(a)));
            }
            NetOut::TapAsk(a) => {
                net.send_reliable(None, &wire::encode(&ToHost::Tap(a)));
            }
            NetOut::Pockets { to, n } => {
                net.send_reliable(to, &wire::encode(&ToClient::Pockets(n)));
            }
            NetOut::FabAsk(a) => {
                net.send_reliable(None, &wire::encode(&ToHost::Fab(a)));
            }
            NetOut::Fab { to, n } => {
                net.send_reliable(to, &wire::encode(&ToClient::Fab(n)));
            }
            NetOut::DispatchAsk(a) => {
                net.send_reliable(None, &wire::encode(&ToHost::Dispatch(a)));
            }
            NetOut::Dispatch { to, n } => {
                net.send_reliable(to, &wire::encode(&ToClient::Dispatch(n)));
            }
            NetOut::Dig { to, d } => {
                net.send_reliable(to, &wire::encode(&ToClient::Dig(d)));
            }
            NetOut::RepairAsk(a) => {
                net.send_reliable(None, &wire::encode(&ToHost::Repair(a)));
            }
            NetOut::RepairDone { to } => {
                net.send_reliable(Some(to), &wire::encode(&ToClient::RepairDone));
            }
            NetOut::Status { to, s } => {
                net.send_reliable(to, &wire::encode(&ToClient::Status(s)));
            }
            NetOut::GameOver => {
                net.send_reliable(None, &wire::encode(&ToClient::GameOver));
            }
            NetOut::Pull(from) => {
                net.send_reliable(None, &wire::encode(&ToHost::Pull(from)));
            }
            NetOut::Treat(t) => {
                net.send_reliable(None, &wire::encode(&ToHost::Treat(t)));
            }
            NetOut::Rescue(t) => {
                net.send_reliable(None, &wire::encode(&ToHost::Rescue(t)));
            }
            NetOut::Refill(on) => {
                net.send_reliable(None, &wire::encode(&ToHost::Refill(on)));
            }
            NetOut::RepairRefused { to } => {
                net.send_reliable(Some(to), &wire::encode(&ToClient::RepairRefused));
            }
            NetOut::Using(s) => {
                net.send_reliable(None, &wire::encode(&ToHost::Using(s)));
            }
        }
    }
}

/// Where the item sits in a figure's hand (figure-local, metres; -z is forward).
const HAND: Vec3 = Vec3::new(0.34, 1.0, -0.4);

#[derive(Component)]
pub(crate) struct HeldOnRemote(Option<String>);

impl HeldOnRemote {
    pub(crate) fn kind(&self) -> Option<&str> {
        self.0.as_deref()
    }
}

#[allow(clippy::too_many_arguments)]
fn remote_held(
    mut commands: Commands,
    items: Res<Items>,
    walkers: Query<(Entity, &crate::net_live::RemoteWalker, Option<&Children>)>,
    mut held: Query<(Entity, &mut HeldOnRemote, &mut Visibility)>,
    mut meshes: ResMut<Assets<Mesh>>,
    mut materials: ResMut<Assets<StandardMaterial>>,
) {
    for (e, rw, children) in &walkers {
        let want = items.client.held_by(rw.owner).map(|s| s.item.kind.to_string());
        let mine = children.and_then(|c| c.iter().find(|ch| held.contains(*ch)));
        let Some(h) = mine else {
            commands.entity(e).with_children(|c| {
                c.spawn((HeldOnRemote(None), Transform::from_translation(HAND), Visibility::Hidden));
            });
            continue;
        };
        let Ok((he, mut m, mut vis)) = held.get_mut(h) else { continue };
        if m.0 != want {
            m.0 = want.clone();
            if let Some(d) = want.as_deref().and_then(|id| items.defs.get(id)) {
                let [x, y, z] = d.shape.extents.map(|v| v as f32);
                let [r, g, b] = d.shape.colour;
                commands.entity(he).insert((Mesh3d(meshes.add(Cuboid::new(x, y, z))), MeshMaterial3d(materials.add(StandardMaterial { base_color: Color::srgb(r, g, b), perceptual_roughness: 0.6, ..default() }))));
            }
        }
        let want_vis = if m.0.is_some() { Visibility::Inherited } else { Visibility::Hidden };
        if *vis != want_vis {
            *vis = want_vis;
        }
    }
}

fn hide_unplaced(mut q: Query<(&LooseView, &mut Visibility)>) {
    for (v, mut vis) in &mut q {
        if !v.placed && *vis != Visibility::Hidden {
            *vis = Visibility::Hidden;
        }
    }
}
