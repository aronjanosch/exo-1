//! Fixed data-only wire format, 148 bytes, little endian. Planet-relative f64 positions, f32
//! velocities and quaternions. Never anything but plain numbers.
use crate::MAX_OWNER;
use glam::{DQuat, DVec3};

pub const SIZE: usize = 148;
pub const VERSION: u32 = 2;
/// A walker is always within its planet's own range (or a cabin); anything beyond is absurd.
const MAX_WALKER_RANGE: f64 = 1.0e6;

/// What the receiver's system allows: the planet ids it knows, and how far from its planet's
/// centre and how fast a ship can be. Derived from the loaded system (a warping ship is millions
/// of metres out at up to the drive's top speed), never fixed here.
#[derive(Copy, Clone, Debug, PartialEq)]
pub struct Limits {
    pub planets: u32,
    pub ship_position: f64,
    pub ship_speed: f64,
}

impl Limits {
    pub fn admits(&self, s: &Snapshot) -> bool {
        s.planet < self.planets && s.p.length() <= self.ship_position && s.v.length() <= self.ship_speed
    }
}

#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub enum FrameKind {
    Planet = 0,
    Ship = 1,
}

/// What `Snapshot::flags` says in a live snapshot (recorded ones keep their own phases there).
#[derive(Copy, Clone, Debug, Default, PartialEq)]
pub struct ShipBits {
    /// The sender has no ship of its own: the pose is only its picture of somebody else's.
    pub absent: bool,
    pub parked: bool,
    pub grounded: bool,
    pub piloted: bool,
    pub boost: bool,
    /// The landing gear is asked up (`flight_core::gear`).
    pub gear_up: bool,
    /// The pilot has not released the drive.
    pub drive_off: bool,
    /// Signed thrust share per ship axis, -1..1; one i8 each on the wire.
    pub thrust: DVec3,
}

impl ShipBits {
    pub fn to_flags(self) -> u32 {
        let byte = |x: f64| if x.is_finite() { (x.clamp(-1.0, 1.0) * 127.0).round() as i8 as u8 } else { 0 };
        let low = [self.absent, self.parked, self.grounded, self.piloted, self.boost, self.gear_up, self.drive_off].iter().enumerate().fold(0u8, |b, (i, on)| b | (u8::from(*on) << i));
        u32::from_le_bytes([low, byte(self.thrust.x), byte(self.thrust.y), byte(self.thrust.z)])
    }

    pub fn from_flags(flags: u32) -> ShipBits {
        let [low, x, y, z] = flags.to_le_bytes();
        let bit = |i: u8| low & (1 << i) != 0;
        let share = |b: u8| (f64::from(b as i8) / 127.0).max(-1.0);
        ShipBits { absent: bit(0), parked: bit(1), grounded: bit(2), piloted: bit(3), boost: bit(4), gear_up: bit(5), drive_off: bit(6), thrust: DVec3::new(share(x), share(y), share(z)) }
    }
}

#[derive(Copy, Clone, Debug, PartialEq)]
pub struct Snapshot {
    pub owner: u32,
    pub planet: u32,
    pub frame: FrameKind,
    /// Owner of the ship the walker is in (frame == Ship), else 0.
    pub frame_id: u32,
    pub seq: u32,
    /// Shared (server) time in seconds.
    pub t: f64,
    pub p: DVec3,
    pub v: DVec3,
    pub q: DQuat,
    /// Walker: planet-relative or ship-local depending on `frame`.
    pub wp: DVec3,
    pub wv: DVec3,
    pub wq: DQuat,
    pub flags: u32,
    pub input_tick: u32,
    /// Cabin gravity (LAG) level of the ship, 0..1; sent as one byte.
    pub lag: f64,
    /// How close the sender's cabin field is to its cap, 0..1; one byte.
    pub stress: f64,
}

