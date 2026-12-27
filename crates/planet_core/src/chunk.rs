//! Chunk build: crust mesh arrays (scatter: scatter.rs). `&self` only, thread-safe after bake.
use crate::math::*;
use crate::look::walk;
use crate::planet::*;
use crate::surface::{convexity, SurfaceAt};

pub const GRID: usize = 32;
pub const M: usize = GRID + 3;

#[derive(Default)]
pub struct ChunkOut {
    pub center: [f64; 3],
    pub verts: Vec<[f32; 3]>,
    pub normals: Vec<[f32; 3]>,
    /// What the ground is made of per vertex, packed (`surface.rs`); beside the colours,
    /// which do not read it. Not morphed between levels.
    pub surface: Vec<[u32; 4]>,
    /// The rivers' and lakes' data per vertex of `inland_water` (`docs/surface-data.md`).
    pub river: Vec<[u32; 2]>,
    /// Biome palette per vertex: ground rgb + cap share, rock rgb + strata share. Under a
    /// lake or river the alpha is minus the wetness (0..1, full a metre down) instead of the cap
    /// share: the terrain shader then leaves out the sea's tint and shore band.
    pub colors: Vec<[f32; 4]>,
    pub rock: Vec<[f32; 4]>,
    /// The biome border: per vertex the two nearest rows in a fixed order, as their ground
    /// colours (`colors` holds the lower id's, this the higher id's rgb) and the higher id's share
    /// in alpha (0.5 on the border). The shader picks one per pixel, frayed by noise, so a border
    /// is a smooth edge, not a stair step of the vertex grid. Rock, cap and strata blend by the share here.
    pub ground_b: Vec<[f32; 4]>,
    pub uvs: Vec<[f32; 2]>,
    /// Height above the base radius per vertex (M*M, skirt ring included), metres.
    pub heights: Vec<f32>,
    /// How many nodes of the coarse grid (`lattice.rs`) were worked out for it; 0 without one.
    pub lattice_nodes: u32,
    pub biomes: Vec<u8>,
    /// Sea surface over this chunk, when any vertex is below sea level: M*M positions
    /// relative to the centre on the sphere at sea level; the skirt ring sits on its edge
    /// vertex (no area: a dipped skirt showed as a dark line through the transparent water).
    pub water: Option<Vec<[f32; 3]>>,
    /// The sea's triangles (the terrain's layout): every quad but those under a lake or river
    /// surface above the sea (the sea sheet would show through a lake over a pocket below the
    /// sea level).
    pub water_tris: Vec<u32>,
    /// Lakes and rivers over this chunk: M*M positions on their surface relative to the
    /// centre, and the triangles of the quads that hold water (all four corners on a surface, one
    /// of them wet; same winding as the terrain). None when the chunk has none.
    pub inland_water: Option<(Vec<[f32; 3]>, Vec<u32>)>,
    /// Geomorphing: per vertex, what to add to `verts` to get the vertex where the PARENT's
    /// mesh has it, the chunk at half resolution (even grid vertices stay, an odd one goes to the
    /// middle of its two even neighbours along the edge, or along the cell's diagonal). A
    /// chunk's children at full morph look exactly like the parent at none. Skirt vertices follow
    /// the edge vertex they hang from.
    pub morph_delta: Vec<[f32; 3]>,
    /// The normals of that coarse shape (the parent mesh's), absolute.
    pub morph_normals: Vec<[f32; 3]>,
    pub min_h: f32,
    pub max_h: f32,
    /// Dune crests run over it: the quadtree refines it from farther off, or they melt.
    pub crests: bool,
}

impl ChunkOut {
    /// A hash of the whole chunk (positions, normals, colours, heights, water): equal chunks hash
    /// equal, on any thread and in any run.
    pub fn hash(&self) -> u64 {
        use crate::coarse::{fnv, FNV_START};
        let mut h = FNV_START;
        let mut put = |bytes: &[u8]| h = fnv(bytes, h);
        for c in self.center {
            put(&c.to_le_bytes());
        }
        for v in self.verts.iter().chain(&self.normals) {
            v.iter().for_each(|x| put(&x.to_le_bytes()));
        }
        for v in self.colors.iter().chain(&self.rock).chain(&self.ground_b) {
            v.iter().for_each(|x| put(&x.to_le_bytes()));
        }
        self.uvs.iter().flatten().for_each(|x| put(&x.to_le_bytes()));
        self.heights.iter().for_each(|x| put(&x.to_le_bytes()));
        put(&self.biomes);
        for w in self.water.iter().chain(self.inland_water.as_ref().map(|(p, _)| p).into_iter()) {
            w.iter().flatten().for_each(|x| put(&x.to_le_bytes()));
        }
        self.water_tris.iter().for_each(|x| put(&x.to_le_bytes()));
        h
    }
}

