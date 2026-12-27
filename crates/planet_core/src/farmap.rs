//! Far relief maps: the planet's surface as two cube maps, baked once from the height function,
//! for ground the mesh is too coarse to show. View only: geometry and collision never read them.
//! The faces and their orientation are the GPU's own cube map layout with an equal-angle warp, so
//! a texel is about the same size everywhere and the hardware filters across the face edges.
use crate::surface::{convexity, SurfaceAt};
use crate::coarse::{fnv, FNV_START};
use crate::math::*;
use crate::planet::{par_rows, Fields, Planet};
use std::path::Path;

/// Bump when the maps' content changes without a change of the recipe.
const VERSION: u32 = 4;
const MAGIC: &[u8; 4] = b"XFAR";

/// Level 0 of both maps, faces +x, -x, +y, -y, +z, -z one after another, rows of RGBA8.
pub struct FarMaps {
    pub n: usize,
    /// sRGB ground colour; alpha how dry the point is (0.5 at a shore), as in the orbit map.
    pub color: Vec<u8>,
    /// Ground normal in planet space (0.5 = 0); alpha the sky the point sees (1 = open).
    pub normal: Vec<u8>,
    /// `surface.rs` per texel, one plane per word, each plane the six faces: 16 bytes a texel.
    pub surface: Vec<u8>,
}

/// Direction of a face coordinate (`u`, `v` in -1..1; beyond that it lands on a neighbour face).
pub fn cube_dir(face: usize, u: f64, v: f64) -> V3 {
    let (u, v) = ((u * std::f64::consts::FRAC_PI_4).tan(), (v * std::f64::consts::FRAC_PI_4).tan());
    match face {
        0 => v3(1.0, -v, -u),
        1 => v3(-1.0, -v, u),
        2 => v3(u, 1.0, v),
        3 => v3(u, -1.0, -v),
        4 => v3(u, -v, 1.0),
        _ => v3(-u, -v, -1.0),
    }
    .normalized()
}

fn to_linear(c: f32) -> f32 {
    if c <= 0.04045 { c / 12.92 } else { ((c + 0.055) / 1.055).powf(2.4) }
}

fn to_srgb_u8(c: f32) -> u8 {
    let c = c.clamp(0.0, 1.0);
    let s = if c <= 0.003_130_8 { c * 12.92 } else { 1.055 * c.powf(1.0 / 2.4) - 0.055 };
    (s * 255.0).round() as u8
}

fn smooth(a: f32, b: f32, x: f32) -> f32 {
    let t = ((x - a) / (b - a).max(1e-9)).clamp(0.0, 1.0);
    t * t * (3.0 - 2.0 * t)
}

struct Sample {
    dir: V3,
    h: f64,
    /// Depth below the sea or a lake or river (negative above).
    wet: f64,
    fields: Fields,
    forced_landform: Option<f64>,
    chain: f64,
    rift: f64,
    place: crate::badlands::Place,
    water: Option<f64>,
}

impl Planet {
    fn far_sample(&self, d: V3) -> Sample {
        let face = face_of(d);
        let (a, b) = sphere_to_face_ab(face, d);
        // (A far texel is far too wide for any rock detail.)
        let (h, fields, forced_landform, place, _, _) = self.height_spaced(face, a, b, d, [1000.0; 2], None, &mut None);
        let water = self.water_level_ab(face, a, b);
        let wet = water.map_or(self.sea - h, |l| (self.sea - h).max(l - h));
        let (chain, rift) = self.plates_ab(face, a, b);
        Sample { dir: d, h, wet, fields, forced_landform, chain, rift, place, water }
    }

