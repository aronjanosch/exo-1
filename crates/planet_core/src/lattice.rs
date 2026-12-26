//! The smooth, dear inputs of the ground (macro fields and the noises that only warp or shift
//! something) on fixed grids per cube face, read by cubic interpolation. A grid is the face's,
//! not the chunk's: every chunk computes the same values at the same nodes, so chunks agree
//! without sharing memory. Only chunk meshes read it; `height_at` asks exactly, so nothing may
//! go on it that interpolation changes by more than centimetres (the noise bands and the ridged
//! relief do: they stay per vertex).

use crate::chunk::M;
use crate::math::{cube_to_sphere, V3};
use crate::planet::{Fields, Planet};
use crate::regions::Loc;

/// The finest grid's cells along a face's side: 7.7 m at a face's middle on the 30 km planet,
/// less at its edges.
const CELLS: f64 = 6144.0;
/// The grid of chunks whose vertices lie further apart than the finest grid's nodes. It holds
/// macro noises alone, whose shortest waves are kilometres long.
const FAR_CELLS: f64 = 1536.0;
/// A far grid's nodes lie at most this many vertex steps apart, or it saves nothing.
const FAR_STEPS: f64 = 3.0;

const NEAR: usize = 12;
const FAR: usize = 4;

/// What a chunk vertex takes from a grid instead of working it out.
pub(crate) struct Broad {
    pub f: Fields,
    pub loc: Option<Loc>,
    /// The warped band's offset (`Planet::band_warp`).
    pub band_warp: [f32; 3],
    /// The calm country's noise (`Regions::calm_noise`).
    pub calm: f64,
}

/// The nodes one chunk reads of one grid, filled as they are asked for. Its vertices form a
/// grid too, so each node row is interpolated once per vertex column.
struct Grid<const N: usize> {
    cells: f64,
    origin: [i64; 2],
    width: usize,
    /// Values and the frame + 1 of the region whose warp is among them; 0 away from any.
    nodes: Vec<Option<([f64; N], u32)>>,
    /// Per node row and vertex column: the row's value there and its frame, `MIXED` if its
    /// nodes disagree.
    rows: Vec<Option<([f64; N], u32)>>,
}

const MIXED: u32 = u32::MAX;

/// Catmull-Rom: through the nodes, with no crease at the grid's lines.
fn weights(t: f64) -> [f64; 4] {
    [((2.0 - t) * t - 1.0) * t * 0.5, ((3.0 * t - 5.0) * t * t + 2.0) * 0.5, ((4.0 - 3.0 * t) * t + 1.0) * t * 0.5, (t - 1.0) * t * t * 0.5]
}

impl<const N: usize> Grid<N> {
    fn new(cells: f64, a0: f64, b0: f64, size: f64, step: f64) -> Self {
        let first = |x: f64| ((x - step + 1.0) * 0.5 * cells).floor() as i64 - 1;
        let width = ((size + 2.0 * step) * 0.5 * cells).ceil() as usize + 5;
        Grid { cells, origin: [first(a0), first(b0)], width, nodes: vec![None; width * width], rows: vec![None; width * M] }
    }

    /// The values at face coordinates `a`, `b` of vertex column `column`, and the frame all
    /// sixteen nodes around share.
    #[inline]
    fn sample(&mut self, column: usize, a: f64, b: f64, mut node: impl FnMut(f64, f64) -> ([f64; N], u32)) -> ([f64; N], u32) {
        let (u, v) = ((a + 1.0) * 0.5 * self.cells, (b + 1.0) * 0.5 * self.cells);
        let (i, j) = (u.floor() as i64, v.floor() as i64);
        let (wu, wv) = (weights(u - i as f64), weights(v - j as f64));
        let (x0, y0) = ((i - 1 - self.origin[0]) as usize, (j - 1 - self.origin[1]) as usize);
        let (mut s, mut frame) = ([0.0; N], 0);
        for (y, wy) in wv.iter().enumerate() {
            let at = (y0 + y) * M + column;
            let (row, row_frame) = match self.rows[at] {
                Some(row) => row,
                None => {
                    let (mut row, mut row_frame) = ([0.0; N], 0);
                    for (x, wx) in wu.iter().enumerate() {
                        let k = (y0 + y) * self.width + x0 + x;
                        let (values, f) = *self.nodes[k].get_or_insert_with(|| {
                            let at = |o: i64, n: usize| (o + n as i64) as f64 / self.cells * 2.0 - 1.0;
                            node(at(self.origin[0], x0 + x), at(self.origin[1], y0 + y))
                        });
                        row_frame = if x == 0 || row_frame == f { f } else { MIXED };
                        for (r, value) in row.iter_mut().zip(values) {
                            *r += wx * value;
                        }
                    }
                    self.rows[at] = Some((row, row_frame));
                    (row, row_frame)
                }
            };
            frame = if y == 0 || frame == row_frame { row_frame } else { MIXED };
            for (s, value) in s.iter_mut().zip(row) {
                *s += wy * value;
            }
        }
        (s, frame)
    }