impl Planet {
    pub fn chunk_edge_m(&self, face: usize, a0: f64, b0: f64, size: f64) -> f64 {
        (cube_to_sphere(face, a0, b0) - cube_to_sphere(face, a0 + size, b0)).length() * self.radius
    }

    pub fn build_chunk(&self, face: usize, a0: f64, b0: f64, size: f64) -> ChunkOut {
        let r = self.radius;
        let step = size / GRID as f64;
        let centre_dir = cube_to_sphere(face, a0 + size * 0.5, b0 + size * 0.5);
        // exactly representable in f32, so the mesh's f32 position is exact
        let c64 = centre_dir * r;
        let centre = v3(c64.x as f32 as f64, c64.y as f32 as f64, c64.z as f32 as f64);
        let edge_m = self.chunk_edge_m(face, a0, b0, size);
        let skirt_depth = (edge_m / GRID as f64 * 4.0).max(2.0);

        let mut pos = vec![V3::default(); M * M];
        let mut dirs = vec![V3::default(); M * M];
        let mut hs = vec![0.0f64; M * M];
        let mut fields: Vec<Fields> = Vec::with_capacity(M * M);
        let mut rifts = vec![0.0f64; M * M];
        let mut places = vec![crate::badlands::Place::default(); M * M];
        let mut rows = vec![0u8; M * M];
        let mut pairs = vec![BiomePair::new(0, 0, 0.0, 0.0); M * M];
        let mut chains = vec![0.0f64; M * M];
        let mut levels = vec![f64::NAN; M * M];
        let spacing = edge_m / GRID as f64;
        let mut parent = vec![V3::default(); M * M];
        let mut plain = vec![0.0f64; M * M];
        let mut lakes = vec![f64::NAN; M * M];
        // With the `regions` piece the smooth inputs come from a coarser grid (`lattice.rs`).
        let mut lattice = self.recipe.pieces.regions.then(|| crate::lattice::Lattice::new(face, a0, b0, size, GRID)).flatten();
        let mut zones = vec![None; M * M];
        for j in 0..M {
            for i in 0..M {
                let a = a0 + (i as f64 - 1.0) * step;
                let b = b0 + (j as f64 - 1.0) * step;
                let dir = cube_to_sphere(face, a, b);
                // The parent keeps the even vertices; its rock detail is its own.
                let coarser = if i % 2 == 1 && j % 2 == 1 { 2.0 * spacing } else { spacing };
                let broad = lattice.as_mut().map(|l| l.sample(self, i, a, b, dir));
                let mut river = None;
                let (h, f, lf, place, up, own) = self.height_spaced(face, a.clamp(-1.0, 1.0), b.clamp(-1.0, 1.0), dir, [spacing, coarser], broad, &mut river);
                let k = j * M + i;
                // (Cinder: right after the height, which has worked out most of it.)
                zones[k] = self.cinder.as_ref().map(|c| c.zones(dir));
                let (ca, cb) = (a.clamp(-1.0, 1.0), b.clamp(-1.0, 1.0));
                // (Off the face's edge the height was read at `dir`, the water is not.)
                let (level, lake) = self.water_ab(face, ca, cb, river.filter(|_| ca == a && cb == b));
                levels[k] = level.unwrap_or(f64::NAN);
                lakes[k] = lake.unwrap_or(f64::NAN);
                pos[k] = dir * (r + h);
                parent[k] = dir * (r + h + up);
                dirs[k] = dir;
                hs[k] = h;
                plain[k] = h - own;
                fields.push(f);
                places[k] = place;
                pairs[k] = self.biome_pair(h - own - self.sea, &f, lf);
                rows[k] = pairs[k].nearest;
                (chains[k], rifts[k]) = self.plates_ab(face, a.clamp(-1.0, 1.0), b.clamp(-1.0, 1.0));
            }
        }

        let mut out = ChunkOut { center: centre.arr(), min_h: f32::MAX, max_h: f32::MIN, ..Default::default() };
        out.verts.reserve_exact(M * M);
        out.normals.reserve_exact(M * M);
        out.colors.reserve_exact(M * M);
        out.ground_b.reserve_exact(M * M);
        out.uvs.reserve_exact(M * M);
        let smooth = self.recipe.pieces.bits() != 0;
        let mut nrms = vec![V3::default(); M * M];
        // The slope the tree line goes by.
        let mut slopes = vec![0.0f64; M * M];
        let mut broadly = crate::treeline::Broadly::new(self, face);
        for j in 0..M {
            for i in 0..M {
                let k = j * M + i;
                let ck = j.clamp(1, M - 2) * M + i.clamp(1, M - 2);
                // With the terrain pieces on, each difference is averaged over three rows (1-2-1):
                // beside a ledge as narrow as the vertex spacing single rows flip between flat
                // and cliff, and the shading comes out as saw teeth.
                let along = |step: usize, across: usize| {
                    let row = |k: usize| pos[k + step] - pos[k - step];
                    if smooth { row(ck - across) + row(ck) * 2.0 + row(ck + across) } else { row(ck) }
                };
                let mut nrm = along(1, M).cross(along(M, 1)).normalized();
                if nrm.dot(dirs[ck]) < 0.0 {
                    nrm = -nrm;
                }
                nrms[k] = nrm;
                out.normals.push([nrm.x as f32, nrm.y as f32, nrm.z as f32]);
                let (vv, uv) = if k == ck {
                    (pos[k] - centre, [0.0, 0.0])
                } else {
                    (pos[ck] - dirs[ck] * skirt_depth - centre, [1.0, 0.0])
                };
                out.verts.push([vv.x as f32, vv.y as f32, vv.z as f32]);
                out.uvs.push(uv);
                let pair = pairs[k];
                let (pa, pb) = self.palettes_at(pair, chains[k], hs[k] - self.sea);
                let t = pair.hi_share;
                let mix = |a: f32, b: f32| a + (b - a) * t;
                let (mut ga, mut gb) = (pa.ground, pb.ground);
                let mut rock = [0.0f32; 3];
                for c in 0..3 {
                    rock[c] = mix(pa.rock[c], pb.rock[c]);
                }
                // Under a lake or river the ground darkens with depth, as the terrain shader does
                // under the sea.
                // Where the vertices are too far apart to find a river's bed, tinting the ones
                // that happen to fall in it would draw blotches: the ribbon shows the river.
                let depth = if spacing < TINT_SPACING_M { levels[k] } else { lakes[k] } - hs[k];
                let mut alpha = mix(pa.cap, pb.cap);
                let (gravel, stone) = self.dry_bed(dirs[k]);
                if gravel > 0.0 {
                    for c in 0..3 {
                        ga[c] += (stone[c] - ga[c]) * gravel;
                        gb[c] += (stone[c] - gb[c]) * gravel;
                    }
                }
                if depth > 0.0 {
                    alpha = -(depth.min(1.0) as f32);
                    let wl = &self.recipe.water;
                    let w = (depth / wl.depth_m.max(1e-3) as f64).clamp(0.0, 1.0) as f32;
                    for c in 0..3 {
                        ga[c] += (wl.deep[c] - ga[c]) * w;
                        gb[c] += (wl.deep[c] - gb[c]) * w;
                        rock[c] += (wl.deep[c] - rock[c]) * w;
                    }
                }
                let place = places[k];
                let mut strata = mix(pa.strata, pb.strata);
                // With regions, rock decides: bands only on dry hills, and a region has its own
                // ground, no bands.
                if let Some(g) = self.recipe.piece_data.regions.as_ref().filter(|_| !self.regions.is_empty()) {
                    strata *= if fields[k].moist < 0.0 { g.desert_strata } else { 0.0 };
                    if let Some(p) = place.region {
                        let spec = g.rock(p.kind);
                        let (w, floor) = (p.weight as f32, p.floor as f32);
                        for c in 0..3 {
                            let own = spec.ground[c] + (spec.floor[c] - spec.ground[c]) * floor;
                            ga[c] += (own - ga[c]) * w;
                            gb[c] += (own - gb[c]) * w;
                            rock[c] += (spec.color[c] - rock[c]) * w;
                        }
                        strata *= 1.0 - w;
                        // Snow lies from well under the summits, in the gullies and on the
                        // ledges (the shader keeps it off the steep faces).
                        if alpha >= 0.0 {
                            // A massif has its own snow line, above the general cap.
                            if p.kind == crate::regions::Kind::Basalt {
                                alpha *= 1.0 - w;
                            }
                            alpha = if p.kind == crate::regions::Kind::Mountains { alpha + (self.regions.snow(p, hs[k]) - alpha) * w } else { alpha.max(self.regions.snow(p, hs[k])) };
                        }
                    }
                }
                // The badlands paint their own ground: no snow, their dust and gravel, and the
                // mark (2 + weight) that makes the shader draw their rock layers.
                if place.weight > 0.0 {
                    if let Some(b) = &self.recipe.piece_data.badlands {
                        let w = place.weight as f32;
                        let floor = (1.0 - smoothstep(0.0, 25.0, place.from_floor)) as f32;
                        for c in 0..3 {
                            let gravel = b.gravel_color[c] * (1.0 - 0.3 * place.bed as f32);
                            let own = b.ground_color[c] + (gravel - b.ground_color[c]) * floor;
                            ga[c] += (own - ga[c]) * w;
                            gb[c] += (own - gb[c]) * w;
                            rock[c] += (b.talus_color[c] - rock[c]) * w;
                        }
                        // (Not the mark of ground under water.)
                        if alpha >= 0.0 {
                            alpha *= 1.0 - w;
                        }
                        strata = 2.0 + w;
                    }
                }
                // A dune's steep side is sand, not rock: the slope's rock takes the ground's colour.
                let sand = fields[k].sand as f32;
                if sand > 0.0 && self.cinder.is_none() {
                    for c in 0..3 {
                        ga[c] += (crate::dunes::SAND[c] - ga[c]) * sand;
                        gb[c] += (crate::dunes::SAND[c] - gb[c]) * sand;
                    }
                    for c in 0..3 {
                        rock[c] += (mix(ga[c], gb[c]) - rock[c]) * sand;
                    }
                    strata *= 1.0 - sand;
                }
                // Cinder's ground goes by its forms, not by climate: no snow, no forest, and the
                // mark (4 + how much the beds show) that makes the shader draw its rock.
                if let Some(c) = &self.cinder {
                    let z = zones[k].expect("asked with the height");
                    let paint = c.paint(dirs[k], hs[k], &z);
                    let sand = fields[k].sand as f32;
                    for n in 0..3 {
                        ga[n] = paint.ground[n] + (c.look().sand[n] - paint.ground[n]) * sand;
                        gb[n] = ga[n];
                        rock[n] = paint.rock[n] + (ga[n] - paint.rock[n]) * sand;
                    }
                    alpha = 0.0;
                    strata = 4.0 + 0.99 * z.bed_show as f32;
                }
                if alpha >= 0.0 && self.cinder.is_none() {
                    slopes[k] = nrms[k].dot(dirs[k]).clamp(-1.0, 1.0).acos().to_degrees();
                    let lie = || {
                        let (slope, crest) = if spacing < crate::treeline::BROAD_BELOW_M {
                            let (a, b) = (a0 + (i as f64 - 1.0) * step, b0 + (j as f64 - 1.0) * step);
                            broadly.at(self, a.clamp(-1.0, 1.0), b.clamp(-1.0, 1.0))
                        } else {
                            // Sharp backs carry no forest: the ground stands over its neighbours.
                            let around = hs[ck - 1] + hs[ck + 1] + hs[ck - M] + hs[ck + M];
                            (slopes[k], smoothstep(0.06, 0.14, (hs[ck] - around / 4.0) / spacing))
                        };
                        slopes[k] = slope;
                        (slope, crest)
                    };
                    if let Some(crate::treeline::Timber { colour: own, weight: w, .. }) = self.timber(dirs[k], hs[k], fields[k].moist, crate::treeline::sunny(dirs[k], nrms[k]), lie, place.weight.max(fields[k].sand), place.region) {
                        for c in 0..3 {
                            ga[c] += (own[c] - ga[c]) * w;
                            gb[c] += (own[c] - gb[c]) * w;
                            rock[c] += (own[c] - rock[c]) * w;
                        }
                    }
                }
                out.colors.push([ga[0], ga[1], ga[2], alpha]);
                out.ground_b.push([gb[0], gb[1], gb[2], t]);
                out.rock.push([rock[0], rock[1], rock[2], strata]);
                out.heights.push(hs[k] as f32);
                if k == ck {
                    out.min_h = out.min_h.min(hs[k] as f32);
                    out.max_h = out.max_h.max(hs[k] as f32);
                }
            }
        }
        out.biomes = rows;
        out.crests = fields.iter().filter(|f| f.sand >= 1.0).count() >= M;
        out.lattice_nodes = lattice.as_ref().map_or(0, |l| l.filled());
        morph_targets(&mut out, &parent, &dirs, centre, skirt_depth, smooth);
        if (out.min_h as f64) < self.water_sea() {
            let mut w = Vec::with_capacity(M * M);
            for j in 0..M {
                for i in 0..M {
                    let ck = j.clamp(1, M - 2) * M + i.clamp(1, M - 2);
                    let p = dirs[ck] * (r + self.sea) - centre;
                    w.push([p.x as f32, p.y as f32, p.z as f32]);
                }
            }
            out.water = Some(w);
            let above = |k: usize| {
                let ck = (k / M).clamp(1, M - 2) * M + (k % M).clamp(1, M - 2);
                levels[ck].is_finite() && levels[ck] > self.sea + 0.01
            };
            for j in 0..M - 1 {
                for i in 0..M - 1 {
                    let (k00, k10, k01, k11) = (j * M + i, j * M + i + 1, (j + 1) * M + i, (j + 1) * M + i + 1);
                    if ![k00, k10, k01, k11].iter().all(|&k| above(k)) {
                        out.water_tris.extend([k00, k10, k01, k10, k11, k01].map(|k| k as u32));
                    }
                }
            }
            if out.water_tris.is_empty() {
                out.water = None;
            }
        }
        // Surface data: the grid's own vertices, the skirt takes its edge vertex's.
        let edge = |k: usize| (k / M).clamp(1, M - 2) * M + (k % M).clamp(1, M - 2);
        let inner: Vec<[u32; 4]> = (0..M * M)
            .map(|k| {
                if edge(k) != k {
                    return [0; 4];
                }
                let around = [hs[k - 1], hs[k + 1], hs[k - M], hs[k + M]];
                self.surface(&SurfaceAt {
                    dir: dirs[k],
                    h: plain[k],
                    fields: &fields[k],
                    pair: pairs[k],
                    plates: (chains[k], rifts[k]),
                    place: places[k],
                    water: Some(levels[k]).filter(|l| l.is_finite()),
                    slope_deg: nrms[k].dot(dirs[k]).clamp(-1.0, 1.0).acos().to_degrees(),
                    convexity: convexity(hs[k], around, spacing),
                    sunny: crate::treeline::sunny(dirs[k], nrms[k]),
                    soil_slope_deg: slopes[k],
                    zones: zones[k],
                })
                .pack()
            })
            .collect();
        out.surface = (0..M * M).map(|k| inner[edge(k)]).collect();

        let mut tris = Vec::new();
        for j in 1..=GRID {
            for i in 1..=GRID {
                let (k00, k10, k01, k11) = (j * M + i, j * M + i + 1, (j + 1) * M + i, (j + 1) * M + i + 1);
                let q = [k00, k10, k01, k11];
                if q.iter().all(|&k| lakes[k].is_finite()) && q.iter().any(|&k| lakes[k] > hs[k]) {
                    tris.extend([k00, k10, k01, k10, k11, k01].map(|k| k as u32));
                }
            }
        }
        let mut w: Vec<[f32; 3]> = if tris.is_empty() {
            Vec::new()
        } else {
            (0..M * M)
                .map(|k| {
                    let level = if lakes[k].is_finite() { lakes[k] } else { hs[k] };
                    let p = dirs[k] * (r + level) - centre;
                    [p.x as f32, p.y as f32, p.z as f32]
                })
                .collect()
        };
        // Still water: its depth, nothing flowing.
        let mut data: Vec<[u32; 2]> = (0..w.len()).map(|k| river_words(V3::default(), 0.0, lakes[k] - hs[k], 0.0, 0.0, 0)).collect();
        if spacing < RIBBON_SPACING_M {
            self.river_ribbon(face, a0, b0, size, spacing, &hs, centre, &mut w, &mut tris, &mut data);
        }
        if !tris.is_empty() {
            out.river = data;
            out.inland_water = Some((w, tris));
        }

        out
    }
}

