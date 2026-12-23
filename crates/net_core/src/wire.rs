//! Datagram format between processes (the Bevy crate owns the sockets). First byte is a magic,
//! second the type. Everything but snapshots is tiny; all of it is plain numbers.
use crate::loose::BodyDatagram;
use crate::reliable::Datagram;
use crate::snapshot::{Snapshot, SIZE};

pub const MAGIC: u8 = 0xE1;
/// IPv4 + UDP header bytes per datagram, for the "on the wire" estimate (no Ethernet framing).
pub const UDP_IP_OVERHEAD: usize = 28;

/// The session's wire version: raised whenever two builds could no longer play together.
pub const PROTOCOL: u16 = 15;

/// Which hull the host's ship has: the kind, and for a hull built from a file the fingerprint of
/// that file, so both sides build the same colliders.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct HullId {
    pub kind: u8,
    pub geometry: u32,
}

impl HullId {
    pub const KACKFASS_1: HullId = HullId { kind: 1, geometry: 0 };
    /// The kind of the starter-ship trial's hull; its `geometry` is the manifest's fingerprint.
    pub const STARTER_KIND: u8 = 2;
    /// The starter trial with the delivery order (`--delivery`): both sides must run it or neither.
    pub const STARTER_DELIVERY_KIND: u8 = 3;
}

/// FNV-1a 32 over the text without `\r`: a Windows checkout may differ in line endings only.
pub fn fingerprint(text: &str) -> u32 {
    text.bytes().filter(|b| *b != b'\r').fold(0x811c_9dc5, |h, b| (h ^ u32::from(b)).wrapping_mul(0x0100_0193))
}

/// Why the host does not let a peer in; the values are the host's.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Refusal {
    Protocol { host: u16 },
    Hull { host: HullId },
}

#[derive(Debug, Clone, PartialEq)]
pub enum Packet {
    Hello { slot: u8, planet: u8, protocol: u16, hull: HullId },
    Accepted { slot: u8, hull: HullId },
    Refused(Refusal),
    Ping { sent: f64 },
    Pong { sent: f64, server_time: f64 },
    Snapshot(Snapshot),
    Bye { slot: u8 },
    Reliable(Datagram),
    Bodies(BodyDatagram),
}

const T_HELLO: u8 = 1;
const T_ACCEPTED: u8 = 2;
const T_PING: u8 = 3;
const T_PONG: u8 = 4;
const T_SNAPSHOT: u8 = 5;
const T_BYE: u8 = 6;
const T_RELIABLE: u8 = 7;
const T_BODIES: u8 = 8;
const T_REFUSED: u8 = 9;

const R_PROTOCOL: u8 = 1;
const R_HULL: u8 = 2;

fn put_hull(b: &mut Vec<u8>, h: HullId) {
    b.push(h.kind);
    b.extend_from_slice(&h.geometry.to_le_bytes());
}

fn get_hull(b: &[u8]) -> HullId {
    HullId { kind: b[0], geometry: u32::from_le_bytes([b[1], b[2], b[3], b[4]]) }
}

pub fn encode_snapshot(s: &Snapshot) -> Vec<u8> {
    let mut b = Vec::with_capacity(2 + SIZE);
    b.extend_from_slice(&[MAGIC, T_SNAPSHOT]);
    b.extend_from_slice(&s.encode());
    b
}

/// Datagram for an already encoded snapshot (the host relays the bytes unchanged).
pub fn wrap_snapshot_bytes(body: &[u8]) -> Vec<u8> {
    let mut b = Vec::with_capacity(2 + body.len());
    b.extend_from_slice(&[MAGIC, T_SNAPSHOT]);
    b.extend_from_slice(body);
    b
}

impl Packet {
    pub fn encode(&self) -> Vec<u8> {
        match self {
            Packet::Hello { slot, planet, protocol, hull } => {
                let mut b = vec![MAGIC, T_HELLO, *slot, *planet];
                b.extend_from_slice(&protocol.to_le_bytes());
                put_hull(&mut b, *hull);
                b
            }
            Packet::Accepted { slot, hull } => {
                let mut b = vec![MAGIC, T_ACCEPTED, *slot];
                put_hull(&mut b, *hull);
                b
            }
            Packet::Refused(Refusal::Protocol { host }) => [&[MAGIC, T_REFUSED, R_PROTOCOL][..], &host.to_le_bytes()].concat(),
            Packet::Refused(Refusal::Hull { host }) => {
                let mut b = vec![MAGIC, T_REFUSED, R_HULL];
                put_hull(&mut b, *host);
                b
            }
            Packet::Ping { sent } => [&[MAGIC, T_PING][..], &sent.to_le_bytes()].concat(),
            Packet::Pong { sent, server_time } => [&[MAGIC, T_PONG][..], &sent.to_le_bytes(), &server_time.to_le_bytes()].concat(),
            Packet::Snapshot(s) => encode_snapshot(s),
            Packet::Bye { slot } => vec![MAGIC, T_BYE, *slot],
            Packet::Reliable(d) => [&[MAGIC, T_RELIABLE][..], &d.encode()].concat(),
            Packet::Bodies(d) => [&[MAGIC, T_BODIES][..], &d.encode()].concat(),
        }
    }

