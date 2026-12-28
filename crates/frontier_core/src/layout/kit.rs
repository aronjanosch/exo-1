//! What all methods share: house sizes, whether a house may stand somewhere, laying a way.
use super::*;
use super::route::{Router, smooth};
use glam::dvec2;
use std::f64::consts::TAU;

/// Highest wall below a floor and deepest cut behind it that still read as a house on a slope (m).
pub const PLINTH_MAX: f64 = 3.0;
pub const CUT_MAX: f64 = 2.5;

pub fn size(role: Role, rng: &mut Rng) -> (DVec2, u32) {
    match role {
        Role::Dock => (dvec2(7.0, 5.0), 2),
        Role::Canteen => (dvec2(6.0, 5.0), 1),
        Role::Store => (dvec2(5.0, 4.0), 1),
        Role::Workshop => (dvec2(6.0, 4.5), 1),
        Role::Condenser => (dvec2(3.0, 3.0), 4),
        Role::Shed => (dvec2(2.5, 2.0), 1),
        Role::Home => (dvec2(rng.range(3.0, 5.0), rng.range(3.0, 4.0)), rng.count(1, 2)),
    }
}

/// The plan while it grows.
pub struct Site<'a> {
    pub g: &'a Ground,
    pub out: Layout,
    pub router: Router,
}