impl Snapshot {
    pub fn new(owner: u32, t: f64, p: DVec3, v: DVec3, q: DQuat) -> Snapshot {
        Snapshot {
            owner,
            planet: 0,
            frame: FrameKind::Planet,
            frame_id: 0,
            seq: 0,
            t,
            p,
            v,
            q,
            wp: p + DVec3::new(6.0, 0.0, 0.0),
            wv: v,
            wq: q,
            flags: 0,
            input_tick: 0,
            lag: 1.0,
            stress: 0.0,
        }
    }

    /// Re-expresses the positions (ship, and walker while in the planet frame) relative to planet
    /// `to` instead of `self.planet`. With one common frame the buffer interpolates straight
    /// through a change of the sender's planet (it holds the older sample across one otherwise).
    /// False, and nothing changes, for a planet id without a centre.
    pub fn to_frame_of(&mut self, centres: &[DVec3], to: usize) -> bool {
        let (Some(from), Some(dest)) = (centres.get(self.planet as usize), centres.get(to)) else {
            return false;
        };
        let shift = *from - *dest;
        self.p += shift;
        if self.frame == FrameKind::Planet {
            self.wp += shift;
        }
        self.planet = to as u32;
        true
    }

    pub fn encode(&self) -> [u8; SIZE] {
        let mut b = [0u8; SIZE];
        b[0..4].copy_from_slice(&VERSION.to_le_bytes());
        b[4..8].copy_from_slice(&self.owner.to_le_bytes());
        b[8..12].copy_from_slice(&self.planet.to_le_bytes());
        b[12..16].copy_from_slice(&(self.frame as u32).to_le_bytes());
        b[16..20].copy_from_slice(&self.frame_id.to_le_bytes());
        b[20..24].copy_from_slice(&self.seq.to_le_bytes());
        b[24..32].copy_from_slice(&self.t.to_le_bytes());
        put_d(&mut b, 32, self.p);
        put_f(&mut b, 56, self.v);
        put_q(&mut b, 68, self.q);
        put_d(&mut b, 84, self.wp);
        put_f(&mut b, 108, self.wv);
        put_q(&mut b, 120, self.wq);
        b[136..140].copy_from_slice(&self.flags.to_le_bytes());
        b[140..144].copy_from_slice(&self.input_tick.to_le_bytes());
        // Lag, two zero bytes, stress. (NaN becomes 0 in the cast.)
        let byte = |x: f64| (x.clamp(0.0, 1.0) * 255.0).round() as u8;
        b[144..148].copy_from_slice(&[byte(self.lag), 0, 0, byte(self.stress)]);
        b
    }

    /// None for anything invalid: wrong size or version, unknown owner/frame, parent id missing,
    /// non-finite values, a walker out of range. Planet id and ship range depend on the system:
    /// `Limits::admits`.
    pub fn decode(b: &[u8]) -> Option<Snapshot> {
        if b.len() != SIZE || u32_at(b, 0) != VERSION {
            return None;
        }
        let owner = u32_at(b, 4);
        let planet = u32_at(b, 8);
        let frame_raw = u32_at(b, 12);
        let frame_id = u32_at(b, 16);
        if !(1..=MAX_OWNER).contains(&owner) || frame_raw > 1 || frame_id > MAX_OWNER {
            return None;
        }
        let frame = if frame_raw == 1 { FrameKind::Ship } else { FrameKind::Planet };
        if frame == FrameKind::Ship && frame_id == 0 {
            return None;
        }
        let t = f64_at(b, 24);
        if !t.is_finite() || t < 0.0 {
            return None;
        }
        let (p, v, wp, wv) = (get_d(b, 32), get_f(b, 56), get_d(b, 84), get_f(b, 108));
        for (x, max) in [(p, f64::MAX), (v, f64::MAX), (wp, MAX_WALKER_RANGE), (wv, MAX_WALKER_RANGE)] {
            if !x.is_finite() || x.length() > max {
                return None;
            }
        }
        let (q, wq) = (get_q(b, 68)?, get_q(b, 120)?);
        let [lag, pad_a, pad_b, stress] = u32_at(b, 144).to_le_bytes();
        if pad_a != 0 || pad_b != 0 {
            return None;
        }
        Some(Snapshot { owner, planet, frame, frame_id, seq: u32_at(b, 20), t, p, v, q, wp, wv, wq, flags: u32_at(b, 136), input_tick: u32_at(b, 140), lag: f64::from(lag) / 255.0, stress: f64::from(stress) / 255.0 })
    }
}