/// Bed gradients from which water is a rapid and a fall.
const RAPID_GRADIENT: f64 = 0.04;
const FALL_GRADIENT: f64 = 0.2;
pub const SPEED_MAX_MPS: f64 = 8.0;

/// A water vertex's data, two words: flow direction (xyz, signed bytes, planet frame) and
/// speed (0..8 m/s); depth (0.1 m), full width (1 m), distance from the bank (0.25 m), flags
/// (1 river, 2 rapid, 4 fall).
pub fn river_words(flow: V3, speed: f64, depth: f64, width: f64, bank: f64, flags: u8) -> [u32; 2] {
    let s = |v: f64| (v.clamp(-1.0, 1.0) * 127.0).round() as i8 as u8;
    let u = |v: f64| v.round().clamp(0.0, 255.0) as u8;
    [
        u32::from_le_bytes([s(flow.x), s(flow.y), s(flow.z), u(speed / SPEED_MAX_MPS * 255.0)]),
        u32::from_le_bytes([u(depth * 10.0), u(width), u(bank * 4.0), flags]),
    ]
}

/// Vertex spacing (m) up to which the ground under a river is tinted as under water, and up to
/// which chunks draw rivers at all (beyond, a river is far under a pixel).
const TINT_SPACING_M: f64 = 12.0;
const RIBBON_SPACING_M: f64 = 250.0;
/// Vertex spacing (m) above which the `coasts` piece lifts river water over the mesh.
const CLEAR_SPACING_M: f64 = 8.0;
/// The widest tidal channel (half width, m) the strip runs on over: a wider one is in the mesh, and
/// its strip would lie on the sea as a pale rectangle.
const TIDAL_HALF_M: f64 = 18.0;