    /// The ground colour as the terrain shader draws it from far away: the two biomes, rock on
    /// steep ground, strata at their mean, the cap on the heights. Linear.
    fn far_colour(&self, s: &Sample, nrm: V3, slope_deg: f64) -> [f32; 3] {
        let m = &self.recipe.material;
        let ha = s.h - self.sea;
        let pair = self.biome_pair(ha.max(0.0), &s.fields, s.forced_landform);
        let (pa, pb) = self.palettes_at(pair, s.chain, ha.max(0.0));
        let t = pair.hi_share;
        let mix = |a: f32, b: f32, t: f32| a + (b - a) * t;
        let pick = smooth(0.45, 0.55, t);
        let slope = slope_deg as f32;
        let rock_t = smooth(m.rock_slope_deg[0], m.rock_slope_deg[1], slope);
        let mut strata = mix(pa.strata, pb.strata, t) * smooth(30.0, 45.0, slope) * m.strata_strength;
        // With regions, bands stay on dry hills only, as in `chunk.rs`.
        if let Some(g) = self.recipe.piece_data.regions.as_ref().filter(|_| !self.regions.is_empty()) {
            strata *= if s.fields.moist < 0.0 { g.desert_strata } else { 0.0 };
        }
        let k = self.look_scale() as f32;
        strata *= 1.0 - s.fields.sand as f32;
        let cap = smooth(m.cap_height_m * k, (m.cap_height_m + m.cap_fade_m) * k, ha as f32) * mix(pa.cap, pb.cap, t) * (1.0 - m.cap_steep_cut * rock_t);
        let mut rock = [0.0f32; 3];
        for c in 0..3 {
            rock[c] = mix(to_linear(pa.rock[c]), to_linear(pb.rock[c]), t);
        }
        if let Some(c) = &self.cinder {
            let paint = c.paint(s.dir, s.h, &c.zones(s.dir));
            let [from, to] = c.look().rock_slope_deg;
            let steep = smooth(from, to, slope);
            let sand = s.fields.sand as f32;
            return std::array::from_fn(|n| {
                let ground = mix(to_linear(paint.ground[n]), to_linear(c.look().sand[n]), sand);
                mix(ground, to_linear(paint.rock[n]), steep * (1.0 - sand))
            });
        }
        let brightest = rock[0].max(rock[1]).max(rock[2]).max(0.05);
        let mut out = [0.0f32; 3];
        for c in 0..3 {
            let ground = mix(to_linear(pa.ground[c]), to_linear(pb.ground[c]), pick);
            let ground = mix(ground, to_linear(crate::dunes::SAND[c]), s.fields.sand as f32);
            rock[c] = mix(rock[c], ground, s.fields.sand as f32);
            let layer = m.strata_colors.iter().map(|s| to_linear(s[c])).sum::<f32>() / m.strata_colors.len().max(1) as f32;
            let banded = mix(rock[c], layer * (rock[c] / brightest * 0.35 + 0.65), strata);
            out[c] = mix(mix(ground, banded, rock_t), to_linear(m.cap_color[c]), cap);
        }
        // A region's own ground, rock and snow, or it would turn planet brown with distance.
        if let Some(g) = self.recipe.piece_data.regions.as_ref().filter(|_| !self.regions.is_empty())
            && let Some(p) = self.regions.place_at(s.dir, s.h)
        {
            let spec = match p.kind {
                crate::regions::Kind::Needles => &g.needles.rock,
                crate::regions::Kind::Basalt => &g.basalt.rock,
                crate::regions::Kind::Mountains => &g.mountains.rock,
            };
            let steep = smooth(27.0, 40.0, slope);
            let snow = self.regions.snow(p, s.h) / (p.weight as f32).max(1e-3);
            for c in 0..3 {
                let ground = spec.ground[c] + (spec.floor[c] - spec.ground[c]) * p.floor as f32;
                let ground = mix(to_linear(ground), to_linear(m.cap_color[c]), snow);
                // (`out` carries the general cap; a massif's own snow takes its place.)
                let rock = mix(to_linear(spec.color[c]), to_linear(spec.dark[c]), 0.2);
                out[c] = mix(out[c], mix(ground, rock, steep), p.weight as f32);
            }
        }
        let place = self.badlands.place(s.dir);
        if let Some(crate::treeline::Timber { colour: own, weight: w, .. }) = self.timber(s.dir, s.h, s.fields.moist, crate::treeline::sunny(s.dir, nrm), || (slope_deg, 0.0), place.weight.max(s.fields.sand), place.region) {
            let snow = smooth(m.cap_height_m * k, (m.cap_height_m + m.cap_fade_m) * k, ha as f32) * mix(pa.cap, pb.cap, t);
            for c in 0..3 {
                out[c] = mix(out[c], to_linear(own[c]), w * (1.0 - snow));
            }
        }
        if let (Some(b), true) = (&self.recipe.piece_data.badlands, place.weight > 0.0) {
            let layer = self.badlands.layer_at(s.h).map_or(b.ground_color, |l| l.color);
            let steep = smooth(18.0, 32.0, slope);
            for c in 0..3 {
                let own = mix(to_linear(b.ground_color[c]), to_linear(layer[c]), steep);
                out[c] = mix(out[c], own, place.weight as f32);
            }
        }
        out
    }

