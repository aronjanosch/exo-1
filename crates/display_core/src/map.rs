//! The local surface map's geometry and bookkeeping, without engine types (#383): the projection
//! (north up, metres true along every line from the anchor), the window a picture covers, the
//! zoom ladder, the fit around a route, which marks win where they overlap, the scale bar, and
//! which terrain picture is still wanted. The glue (`exo_app::map`) draws and owns the input.
use crate::hud::north_at;
use glam::{DVec2, DVec3};

/// Within this distance of a pole (m) a map is anchored at the pole itself. North turns right
/// round there within a few steps (the starter plot stands on Hearth's pole), so a map opened
/// anywhere on the plot would face another way each time; anchored at the pole they all agree.
pub const POLE_SNAP_M: f64 = 60.0;

/// The projection of one opened map: azimuthal equidistant around `anchor` (a unit direction
/// from the planet's centre). Plane coordinates are metres east (x) and north (y) of the anchor,
/// north as the compass has it at the anchor (`hud::north_at`, +x world at a pole). Continuous
/// everywhere except the anchor's antipode, so a route across the pole draws without a jump.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct MapFrame {
    pub anchor: DVec3,
    pub east: DVec3,
    pub north: DVec3,
    /// Planet radius (m).
    pub radius: f64,
}

impl MapFrame {
    pub fn at(dir: DVec3, radius: f64) -> MapFrame {
        let d = dir.try_normalize().unwrap_or(DVec3::Y);
        let from_pole = radius * d.y.abs().clamp(0.0, 1.0).acos();
        let anchor = if from_pole < POLE_SNAP_M { DVec3::Y * d.y.signum() } else { d };
        let north = north_at(anchor);
        let east = north.cross(anchor).normalize();
        MapFrame { anchor, east, north, radius }
    }

    /// Metres east and north of the anchor for direction `d` (any length).
    pub fn offset(&self, d: DVec3) -> DVec2 {
        let Some(d) = d.try_normalize() else { return DVec2::ZERO };
        let cos = self.anchor.dot(d).clamp(-1.0, 1.0);
        let t = d - self.anchor * cos;
        let len = t.length();
        if len < 1e-12 {
            return DVec2::ZERO;
        }
        DVec2::new(t.dot(self.east), t.dot(self.north)) * (cos.acos() * self.radius / len)
    }

    /// The direction at plane point `m` (the inverse of `offset`).
    pub fn dir(&self, m: DVec2) -> DVec3 {
        let dist = m.length();
        if !(dist > 1e-9) {
            return self.anchor;
        }
        let t = (self.east * m.x + self.north * m.y) / dist;
        let a = dist / self.radius;
        (self.anchor * a.cos() + t * a.sin()).normalize()
    }

    /// The way `look` points at direction `d`, as drawn on the map: radians clockwise from map
    /// up. Taken from a short step along the ground, so it stays right where the plane bends
    /// away from the planet. None when `look` has no part along the ground.
    pub fn bearing_on_map(&self, d: DVec3, look: DVec3) -> Option<f64> {
        let d = d.try_normalize()?;
        let flat = (look - d * look.dot(d)).try_normalize()?;
        let a = 2.0 / self.radius;
        let ahead = (d * a.cos() + flat * a.sin()).normalize();
        let v = self.offset(ahead) - self.offset(d);
        (v.length() > 1e-9).then(|| v.x.atan2(v.y))
    }
}

/// Half widths (m) the zoom keys step through, nearby detail first. The nearby step shows a pad,
/// its receiver and the ramp side apart; the largest covers the trial's whole delivery.
/// TODO(initiator): the steps.
pub const ZOOM_STEPS_M: [f64; 6] = [150.0, 300.0, 600.0, 1200.0, 2500.0, 5000.0];
/// The view a map opens with when there is no destination: the plot and the port beside it.
pub const AREA_M: f64 = 600.0;
/// From this half width down the landing options of the destination are drawn apart.
pub const LANDING_DETAIL_M: f64 = 400.0;

/// What part of the plane the map shows: a square of `2 * half_m` around `centre` (metres).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Window {
    pub centre: DVec2,
    pub half_m: f64,
}

impl Window {
    /// Plane point to picture pixels (top left 0, 0; `size` across).
    pub fn to_px(&self, m: DVec2, size: f64) -> DVec2 {
        let k = size / (2.0 * self.half_m);
        DVec2::new(size / 2.0 + (m.x - self.centre.x) * k, size / 2.0 - (m.y - self.centre.y) * k)
    }

    pub fn contains(&self, m: DVec2, margin_m: f64) -> bool {
        let r = self.half_m - margin_m;
        (m.x - self.centre.x).abs() <= r && (m.y - self.centre.y).abs() <= r
    }

