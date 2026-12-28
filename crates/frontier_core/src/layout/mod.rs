//! A port's plan: where the pad, the houses, the ways and the pipe go. Three methods plus a
//! variant of the baseline build the same programme, so that a comparison shows the method.
pub mod built;
pub mod grown;
pub mod kit;
pub mod route;
pub mod stamp;
pub mod street;

use crate::Rng;
use crate::ground::Ground;
use glam::DVec2;

pub const PAD_R: f64 = 14.0;
/// Ground beside the pad that eases back to the terrain, as in the game's places.
pub const PAD_ROLL: f64 = 14.0;

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Method {
    /// The baseline: one drawn plan on one level plot, as the game's city stands today.
    Stamp,
    /// The same plan on the bare terrain.
    Drape,
    /// One main street found by slope cost, houses along its edge, spurs to the rest.
    Street,
    /// House by house where the ground and the neighbours suit it, each joined by its own path.
    Grown,
}
pub const METHODS: [Method; 4] = [Method::Stamp, Method::Drape, Method::Street, Method::Grown];

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Role {
    /// The fizz dock: tops up what the ship runs on. The useful service.
    Dock,
    Canteen,
    Store,
    Workshop,
    /// Catches fog high up and feeds the pipe.
    Condenser,
    /// Beside the pipe, out of the way: the optional discovery.
    Shed,
    Home,
}

#[derive(Clone, Debug)]
pub struct Building {
    pub role: Role,
    pub at: DVec2,
    /// Direction the door faces (rad, counter-clockwise from east).
    pub face: f64,
    /// Half the front and half the depth (m).
    pub half: DVec2,
    pub storeys: u32,
    /// Floor level (m above the base radius).
    pub floor: f64,
}

impl Building {
    pub fn axes(&self) -> (DVec2, DVec2) {
        let f = DVec2::from_angle(self.face);
        (f.perp(), f)
    }
    pub fn door(&self) -> DVec2 {
        self.at + self.axes().1 * (self.half.y + 1.2)
    }
    pub fn corners(&self) -> [DVec2; 4] {
        let (s, f) = self.axes();
        let (s, f) = (s * self.half.x, f * self.half.y);
        [self.at - s - f, self.at + s - f, self.at + s + f, self.at - s + f]
    }
    pub fn roof(&self) -> f64 {
        self.floor + 3.4 * self.storeys as f64
    }
    /// Distance from the footprint, 0 inside.
    pub fn distance(&self, q: DVec2) -> f64 {
        let (s, f) = self.axes();
        let d = q - self.at;
        let o = DVec2::new(d.dot(s).abs() - self.half.x, d.dot(f).abs() - self.half.y);
        o.max(DVec2::ZERO).length()
    }
    /// Footprints closer than `gap` (separating axes; corners a little stricter than needed).
    pub fn near(&self, o: &Building, gap: f64) -> bool {
        let axes = [self.axes().0, self.axes().1, o.axes().0, o.axes().1];
        let (a, b) = (self.corners(), o.corners());
        axes.iter().all(|x| {
            let span = |c: &[DVec2; 4]| c.iter().fold((f64::MAX, f64::MIN), |(lo, hi), p| (lo.min(p.dot(*x)), hi.max(p.dot(*x))));
            let ((al, ah), (bl, bh)) = (span(&a), span(&b));
            al < bh + gap && bl < ah + gap
        })
    }
    /// Lowest and highest bare ground under the footprint.
    pub fn ground_span(&self, g: &Ground) -> (f64, f64) {
        let (s, f) = self.axes();
        let mut span = (f64::MAX, f64::MIN);
        for i in -2..=2 {
            for j in -2..=2 {
                let h = g.height(self.at + s * self.half.x * i as f64 / 2.0 + f * self.half.y * j as f64 / 2.0);
                span = (span.0.min(h), span.1.max(h));
            }
        }
        span
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Way {
    Street,
    Lane,
    Trail,
}

impl Way {
    pub fn half_width(self) -> f64 {
        match self {
            Way::Street => 2.5,
            Way::Lane => 1.5,
            Way::Trail => 0.8,
        }
    }
}

#[derive(Clone, Debug)]
pub struct Path {
    pub way: Way,
    /// Points about 2 m apart.
    pub pts: Vec<DVec2>,
    /// The way's own level at each point.
    pub z: Vec<f64>,
}

#[derive(Clone, Copy, Debug)]
pub struct Disc {
    pub at: DVec2,
    pub r: f64,
    pub level: f64,
}

/// What the plan could not do. Kept, never hidden: these are the spike's failure cases.
#[derive(Clone, Debug, PartialEq)]
pub enum Fault {
    /// No ground good enough for the pad.
    NoPad,
    /// No room for this building.
    NoRoom(Role),
    /// No way found to it.
    NoWay(Role),
}

#[derive(Clone, Debug)]
pub struct Layout {
    pub method: Method,
    pub seed: u64,
    pub pad: Disc,
    pub plaza: Disc,
    pub lookout: Disc,
    pub buildings: Vec<Building>,
    pub paths: Vec<Path>,
    /// From the condenser to the dock.
    pub pipe: Vec<DVec2>,
    /// The one level plot under everything (centre, half extents, level), `Stamp` only.
    pub plot: Option<(DVec2, DVec2, f64)>,
    pub faults: Vec<Fault>,
}

impl Layout {
    pub fn find(&self, role: Role) -> Option<&Building> {
        self.buildings.iter().find(|b| b.role == role)
    }
    /// A number that differs when the plan does (to the millimetre).
    pub fn print(&self) -> u64 {
        let mut h = 0xcbf2_9ce4_8422_2325u64;
        let mut eat = |v: f64| h = (h ^ (v * 1000.0).round() as i64 as u64).wrapping_mul(0x100_0000_01b3);
        for b in &self.buildings {
            [b.at.x, b.at.y, b.floor, b.face].into_iter().for_each(&mut eat);
        }
        for (q, z) in self.paths.iter().flat_map(|p| p.pts.iter().zip(&p.z)) {
            [q.x, q.y, *z].into_iter().for_each(&mut eat);
        }
        h
    }
    pub fn homes(&self) -> impl Iterator<Item = &Building> {
        self.buildings.iter().filter(|b| b.role == Role::Home)
    }
}

/// How much port: everything else is the same in every port.
#[derive(Clone, Copy, Debug)]
pub struct Programme {
    pub homes: usize,
}

impl Default for Programme {
    fn default() -> Self {
        Programme { homes: 8 }
    }
}

pub fn plan(method: Method, g: &Ground, prog: Programme, seed: u64) -> Layout {
    let mut rng = Rng::derive(seed, 0x1a_70);
    match method {
        Method::Stamp => stamp::plan(g, prog, seed, &mut rng, true),
        Method::Drape => stamp::plan(g, prog, seed, &mut rng, false),
        Method::Street => street::plan(g, prog, seed, &mut rng),
        Method::Grown => grown::plan(g, prog, seed, &mut rng),
    }
}
