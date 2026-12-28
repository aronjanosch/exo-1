//! Live network: plain UDP (std::net, no dependency), host relay, client authority.
use crate::precision::Wide;
use crate::cargo_motion::HullStress;
use crate::env::PlanetRes;
use crate::origin::{BodyInterp, RenderOrigin, WorldPose};
use crate::ship::{add_hull, RemoteShip, Ship};
use crate::walker::Player;
use avian3d::prelude::*;
use bevy::math::{DQuat, DVec3};
use bevy::prelude::*;
use net_core::buffer::{Buffer, Mode};
use net_core::clock::ClockSync;
use net_core::link::Link;
use net_core::loose::BodyDatagram;
use net_core::reliable::Reliable;
use net_core::snapshot::{FrameKind, Limits, ShipBits, Snapshot};
use net_core::wire::{self, HullId, Packet, Refusal, PROTOCOL, UDP_IP_OVERHEAD};
use std::collections::{HashMap, HashSet};
use std::net::{SocketAddr, UdpSocket};
use std::time::Instant;

/// A session can also start later, from the menu: the systems wait for the `Net` resource.
pub fn plugin(app: &mut App) {
    app.add_systems(FixedUpdate, net_pre.run_if(resource_exists::<Net>).after(crate::scenario::run_script).in_set(crate::phases::Fx::Input));
    app.add_systems(FixedLast, net_post.run_if(resource_exists::<Net>));
    app.add_systems(FixedLast, net_channels.run_if(resource_exists::<Net>).after(net_post));
    app.add_systems(PostUpdate, draw_aboard.run_if(resource_exists::<Net>).before(crate::origin::sync_world_pose));
}

/// A remote walker in a cabin, ship-local. Its world pose follows the ship as it is drawn.
#[derive(Component)]
pub(crate) struct Aboard {
    pub(crate) ship: Entity,
    pub(crate) pos: DVec3,
    rot: DQuat,
}

/// The ship is drawn between its last two ticks, after the physics step; `net_pre` placed the
/// walker before it, which at flying speed is most of a metre off the deck.
fn draw_aboard(fixed: Res<Time<Fixed>>, ships: Query<(&Position, &Rotation, Option<&BodyInterp>)>, mut walkers: Query<(&Aboard, &mut WorldPose)>) {
    let f = fixed.overstep_fraction_f64();
    for (a, mut wp) in &mut walkers {
        let Ok((p, r, interp)) = ships.get(a.ship) else { continue };
        let (pos, rot) = interp.map(|i| i.at(f)).unwrap_or((p.0, r.0.wide()));
        wp.pos = pos + rot * a.pos;
        wp.rot = rot * a.rot;
    }
}

/// The hull of this session's ship, set by a trial with its own ship; without it the Kackfass-1.
#[derive(Resource, Clone, Copy, Debug)]
pub struct SessionHull(pub HullId);

/// Last of the tick: the reliable channels send (item messages queued this tick go out).
pub fn net_channels(mut net: ResMut<Net>) {
    net.flush_channels();
}

const TICK_S: f64 = 1.0 / 60.0;
/// A remote owner without snapshots for this long is removed (2 s).
const EXPIRY: f64 = 2.0;