    /// The plane point of pixel `(x, y)`'s centre in a `px` picture.
    pub fn pixel(&self, px: usize, x: usize, y: usize) -> DVec2 {
        let half = px as f64 / 2.0;
        self.centre + DVec2::new((x as f64 + 0.5 - half) / half, (half - y as f64 - 0.5) / half) * self.half_m
    }
}

/// The view that shows `a` and `b` with a margin, centred between them, never closer than the
/// nearby step.
pub fn fit(a: DVec2, b: DVec2) -> Window {
    let d = (b - a).abs();
    let half = (d.x.max(d.y) / 2.0 * 1.15 + 80.0).max(ZOOM_STEPS_M[0]);
    Window { centre: (a + b) / 2.0, half_m: half }
}

/// The next zoom step in (`dir` < 0) or out (`dir` > 0) from `half_m`.
pub fn zoom_step(half_m: f64, dir: i32) -> f64 {
    let s = &ZOOM_STEPS_M;
    if dir < 0 {
        s.iter().rev().copied().find(|&h| h < half_m * 0.99).unwrap_or(s[0])
    } else if dir > 0 {
        s.iter().copied().find(|&h| h > half_m * 1.01).unwrap_or(s[s.len() - 1])
    } else {
        half_m
    }
}

/// A scale bar of a round length (1, 2 or 5 times a power of ten) at most `max_px` long:
/// (metres, pixels).
pub fn scale_bar(m_per_px: f64, max_px: f64) -> (f64, f64) {
    let most = (m_per_px * max_px).max(1e-9);
    let p = 10f64.powf(most.log10().floor());
    let m = [5.0, 2.0, 1.0].into_iter().map(|k| k * p).find(|&m| m <= most).unwrap_or(p);
    (m, m / m_per_px)
}

