//! Pictograms as drawn shapes, readable at Tier S without colour: each differs in outline, not
//! only in ink. The geometry lives in a unit square (0..1, y down, like the canvas) so the art
//! lanes can copy it onto lids and decals; every stroke stays 0.08 inside the square.
//!
//! Proportions:
//! - lens: ring r 0.44, inner lens r 0.28, four spokes between them (the protective mount), and a
//!   glint arc r 0.17 from 200 to 280 degrees.
//! - nut: hexagon of circumradius 0.42 with vertices at 0, 60, ... degrees (points left and right),
//!   hole r 0.16.
//! - clamp: an open-top case body (left, bottom, right sides at x 0.15 / 0.85, y 0.4..0.8). Closed:
//!   a lid across the top and a latch tick down the middle. Open: the lid swung up from the left
//!   hinge to (0.78, 0.12), no latch.
use crate::canvas::{Ink, Shape};

#[derive(Clone, Debug, Default, PartialEq)]
pub struct IconGeom {
    /// Full circles: centre x, y, radius.
    pub circles: Vec<[f64; 3]>,
    /// Arcs: centre x, y, radius, from and to in degrees (0 right, 90 down).
    pub arcs: Vec<[f64; 5]>,
    pub lines: Vec<[[f64; 2]; 2]>,
}

pub fn lens_geom() -> IconGeom {
    let spoke = |a: f64| {
        let (c, s) = a.to_radians().sin_cos();
        [[0.5 + 0.28 * s, 0.5 + 0.28 * c], [0.5 + 0.44 * s, 0.5 + 0.44 * c]]
    };
    IconGeom { circles: vec![[0.5, 0.5, 0.44], [0.5, 0.5, 0.28]], arcs: vec![[0.5, 0.5, 0.17, 200.0, 280.0]], lines: [0.0, 90.0, 180.0, 270.0].map(spoke).to_vec() }
}

pub fn nut_geom() -> IconGeom {
    let v = |i: usize| {
        let a = (i as f64 * 60.0).to_radians();
        [0.5 + 0.42 * a.cos(), 0.5 + 0.42 * a.sin()]
    };
    IconGeom { circles: vec![[0.5, 0.5, 0.16]], arcs: vec![], lines: (0..6).map(|i| [v(i), v((i + 1) % 6)]).collect() }
}

pub fn clamp_geom(closed: bool) -> IconGeom {
    let mut lines = vec![[[0.15, 0.4], [0.15, 0.8]], [[0.15, 0.8], [0.85, 0.8]], [[0.85, 0.8], [0.85, 0.4]]];
    if closed {
        lines.push([[0.15, 0.4], [0.85, 0.4]]);
        lines.push([[0.5, 0.4], [0.5, 0.58]]);
    } else {
        lines.push([[0.15, 0.4], [0.78, 0.12]]);
    }
    IconGeom { circles: vec![], arcs: vec![], lines }
}

/// The geometry as canvas shapes in a `size` square at the canvas origin, stroked in `ink`.
pub fn icon_shapes(g: &IconGeom, size: f64, ink: Ink) -> Vec<Shape> {
    let w = (size * 0.07).max(2.0);
    let mut out = Vec::new();
    for [cx, cy, r] in &g.circles {
        // The outline lies inside the radius, so the stroke stays in the box.
        out.push(Shape::Circle { cx: cx * size, cy: cy * size, r: r * size, fill: None, stroke: Some((ink, w)) });
    }
    for [cx, cy, r, from, to] in &g.arcs {
        out.push(Shape::Arc { cx: cx * size, cy: cy * size, r: r * size, from: *from, to: *to, stroke: w, ink, dash: None });
    }
    for [a, b] in &g.lines {
        out.push(Shape::Line { a: [a[0] * size, a[1] * size], b: [b[0] * size, b[1] * size], width: w, ink, dash: None });
    }
    out
}

/// A lens in a protective ring.
pub fn lens_icon(size: f64) -> Vec<Shape> {
    icon_shapes(&lens_geom(), size, Ink::Fg1)
}

/// A hex nut.
pub fn nut_icon(size: f64) -> Vec<Shape> {
    icon_shapes(&nut_geom(), size, Ink::Fg1)
}

/// A case clamp: lid down with a latch when closed, lid swung up when open.
pub fn clamp_icon(size: f64, closed: bool) -> Vec<Shape> {
    icon_shapes(&clamp_geom(closed), size, Ink::Fg1)
}