#[derive(Clone, Debug)]
pub struct NetConfig {
    pub host: bool,
    pub connect: Option<SocketAddr>,
    pub bind: String,
    pub port: u16,
    pub slot: u32,
    pub rate: f64,
    /// Playout buffer in seconds.
    pub buffer: f64,
    /// Display-only extrapolation during an underrun, ms (default 100; 0 = hold).
    pub extrapolate_ms: f64,
    pub bot: bool,
    pub headless: bool,
    /// Artificial delay, jitter and loss on everything this process receives (a test of the
    /// internet on a LAN or on loopback); both ends set it to get it each way.
    pub sim: Option<Sim>,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Sim {
    pub delay_ms: f64,
    pub jitter_ms: f64,
    pub loss_percent: f64,
}

impl NetConfig {
    pub fn parse(args: &[(String, String)]) -> Option<NetConfig> {
        let get = |k: &str| args.iter().find(|(a, _)| a == k).map(|(_, v)| v.as_str());
        let host = get("--net-host").is_some();
        let connect = get("--net-connect").map(|v| v.parse::<SocketAddr>().expect("--net-connect=ip:port"));
        if !host && connect.is_none() {
            return None;
        }
        let num = |k: &str, d: f64| get(k).map(|v| v.parse::<f64>().unwrap_or_else(|_| panic!("{k}"))).unwrap_or(d);
        let slot = num("--slot", if host { 1.0 } else { 2.0 }) as u32;
        assert!((1..=8).contains(&slot), "--slot must be 1..8");
        assert!(!host || slot == 1, "the host is slot 1");
        Some(NetConfig {
            host,
            connect,
            bind: get("--bind").unwrap_or("0.0.0.0").to_string(),
            port: num("--port", 17441.0) as u16,
            slot,
            rate: num("--rate", 30.0).clamp(1.0, 60.0),
            buffer: num("--buffer", 150.0).clamp(0.0, 1000.0) / 1000.0,
            extrapolate_ms: num("--extrapolate", 100.0),
            bot: get("--bot").is_some(),
            headless: false,
            sim: (get("--sim-delay").is_some() || get("--sim-jitter").is_some() || get("--sim-loss").is_some())
                .then(|| Sim { delay_ms: num("--sim-delay", 0.0), jitter_ms: num("--sim-jitter", 0.0), loss_percent: num("--sim-loss", 0.0) }),
        })
    }
}

struct Peer {
    addr: SocketAddr,
    last: f64,
    chan: Reliable,
}

/// A peer whose reliable channel has seen no ack for this long (s) is dropped.
const PEER_STALL: f64 = 15.0;

#[derive(Default)]
pub struct NetStats {
    pub wire_tx: u64,
    pub wire_rx: u64,
    pub invalid: u64,
    pub holds: u64,
    pub displayed: u64,
    /// Datagrams with poses of loose items sent (host): none while everything lies still.
    pub bodies_tx: u64,
}

#[derive(Resource)]
pub struct Net {
    pub cfg: NetConfig,
    pub hull: HullId,
    /// Client: the host does not let this process in, and why.
    pub refused: Option<Refusal>,
    /// Host: addresses whose refusal has been logged (one line each, not one per hello).
    refused_logged: HashSet<SocketAddr>,
    /// Owners whose proxy is a ship this process already had (`adopt`): posed, never despawned.
    adopted: HashSet<u32>,
    /// Adopted ships that a snapshot has posed at least once.
    posed: HashSet<u32>,
    sock: UdpSocket,
    rx: std::sync::Mutex<std::sync::mpsc::Receiver<(SocketAddr, Vec<u8>, f64)>>,
    start: Instant,
    clock: ClockSync,
    ready: bool,
    host_addr: Option<SocketAddr>,
    peers: HashMap<u32, Peer>,
    hist: HashMap<u32, Buffer>,
    seen: HashMap<u32, f64>,
    proxies: HashMap<u32, Entity>,
    walkers: HashMap<u32, Entity>,
    seq: u32,
    send_accum: f64,
    ping_accum: f64,
    hello_accum: f64,
    pub st: NetStats,
    /// Planet centres of the system: a snapshot is relative to its sender's planet, the buffers
    /// hold everything relative to planet 0 so a sender changing planet in a warp is
    /// interpolated straight through.
    centres: Vec<DVec3>,
    limits: Limits,
    host_chan: Reliable,
    rx_link: Option<Link<(SocketAddr, Vec<u8>)>>,
    new_peers: Vec<u32>,
    left_peers: Vec<u32>,
    bodies_in: Vec<BodyDatagram>,
    /// Host: poses of the crates the clients carry (#332), with the slot they came from.
    peer_bodies: Vec<(u32, BodyDatagram)>,
    body_seq: u32,
}

pub fn limits(sys: &warp_core::System) -> Limits {
    Limits { planets: sys.planets.len() as u32, ship_position: sys.max_ship_offset(), ship_speed: sys.max_ship_speed() }
}

/// A peer's walker as the host last heard it, in the host's own cabin frame.
#[derive(Clone, Copy, Debug)]
pub struct CabinPose {
    /// Ship-local position of the walker (m), exactly as the peer sent it: unchecked.
    pub pos: DVec3,
    /// The sender's snapshot counter: grows with each snapshot, so "newer than X" is `seq > X`.
    pub seq: u32,
    /// Seconds since that snapshot arrived.
    pub age_s: f64,
    /// The shared time the sender stamped on it.
    pub t: f64,
}

/// A peer's walker as the host last heard it, aboard the host's ship or on the planet.
#[derive(Clone, Copy, Debug)]
pub struct PeerPose {
    /// Aboard: `pos`, `vel` and `up` are ship-local; else world.
    pub aboard: bool,
    pub pos: DVec3,
    pub vel: DVec3,
    pub up: DVec3,
    pub age_s: f64,
}

#[derive(Component)]
pub struct RemoteWalker {
    pub owner: u32,
}

impl Net {
    pub fn new(cfg: NetConfig, sys: &warp_core::System) -> Net {
        Net::try_new(cfg, sys).unwrap_or_else(|e| panic!("{e}"))
    }