    pub fn decode(b: &[u8]) -> Option<Packet> {
        if b.len() < 3 || b[0] != MAGIC {
            return None;
        }
        let f64_at = |o: usize| -> Option<f64> {
            let v = f64::from_le_bytes(b.get(o..o + 8)?.try_into().ok()?);
            v.is_finite().then_some(v)
        };
        match (b[1], b.len()) {
            // A build before the protocol number: kept readable so the host can say why not.
            (T_HELLO, 4) => Some(Packet::Hello { slot: b[2], planet: b[3], protocol: 0, hull: HullId::KACKFASS_1 }),
            (T_HELLO, 11) => Some(Packet::Hello { slot: b[2], planet: b[3], protocol: u16::from_le_bytes([b[4], b[5]]), hull: get_hull(&b[6..]) }),
            (T_ACCEPTED, 8) => Some(Packet::Accepted { slot: b[2], hull: get_hull(&b[3..]) }),
            (T_REFUSED, 5) if b[2] == R_PROTOCOL => Some(Packet::Refused(Refusal::Protocol { host: u16::from_le_bytes([b[3], b[4]]) })),
            (T_REFUSED, 8) if b[2] == R_HULL => Some(Packet::Refused(Refusal::Hull { host: get_hull(&b[3..]) })),
            (T_PING, 10) => Some(Packet::Ping { sent: f64_at(2)? }),
            (T_PONG, 18) => Some(Packet::Pong { sent: f64_at(2)?, server_time: f64_at(10)? }),
            (T_SNAPSHOT, n) if n == 2 + SIZE => Snapshot::decode(&b[2..]).map(Packet::Snapshot),
            (T_BYE, 3) => Some(Packet::Bye { slot: b[2] }),
            (T_RELIABLE, _) => Datagram::decode(&b[2..]).map(Packet::Reliable),
            (T_BODIES, _) => BodyDatagram::decode(&b[2..]).map(Packet::Bodies),
            _ => None,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::loose::{BodyFrame, BodyState};
    use crate::reliable::Frame;
    use glam::{DQuat, DVec3};

    #[test]
    fn join_packets_round_trip() {
        let hull = HullId { kind: HullId::STARTER_KIND, geometry: 0xDEAD_BEEF };
        for p in [
            Packet::Hello { slot: 2, planet: 1, protocol: PROTOCOL, hull },
            Packet::Accepted { slot: 2, hull },
            Packet::Refused(Refusal::Protocol { host: 7 }),
            Packet::Refused(Refusal::Hull { host: hull }),
        ] {
            let b = p.encode();
            assert_eq!(Packet::decode(&b), Some(p.clone()), "{p:?}");
            // Short and long packets are nothing (an 11-byte hello cut to 4 bytes is the old format).
            for n in (0..b.len()).filter(|n| !(b[1] == T_HELLO && *n == 4)) {
                assert_eq!(Packet::decode(&b[..n]), None, "{p:?} cut to {n}");
            }
            assert_eq!(Packet::decode(&[&b[..], &[0]].concat()), None, "{p:?} too long");
        }
        assert_eq!(Packet::decode(&[MAGIC, T_HELLO, 3, 0]), Some(Packet::Hello { slot: 3, planet: 0, protocol: 0, hull: HullId::KACKFASS_1 }));
        assert_eq!(Packet::decode(&[MAGIC, T_REFUSED, 99, 0, 0]), None);
    }

    #[test]
    fn a_fingerprint_ignores_line_endings_only() {
        assert_eq!(fingerprint("a\nb\n"), fingerprint("a\r\nb\r\n"));
        assert_ne!(fingerprint("a\nb\n"), fingerprint("a\nc\n"));
        assert_eq!(fingerprint(""), 0x811c_9dc5);
        assert_eq!(fingerprint("a"), 0xe40c_292c);
    }

    #[test]
    fn reliable_and_body_packets_round_trip() {
        let r = Packet::Reliable(Datagram { next: 3, sack: 1, frames: vec![Frame { seq: 3, more: false, data: b"hi".to_vec() }] });
        assert_eq!(Packet::decode(&r.encode()), Some(r));
        let b = Packet::Bodies(BodyDatagram { t: 2.0, seq: 1, bodies: vec![BodyState { id: 4, frame: BodyFrame::Ship(1), pos: DVec3::new(1.0, 2.0, 3.0), vel: DVec3::ZERO, rot: DQuat::IDENTITY }] });
        assert_eq!(Packet::decode(&b.encode()), Some(b));
        assert!(Packet::decode(&[MAGIC, T_RELIABLE, 1, 2, 3]).is_none() && Packet::decode(&[MAGIC, T_BODIES, 0, 0]).is_none());
    }
}