impl Planet {
    /// The rivers' water of one chunk: a strip along each curve piece whose middle lies in it,
    /// three vertices across, at the level the water query gives there. Where the chunk is too
    /// coarse to show the bed (`spacing` over half the width) the strip is draped onto the
    /// chunk's own triangles and drawn a little wider, so it does not break into dashes.
    #[allow(clippy::too_many_arguments)]
    fn river_ribbon(&self, face: usize, a0: f64, b0: f64, size: f64, spacing: f64, hs: &[f64], centre: V3, verts: &mut Vec<[f32; 3]>, tris: &mut Vec<u32>, data: &mut Vec<[u32; 2]>) {
        let r = self.radius;
        let step = size / GRID as f64;
        // The heights of the parent's mesh at this grid: the drawn ground morphs towards them
        // with distance, so a strip has to clear both.
        let parent: Vec<f64> = (0..M * M)
            .map(|k| {
                let [a, b] = coarse_pattern((k % M).clamp(1, M - 2), (k / M).clamp(1, M - 2));
                (hs[a.1 * M + a.0] + hs[b.1 * M + b.0]) * 0.5
            })
            .collect();
        // The higher of the two at face coordinates: the chunk's grid, its diagonal.
        let ground = |d: V3| {
            let (a, b) = sphere_to_face_ab(face, d);
            let u = ((a - a0) / step + 1.0).clamp(0.0, (M - 1) as f64);
            let v = ((b - b0) / step + 1.0).clamp(0.0, (M - 1) as f64);
            let (i, j) = ((u as usize).min(M - 2), (v as usize).min(M - 2));
            let (fu, fv) = (u - i as f64, v - j as f64);
            let on = |hs: &[f64]| {
                let h = |i: usize, j: usize| hs[j * M + i];
                if fu + fv <= 1.0 {
                    h(i, j) + (h(i + 1, j) - h(i, j)) * fu + (h(i, j + 1) - h(i, j)) * fv
                } else {
                    h(i + 1, j + 1) + (h(i, j + 1) - h(i + 1, j + 1)) * (1.0 - fu) + (h(i + 1, j) - h(i + 1, j + 1)) * (1.0 - fv)
                }
            };
            on(hs).max(on(&parent))
        };
        for code in self.river_idx.pieces_in(face, a0, b0, size) {
            let [(a, ta, wa), (b, tb, wb)] = self.river_idx.piece(self.rivers(), r, code);
            if wa <= 0.0 && wb <= 0.0 {
                continue;
            }
            let length = (b - a).length();
            let [bed_a, bed_b] = self.river_idx.piece_beds(self.rivers(), code);
            // Downhill positive: the pieces run from their node towards the mouth.
            let gradient = (bed_a - bed_b) / length.max(1e-3);
            // Draped strips follow the ground: cut to the mesh's cells.
            let draped = spacing > wa.max(wb);
            // With coasts, on far chunks: cut at half the spacing and lifted, the further apart
            // the vertices the higher. The ground covers flat water in stretches there, and a far
            // river looks like a ladder.
            let clear = self.recipe.pieces.coasts && spacing > CLEAR_SPACING_M;
            let parts = if clear {
                (2.0 * length / spacing).ceil().clamp(1.0, 12.0) as usize
            } else if draped {
                (length / spacing).ceil().clamp(1.0, 4.0) as usize
            } else {
                1
            };
            // Across at each cut: (left, middle, right), or nothing under the sea or a lake.
            // Each cut: the strip's three points, their data and the water's height over the sea.
            let rows: Vec<Option<([V3; 3], [[u32; 2]; 3], f64)>> = (0..=parts)
                .map(|n| {
                    let t = n as f64 / parts as f64;
                    let p = (a + (b - a) * t).normalized();
                    let along = ta + (tb - ta) * t;
                    let side = p.cross(along).normalized();
                    let half = wa + (wb - wa) * t;
                    let (fa, fb) = sphere_to_face_ab(face, p);
                    // Just inside the ends, so a joint takes this piece's level.
                    let (level, lake) = self.water_ab(face, fa.clamp(-1.0, 1.0), fb.clamp(-1.0, 1.0), None);
                    let level = level?;
                    let over_sea = level - self.sea;
                    // (With coasts the piece that runs into the sea is drawn up to where it gets
                    // there: neither covers that stretch otherwise.)
                    let at_sea = level <= self.sea + 0.01;
                    if at_sea && !self.recipe.pieces.coasts || lake.is_some_and(|l| l >= level - 0.05) {
                        return None;
                    }
                    // A tidal stretch holds the sea's water, which shows only where the mesh
                    // lies under the sea: a coarse one misses the channel and leaves puddles.
                    // There the strip runs on over it, as far out as the shore.
                    let tidal = clear && at_sea && half <= TIDAL_HALF_M && !self.coarse.shore.is_empty() && self.coarse.shore.dist_at(face, fa.clamp(-1.0, 1.0), fb.clamp(-1.0, 1.0)) > 0.0;
                    let level = if at_sea { self.sea - 0.02 } else { level };
                    let far = (spacing / half.max(1.0) - 0.5).clamp(0.0, 1.0);
                    let drawn = half.max((spacing * 0.12).min(2.5 * half));
                    // (Flat across; capped, or a strip in a narrow valley climbs its walls.)
                    let over = clear.then(|| [-0.5, 0.0, 0.5].iter().map(|&s| ground(walk(p, side * s, drawn, r)) + 0.5 - level).fold(0.15 * spacing, f64::max).min(6.0));
                    let points = [-1.0, 0.0, 1.0].map(|s| {
                        let d = walk(p, side * s, drawn, r);
                        let lifted = over.unwrap_or_else(|| far * (ground(d) + 0.3 - level).max(0.0));
                        d * (r + level + lifted) - centre
                    });
                    let depth = level - (bed_a + (bed_b - bed_a) * t);
                    let flags = 1 | (u8::from(gradient > RAPID_GRADIENT) << 1) | (u8::from(gradient > FALL_GRADIENT) << 2);
                    // Manning's rule with a stony bed, the middle faster than the banks.
                    let speed = |depth: f64| (25.0 * (0.67 * depth.max(0.0)).powf(2.0 / 3.0) * gradient.max(0.0).sqrt()).min(SPEED_MAX_MPS);
                    let data = [-1.0f64, 0.0, 1.0].map(|s| {
                        let mid = 1.0 - s.abs();
                        river_words(along.normalized(), speed(depth) * (0.5 + 0.5 * mid), depth * mid, 2.0 * half, half * mid, flags)
                    });
                    // (Counts as wet: drawn.)
                    Some((points, data, if tidal { 1.0 } else { over_sea }))
                })
                .collect();
            for pair in rows.windows(2) {
                let [Some((x, dx, over_x)), Some((y, dy, over_y))] = pair else { continue };
                let (wet_x, wet_y) = (*over_x > 0.01, *over_y > 0.01);
                if !wet_x && !wet_y {
                    continue;
                }
                let (mut x, mut y) = (*x, *y);
                if wet_x != wet_y {
                    // Cut where the water comes down to the sea.
                    let (from, to, t) = if wet_x { (x, &mut y, over_x / (over_x - over_y.min(0.0))) } else { (y, &mut x, over_y / (over_y - over_x.min(0.0))) };
                    for s in 0..3 {
                        to[s] = from[s] + (to[s] - from[s]) * t.clamp(0.0, 1.0);
                    }
                }
                // Inside a tight bend a wide strip's edge runs backwards and folds over itself:
                // there it stays at one point.
                if self.recipe.pieces.regions {
                    for s in [0, 2] {
                        if (y[s] - x[s]).dot(b - a) < 0.0 {
                            y[s] = x[s];
                        }
                    }
                }
                let base = verts.len() as u32;
                if base as usize + 6 > u16::MAX as usize {
                    return;
                }
                data.extend(dx.iter().chain(dy));
                verts.extend(x.iter().chain(&y).map(|p| [p.x as f32, p.y as f32, p.z as f32]));
                for q in [0, 1] {
                    let (k00, k10, k01, k11) = (base + q, base + q + 1, base + 3 + q, base + 4 + q);
                    tris.extend([k00, k10, k01, k10, k11, k01]);
                }
            }
        }
    }
}