    /// As `new`, with a socket that cannot bind as an error (the menu shows it).
    pub fn try_new(cfg: NetConfig, sys: &warp_core::System) -> Result<Net, String> {
        let sock = if cfg.host {
            UdpSocket::bind(format!("{}:{}", cfg.bind, cfg.port)).map_err(|e| format!("bind {}:{}: {e}", cfg.bind, cfg.port))?
        } else {
            UdpSocket::bind("0.0.0.0:0").map_err(|e| format!("bind client socket: {e}"))?
        };
        let start = Instant::now();
        // answers pings itself, so clock sync does not wait for the next 60 Hz tick.
        let (tx, rx) = std::sync::mpsc::channel();
        let recv_sock = sock.try_clone().expect("clone socket");
        // With an artificial network the main thread answers pings after the delay, so the clock
        // sync sees the delay each way.
        let is_host = cfg.host && cfg.sim.is_none();
        let rx_link = cfg.sim.map(|m| Link::new(m.delay_ms, m.jitter_ms, m.loss_percent, 0x5EED ^ cfg.slot as u64));
        std::thread::Builder::new()
            .name("net-recv".into())
            .spawn(move || {
                let mut buf = [0u8; 2048];
                while let Ok((n, from)) = recv_sock.recv_from(&mut buf) {
                    let arrival = start.elapsed().as_secs_f64();
                    if is_host {
                        if let Some(Packet::Ping { sent }) = Packet::decode(&buf[..n]) {
                            let pong = Packet::Pong { sent, server_time: start.elapsed().as_secs_f64() }.encode();
                            let _ = recv_sock.send_to(&pong, from);
                        }
                    }
                    if tx.send((from, buf[..n].to_vec(), arrival)).is_err() {
                        break;
                    }
                }
            })
            .expect("spawn receive thread");
        let host = cfg.host;
        let host_addr = cfg.connect;
        println!("NET START slot={} host={} port={}", cfg.slot, host, cfg.port);
        Ok(Net {
            cfg,
            hull: HullId::KACKFASS_1,
            refused: None,
            refused_logged: HashSet::new(),
            adopted: HashSet::new(),
            posed: HashSet::new(),
            sock,
            rx: std::sync::Mutex::new(rx),
            start,
            clock: if host { ClockSync::host() } else { ClockSync::default() },
            ready: host,
            host_addr,
            peers: HashMap::new(),
            hist: HashMap::new(),
            seen: HashMap::new(),
            proxies: HashMap::new(),
            walkers: HashMap::new(),
            seq: 0,
            send_accum: 0.0,
            ping_accum: 0.0,
            hello_accum: 1.0,
            st: NetStats::default(),
            centres: sys.planets.iter().map(|p| p.centre()).collect(),
            limits: limits(sys),
            host_chan: Reliable::new(),
            rx_link,
            new_peers: Vec::new(),
            left_peers: Vec::new(),
            bodies_in: Vec::new(),
            peer_bodies: Vec::new(),
            body_seq: 0,
        })
    }

    fn now(&self) -> f64 {
        self.start.elapsed().as_secs_f64()
    }

    fn send(&mut self, bytes: &[u8], to: SocketAddr) {
        if self.sock.send_to(bytes, to).is_ok() {
            self.st.wire_tx += (bytes.len() + UDP_IP_OVERHEAD) as u64;
        }
    }

    fn handle(&mut self, from: SocketAddr, data: &[u8], now: f64) {
        self.st.wire_rx += (data.len() + UDP_IP_OVERHEAD) as u64;
        let Some(packet) = Packet::decode(data) else {
            self.st.invalid += 1;
            return;
        };
        if self.cfg.host {
            self.handle_host(from, packet, data, now);
        } else if Some(from) == self.host_addr {
            match packet {
                Packet::Accepted { hull, .. } => {
                    if hull != self.hull {
                        self.refuse(Refusal::Hull { host: hull });
                    } else if self.refused.is_none() {
                        self.ready = true;
                    }
                }
                Packet::Refused(why) if !self.ready => self.refuse(why),
                Packet::Pong { sent, server_time } => self.clock.on_pong(sent, server_time, now),
                Packet::Snapshot(s) => self.ingest(s, now),
                Packet::Reliable(d) => self.host_chan.on_datagram(now, &d),
                Packet::Bodies(d) => {
                    if self.bodies_in.len() < 256 {
                        self.bodies_in.push(d);
                    }
                }
                _ => {}
            }
        } else {
            self.st.invalid += 1;
        }
    }

