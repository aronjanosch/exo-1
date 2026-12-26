//! Floating islands (spike 17, piece 5): placed models above the ground. The model's collision
//! mesh is the one source of its shape here: the game builds its collider from it, and the
//! height of the ground on top is read off the same triangles.
use crate::look::{tangent_frame, walk};
use crate::math::*;
use crate::planet::Planet;

/// The underside's lowest point stands this high over the highest ground under the island (m).
const CLEAR_M: f64 = 250.0;
/// A point this far under the top still counts as standing on it (m): a foot or a skid sinks a
/// little into the contact.
const SINK_M: f64 = 3.0;
/// Width of a cell of the grid over the top's triangles (m).
const CELL_M: f64 = 12.0;
/// Where the main island stands, from the pole where the game starts (m east, m north).
/// Placed by hand; TODO: by seed (piece 5, step 4).
const MAIN_AT_M: [f64; 2] = [-1100.0, 1300.0];

const MAIN_MESH: &str = include_str!("../../../content/islands/island_main.col.json");

/// A collision mesh in the model's axes (glTF: +y up). The first `top` triangles are the ground
/// on top.
#[derive(serde::Deserialize, Debug)]
pub struct Mesh {
    pub verts: Vec<[f64; 3]>,
    pub tris: Vec<[u32; 3]>,
    pub top: usize,
}

#[derive(Debug)]
pub struct Island {
    /// The model's file under `content/islands/`, without ending.
    pub model: &'static str,
    /// The model's origin (planet space), on the level landing place.
    pub origin: V3,
    /// The model's x, y and z axes in planet space.
    pub axes: [V3; 3],
    pub mesh: Mesh,
    half_m: f64,
    cells: Vec<Vec<u32>>,
    side: usize,
}

impl Island {
    fn new(model: &'static str, mesh: &str, origin: V3, axes: [V3; 3]) -> Island {
        let mesh: Mesh = serde_json::from_str(mesh).expect("an island's collision mesh");
        let half_m = mesh.verts.iter().map(|v| v[0].abs().max(v[2].abs())).fold(0.0, f64::max) + 1.0;
        let side = (2.0 * half_m / CELL_M).ceil() as usize;
        let mut cells = vec![Vec::new(); side * side];
        let cell = |x: f64| (((x + half_m) / CELL_M) as usize).min(side - 1);
        for (i, t) in mesh.tris.iter().take(mesh.top).enumerate() {
            let p = t.map(|k| mesh.verts[k as usize]);
            let span = |a: usize| (cell(p.iter().map(|v| v[a]).fold(f64::MAX, f64::min)), cell(p.iter().map(|v| v[a]).fold(f64::MIN, f64::max)));
            let ((x0, x1), (z0, z1)) = (span(0), span(2));
            for z in z0..=z1 {
                for x in x0..=x1 {
                    cells[z * side + x].push(i as u32);
                }
            }
        }
        Island { model, origin, axes, mesh, half_m, cells, side }
    }

    /// The model's lowest point under its origin (m, negative).
    pub fn lowest_m(&self) -> f64 {
        self.mesh.verts.iter().map(|v| v[1]).fold(0.0, f64::min)
    }

    /// Model coordinates of a planet-space point.
    pub fn local(&self, p: V3) -> [f64; 3] {
        let q = p - self.origin;
        self.axes.map(|a| q.dot(a))
    }

    pub fn point(&self, l: [f64; 3]) -> V3 {
        self.origin + self.axes[0] * l[0] + self.axes[1] * l[1] + self.axes[2] * l[2]
    }

    /// The top's height (model y) over model (x, z); `None` past the edge.
    pub fn top_at(&self, x: f64, z: f64) -> Option<f64> {
        if x.abs() >= self.half_m || z.abs() >= self.half_m {
            return None;
        }
        let cell = |x: f64| (((x + self.half_m) / CELL_M) as usize).min(self.side - 1);
        self.cells[cell(z) * self.side + cell(x)]
            .iter()
            .filter_map(|&i| {
                let [a, b, c] = self.mesh.tris[i as usize].map(|k| self.mesh.verts[k as usize]);
                let d = (b[2] - c[2]) * (a[0] - c[0]) + (c[0] - b[0]) * (a[2] - c[2]);
                if d.abs() < 1e-9 {
                    return None;
                }
                let u = ((b[2] - c[2]) * (x - c[0]) + (c[0] - b[0]) * (z - c[2])) / d;
                let v = ((c[2] - a[2]) * (x - c[0]) + (a[0] - c[0]) * (z - c[2])) / d;
                let w = 1.0 - u - v;
                (u >= -1e-9 && v >= -1e-9 && w >= -1e-9).then(|| u * a[1] + v * b[1] + w * c[1])
            })
            .reduce(f64::max)
    }
}

impl Planet {
    /// Places the islands over the finished ground (switch `islands`).
    pub(crate) fn lay_islands(&self) -> Vec<Island> {
        if !self.recipe.pieces.islands {
            return Vec::new();
        }
        let pole = v3(0.0, 1.0, 0.0);
        let (e0, n0) = tangent_frame(pole);
        let [east_m, north_m] = MAIN_AT_M;
        let m = (east_m * east_m + north_m * north_m).sqrt();
        let up = walk(pole, (e0 * east_m + n0 * north_m) * (1.0 / m), m, self.radius);
        let (east, north) = tangent_frame(up);
        let mut island = Island::new("island_main", MAIN_MESH, up * self.radius, [east, up, -north]);
        // Over the highest ground under it, the sea included.
        let mut ground = self.sea;
        for i in -10..=10 {
            for j in -10..=10 {
                let d = (up + (east * f64::from(i) + north * f64::from(j)) * (island.half_m / 10.0 / self.radius)).normalized();
                ground = ground.max(self.height_at(d));
            }
        }
        island.origin = up * (self.radius + ground + CLEAR_M - island.lowest_m());
        vec![island]
    }

    /// The ground under a planet-space point, as a height over the base radius: an island's top
    /// when the point is over one, else the terrain.
    pub fn ground_under(&self, p: V3) -> f64 {
        for i in &self.islands {
            let l = i.local(p);
            if let Some(top) = i.top_at(l[0], l[2])
                && l[1] > top - SINK_M
            {
                return i.point([l[0], top, l[2]]).length() - self.radius;
            }
        }
        self.height_at(p.normalized())
    }
}
