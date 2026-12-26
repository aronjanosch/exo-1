//! Room to fly around the places a ship lands at (`borders`): from the edge of the levelled
//! ground outward the terrain rises no steeper than `SLOPE_DEG`, up to `FULL_M`, and the limit
//! fades out by `OUT_M`. Lower ground stays. It acts on the finished height, after the drainage,
//! where the places' ground edits are.
use crate::math::*;
use crate::place::Place;
use crate::planet::Planet;
use crate::recipe::Edit;

pub const SLOPE_DEG: f64 = 20.0;
pub const FULL_M: f64 = 250.0;
pub const OUT_M: f64 = 500.0;
/// Half width of the soft corner between the ground and the limit (m of height).
const SOFT_M: f64 = 6.0;
/// Spacing of the points that are looked at on levelled ground (m).
const STEP_M: f64 = 4.0;

#[derive(Clone, Copy, Debug)]
enum Level {
    /// A place with pads and no levelled ground: the limit starts at its centre.
    Point,
    Disc(f64),
    Rect(f64, f64),
}

impl Level {
    fn of(p: &Place) -> Level {
        let flat = p.edits.iter().find_map(|e| match *e {
            Edit::Flatten { radius_m: Some(r), .. } => Some(Level::Disc(r)),
            Edit::Flatten { half_extent_m: Some([x, y]), .. } => Some(Level::Rect(x, y)),
            _ => None,
        });
        flat.unwrap_or(Level::Point)
    }

    /// Metres outside the levelled ground of a point `x`, `y` metres from the centre.
    fn outside(self, x: f64, y: f64) -> f64 {
        match self {
            Level::Point => x.hypot(y),
            Level::Disc(r) => (x.hypot(y) - r).max(0.0),
            Level::Rect(hx, hy) => (x.abs() - hx).max(0.0).hypot((y.abs() - hy).max(0.0)),
        }
    }
}

/// Places high in a massif: the limit would cut hundreds of metres off the mountain they are
/// there for, so they keep their walls.
const IN_THE_MOUNTAINS: [&str; 2] = ["noodle_town", "noodle_scrub"];

/// A place a ship lands at: the start, and every place with a pad.
pub fn is_landing_place(p: &Place) -> bool {
    (!p.pads.is_empty() || p.id == "start_plot") && !IN_THE_MOUNTAINS.contains(&p.id.as_str())
}

#[derive(Clone, Debug)]
pub(crate) struct Room {
    dir: V3,
    cos_reach: f64,
    east: V3,
    north: V3,
    ground_m: f64,
    level: Level,
}

impl Planet {
    /// The directions of the points on a place's levelled ground (none without any).
    pub fn levelled_points(&self, id: &str) -> Vec<V3> {
        let Some(p) = self.places.iter().find(|p| p.id == id) else { return Vec::new() };
        let level = Level::of(p);
        let (hx, hy) = match level {
            Level::Point => return Vec::new(),
            Level::Disc(r) => (r, r),
            Level::Rect(x, y) => (x, y),
        };
        let site = p.site(0.0, self.radius);
        let (nx, ny) = ((hx / STEP_M).floor() as i32, (hy / STEP_M).floor() as i32);
        (-nx..=nx)
            .flat_map(|i| (-ny..=ny).map(move |j| (f64::from(i) * STEP_M, f64::from(j) * STEP_M)))
            .filter(|&(x, y)| level.outside(x, y) == 0.0)
            .map(|(x, y)| (site.dir + (site.east * x + site.north * y) * (1.0 / self.radius)).normalized())
            .collect()
    }

    /// The rooms of the placed sites; call once the sites stand.
    pub(crate) fn lay_rooms(&self) -> Vec<Room> {
        if !self.recipe.pieces.borders {
            return Vec::new();
        }
        self.places
            .iter()
            .filter(|p| is_landing_place(p))
            .filter_map(|p| {
                let s = self.sites.iter().find(|s| s.id == p.id)?;
                let level = Level::of(p);
                let span = match level {
                    Level::Point => 0.0,
                    Level::Disc(r) => r,
                    Level::Rect(x, y) => x.hypot(y),
                };
                Some(Room { dir: s.dir, cos_reach: ((span + OUT_M) / self.radius).cos(), east: s.east, north: s.north, ground_m: s.ground_m, level })
            })
            .collect()
    }

    /// Whether any limit may act at `dir`.
    pub(crate) fn in_room(&self, dir: V3) -> bool {
        self.rooms.iter().any(|r| dir.dot(r.dir) > r.cos_reach)
    }

    /// The height `h` at `dir` under the limits of the places in reach.
    pub(crate) fn room(&self, dir: V3, mut h: f64) -> f64 {
        for r in &self.rooms {
            if dir.dot(r.dir) <= r.cos_reach {
                continue;
            }
            let x = self.radius * dir.dot(r.east).clamp(-1.0, 1.0).asin();
            let y = self.radius * dir.dot(r.north).clamp(-1.0, 1.0).asin();
            let out = r.level.outside(x, y);
            if out >= OUT_M {
                continue;
            }
            // Heights over the place. The soft corner narrows to nothing at the edge of the
            // levelled ground: the slope starts right there, with no lip and nothing taken off
            // the levelled ground itself.
            let (up, limit) = (h - r.ground_m, out * SLOPE_DEG.to_radians().tan());
            let soft = SOFT_M.min(limit);
            let over = up - limit + soft;
            if over <= 0.0 {
                continue;
            }
            let cut = if over >= 2.0 * soft { up - limit } else { over * over / (4.0 * soft) };
            h -= cut * (1.0 - smoothstep(FULL_M, OUT_M, out));
        }
        h
    }
}