    fn handle_host(&mut self, from: SocketAddr, packet: Packet, raw: &[u8], now: f64) {
        match packet {
            Packet::Hello { slot, protocol, hull, .. } => {
                let slot = slot as u32;
                if !(2..=8).contains(&slot) {
                    return;
                }
                let why = if protocol != PROTOCOL {
                    Some(Refusal::Protocol { host: PROTOCOL })
                } else {
                    (hull != self.hull).then_some(Refusal::Hull { host: self.hull })
                };
                if let Some(why) = why {
                    if self.refused_logged.len() < 64 && self.refused_logged.insert(from) {
                        println!("NET REFUSE slot={slot}: protocol {protocol}, {hull:?} (here {PROTOCOL}, {:?})", self.hull);
                    }
                    let no = Packet::Refused(why).encode();
                    self.send(&no, from);
                    return;
                }
                let free = match self.peers.get(&slot) {
                    None => true,
                    Some(p) => p.addr == from || now - p.last > 1.0,
                };
                if free {
                    match self.peers.get_mut(&slot) {
                        // A repeated hello (the accept was lost): same connection.
                        Some(p) if p.addr == from => p.last = now,
                        old => {
                            // A rejoin replaces the old connection: the host's state of it is
                            // released first (held crate, repair, sprays).
                            if old.is_some() {
                                self.left_peers.push(slot);
                                self.hist.remove(&slot);
                            }
                            println!("NET JOIN slot={slot}");
                            self.peers.insert(slot, Peer { addr: from, last: now, chan: Reliable::new() });
                            self.new_peers.push(slot);
                        }
                    }
                    let ack = Packet::Accepted { slot: slot as u8, hull: self.hull }.encode();
                    self.send(&ack, from);
                }
            }
            Packet::Ping { sent } => {
                if let Some(p) = self.peers.values_mut().find(|p| p.addr == from) {
                    p.last = now;
                }
                // The receive thread answers pings itself, except with an artificial network.
                if self.cfg.sim.is_some() {
                    let pong = Packet::Pong { sent, server_time: now }.encode();
                    self.send(&pong, from);
                }
            }
            Packet::Reliable(d) => match self.peers.iter_mut().find(|(_, p)| p.addr == from) {
                Some((_, p)) => {
                    p.last = now;
                    p.chan.on_datagram(now, &d);
                }
                None => self.st.invalid += 1,
            },
            Packet::Snapshot(s) => {
                let Some(slot) = self.peers.iter().find(|(_, p)| p.addr == from).map(|(k, _)| *k) else {
                    self.st.invalid += 1;
                    return;
                };
                if s.owner != slot {
                    self.st.invalid += 1;
                    return;
                }
                self.peers.get_mut(&slot).unwrap().last = now;
                let others: Vec<SocketAddr> = self.peers.iter().filter(|(k, _)| **k != slot).map(|(_, p)| p.addr).collect();
                let out = wire::wrap_snapshot_bytes(&raw[2..]);
                for a in others {
                    self.send(&out, a);
                }
                self.ingest(s, now);
            }
            Packet::Bodies(d) => {
                let Some(slot) = self.peers.iter().find(|(_, p)| p.addr == from).map(|(k, _)| *k) else {
                    self.st.invalid += 1;
                    return;
                };
                if self.peer_bodies.len() < 256 {
                    self.peer_bodies.push((slot, d));
                }
            }
            Packet::Bye { slot } => {
                if self.peers.get(&(slot as u32)).is_some_and(|p| p.addr == from) {
                    self.peers.remove(&(slot as u32));
                    self.left_peers.push(slot as u32);
                }
            }
            _ => {}
        }
    }

    /// A received snapshot goes into its owner's buffer. Snapshot times are shared (host) time.
    fn ingest(&mut self, s: Snapshot, arrival: f64) {
        if s.owner == self.cfg.slot {
            return;
        }
        let mut s = s;
        if !self.limits.admits(&s) || !s.to_frame_of(&self.centres, 0) {
            self.st.invalid += 1;
            return;
        }
        self.seen.insert(s.owner, arrival);
        self.hist.entry(s.owner).or_default().push(s);
    }

    fn refuse(&mut self, why: Refusal) {
        if self.refused.is_none() {
            self.refused = Some(why);
            println!("NET REFUSED: {}", self.refusal_text().unwrap_or_default());
        }
    }

    /// Why the host did not let this player in, for the player. None when it did (or has not said).
    pub fn refusal_text(&self) -> Option<String> {
        Some(match self.refused? {
            Refusal::Protocol { .. } => "Cannot join: the host runs a different game version. Update both to the same version.",
            Refusal::Hull { host } if [host.kind, self.hull.kind].contains(&HullId::STARTER_DELIVERY_KIND) && [host.kind, self.hull.kind].contains(&HullId::STARTER_KIND) => {
                "Cannot join: only one of you runs the delivery order. Both start with --delivery, or neither."
            }
            Refusal::Hull { host } if host.kind != self.hull.kind => "Cannot join: the host flies another ship. Start both with the same trial.",
            Refusal::Hull { .. } => "Cannot join: the ship's files differ. Update both to the same version.",
        }
        .to_string())
    }

