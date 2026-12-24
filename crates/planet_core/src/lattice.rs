//! The smooth, dear inputs of the ground (macro fields and the noises that only warp or shift
//! something) on a fixed grid of some 8 m per cube face, read by cubic interpolation. The grid
//! is the face's, not the chunk's: every chunk computes the same values at the same nodes, so
//! chunks and levels agree without sharing memory. Only chunk meshes read it; `height_at` asks
//! exactly, so nothing may go on it that interpolation changes by more than centimetres (the
//! noise bands and the ridged relief do: they stay per vertex).

use crate::math::{cube_to_sphere, V3};
use crate::planet::{Fields, Planet};
use crate::regions::Loc;

/// Cells along a face's side: 7.7 m at a face's middle on the 30 km planet, less at its edges.
const CELLS: f64 = 6144.0;
const CHANNELS: usize = 12;

#[derive(Clone, Copy)]
struct Node {
    v: [f64; CHANNELS],
    /// The frame + 1 of the region whose warp is in `v`; 0 away from every region.
    frame: u32,
}

/// What a chunk vertex takes from the grid instead of working it out.
pub(crate) struct Broad {
    pub f: Fields,
    pub loc: Option<Loc>,
    /// The warped band's offset (`Planet::band_warp`).
    pub band_warp: [f32; 3],
    /// The calm country's noise (`Regions::calm_noise`).
    pub calm: f64,
}

/// The nodes one chunk reads, filled as they are asked for.
pub(crate) struct Lattice {
    face: usize,
    origin: [i64; 2],
    width: usize,
    nodes: Vec<Option<Node>>,
}

impl Lattice {
    /// For the chunk at `a0`, `b0` of edge `size` with `grid` cells; `None` where its vertices
    /// lie further apart than the lattice's nodes and exact values cost no more.
    pub fn new(face: usize, a0: f64, b0: f64, size: f64, grid: usize) -> Option<Self> {
        let step = size / grid as f64;
        if step >= 2.0 / CELLS {
            return None;
        }
        let first = |x: f64| ((x - step + 1.0) * 0.5 * CELLS).floor() as i64 - 1;
        let width = ((size + 2.0 * step) * 0.5 * CELLS).ceil() as usize + 5;
        Some(Self { face, origin: [first(a0), first(b0)], width, nodes: vec![None; width * width] })
    }

    pub fn filled(&self) -> u32 {
        self.nodes.iter().flatten().count() as u32
    }

    fn node(&mut self, planet: &Planet, i: i64, j: i64) -> Node {
        let k = (j - self.origin[1]) as usize * self.width + (i - self.origin[0]) as usize;
        let face = self.face;
        *self.nodes[k].get_or_insert_with(|| {
            let a = i as f64 / CELLS * 2.0 - 1.0;
            let b = j as f64 / CELLS * 2.0 - 1.0;
            let dir = cube_to_sphere(face, a, b);
            let inside = a.abs() <= 1.0 && b.abs() <= 1.0;
            let f = planet.fields_on(dir, inside.then_some((face, a, b)));
            let (frame, off, width) = planet.regions.outline(dir).map_or((0, 0.0, 0.0), |(k, _)| {
                let (off, width) = planet.regions.warp(k, dir);
                (k as u32 + 1, off, width)
            });
            let w = planet.band_warp(planet.p32(dir));
            let calm = planet.regions.calm_noise(dir);
            Node { v: [f.elev, f.temp, f.moist, f.land, f.weird, f.erosion, off, width, w[0] as f64, w[1] as f64, w[2] as f64, calm], frame }
        })
    }

    pub fn sample(&mut self, planet: &Planet, a: f64, b: f64, dir: V3) -> Broad {
        let (u, v) = ((a + 1.0) * 0.5 * CELLS, (b + 1.0) * 0.5 * CELLS);
        let (i, j) = (u.floor() as i64, v.floor() as i64);
        // Catmull-Rom: through the nodes, with no crease at the grid's lines.
        let weights = |t: f64| [((2.0 - t) * t - 1.0) * t * 0.5, ((3.0 * t - 5.0) * t * t + 2.0) * 0.5, ((4.0 - 3.0 * t) * t + 1.0) * t * 0.5, (t - 1.0) * t * t * 0.5];
        let (wu, wv) = (weights(u - i as f64), weights(v - j as f64));
        let mut s = [0.0; CHANNELS];
        let (mut frame, mut mixed) = (None, false);
        for (y, wy) in wv.iter().enumerate() {
            for (x, wx) in wu.iter().enumerate() {
                let n = self.node(planet, i + x as i64 - 1, j + y as i64 - 1);
                mixed |= *frame.get_or_insert(n.frame) != n.frame;
                for (s, v) in s.iter_mut().zip(n.v) {
                    *s += wx * wy * v;
                }
            }
        }
        // The layout's own distance is creased: looked up here. Where the nodes' frames differ
        // there is nothing to blend.
        let loc = planet.regions.outline(dir).map(|(k, sd)| {
            let (off, width) = if !mixed && frame == Some(k as u32 + 1) { (s[6], s[7]) } else { planet.regions.warp(k, dir) };
            planet.regions.loc_from(k, dir, sd + off, width)
        });
        Broad { f: Fields { elev: s[0], temp: s[1], moist: s[2], land: s[3], weird: s[4], erosion: s[5] }, loc, band_warp: [s[8] as f32, s[9] as f32, s[10] as f32], calm: s[11] }
    }
}