/// What a mark on the map stands for, in drawing order from the bottom; the order is also the
/// priority where marks overlap (later wins).
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum MarkKind {
    /// A place the crew may use (no job leads there).
    Landmark,
    /// The ship's home plot.
    Home,
    /// One way to land at the destination: drawn apart only close in.
    Landing(Landing),
    /// Another player.
    Crew,
    /// Where the route leads.
    Destination,
    /// The player.
    Own,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Landing {
    Pad,
    /// Where the cargo goes in (a receiver hatch, a drop box).
    Receiver,
    /// Where the ship should stand so its ramp faces the receiver.
    RampApproach,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Mark {
    pub kind: MarkKind,
    pub label: String,
    /// Plane position (m).
    pub at: DVec2,
}

/// A mark as drawn: picture pixels, whether it sits on the edge (it lies outside the view and
/// points there), and whether its label shows.
#[derive(Clone, Debug, PartialEq)]
pub struct Placed {
    pub mark: usize,
    pub px: DVec2,
    pub edge: bool,
    pub label: bool,
}

/// Marks closer than this (px) overlap: the lower one gives way.
pub const OVERLAP_PX: f64 = 16.0;
/// How far in from the picture's edge a pinned mark is drawn (px).
pub const EDGE_PX: f64 = 14.0;

/// Which marks show where on a `size` picture of `view`, highest priority first. The player and
/// the destination always show (on the edge when outside); the landing options only close in;
/// a landmark or the home plot under a higher mark is dropped, any other mark there but the
/// destination loses its label.
pub fn layout(marks: &[Mark], view: Window, size: f64) -> Vec<Placed> {
    let mut order: Vec<usize> = (0..marks.len()).collect();
    order.sort_by(|&a, &b| marks[b].kind.cmp(&marks[a].kind));
    let mut out: Vec<Placed> = Vec::new();
    for i in order {
        let m = &marks[i];
        if !(m.at.x.is_finite() && m.at.y.is_finite()) {
            continue;
        }
        if matches!(m.kind, MarkKind::Landing(_)) && view.half_m > LANDING_DETAIL_M {
            continue;
        }
        let raw = view.to_px(m.at, size);
        let inside = (0.0..=size).contains(&raw.x) && (0.0..=size).contains(&raw.y);
        let (px, edge) = if inside {
            (raw, false)
        } else if matches!(m.kind, MarkKind::Own | MarkKind::Destination) {
            (edge_point(raw, size), true)
        } else {
            continue;
        };
        let near = out.iter().any(|p| p.px.distance(px) < OVERLAP_PX);
        match m.kind {
            MarkKind::Landmark | MarkKind::Home if near => continue,
            _ => {}
        }
        let label = !m.label.is_empty()
            && match m.kind {
                MarkKind::Own => false,
                MarkKind::Destination => true,
                _ => !near,
            };
        out.push(Placed { mark: i, px, edge, label });
    }
    out
}

/// Where the line from the picture's centre to `p` leaves the picture, `EDGE_PX` inside.
fn edge_point(p: DVec2, size: f64) -> DVec2 {
    let c = DVec2::splat(size / 2.0);
    let v = p - c;
    let r = size / 2.0 - EDGE_PX;
    let k = r / v.x.abs().max(v.y.abs()).max(1e-9);
    c + v * k.min(1.0)
}

/// The terrain pictures asked for, by generation: only the latest request may land; anything
/// older (the view moved, zoomed or closed since) is thrown away. A picture may arrive in a
/// coarse and then a fine pass; a coarser one never replaces a finer one of the same request.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Pictures {
    next: u64,
    wanted: Option<u64>,
    shown_px: usize,
}

impl Pictures {
    /// A new request; every earlier one is stale from now on.
    pub fn request(&mut self) -> u64 {
        self.next += 1;
        self.wanted = Some(self.next);
        self.shown_px = 0;
        self.next
    }

    /// Nothing is wanted any more (the map closed).
    pub fn cancel(&mut self) {
        self.wanted = None;
    }

    /// Whether work for `generation` should go on.
    pub fn is_wanted(&self, generation: u64) -> bool {
        self.wanted == Some(generation)
    }

    /// The generation a worker should keep working for (0: none), for a shared atomic.
    pub fn wanted(&self) -> u64 {
        self.wanted.unwrap_or(0)
    }

    /// A finished picture of `px` across arrived: true when it is to be shown.
    pub fn accept(&mut self, generation: u64, px: usize) -> bool {
        if self.wanted != Some(generation) || px <= self.shown_px {
            return false;
        }
        self.shown_px = px;
        true
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const R: f64 = 5000.0;

    fn surface(lat_deg: f64, lon_deg: f64) -> DVec3 {
        let (la, lo) = (lat_deg.to_radians(), lon_deg.to_radians());
        DVec3::new(la.cos() * lo.cos(), la.sin(), la.cos() * lo.sin())
    }

    #[test]
    fn offset_and_dir_are_inverse_and_distances_true() {
        for anchor in [surface(10.0, 30.0), surface(89.99, 0.0), DVec3::Y, surface(-60.0, 200.0)] {
            let f = MapFrame::at(anchor, R);
            for m in [DVec2::new(0.0, 0.0), DVec2::new(120.0, -40.0), DVec2::new(-4200.0, 600.0), DVec2::new(0.0, 7000.0)] {
                let back = f.offset(f.dir(m));
                assert!((back - m).length() < 1e-6, "{anchor:?} {m:?} -> {back:?}");
                // Distance from the anchor is the arc along the surface.
                let arc = R * f.anchor.dot(f.dir(m)).clamp(-1.0, 1.0).acos();
                assert!((arc - m.length()).abs() < 1e-6);
            }
        }
    }

    #[test]
    fn north_up_matches_the_compass() {
        let d = surface(40.0, 75.0);
        let f = MapFrame::at(d, R);
        // A step towards the pole goes up on the map; a step to the compass's right goes right.
        let up = f.bearing_on_map(d, north_at(d)).unwrap();
        assert!(up.abs() < 1e-6, "{up}");
        let east = north_at(d).cross(d);
        let right = f.bearing_on_map(d, east).unwrap();
        assert!((right - std::f64::consts::FRAC_PI_2).abs() < 1e-6, "{right}");
    }

    /// The trial plot is on the pole: every map opened on the plot is the same map, and a walk
    /// straight across the pole draws as a straight, gap-free line.
    #[test]
    fn the_pole_gives_one_stable_frame_and_a_continuous_track() {
        let near = [surface(90.0, 0.0), surface(89.6, 0.0), surface(89.6, 180.0), surface(89.5, 97.0)];
        let frames: Vec<MapFrame> = near.iter().map(|&d| MapFrame::at(d, R)).collect();
        assert!(frames.iter().all(|f| *f == frames[0]), "within {POLE_SNAP_M} m of the pole one frame: {frames:?}");
        assert!(frames[0].east.is_finite() && frames[0].north.is_finite());
        let f = frames[0];
        // 2 km straight across the pole, along one meridian and on along the opposite one.
        let mut prev: Option<DVec2> = None;
        for i in 0..=400 {
            let s = -1000.0 + 5.0 * i as f64;
            let lat = 90.0 - (s.abs() / R).to_degrees();
            let d = surface(lat, if s < 0.0 { 30.0 } else { 210.0 });
            let p = f.offset(d);
            assert!(p.is_finite());
            if let Some(q) = prev {
                let step = p.distance(q);
                assert!((step - 5.0).abs() < 1e-3, "step {step} at {s} m");
            }
            prev = Some(p);
        }
        // Heading while crossing: always the same way on the map.
        let a = f.bearing_on_map(surface(89.9, 30.0), DVec3::Y - surface(89.9, 30.0)).unwrap();
        let b = f.bearing_on_map(surface(89.9, 210.0), -(DVec3::Y - surface(89.9, 210.0))).unwrap();
        assert!((a - b).abs() < 1e-3, "{a} {b}");
    }

    #[test]
    fn nothing_nan_at_degenerate_points() {
        let f = MapFrame::at(DVec3::ZERO, R);
        assert!(f.east.is_finite() && f.north.is_finite());
        assert_eq!(f.offset(DVec3::ZERO), DVec2::ZERO);
        assert!(f.offset(-f.anchor).is_finite());
        assert!(f.dir(DVec2::new(f64::NAN, 0.0)).is_finite());
        assert!(f.bearing_on_map(f.anchor, f.anchor).is_none());
        let south = MapFrame::at(-DVec3::Y, R);
        assert!(south.east.is_finite() && (south.east.length() - 1.0).abs() < 1e-9);
        let marks = vec![Mark { kind: MarkKind::Own, label: String::new(), at: DVec2::new(f64::NAN, 1.0) }];
        assert!(layout(&marks, Window { centre: DVec2::ZERO, half_m: 100.0 }, 640.0).is_empty());
    }

    #[test]
    fn stale_pictures_are_thrown_away() {
        let mut p = Pictures::default();
        let a = p.request();
        let b = p.request();
        assert!(!p.accept(a, 256), "an older request never lands");
        assert!(p.accept(b, 64));
        assert!(!p.accept(b, 64) && p.accept(b, 256));
        assert!(!p.accept(b, 64), "coarse never replaces fine");
        let c = p.request();
        p.cancel();
        assert!(!p.is_wanted(c) && !p.accept(c, 256), "a closed map takes nothing");
        assert_eq!(p.wanted(), 0);
    }

    #[test]
    fn priority_where_marks_overlap() {
        let at = DVec2::new(10.0, 10.0);
        let marks = vec![
            Mark { kind: MarkKind::Landmark, label: "Port".into(), at },
            Mark { kind: MarkKind::Destination, label: "Relay".into(), at: at + DVec2::new(2.0, 0.0) },
            Mark { kind: MarkKind::Own, label: String::new(), at: at + DVec2::new(-2.0, 0.0) },
            Mark { kind: MarkKind::Landing(Landing::Pad), label: "pad".into(), at },
        ];
        let far = layout(&marks, Window { centre: DVec2::ZERO, half_m: 2500.0 }, 640.0);
        let kinds: Vec<MarkKind> = far.iter().map(|p| marks[p.mark].kind).collect();
        assert_eq!(kinds, vec![MarkKind::Own, MarkKind::Destination], "own first, the landmark under them gone, no landing far out");
        assert!(far[1].label, "the destination keeps its name");
        // Close in the landing options show, apart.
        let near = layout(&marks, Window { centre: at, half_m: ZOOM_STEPS_M[0] }, 640.0);
        assert!(near.iter().any(|p| marks[p.mark].kind == MarkKind::Landing(Landing::Pad)));
    }

    #[test]
    fn own_and_destination_stay_on_the_edge() {
        let marks = vec![
            Mark { kind: MarkKind::Own, label: String::new(), at: DVec2::new(5000.0, 0.0) },
            Mark { kind: MarkKind::Destination, label: "Relay".into(), at: DVec2::new(0.0, -9000.0) },
            Mark { kind: MarkKind::Landmark, label: "far".into(), at: DVec2::new(0.0, 9000.0) },
        ];
        let p = layout(&marks, Window { centre: DVec2::ZERO, half_m: 150.0 }, 640.0);
        assert_eq!(p.len(), 2);
        assert!(p.iter().all(|p| p.edge && (0.0..=640.0).contains(&p.px.x) && (0.0..=640.0).contains(&p.px.y)));
    }

    #[test]
    fn zoom_fit_and_scale() {
        assert_eq!(zoom_step(600.0, -1), 300.0);
        assert_eq!(zoom_step(600.0, 1), 1200.0);
        assert_eq!(zoom_step(150.0, -1), 150.0);
        assert_eq!(zoom_step(5000.0, 1), 5000.0);
        assert_eq!(zoom_step(2000.0, -1), 1200.0);
        let w = fit(DVec2::ZERO, DVec2::new(4238.0, -596.0));
        assert!(w.contains(DVec2::ZERO, 50.0) && w.contains(DVec2::new(4238.0, -596.0), 50.0));
        let (m, px) = scale_bar(5000.0 / 320.0, 160.0);
        assert!(m == 2000.0 && px <= 160.0, "{m} {px}");
        let (m, _) = scale_bar(0.47, 160.0);
        assert_eq!(m, 50.0);
    }
}