    /// An existing ship becomes the picture of `owner`'s ship, in place of a proxy. The caller
    /// gives it the `RemoteShip` and the kinematic body.
    pub fn adopt(&mut self, owner: u32, ship: Entity) {
        self.proxies.insert(owner, ship);
        self.adopted.insert(owner);
    }

    /// A snapshot has put `owner`'s adopted ship where it is.
    pub fn posed(&self, owner: u32) -> bool {
        self.posed.contains(&owner)
    }

    pub fn server_now(&self) -> f64 {
        self.clock.server_now(self.now())
    }

    pub fn playout_time(&self) -> f64 {
        self.server_now() - self.cfg.buffer
    }

    /// Display-only extrapolation during an underrun (s).
    pub fn extrapolation(&self) -> f64 {
        self.cfg.extrapolate_ms / 1000.0
    }

    pub fn connected(&self) -> bool {
        self.ready && self.clock.ready
    }

    pub fn proxy_of(&self, owner: u32) -> Option<Entity> {
        self.proxies.get(&owner).copied()
    }

    /// Host: where a joined peer's walker is in the host's own cabin, ship-local m, from the
    /// peer's latest snapshot. `None` when the peer is not connected, is outside, or is aboard
    /// another ship (so a walker in its own ship or on a third ship is never "aboard" here).
    /// The caller decides how old a pose may be (`CabinPose::age_s`) and whether it lies inside
    /// the cabin.
    pub fn cabin_pose_of(&self, slot: u32) -> Option<CabinPose> {
        if !self.cfg.host || !self.peers.contains_key(&slot) {
            return None;
        }
        let s = self.hist.get(&slot)?.history.back()?;
        if s.owner != slot || s.frame != FrameKind::Ship || s.frame_id != self.cfg.slot {
            return None;
        }
        Some(CabinPose { pos: s.wp, seq: s.seq, age_s: self.now() - self.seen.get(&slot).copied()?, t: s.t })
    }

    /// Host: a joined peer's walker from its latest snapshot (unchecked, not interpolated).
    /// `None` when it is not connected or aboard another ship.
    pub fn walker_pose_of(&self, slot: u32) -> Option<PeerPose> {
        let (ship, pose) = self.walker_frame_of(slot)?;
        ship.is_none_or(|owner| owner == self.cfg.slot).then_some(pose)
    }

    /// As `walker_pose_of`, aboard any ship: the owner of the ship whose frame the pose is in,
    /// `None` for the world.
    pub fn walker_frame_of(&self, slot: u32) -> Option<(Option<u32>, PeerPose)> {
        if !self.cfg.host || !self.peers.contains_key(&slot) {
            return None;
        }
        let s = self.hist.get(&slot)?.history.back()?;
        let (ship, pos) = match s.frame {
            FrameKind::Ship => (Some(s.frame_id), s.wp),
            FrameKind::Planet => (None, self.centres[0] + s.wp),
        };
        let age_s = self.now() - self.seen.get(&slot).copied()?;
        (s.owner == slot).then(|| (ship, PeerPose { aboard: ship.is_some(), pos, vel: s.wv, up: s.wq * DVec3::Y, age_s }))
    }

    /// The ship pose (world) in `owner`'s latest snapshot, not interpolated. A guest without a
    /// ship of its own sends back the one it is aboard.
    pub fn last_ship_pose(&self, owner: u32) -> Option<(DVec3, DQuat)> {
        let s = self.hist.get(&owner)?.history.back()?;
        Some((self.centres[0] + s.p, s.q))
    }

    /// Client: tells the host this peer leaves, so its slot is freed at once instead of after the
    /// reliable channel has stalled. The packet already exists on the wire (`Packet::Bye`).
    pub fn say_bye(&mut self) {
        if let (false, Some(host)) = (self.cfg.host, self.host_addr) {
            let bye = Packet::Bye { slot: self.cfg.slot as u8 }.encode();
            self.send(&bye, host);
        }
    }

    pub fn take_new_peers(&mut self) -> Vec<u32> {
        std::mem::take(&mut self.new_peers)
    }

    pub fn take_left_peers(&mut self) -> Vec<u32> {
        std::mem::take(&mut self.left_peers)
    }

    pub fn peer_slots(&self) -> Vec<u32> {
        let mut v: Vec<u32> = self.peers.keys().copied().collect();
        v.sort_unstable();
        v
    }

    /// (client; `to` ignored). False if the channel refused it (too big, or too many waiting).
    pub fn send_reliable(&mut self, to: Option<u32>, msg: &[u8]) -> bool {
        if !self.cfg.host {
            return self.host_chan.send(msg);
        }
        let mut ok = true;
        for (slot, p) in self.peers.iter_mut() {
            if to.is_none_or(|t| t == *slot) {
                ok &= p.chan.send(msg);
            }
        }
        ok
    }