impl<'a> Site<'a> {
    pub fn new(g: &'a Ground, method: Method, seed: u64, pad: Disc) -> Site<'a> {
        let none = Disc { at: pad.at, r: 0.0, level: pad.level };
        let mut router = Router::new(g);
        router.block(|q| q.distance(pad.at) < pad.r + 1.0);
        Site { g, out: Layout { method, seed, pad, plaza: none, lookout: none, buildings: vec![], paths: vec![], pipe: vec![], plot: None, faults: vec![] }, router }
    }

    /// A house of `role` at `at` facing `face`, its floor at the level of the ground before its
    /// door, or None where it may not stand.
    pub fn fits(&self, role: Role, half: DVec2, storeys: u32, at: DVec2, face: f64) -> Option<Building> {
        let mut b = Building { role, at, face, half, storeys, floor: 0.0 };
        let o = &self.out;
        let r = half.length();
        if !Ground::inside(at, r + 6.0) || at.distance(o.pad.at) < o.pad.r + r + 4.0 || at.distance(o.plaza.at) < o.plaza.r + half.y.min(half.x) {
            return None;
        }
        if o.lookout.r > 0.0 && b.distance(o.lookout.at) < o.lookout.r {
            return None;
        }
        if o.buildings.iter().any(|x| b.near(x, 2.0)) || self.g.wet_within(at, r + 1.0) {
            return None;
        }
        if o.paths.iter().any(|p| p.pts.iter().any(|&q| b.distance(q) < p.way.half_width() + 0.7)) {
            return None;
        }
        b.floor = self.g.height(b.door()) + 0.15;
        let (lo, hi) = b.ground_span(self.g);
        (b.floor - lo <= PLINTH_MAX && hi - b.floor <= CUT_MAX).then_some(b)
    }

    pub fn put(&mut self, b: Building) -> usize {
        // The margin keeps a way off the walls; the door's own cell must stay open.
        let door = b.door();
        self.router.block(|q| b.distance(q) < 2.6 && (q.distance(door) > 2.5 || b.distance(q) < 0.9));
        self.out.buildings.push(b);
        self.out.buildings.len() - 1
    }

    /// Puts a house and joins its door; takes it back when there is no way. The house stands
    /// before its way is looked for, or the way would lead through it.
    pub fn put_joined(&mut self, b: Building, way: Way, slope_weight: f64) -> bool {
        let (door, before) = (b.door(), self.router.blocks());
        self.put(b);
        if self.join(door, way, slope_weight) {
            return true;
        }
        self.out.buildings.pop();
        self.router.restore(before);
        false
    }

    /// Joins `from` to the ways already there (or the pad's edge). False when there is none.
    pub fn join(&mut self, from: DVec2, way: Way, slope_weight: f64) -> bool {
        let (pad, plaza) = (self.out.pad, self.out.plaza);
        let on: Vec<DVec2> = self.out.paths.iter().filter(|p| p.way != Way::Trail).flat_map(|p| p.pts.iter().copied()).collect();
        let near = |q: DVec2| on.iter().filter(|p| p.distance(q) < 3.5).min_by(|a, b| a.distance(q).total_cmp(&b.distance(q))).copied();
        let edge = |d: Disc, q: DVec2| d.r > 0.0 && q.distance(d.at) < d.r + 4.5;
        let Some((mut pts, _)) = self.router.find(from, slope_weight, |q| edge(pad, q) || edge(plaza, q) || near(q).is_some()) else { return false };
        let end = *pts.last().expect("a way has points");
        // The last bit onto the way, the pad or the plaza itself.
        pts.push(near(end).unwrap_or_else(|| {
            let d = if edge(pad, end) { pad } else { plaza };
            d.at + (end - d.at).normalize_or(DVec2::X) * (d.r - 0.5)
        }));
        self.lay(&pts, way);
        true
    }

    pub fn lay(&mut self, pts: &[DVec2], way: Way) {
        let mut pts = smooth(pts);
        // Smoothing cuts corners: points too close to a wall are pushed off it.
        let n = pts.len();
        for p in pts.iter_mut().take(n.saturating_sub(1)).skip(1) {
            for b in &self.out.buildings {
                let need = way.half_width() + 0.3;
                for _ in 0..8 {
                    if b.distance(*p) >= need || p.distance(b.door()) < 2.5 && b.distance(*p) > 0.8 {
                        break;
                    }
                    *p += (*p - b.at).normalize_or(DVec2::X) * 0.4;
                }
            }
        }
        // The lookout is level to its rim; a path that fell from its middle would leave a step there.
        let look = self.out.lookout;
        if look.r > 0.0 && pts[0].distance(look.at) < 0.1 {
            let inside = pts.iter().take_while(|p| p.distance(look.at) < look.r - 0.5).count();
            pts.drain(..inside.saturating_sub(1).min(pts.len().saturating_sub(2)));
        }
        self.router.mark_used(&pts);
        let z = self.level(&pts);
        self.out.paths.push(Path { way, pts, z });
    }

    /// A way's level: the ground, evened out over about 10 m, its ends where they join.
    fn level(&self, pts: &[DVec2]) -> Vec<f64> {
        let mut z: Vec<f64> = pts.iter().map(|&p| self.level_at(p)).collect();
        // Both ends stay where they join; what lies between settles towards its neighbours.
        for _ in 0..40 {
            for i in 1..z.len().saturating_sub(1) {
                z[i] += 0.5 * ((z[i - 1] + z[i + 1]) / 2.0 - z[i]);
            }
        }
        z
    }

    /// What a new way meets here: the pad, the plaza, a way that is there, or the ground.
    pub fn level_at(&self, q: DVec2) -> f64 {
        for d in [self.out.pad, self.out.plaza, self.out.lookout] {
            if d.r > 0.0 && q.distance(d.at) < d.r + 0.5 {
                return d.level;
            }
        }
        let met = self.out.paths.iter().flat_map(|p| p.pts.iter().zip(&p.z).map(move |(a, z)| (a.distance(q) - p.way.half_width(), *z))).filter(|m| m.0 < 0.0).min_by(|a, b| a.0.total_cmp(&b.0));
        if let Some((_, z)) = met {
            return z;
        }
        let g = self.g.height(q);
        let d = q.distance(self.out.pad.at) - self.out.pad.r;
        if d < PAD_ROLL { self.out.pad.level + (g - self.out.pad.level) * smoothstep(d / PAD_ROLL) } else { g }
    }

    /// The pipe and the discovery beside it: common to the methods that read the ground.
    pub fn pipe_and_shed(&mut self, rng: &mut Rng) {
        let (Some(c), Some(d)) = (self.out.find(Role::Condenser).cloned(), self.out.find(Role::Dock).cloned()) else { return };
        // A pipe takes a shorter way than a street and minds slopes little.
        let bare = Router::new(self.g);
        let mut bare = bare;
        for b in &self.out.buildings {
            bare.block(|q| b.distance(q) < 2.0);
        }
        bare.block(|q| q.distance(self.out.pad.at) < PAD_R + 2.0);
        let (dock_back, cond_front) = (d.at - d.axes().1 * (d.half.y + 1.0), c.door());
        self.out.pipe = match bare.find(cond_front, 0.05, |q| q.distance(dock_back) < 4.5) {
            Some((mut p, _)) => { p.push(dock_back); smooth(&p) }
            None => route::resample(&[cond_front, dock_back], 2.0),
        };
        let (half, storeys) = size(Role::Shed, rng);
        let eyes: Vec<(DVec2, f64)> = [self.out.pad, self.out.plaza].iter().map(|d| (d.at, d.level + 1.7)).collect();
        let n = self.out.pipe.len();
        let mut spots: Vec<(f64, Building)> = Vec::new();
        for _ in 0..700 {
            let i = (n as f64 * rng.range(0.2, 0.85)) as usize;
            let p = self.out.pipe[i.min(n - 1)];
            let at = p + DVec2::from_angle(rng.range(0.0, TAU)) * rng.range(4.0, 11.0);
            let face = (p - at).to_angle();
            let Some(b) = self.fits(Role::Shed, half, storeys, at, face) else { continue };
            let clear = self.out.paths.iter().flat_map(|w| &w.pts).map(|q| q.distance(at)).fold(f64::MAX, f64::min);
            let seen = eyes.iter().filter(|(e, z)| self.sees_past_houses(*e, *z, at, b.roof() - 0.3)).count();
            // Hidden first, then a short step off a way: near enough to stumble on.
            let score = -40.0 * seen as f64 - (clear - 14.0).abs() + rng.unit();
            spots.push((score, b));
        }
        spots.sort_by(|a, b| b.0.total_cmp(&a.0));
        if spots.is_empty() {
            self.out.faults.push(Fault::NoRoom(Role::Shed));
        } else if !spots.into_iter().take(8).any(|(_, b)| self.put_joined(b, Way::Trail, 0.6)) {
            self.out.faults.push(Fault::NoWay(Role::Shed));
        }
    }

    pub fn sees_past_houses(&self, a: DVec2, az: f64, b: DVec2, bz: f64) -> bool {
        self.g.sees(a, az, b, bz)
            && !self.out.buildings.iter().any(|h| {
                (1..40).any(|i| {
                    let t = i as f64 / 40.0;
                    h.distance(a.lerp(b, t)) == 0.0 && az + (bz - az) * t < h.roof()
                })
            })
    }

    /// The best spot within the patch to look out from: high, far view, not on a house.
    pub fn lookout(&mut self, rng: &mut Rng) {
        let mut best: Option<(f64, DVec2)> = None;
        for _ in 0..200 {
            let q = self.out.pad.at + DVec2::from_angle(rng.range(0.0, TAU)) * rng.range(45.0, 110.0);
            if !Ground::inside(q, 25.0) || self.g.wet_within(q, 5.0) || self.out.buildings.iter().any(|b| b.distance(q) < 7.0) || self.g.slope_deg(q, 4.0) > 18.0 {
                continue;
            }
            let eye = self.g.height(q) + 1.7;
            let open = (0..24).filter(|&k| self.g.sees(q, eye, q + DVec2::from_angle(k as f64 / 24.0 * TAU) * 50.0, eye - 3.0)).count() as f64;
            let score = open + (eye - self.out.pad.level) * 0.25 - q.distance(self.out.pad.at) * 0.03;
            if best.is_none_or(|b| score > b.0) {
                best = Some((score, q));
            }
        }
        if let Some((_, at)) = best {
            self.out.lookout = Disc { at, r: 3.5, level: self.g.height(at) };
            self.join(at, Way::Trail, 0.8);
        }
    }
}

pub fn smoothstep(t: f64) -> f64 {
    let t = t.clamp(0.0, 1.0);
    t * t * (3.0 - 2.0 * t)
}

/// The pad where the least ground has to move, within `reach` of the middle.
pub fn best_pad(g: &Ground, reach: f64) -> Option<Disc> {
    let mut best: Option<(f64, DVec2)> = None;
    let n = (reach / 6.0) as i32;
    for j in -n..=n {
        for i in -n..=n {
            let q = dvec2(i as f64, j as f64) * 6.0;
            if q.length() > reach || g.wet_within(q, PAD_R + 3.0) {
                continue;
            }
            let (lo, hi) = g.span(q, PAD_R + 4.0);
            // The span decides; the wider ring keeps the pad out of a pocket walled in by slopes.
            let (_, rim) = g.span(q, PAD_R * 3.0);
            let cost = (hi - lo) + 0.15 * (rim - g.height(q)).max(0.0) + 0.01 * q.length();
            if best.is_none_or(|b| cost < b.0) {
                best = Some((cost, q));
            }
        }
    }
    let (_, at) = best?;
    let (lo, hi) = g.span(at, PAD_R + 4.0);
    (hi - lo < 9.0).then(|| Disc { at, r: PAD_R, level: g.height(at) })
}

/// The condenser's place: high above the pad, 60 to 125 m off, ground it can stand on.
pub fn condenser(site: &mut Site, rng: &mut Rng) {
    let (half, storeys) = size(Role::Condenser, rng);
    let pad = site.out.pad;
    let mut spots: Vec<(f64, Building)> = Vec::new();
    for _ in 0..300 {
        let q = pad.at + DVec2::from_angle(rng.range(0.0, TAU)) * rng.range(60.0, 125.0);
        let face = (pad.at - q).to_angle();
        if let Some(b) = site.fits(Role::Condenser, half, storeys, q, face) {
            let clear = site.out.buildings.iter().map(|b| b.at.distance(q)).fold(f64::MAX, f64::min);
            spots.push(((site.g.height(q) - pad.level).min(25.0) - 0.08 * q.distance(pad.at) + if clear < 15.0 { -10.0 } else { 0.0 }, b));
        }
    }
    spots.sort_by(|a, b| b.0.total_cmp(&a.0));
    // The highest one with a way to it.
    for (_, b) in spots.into_iter().step_by(8).take(6) {
        if site.put_joined(b, Way::Lane, 1.0) {
            return;
        }
    }
    site.out.faults.push(Fault::NoRoom(Role::Condenser));
}