    fn filled(&self) -> u32 {
        self.nodes.iter().flatten().count() as u32
    }
}

enum Grids {
    Near(Grid<NEAR>),
    Far(Grid<FAR>),
}

/// The grid one chunk reads.
pub(crate) struct Lattice {
    face: usize,
    grid: Grids,
}

impl Lattice {
    /// For the chunk at `a0`, `b0` of edge `size` with `grid` cells; `None` where its vertices
    /// lie so far apart that exact values cost no more.
    pub fn new(face: usize, a0: f64, b0: f64, size: f64, grid: usize) -> Option<Self> {
        let step = size / grid as f64;
        let grid = if step < 2.0 / CELLS {
            Grids::Near(Grid::new(CELLS, a0, b0, size, step))
        } else {
            if 2.0 / FAR_CELLS > FAR_STEPS * step {
                return None;
            }
            Grids::Far(Grid::new(FAR_CELLS, a0, b0, size, step))
        };
        Some(Self { face, grid })
    }

    pub fn filled(&self) -> u32 {
        match &self.grid {
            Grids::Near(g) => g.filled(),
            Grids::Far(g) => g.filled(),
        }
    }

    /// The inputs of the vertex in `column` at `dir`, the face coordinates `a`, `b`, which
    /// reach past the face's edges on a chunk's apron.
    pub fn sample(&mut self, planet: &Planet, column: usize, a: f64, b: f64, dir: V3) -> Broad {
        let face = self.face;
        let clamped = (a.clamp(-1.0, 1.0), b.clamp(-1.0, 1.0));
        match &mut self.grid {
            Grids::Near(grid) => {
                let (s, frame) = grid.sample(column, clamped.0, clamped.1, |a, b| {
                    let dir = cube_to_sphere(face, a, b);
                    let inside = a.abs() <= 1.0 && b.abs() <= 1.0;
                    let f = planet.fields_on(dir, inside.then_some((face, a, b)));
                    let (frame, off, width) = planet.regions.outline(dir).map_or((0, 0.0, 0.0), |(k, _)| {
                        let (off, width) = planet.regions.warp(k, dir);
                        (k as u32 + 1, off, width)
                    });
                    let w = planet.band_warp(planet.p32(dir));
                    let calm = planet.regions.calm_noise(dir);
                    ([f.elev, f.temp, f.moist, f.land, f.weird, f.erosion, off, width, w[0] as f64, w[1] as f64, w[2] as f64, calm], frame)
                });
                // The layout's own distance is creased: looked up here. Where the nodes' frames
                // differ there is nothing to blend.
                let loc = planet.regions.outline(dir).map(|(k, sd)| {
                    let (off, width) = if frame == k as u32 + 1 { (s[6], s[7]) } else { planet.regions.warp(k, dir) };
                    planet.regions.loc_from(k, dir, sd + off, width)
                });
                Broad { f: Fields { elev: s[0], temp: s[1], moist: s[2], land: s[3], weird: s[4], erosion: s[5], coast: None, sand: 0.0, ripple: [0.0; 2] }, loc, band_warp: [s[8] as f32, s[9] as f32, s[10] as f32], calm: s[11] }
            }
            Grids::Far(grid) => {
                // Unclamped: the exact ground takes its noise at the vertex itself.
                let (noises, _) = grid.sample(column, a, b, |a, b| (planet.broad_noises(planet.p32(cube_to_sphere(face, a, b))), 0));
                let p = planet.p32(dir);
                let f = planet.fields_from(dir, Some((face, clamped.0, clamped.1)), noises, planet.shape_noises(p));
                Broad { f, loc: planet.regions.locate(dir), band_warp: planet.band_warp(planet.p32(dir)), calm: planet.regions.calm_noise(dir) }
            }
        }
    }
}