    /// client the sender is the host, slot 1.
    pub fn take_messages(&mut self) -> Vec<(u32, Vec<u8>)> {
        let mut out = Vec::new();
        if self.cfg.host {
            let mut slots: Vec<u32> = self.peers.keys().copied().collect();
            slots.sort_unstable();
            for slot in slots {
                let chan = &mut self.peers.get_mut(&slot).unwrap().chan;
                while let Some(m) = chan.recv() {
                    out.push((slot, m));
                }
            }
        } else {
            while let Some(m) = self.host_chan.recv() {
                out.push((1, m));
            }
        }
        out
    }

    pub fn send_bodies(&mut self, t: f64, bodies: Vec<net_core::loose::BodyState>) {
        let addrs: Vec<SocketAddr> = self.peers.values().map(|p| p.addr).collect();
        if addrs.is_empty() {
            return;
        }
        for chunk in bodies.chunks(net_core::loose::MAX_BODIES) {
            self.body_seq += 1;
            let bytes = Packet::Bodies(BodyDatagram { t, seq: self.body_seq, bodies: chunk.to_vec() }).encode();
            for a in &addrs {
                self.send(&bytes, *a);
                self.st.bodies_tx += 1;
            }
        }
    }

    /// Client: the poses of the crates this client carries, to the host (#332).
    pub fn send_bodies_to_host(&mut self, t: f64, bodies: Vec<net_core::loose::BodyState>) {
        let Some(host) = self.host_addr.filter(|_| !self.cfg.host && self.ready) else { return };
        for chunk in bodies.chunks(net_core::loose::MAX_BODIES) {
            self.body_seq += 1;
            let bytes = Packet::Bodies(BodyDatagram { t, seq: self.body_seq, bodies: chunk.to_vec() }).encode();
            self.send(&bytes, host);
            self.st.bodies_tx += 1;
        }
    }

    /// Host: the crate poses the clients sent, by slot.
    pub fn take_peer_bodies(&mut self) -> Vec<(u32, BodyDatagram)> {
        std::mem::take(&mut self.peer_bodies)
    }

    pub fn take_bodies(&mut self) -> Vec<BodyDatagram> {
        std::mem::take(&mut self.bodies_in)
    }

    /// peers whose channel has gone dead.
    pub fn flush_channels(&mut self) {
        let now = self.now();
        let mut out: Vec<(SocketAddr, Vec<u8>)> = Vec::new();
        if self.cfg.host {
            let dead: Vec<u32> = self.peers.iter().filter(|(_, p)| p.chan.stalled(now, PEER_STALL) || p.chan.broken()).map(|(s, _)| *s).collect();
            for slot in dead {
                self.peers.remove(&slot);
                self.left_peers.push(slot);
                println!("NET DROP slot={slot} (no answer on the reliable channel)");
            }
            for p in self.peers.values_mut() {
                for d in p.chan.poll(now) {
                    out.push((p.addr, Packet::Reliable(d).encode()));
                }
            }
        } else if self.ready && self.clock.ready {
            if let Some(host) = self.host_addr {
                for d in self.host_chan.poll(now) {
                    out.push((host, Packet::Reliable(d).encode()));
                }
            }
        }
        for (to, bytes) in out {
            self.send(&bytes, to);
        }
    }