fn u32_at(b: &[u8], o: usize) -> u32 {
    u32::from_le_bytes(b[o..o + 4].try_into().unwrap())
}
fn f32_at(b: &[u8], o: usize) -> f32 {
    f32::from_le_bytes(b[o..o + 4].try_into().unwrap())
}
fn f64_at(b: &[u8], o: usize) -> f64 {
    f64::from_le_bytes(b[o..o + 8].try_into().unwrap())
}
fn put_d(b: &mut [u8], o: usize, v: DVec3) {
    for (i, c) in [v.x, v.y, v.z].into_iter().enumerate() {
        b[o + i * 8..o + i * 8 + 8].copy_from_slice(&c.to_le_bytes());
    }
}
fn put_f(b: &mut [u8], o: usize, v: DVec3) {
    for (i, c) in [v.x, v.y, v.z].into_iter().enumerate() {
        b[o + i * 4..o + i * 4 + 4].copy_from_slice(&(c as f32).to_le_bytes());
    }
}
fn put_q(b: &mut [u8], o: usize, q: DQuat) {
    for (i, c) in [q.x, q.y, q.z, q.w].into_iter().enumerate() {
        b[o + i * 4..o + i * 4 + 4].copy_from_slice(&(c as f32).to_le_bytes());
    }
}
fn get_d(b: &[u8], o: usize) -> DVec3 {
    DVec3::new(f64_at(b, o), f64_at(b, o + 8), f64_at(b, o + 16))
}
fn get_f(b: &[u8], o: usize) -> DVec3 {
    DVec3::new(f32_at(b, o) as f64, f32_at(b, o + 4) as f64, f32_at(b, o + 8) as f64)
}
fn get_q(b: &[u8], o: usize) -> Option<DQuat> {
    let q = DQuat::from_xyzw(f32_at(b, o) as f64, f32_at(b, o + 4) as f64, f32_at(b, o + 8) as f64, f32_at(b, o + 12) as f64);
    if !q.is_finite() || !(0.5..=1.5).contains(&q.length_squared()) {
        return None;
    }
    Some(q.normalize())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn limits_come_from_the_system() {
        // `new` copies the ship's values into the walker's; a ship in flight has a walker in its cabin.
        let at = |p: DVec3, v: DVec3| {
            let mut s = Snapshot::new(1, 1.0, p, v, DQuat::IDENTITY);
            s.frame = FrameKind::Ship;
            s.frame_id = 1;
            s.wp = DVec3::new(0.0, 0.3, -2.0);
            s.wv = DVec3::ZERO;
            Snapshot::decode(&s.encode()).expect("decodes")
        };
        let lim = Limits { planets: 2, ship_position: 1.0e8, ship_speed: 2.0e6 };
        assert!(lim.admits(&at(DVec3::new(6.0e6, 7000.0, 0.0), DVec3::new(1.0e6, 0.0, 0.0))));
        assert!(!lim.admits(&at(DVec3::new(2.0e8, 0.0, 0.0), DVec3::ZERO)));
        assert!(!lim.admits(&at(DVec3::ZERO, DVec3::new(5.0e6, 0.0, 0.0))));
        let mut s = at(DVec3::ZERO, DVec3::ZERO);
        s.planet = 7;
        let mut r = Snapshot::decode(&s.encode()).unwrap();
        assert!(!lim.admits(&r));
        let centres = [DVec3::ZERO, DVec3::new(12_500_000.0, 0.0, 0.0)];
        assert!(!r.to_frame_of(&centres, 0));
        assert_eq!(r.planet, 7);
        r.planet = u32::MAX;
        assert!(!r.to_frame_of(&centres, 0));
        let mut w = Snapshot::new(1, 1.0, DVec3::ZERO, DVec3::ZERO, DQuat::IDENTITY);
        w.wp = DVec3::new(5.0e6, 0.0, 0.0);
        assert!(Snapshot::decode(&w.encode()).is_none());
    }

    #[test]
    fn ship_bits_round_trip_through_the_flags() {
        for (i, thrust) in [DVec3::ZERO, DVec3::new(1.0, -1.0, 0.5), DVec3::new(-0.013, 0.7, -0.99)].into_iter().enumerate() {
            let on = |n: usize| (i + n) % 2 == 0;
            let a = ShipBits { absent: on(0), parked: on(1), grounded: on(0), piloted: on(1), boost: on(0), gear_up: on(1), drive_off: on(0), thrust };
            let mut s = Snapshot::new(1, 1.0, DVec3::ZERO, DVec3::ZERO, DQuat::IDENTITY);
            s.flags = a.to_flags();
            let b = ShipBits::from_flags(Snapshot::decode(&s.encode()).unwrap().flags);
            assert_eq!((a.absent, a.parked, a.grounded, a.piloted, a.boost), (b.absent, b.parked, b.grounded, b.piloted, b.boost));
            assert!((a.thrust - b.thrust).abs().max_element() <= 1.0 / 127.0, "{thrust} -> {}", b.thrust);
        }
        let bad = ShipBits { thrust: DVec3::new(f64::NAN, f64::INFINITY, 2.0), ..Default::default() };
        assert_eq!(ShipBits::from_flags(bad.to_flags()).thrust, DVec3::new(0.0, 0.0, 1.0));
        assert!(ShipBits::from_flags(u32::MAX).thrust.abs().max_element() <= 1.0);
    }

    #[test]
    fn stress_round_trips_and_hostile_bytes_stay_in_range() {
        let mut s = Snapshot::new(1, 1.0, DVec3::ZERO, DVec3::ZERO, DQuat::IDENTITY);
        s.lag = 0.4;
        for x in [0.0, 0.5, 1.0] {
            s.stress = x;
            let r = Snapshot::decode(&s.encode()).unwrap();
            assert!((r.stress - x).abs() <= 0.5 / 255.0 && (r.lag - 0.4).abs() <= 0.5 / 255.0, "{x} -> {}", r.stress);
        }
        for (bad, want) in [(f64::NAN, 0.0), (f64::INFINITY, 1.0), (-3.0, 0.0), (9.0, 1.0)] {
            s.stress = bad;
            assert_eq!(Snapshot::decode(&s.encode()).unwrap().stress, want, "{bad}");
        }
        for byte in 0..=255u8 {
            let mut wire = s.encode();
            wire[147] = byte;
            let got = Snapshot::decode(&wire).unwrap().stress;
            assert!(got.is_finite() && (0.0..=1.0).contains(&got));
        }
    }

    #[test]
    fn frame_change_keeps_the_world_position() {
        let centres = [DVec3::ZERO, DVec3::new(12_500_000.0, 0.0, 0.0)];
        let mut s = Snapshot::new(1, 1.0, DVec3::new(10.0, 20.0, 30.0), DVec3::ZERO, DQuat::IDENTITY);
        s.planet = 1;
        s.wp = DVec3::new(1.0, 2.0, 3.0);
        let world = (centres[1] + s.p, centres[1] + s.wp);
        assert!(s.to_frame_of(&centres, 0));
        assert_eq!(s.planet, 0);
        assert_eq!((s.p, s.wp), world);
        let mut c = Snapshot::new(1, 1.0, DVec3::ZERO, DVec3::ZERO, DQuat::IDENTITY);
        c.planet = 1;
        c.frame = FrameKind::Ship;
        c.frame_id = 1;
        c.wp = DVec3::new(0.0, 0.3, -2.0);
        assert!(c.to_frame_of(&centres, 0));
        assert_eq!(c.wp, DVec3::new(0.0, 0.3, -2.0));
    }
}