    /// Bakes both maps at `n` x `n` texels per face. The same bytes on any number of threads.
    pub fn far_maps(&self, n: usize, threads: usize) -> FarMaps {
        let threads = if threads == 0 { std::thread::available_parallelism().map(|n| n.get()).unwrap_or(1) } else { threads };
        let spec = self.recipe.piece_data.farmap.clone().unwrap_or_default();
        // Texel size at a face's centre (m).
        let texel = std::f64::consts::FRAC_PI_2 / n as f64 * self.radius;
        let blur = ((spec.occlusion_radius_m / texel).round() as usize).clamp(1, n / 4);
        // A margin beyond each face, for the normals and the blur at its edge.
        let g = blur + 1;
        let w = n + 2 * g;
        let depth = (spec.occlusion_depth_m * self.look_scale()).max(1e-3);
        let water_fade = crate::look::ORBIT_SHORE_M * self.look_scale();
        let mut color = Vec::with_capacity(6 * n * n * 4);
        let mut normal = Vec::with_capacity(6 * n * n * 4);
        let mut surface: [Vec<u8>; 4] = Default::default();
        for face in 0..6 {
            let dir = |i: usize, j: usize| {
                let at = |k: usize| (k as f64 - g as f64 + 0.5) * 2.0 / n as f64 - 1.0;
                cube_dir(face, at(i), at(j))
            };
            let samples: Vec<Sample> = par_rows(w, threads, |y0, y1| (y0 * w..y1 * w).map(|k| self.far_sample(dir(k % w, k / w))).collect::<Vec<_>>()).into_iter().flatten().collect();
            // The ground blurred in two passes; the sea counts as flat.
            let ground: Vec<f64> = samples.iter().map(|s| s.h.max(self.sea)).collect();
            let pass = |v: &[f64], step: usize| -> Vec<f64> {
                (0..w * w)
                    .map(|k| {
                        let (along, base) = if step == 1 { (k % w, k - k % w) } else { (k / w, k % w) };
                        let (lo, hi) = (along.saturating_sub(blur), (along + blur).min(w - 1));
                        (lo..=hi).map(|a| v[base + a * step]).sum::<f64>() / (hi - lo + 1) as f64
                    })
                    .collect()
            };
            let low = pass(&pass(&ground, 1), w);
            let rows = par_rows(n, threads, |y0, y1| {
                let mut out = Vec::with_capacity((y1 - y0) * n);
                for y in y0..y1 {
                    for x in 0..n {
                        let (i, j) = (x + g, y + g);
                        let k = j * w + i;
                        let at = |i: usize, j: usize| dir(i, j) * (self.radius + samples[j * w + i].h);
                        let d = dir(i, j);
                        let mut nrm = (at(i + 1, j) - at(i - 1, j)).cross(at(i, j + 1) - at(i, j - 1)).normalized();
                        if nrm.dot(d) < 0.0 {
                            nrm = -nrm;
                        }
                        let slope = nrm.dot(d).clamp(-1.0, 1.0).acos().to_degrees();
                        let c = self.far_colour(&samples[k], nrm, slope);
                        // The ramp is at least as wide as the depth changes per texel: a narrower one is all
                        // wet or all dry texels, and filtering those draws the shore in stair steps.
                        let wet = |i: usize, j: usize| samples[j * w + i].wet;
                        let step = ((wet(i + 1, j) - wet(i - 1, j)).hypot(wet(i, j + 1) - wet(i, j - 1))) * 0.5;
                        let dry = (0.5 - samples[k].wet / water_fade.max(step)).clamp(0.0, 1.0);
                        let open = 1.0 - ((low[k] - ground[k]) / depth).clamp(0.0, 1.0);
                        let byte = |v: f64| (v.clamp(0.0, 1.0) * 255.0).round() as u8;
                        // The same function as the chunks', at the texel's own scale.
                        let s = &samples[k];
                        let around = [samples[k - 1].h, samples[k + 1].h, samples[k - w].h, samples[k + w].h];
                        let across = (at(i + 1, j) - at(i - 1, j)).length() * 0.5;
                        let ground_data = self
                            .surface(&SurfaceAt {
                                dir: s.dir,
                                h: s.h,
                                fields: &s.fields,
                                pair: self.biome_pair(s.h - self.sea, &s.fields, s.forced_landform),
                                plates: (s.chain, s.rift),
                                place: s.place,
                                water: s.water,
                                slope_deg: slope,
                                convexity: convexity(s.h, around, across),
                                sunny: crate::treeline::sunny(d, nrm),
                                soil_slope_deg: slope,
                                zones: None,
                            })
                            .pack();
                        out.push((
                            [to_srgb_u8(c[0]), to_srgb_u8(c[1]), to_srgb_u8(c[2]), byte(dry)],
                            [byte(nrm.x * 0.5 + 0.5), byte(nrm.y * 0.5 + 0.5), byte(nrm.z * 0.5 + 0.5), byte(open)],
                            ground_data,
                        ));
                    }
                }
                out
            });
            for (c, nm, words) in rows.into_iter().flatten() {
                color.extend(c);
                normal.extend(nm);
                for (plane, word) in surface.iter_mut().zip(words) {
                    plane.extend(word.to_le_bytes());
                }
            }
        }
        FarMaps { n, color, normal, surface: surface.concat() }
    }