    pub fn hud_line(&self) -> String {
        let secs = self.now().max(1e-3);
        if let Some(why) = self.refusal_text() {
            return format!("net slot {} | {why}", self.cfg.slot);
        }
        let state = if self.cfg.host {
            format!("host, {} clients", self.peers.len())
        } else if !self.ready {
            "joining...".to_string()
        } else {
            format!("client, rtt {:.0} ms", self.clock.best_rtt.unwrap_or(0.0) * 1000.0)
        };
        format!(
            "net slot {} {} | remote ships {} | holds {:.2} % | {:.1} kB/s in, {:.1} kB/s out | {} Hz + {:.0} ms buffer",
            self.cfg.slot,
            state,
            self.proxies.len(),
            100.0 * (self.st.holds as f64) / (self.st.displayed.max(1) as f64),
            self.st.wire_rx as f64 / secs / 1000.0,
            self.st.wire_tx as f64 / secs / 1000.0,
            self.cfg.rate,
            self.cfg.buffer * 1000.0,
        )
    }
}

pub fn spawn_proxy(commands: &mut Commands, owner: u32, pos: DVec3, rot: DQuat) -> Entity {
    let e = commands
        .spawn((
            RemoteShip { owner, lag: 1.0, bits: ShipBits::default() },
            RigidBody::Kinematic,
            Position(pos),
            Rotation(rot.as_quat()),
            LinearVelocity::default(),
            AngularVelocity::default(),
            SleepingDisabled,
            Transform::default(),
            Visibility::default(),
            BodyInterp { prev: (pos, rot), curr: (pos, rot) },
        ))
        .id();
    add_hull(commands, e, crate::Layer::Remote);
    e
}

#[allow(clippy::too_many_arguments)]
pub fn net_pre(
    mut commands: Commands,
    mut net: ResMut<Net>,
    mut origin: ResMut<RenderOrigin>,
    mut players: Query<&mut Player>,
    own: Query<(Entity, &Position, &Rotation), (With<Ship>, Without<RemoteShip>)>,
    mut proxies: Query<(&mut Position, &mut Rotation, &mut LinearVelocity, &mut AngularVelocity, &mut RemoteShip), With<RemoteShip>>,
    mut walkers: Query<&mut WorldPose, With<RemoteWalker>>,
    hull: Option<Res<SessionHull>>,
    mut stress: ResMut<HullStress>,
) {
    let net = &mut *net;
    if let Some(h) = hull {
        net.hull = h.0;
    }
    let now = net.now();
    // Headless has no camera: the own ship (or the one a guest is aboard) is the view, so the
    // render origin follows it.
    if net.cfg.headless {
        let adopted = net.adopted.iter().filter_map(|o| net.proxies.get(o)).find_map(|e| proxies.get(*e).ok().map(|(p, ..)| p.0));
        if let Some(p) = own.single().ok().map(|(_, p, _)| p.0).or(adopted) {
            origin.view = p;
        }
    }
    let incoming: Vec<_> = {
        let rx = net.rx.lock().unwrap();
        std::iter::from_fn(|| rx.try_recv().ok()).take(512).collect()
    };
    for (from, data, arrival) in incoming {
        match net.rx_link.as_mut() {
            Some(link) => link.enqueue(now, (from, data)),
            None => net.handle(from, &data, arrival),
        }
    }
    let delayed = net.rx_link.as_mut().map(|l| l.ready(now)).unwrap_or_default();
    for (from, data) in delayed {
        net.handle(from, &data, now);
    }
    let server_now = net.clock.server_now(now);
    // Owners that went silent leave. A walker inside their ship is put back into the planet frame.
    let gone: Vec<u32> = net.seen.iter().filter(|(_, t)| now - **t > EXPIRY).map(|(o, _)| *o).collect();
    for o in gone {
        net.seen.remove(&o);
        net.hist.remove(&o);
        if net.adopted.contains(&o) {
            // The ship is this process's only one: it stops where it was last seen, the walker
            // stays aboard, and snapshots that return carry it on.
            if let Some(e) = net.proxies.get(&o)
                && let Ok((_, _, mut v, mut w, mut rs)) = proxies.get_mut(*e)
            {
                v.0 = Vec3::ZERO;
                w.0 = Vec3::ZERO;
                rs.bits.thrust = DVec3::ZERO;
                rs.bits.boost = false;
                stress.0 = 0.0;
            }
        } else if let Some(e) = net.proxies.remove(&o) {
            if let Ok(mut pl) = players.single_mut() {
                if pl.ship == Some(e) {
                    if let Ok((p, r, v, ..)) = proxies.get(e) {
                        let f = walker_core::Frame { origin: p.0, rot: r.0.wide() };
                        pl.w.change_frame(&f, &walker_core::Frame::IDENTITY, v.0.wide());
                        pl.ship = None;
                    }
                }
            }
            commands.entity(e).despawn();
        }
        if let Some(e) = net.walkers.remove(&o) {
            commands.entity(e).despawn();
        }
        println!("NET LEAVE owner={o}");
    }
    let target = server_now - net.cfg.buffer;
    let samples: HashMap<u32, net_core::buffer::Sample> =
        net.hist.iter().filter_map(|(o, b)| b.sample_extrapolated(target, net.cfg.extrapolate_ms / 1000.0).map(|s| (*o, s))).collect();
    for (&owner, sample) in &samples {
        let s = &sample.s;
        net.st.displayed += 1;
        if sample.mode == Mode::Hold {
            net.st.holds += 1;
        }
        let pos = net.centres[0] + s.p;
        let ahead = net.hist[&owner].sample(target + TICK_S).map(|x| x.s.q).unwrap_or(s.q);
        let spin = {
            let d = ahead * s.q.inverse();
            let (axis, angle) = d.to_axis_angle();
            let angle = if angle > std::f64::consts::PI { angle - std::f64::consts::TAU } else { angle };
            axis * angle / TICK_S
        };
        match net.proxies.get(&owner).copied() {
            Some(e) => {
                if let Ok((mut p, mut r, mut v, mut w, mut rs)) = proxies.get_mut(e) {
                    p.0 = pos;
                    r.0 = s.q.as_quat();
                    v.0 = s.v.as_vec3();
                    w.0 = if spin.is_finite() { spin.as_vec3() } else { Vec3::ZERO };
                    rs.lag = s.lag;
                    rs.bits = ShipBits::from_flags(s.flags);
                    if net.adopted.contains(&owner) {
                        net.posed.insert(owner);
                        // The ship this crew is aboard, at the same time as its pose.
                        stress.0 = s.stress as f32;
                    }
                }
            }
            // No ship of its own: only its walker is shown.
            None if ShipBits::from_flags(s.flags).absent => {}
            None => {
                let e = spawn_proxy(&mut commands, owner, pos, s.q);
                net.proxies.insert(owner, e);
            }
        }
    }
    for (&owner, sample) in &samples {
        let s = &sample.s;
        let (pos, rot, aboard) = match s.frame {
            FrameKind::Planet => (net.centres[0] + s.wp, s.wq, None),
            FrameKind::Ship => {
                let parent = if s.frame_id == net.cfg.slot {
                    own.single().ok().map(|(e, p, r)| (e, p.0, r.0.wide()))
                } else {
                    samples.get(&s.frame_id).zip(net.proxies.get(&s.frame_id)).map(|(x, e)| (*e, net.centres[0] + x.s.p, x.s.q))
                };
                match parent {
                    Some((ship, pp, pr)) => (pp + pr * s.wp, pr * s.wq, Some(Aboard { ship, pos: s.wp, rot: s.wq })),
                    None => continue,
                }
            }
        };
        let e = match net.walkers.get(&owner).copied() {
            Some(e) => {
                if let Ok(mut wp) = walkers.get_mut(e) {
                    wp.pos = pos;
                    wp.rot = rot;
                }
                e
            }
            None => {
                let e = commands.spawn((RemoteWalker { owner }, WorldPose { pos, rot }, Transform::default(), Visibility::default())).id();
                net.walkers.insert(owner, e);
                e
            }
        };
        match aboard {
            Some(a) => commands.entity(e).insert(a),
            None => commands.entity(e).remove::<Aboard>(),
        };
    }
}

pub fn net_post(
    mut net: ResMut<Net>,
    planet: Res<PlanetRes>,
    ships: Query<(&Position, &Rotation, &LinearVelocity, &Ship), Without<RemoteShip>>,
    adopted: Query<(&Position, &Rotation, &LinearVelocity, &Ship), With<RemoteShip>>,
    remote_ships: Query<&RemoteShip>,
    players: Query<&Player>,
    stress: Res<HullStress>,
) {
    let net = &mut *net;
    let now = net.now();
    // A guest without a ship of its own sends the one it is aboard, marked absent.
    let own = ships.single().ok();
    let absent = own.is_none();
    let (Some((p, r, v, ship)), Ok(pl)) = (own.or_else(|| adopted.single().ok()), players.single()) else { return };
    if net.refused.is_some() {
        return;
    }
    if !net.cfg.host {
        let host = net.host_addr.unwrap();
        if !net.ready {
            net.hello_accum += TICK_S;
            if net.hello_accum >= 0.25 {
                net.hello_accum = 0.0;
                let hello = Packet::Hello { slot: net.cfg.slot as u8, planet: planet.id.0, protocol: PROTOCOL, hull: net.hull }.encode();
                net.send(&hello, host);
            }
        } else {
            net.ping_accum += TICK_S;
            if net.ping_accum >= 0.5 || !net.clock.ready {
                net.ping_accum = 0.0;
                let ping = Packet::Ping { sent: now }.encode();
                net.send(&ping, host);
            }
        }
    }
    net.send_accum += TICK_S;
    if net.send_accum >= 1.0 / net.cfg.rate && net.ready && net.clock.ready {
        net.send_accum %= 1.0 / net.cfg.rate;
        net.seq += 1;
        // The cabin the walker is in: own ship, or the owner of the remote ship it boarded.
        let frame_owner = pl.ship.and_then(|e| remote_ships.get(e).ok()).map(|r| r.owner).unwrap_or(net.cfg.slot);
        let mut s = crate::net::build_snapshot(net.cfg.slot, frame_owner, planet.id.wire(), net.clock.server_now(now), net.seq, &planet, (p, r, v), pl);
        s.lag = ship.lag.level;
        s.stress = if absent { 0.0 } else { f64::from(stress.0) };
        s.flags = if absent {
            ShipBits { absent: true, ..Default::default() }
        } else {
            ShipBits { absent: false, parked: ship.parked, grounded: ship.grounded, piloted: ship.piloted, boost: ship.boost_active(), gear_up: !ship.gear.down, drive_off: !ship.drive.on, thrust: ship.thrust_signal() }
        }
        .to_flags();
        let bytes = wire::encode_snapshot(&s);
        let to: Vec<SocketAddr> = if net.cfg.host { net.peers.values().map(|p| p.addr).collect() } else { vec![net.host_addr.unwrap()] };
        for a in to {
            net.send(&bytes, a);
        }
    }
}