/// The two real vertices (grid indices 1..=M-2) whose middle is the coarse (parent-level)
/// position of `(i, j)`: the vertex itself on even ones, else its neighbours along the edge, or
/// along the cell diagonal (the shared index buffer runs it from (i+1, j) to (i, j+1)).
fn coarse_pattern(i: usize, j: usize) -> [(usize, usize); 2] {
    match ((i - 1) % 2, (j - 1) % 2) {
        (0, 0) => [(i, j), (i, j)],
        (1, 0) => [(i - 1, j), (i + 1, j)],
        (0, 1) => [(i, j - 1), (i, j + 1)],
        _ => [(i + 1, j - 1), (i - 1, j + 1)],
    }
}

fn morph_targets(out: &mut ChunkOut, pos: &[V3], dirs: &[V3], centre: V3, skirt_depth: f64, smooth: bool) {
    let at = |(i, j): (usize, usize)| j * M + i;
    // Normals of the coarse mesh at the even vertices: central differences two cells wide. On the
    // border the outer sample would lie two cells out; a second order difference through the
    // apron vertex stands in for it. A one-sided one differed from the coarse neighbour's normal
    // and showed as a straight dark line between levels.
    let tangent = |k: usize, p: &dyn Fn(usize) -> V3| {
        if k == 1 {
            p(1) * 0.5 + p(3) * (1.0 / 6.0) - p(0) * (2.0 / 3.0)
        } else if k == M - 2 {
            p(M - 1) * (2.0 / 3.0) - p(M - 2) * 0.5 - p(M - 4) * (1.0 / 6.0)
        } else {
            p(k + 2) - p(k - 2)
        }
    };
    // The parent's three rows, two cells apart here. The outer one of a border row would lie
    // two cells out: a straight line through the row and the apron stands in for it.
    let rows = |k: usize, t: &dyn Fn(usize) -> V3| {
        if !smooth {
            return t(k);
        }
        let before = if k == 1 { t(0) * 2.0 - t(1) } else { t(k - 2) };
        let after = if k == M - 2 { t(M - 1) * 2.0 - t(M - 2) } else { t(k + 2) };
        before + t(k) * 2.0 + after
    };
    let coarse_n = |i: usize, j: usize| {
        let du = rows(j, &|y| tangent(i, &|x| pos[at((x, y))]));
        let dv = rows(i, &|x| tangent(j, &|y| pos[at((x, y))]));
        let n = du.cross(dv).normalized();
        if n.dot(dirs[at((i, j))]) < 0.0 { -n } else { n }
    };
    // The coarse vertices are the odd grid indices, each asked for by its neighbours too.
    const C: usize = GRID / 2 + 1;
    let even: Vec<V3> = (0..C * C).map(|n| coarse_n(2 * (n % C) + 1, 2 * (n / C) + 1)).collect();
    let normal = |(i, j): (usize, usize)| even[j / 2 * C + i / 2];
    let mut tp = vec![V3::default(); M * M];
    let mut tn = vec![V3::default(); M * M];
    for j in 1..M - 1 {
        for i in 1..M - 1 {
            let [a, b] = coarse_pattern(i, j);
            tp[at((i, j))] = (pos[at(a)] + pos[at(b)]) * 0.5;
            let (na, nb) = (normal(a), normal(b));
            tn[at((i, j))] = if a == b { na } else { (na + nb).normalized() };
        }
    }
    out.morph_delta.reserve_exact(M * M);
    out.morph_normals.reserve_exact(M * M);
    for j in 0..M {
        for i in 0..M {
            let k = j * M + i;
            let ck = j.clamp(1, M - 2) * M + i.clamp(1, M - 2);
            let target = if k == ck { tp[ck] } else { tp[ck] - dirs[ck] * skirt_depth };
            let own = out.verts[k];
            let d = target - centre - v3(own[0] as f64, own[1] as f64, own[2] as f64);
            out.morph_delta.push([d.x as f32, d.y as f32, d.z as f32]);
            let n = tn[ck];
            out.morph_normals.push([n.x as f32, n.y as f32, n.z as f32]);
        }
    }
}