    /// The maps' cache key: the coarse layer's key and content, and the ceiling (which the
    /// coarse key leaves out on a planet without a terrain piece).
    pub fn far_key(&self, n: usize) -> u64 {
        let places = fnv(format!("{:?}", self.places).as_bytes(), FNV_START);
        let mut key = self.cache_key(places);
        let region = fnv(format!("{:?}", self.recipe.piece_data.badlands.as_ref().filter(|_| self.recipe.pieces.badlands)).as_bytes(), FNV_START);
        let region = fnv(format!("{:?}", self.recipe.piece_data.regions.as_ref().filter(|_| self.recipe.pieces.regions)).as_bytes(), region);
        for v in [VERSION as u64, n as u64, self.ceiling_m.to_bits(), self.coarse.hash(), region] {
            key = fnv(&v.to_le_bytes(), key);
        }
        key
    }

    /// `far_maps` kept in `cache`; true when they came from there.
    pub fn far_maps_cached(&self, n: usize, cache: Option<&Path>, threads: usize) -> (FarMaps, bool) {
        let key = self.far_key(n);
        let path = cache.map(|d| d.join(format!("farmap-{key:016x}.bin")));
        if let Some(maps) = path.as_ref().and_then(|p| std::fs::read(p).ok()).and_then(|b| FarMaps::decode(&b, key)) {
            return (maps, true);
        }
        let maps = self.far_maps(n, threads);
        if let Some(p) = path {
            // A temporary file first, so a half-written one never loads.
            let tmp = p.with_extension("tmp");
            let written = p.parent().map_or(Ok(()), std::fs::create_dir_all).and_then(|()| std::fs::write(&tmp, maps.encode(key))).and_then(|()| std::fs::rename(&tmp, &p));
            if let Err(e) = written {
                eprintln!("planet_core: far maps not cached in {}: {e}", p.display());
            }
        }
        (maps, false)
    }
}

impl FarMaps {
    pub fn encode(&self, key: u64) -> Vec<u8> {
        let mut out = Vec::with_capacity(self.color.len() + self.normal.len() + self.surface.len() + 32);
        out.extend(MAGIC);
        out.extend(key.to_le_bytes());
        out.extend((self.n as u64).to_le_bytes());
        out.extend(&self.color);
        out.extend(&self.normal);
        out.extend(&self.surface);
        out.extend(fnv(&out, FNV_START).to_le_bytes());
        out
    }

    pub fn decode(bytes: &[u8], key: u64) -> Option<FarMaps> {
        let (body, sum) = bytes.split_at_checked(bytes.len().checked_sub(8)?)?;
        if body.len() < 20 || &body[..4] != MAGIC || fnv(body, FNV_START).to_le_bytes() != sum || body[4..12] != key.to_le_bytes() {
            return None;
        }
        let n = u64::from_le_bytes(body[12..20].try_into().ok()?) as usize;
        let len = 6 * n * n * 4;
        if body.len() != 20 + 6 * len {
            return None;
        }
        Some(FarMaps { n, color: body[20..20 + len].to_vec(), normal: body[20 + len..20 + 2 * len].to_vec(), surface: body[20 + 2 * len..].to_vec() })
    }
}

/// One map with all its mip levels, in the GPU's order: each face's levels together.
pub fn with_mips(level0: &[u8], n: usize) -> (Vec<u8>, u32) {
    let levels = n.ilog2() + 1;
    let mut out = Vec::with_capacity(level0.len() * 4 / 3 + 64);
    for face in level0.chunks_exact(n * n * 4) {
        let mut level = face.to_vec();
        let mut size = n;
        out.extend(&level);
        while size > 1 {
            let half = size / 2;
            let next: Vec<u8> = (0..half * half * 4)
                .map(|k| {
                    let (x, y, c) = (k / 4 % half, k / 4 / half, k % 4);
                    let at = |dx: usize, dy: usize| level[((2 * y + dy) * size + 2 * x + dx) * 4 + c] as u32;
                    ((at(0, 0) + at(1, 0) + at(0, 1) + at(1, 1) + 2) / 4) as u8
                })
                .collect();
            out.extend(&next);
            level = next;
            size = half;
        }
    }
    (out, levels)
}

/// `with_mips` for bytes that must not be averaged (packed ids): each level takes every
/// second texel.
pub fn with_mips_picked(level0: &[u8], n: usize) -> Vec<u8> {
    let mut out = Vec::with_capacity(level0.len() * 4 / 3 + 64);
    for face in level0.chunks_exact(n * n * 4) {
        let mut size = n;
        out.extend(face);
        while size > 1 {
            size /= 2;
            let step = n / size;
            for y in 0..size {
                for x in 0..size {
                    let k = (y * step * n + x * step) * 4;
                    out.extend(&face[k..k + 4]);
                }
            }
        }
    }
    out
}
