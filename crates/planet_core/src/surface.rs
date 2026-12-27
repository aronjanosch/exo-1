//! Surface data (spike 15 Q): what the ground is made of at a point, for the renderer.
//! `Planet::surface` is the one place that decides it; chunks, the far maps and `surface_at`
//! call it. Today's colours do not read it. Channel table: `docs/surface-data.md`.
//!
//! Packed as four words of four bytes each (`Surface::pack`), the same per chunk vertex
//! (`ChunkOut::surface`) and per far map texel (`FarMaps::surface`, one plane per word):
//!
//! | word | byte | channel | range |
//! |---|---|---|---|
//! | 0 | 0..3 | rock weights: sediment, granite, basalt, slate | 0..1, sum 1 |
//! | 1 | 0..3 | cover: bare rock, scree/gravel, sand, soil/grass (snow = 1 - their sum) | 0..1 |
//! | 2 | 0 | moisture | 0..1 |
//! | 2 | 1 | temperature | 0..1 |
//! | 2 | 2 | wetness from water next to it | 0..1 |
//! | 2 | 3 | convexity: 0 valley, 0.5 flat, 1 ridge | 0..1 |
//! | 3 | 0 | biome ids: low nibble first, high nibble second | 0..15 |
//! | 3 | 1 | share of the second biome | 0..1 |
//! | 3 | 2 | height above water, code = sqrt(m / 512) * 255 | 0..512 m |
//! | 3 | 3 | bed offset, code = 128 + m / 2 | -256..254 m |

use crate::badlands::Place;
use crate::math::*;
use crate::planet::{BiomePair, Fields, Planet};
use crate::regions::Kind;
use crate::rivers::vnoise;

/// Rock type ids; their names are `rock_types` in the planet's recipe.
pub mod rock {
    pub const SEDIMENT: usize = 0;
    pub const GRANITE: usize = 1;
    pub const BASALT: usize = 2;
    pub const SLATE: usize = 3;
    pub const COUNT: usize = 4;
}

impl Kind {
    /// The rock a region is made of.
    pub fn rock_type(self) -> usize {
        match self {
            Kind::Needles => rock::GRANITE,
            Kind::Basalt => rock::BASALT,
            Kind::Mountains => rock::SLATE,
        }
    }
}

pub const ABOVE_WATER_MAX_M: f32 = 512.0;
/// Metres per step of the bed offset's byte.
pub const BED_STEP_M: f32 = 2.0;
/// The climate temperature mapped to 0 and 1.
pub const TEMPERATURE_RANGE: [f64; 2] = [-1.0, 2.0];
/// Sample distance of `surface_at` for slope and convexity (m): near the finest chunks' 1.4 m.
pub const SURFACE_STEP_M: f64 = 1.5;

/// Slopes over which cover turns to scree and to bare rock (degrees).
pub const SCREE_SLOPE_DEG: [f64; 2] = [24.0, 32.0];
pub const ROCK_SLOPE_DEG: [f64; 2] = [36.0, 46.0];

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Surface {
    /// Weight per rock type, sum 1. The first and second type are the two largest.
    pub rock: [f32; rock::COUNT],
    /// The two nearest biomes, lower id first, and the share of the second (0..1).
    pub biome: [u8; 2],
    pub biome_blend: f32,
    pub moisture: f32,
    pub temperature: f32,
    pub wetness: f32,
    /// Bare rock, scree or gravel, sand, soil or grass, snow; sum 1.
    pub cover: [f32; 5],
    /// Above the lake or river here (only inside it and on its shore), else above the sea.
    pub above_water_m: f32,
    /// Slope at the scale it was sampled. Not packed: the renderer has its normals.
    pub slope_deg: f32,
    /// -1 valley, 0 flat, 1 ridge, at the scale it was sampled.
    pub convexity: f32,
    /// The rock beds are drawn by `height + bed_offset_m`, so tilt and folds follow.
    pub bed_offset_m: f32,
}

/// What is known about a point when its surface is asked for.
pub struct SurfaceAt<'a> {
    pub dir: V3,
    /// Ground height above the base radius (m).
    pub h: f64,
    pub fields: &'a Fields,
    pub pair: BiomePair,
    /// The plates' (chain, rift).
    pub plates: (f64, f64),
    pub place: Place,
    /// The lake or river surface here, if any.
    pub water: Option<f64>,
    pub slope_deg: f64,
    pub convexity: f64,
    /// How far the slope faces the sun, -1..1 (`treeline::sunny`).
    pub sunny: f64,
    /// The slope the tree line goes by (`treeline::Broadly`).
    pub soil_slope_deg: f64,
    /// Where it lies among Cinder's forms, if the caller has asked already (else asked here).
    pub zones: Option<crate::cinder::Zones>,
}

/// Moves the weights `share` of the way to all of `kind`.
pub(crate) fn towards(w: &mut [f32; rock::COUNT], kind: usize, share: f64) {
    for (k, v) in w.iter_mut().enumerate() {
        *v += (if k == kind { 1.0 } else { 0.0 } - *v) * share as f32;
    }
}

fn smooth(a: f64, b: f64, x: f64) -> f64 {
    let t = ((x - a) / (b - a)).clamp(0.0, 1.0);
    t * t * (3.0 - 2.0 * t)
}

/// How far a ground lies over or under its neighbours' mean, at their spacing: -1..1.
pub fn convexity(h: f64, neighbours: [f64; 4], spacing_m: f64) -> f64 {
    ((h - neighbours.iter().sum::<f64>() / 4.0) / (0.25 * spacing_m.max(1e-3))).clamp(-1.0, 1.0)
}

/// Weights as bytes that add up to 255 exactly (largest remainders).
fn bytes_of_one<const N: usize>(w: [f32; N]) -> [u8; N] {
    let sum: f32 = w.iter().sum::<f32>().max(1e-6);
    let exact = w.map(|v| v.max(0.0) / sum * 255.0);
    let mut out = exact.map(|v| v as u8);
    let mut left = 255 - out.iter().map(|&v| v as u32).sum::<u32>();
    let mut rest: [f32; N] = std::array::from_fn(|k| exact[k] - out[k] as f32);
    while left > 0 {
        // (The last of equals.)
        let mut k = 0;
        for n in 1..N {
            if rest[n] >= rest[k] {
                k = n;
            }
        }
        out[k] += 1;
        rest[k] -= 1.0;
        left -= 1;
    }
    out
}

fn unit(v: f32) -> u8 {
    (v.clamp(0.0, 1.0) * 255.0).round() as u8
}

impl Surface {
    pub fn pack(&self) -> [u32; 4] {
        let rock = bytes_of_one(self.rock);
        let cover = bytes_of_one(self.cover);
        let climate = [unit(self.moisture), unit(self.temperature), unit(self.wetness), unit(self.convexity * 0.5 + 0.5)];
        let rest = [
            self.biome[0] | (self.biome[1] << 4),
            unit(self.biome_blend),
            unit((self.above_water_m.max(0.0) / ABOVE_WATER_MAX_M).sqrt()),
            (self.bed_offset_m / BED_STEP_M + 128.0).round().clamp(0.0, 255.0) as u8,
        ];
        [rock, [cover[0], cover[1], cover[2], cover[3]], climate, rest].map(u32::from_le_bytes)
    }

    /// `slope_deg` is not packed and comes back 0.
    pub fn unpack(words: [u32; 4]) -> Surface {
        let [r, c, k, m] = words.map(u32::to_le_bytes);
        let f = |v: u8| v as f32 / 255.0;
        let snow = 255u32.saturating_sub(c.iter().map(|&v| v as u32).sum()) as f32 / 255.0;
        Surface {
            rock: r.map(f),
            biome: [m[0] & 15, m[0] >> 4],
            biome_blend: f(m[1]),
            moisture: f(k[0]),
            temperature: f(k[1]),
            wetness: f(k[2]),
            cover: [f(c[0]), f(c[1]), f(c[2]), f(c[3]), snow],
            above_water_m: f(m[2]) * f(m[2]) * ABOVE_WATER_MAX_M,
            slope_deg: 0.0,
            convexity: f(k[3]) * 2.0 - 1.0,
            bed_offset_m: (m[3] as f32 - 128.0) * BED_STEP_M,
        }
    }
}

impl Planet {
    /// The rock under a point, planet-wide: slate and gneiss on the plates' chains with granite
    /// where old intrusions show through them, basalt in the rifts and on scattered volcanic
    /// fields, sediment in dry and low country, granite in the rest.
    pub(crate) fn rock_of(&self, dir: V3, fields: &Fields, plates: (f64, f64)) -> [f32; rock::COUNT] {
        let (chain, rift) = plates;
        let p = dir * (self.radius / 5200.0);
        let seed = (self.recipe.seed % 1000) as f64;
        // Age: old cores, a few kilometres wide. Volcanism: rarer and smaller.
        let uplift = smooth(0.05, 0.3, chain);
        // (Each noise only where it can still change something.)
        let slate = if uplift > 0.0 { uplift * (1.0 - 0.85 * smooth(0.25, 0.5, vnoise(p + v3(seed, 3.1, 7.7)))) } else { 0.0 };
        let rifted = smooth(0.05, 0.35, rift);
        let basalt = if rifted < 1.0 && uplift < 1.0 { rifted.max(smooth(0.45, 0.62, vnoise(p * 1.8 + v3(5.3, seed, 1.9)))) * (1.0 - uplift) } else { rifted * (1.0 - uplift) };
        let rest = 1.0 - slate - basalt;
        // Sediment lies where nothing lifted it away.
        let sediment = rest * smooth(0.1, -0.25, fields.moist).max(smooth(0.05, -0.3, fields.land)) * (1.0 - uplift);
        let mut w = [0.0; rock::COUNT];
        w[rock::SEDIMENT] = sediment as f32;
        w[rock::GRANITE] = (rest - sediment) as f32;
        w[rock::BASALT] = basalt as f32;
        w[rock::SLATE] = slate as f32;
        w
    }

    /// `rock_of` with the region's own rock and the badlands' sediment.
    fn rock_weights(&self, at: &SurfaceAt) -> [f32; rock::COUNT] {
        let mut w = self.rock_of(at.dir, at.fields, at.plates);
        if let Some(p) = at.place.region {
            towards(&mut w, p.kind.rock_type(), p.weight);
        }
        towards(&mut w, rock::SEDIMENT, at.place.weight);
        // Under sand no rock paints its face: a dune's lee is steep enough to take it in spots.
        towards(&mut w, rock::SEDIMENT, at.fields.sand);
        // Nor under forest and meadow (`treeline.rs`): soil covers the rock.
        if let Some(t) = self.timber(at.dir, at.h, at.fields.moist, at.sunny, || (at.soil_slope_deg, 0.0), at.place.weight.max(at.fields.sand), at.place.region) {
            towards(&mut w, rock::SEDIMENT, f64::from(t.green));
        }
        // The islands' rock, half beds and half cut faces, in the walls of their basin.
        let wall = self.basin_wall(at.dir);
        towards(&mut w, rock::SEDIMENT, wall);
        towards(&mut w, rock::SLATE, 0.5 * wall);
        w
    }

    /// How far the beds are lifted or folded at `dir`, taken off the height: flat in granite
    /// and basalt, gentle in sediment, folded in slate, and the badlands' own tilt and faults.
    fn bed_offset(&self, dir: V3, rocks: &[f32; rock::COUNT], badlands: f64) -> f32 {
        let p = dir * self.radius;
        let wave = |k: V3, phase: f64| (p.dot(k) + phase).sin();
        let seed = (self.recipe.seed % 1000) as f64;
        // Two crossed waves some kilometres long.
        let fold = wave(v3(0.0021, 0.0007, -0.0012), seed) * 0.6 + wave(v3(-0.0009, 0.0018, 0.0031), seed * 1.7) * 0.4;
        let own = fold * (12.0 * rocks[rock::SEDIMENT] as f64 + 180.0 * rocks[rock::SLATE] as f64);
        let region = if badlands > 0.0 { -self.badlands.lift_at(dir) } else { 0.0 };
        (own + (region - own) * badlands) as f32
    }

    /// Bare rock, scree, sand, soil, snow.
    fn cover(&self, at: &SurfaceAt) -> [f32; 5] {
        let m = &self.recipe.material;
        let slope = at.slope_deg;
        let above_sea = at.h - self.sea;
        // Physical slopes, not the look's `rock_slope_deg` (which paints rock colour early).
        // (A dune's lee is as steep as sand lies, and is neither rock nor scree.)
        let rock = smooth(ROCK_SLOPE_DEG[0], ROCK_SLOPE_DEG[1], slope) * (1.0 - at.fields.sand);
        let gravel = self.dry_bed(at.dir).0 as f64;
        // Fallen rock lies at a cliff's foot whatever the slope there.
        let foot = at.fields.coast.map_or(0.0, |c| c.1);
        let scree = smooth(SCREE_SLOPE_DEG[0], SCREE_SLOPE_DEG[1], slope).max(gravel).max(0.8 * foot) * (1.0 - rock) * (1.0 - at.fields.sand);
        let rest = (1.0 - rock - scree).max(0.0);
        let shore = match at.fields.coast {
            Some((beach, _)) => beach * (1.0 - smooth(crate::coast::BEACH_HEIGHT_M - 2.0, crate::coast::BEACH_HEIGHT_M, above_sea)),
            None => 1.0 - smooth(1.0, 3.0, at.h - self.water_sea()),
        };
        let sand = rest * shore.max(smooth(-0.1, -0.45, at.fields.moist));
        // Snow: the biomes' cap over the snow height, and a mountain region's own line; none
        // on faces too steep to hold it, none in the badlands.
        let (a, b) = self.palettes_at(at.pair, at.plates.0, above_sea.max(0.0));
        let share = (a.cap + (b.cap - a.cap) * at.pair.hi_share) as f64;
        let k = self.look_scale();
        let mut snow = share * smooth(m.cap_height_m as f64 * k, (m.cap_height_m + m.cap_fade_m) as f64 * k, above_sea);
        if let Some(p) = at.place.region {
            if p.kind == Kind::Basalt {
                snow *= 1.0 - p.weight;
            }
            let own = self.regions.snow(p, at.h) as f64;
            snow = if p.kind == Kind::Mountains { snow + (own - snow) * p.weight } else { snow.max(own) };
        }
        let snow = snow * (1.0 - at.place.weight) * (1.0 - smooth(48.0, 62.0, slope));
        let bare = 1.0 - snow;
        [rock * bare, scree * bare, sand * bare, (rest - sand) * bare, snow].map(|v| v as f32)
    }

    /// The surface at a point. The only source of this data.
    pub fn surface(&self, at: &SurfaceAt) -> Surface {
        // Cinder: sediment, and dark basalt where its forms have walls.
        let zones = self.cinder.as_ref().map(|c| at.zones.unwrap_or_else(|| c.zones(at.dir)));
        let rock = match zones {
            Some(z) => {
                let mut rock = [0.0; rock::COUNT];
                rock[rock::SEDIMENT] = 1.0;
                towards(&mut rock, rock::BASALT, z.wall);
                rock
            }
            None => self.rock_weights(at),
        };
        let above_sea = at.h - self.sea;
        let water = at.water.unwrap_or(f64::MIN).max(self.water_sea());
        let above = at.h - water;
        let [cold, hot] = TEMPERATURE_RANGE;
        Surface {
            rock,
            biome: [at.pair.lo, at.pair.hi],
            biome_blend: at.pair.hi_share,
            moisture: ((at.fields.moist + 1.0) * 0.5).clamp(0.0, 1.0) as f32,
            temperature: ((self.temperature_at(at.fields, above_sea) - cold) / (hot - cold)).clamp(0.0, 1.0) as f32,
            wetness: (1.0 - smooth(0.0, 5.0, above)) as f32,
            cover: self.cover(at),
            above_water_m: above.clamp(0.0, ABOVE_WATER_MAX_M as f64) as f32,
            slope_deg: at.slope_deg as f32,
            convexity: at.convexity as f32,
            bed_offset_m: zones.map_or_else(|| self.bed_offset(at.dir, &rock, at.place.weight), |z| z.bed_offset_m as f32),
        }
    }

    /// `surface` for a direction alone: for tools, tests and placement rules.
    pub fn surface_at(&self, dir: V3) -> Surface {
        let d = dir.normalized();
        let face = face_of(d);
        let (a, b) = sphere_to_face_ab(face, d);
        let (h, fields, forced, place, _, own) = self.height_spaced(face, a, b, d, [0.0; 2], None, &mut None);
        let h = h - own;
        let (e, n) = crate::look::tangent_frame(d);
        let around = [(e, 1.0), (e, -1.0), (n, 1.0), (n, -1.0)].map(|(t, s)| self.height_at(crate::look::walk(d, t * s, SURFACE_STEP_M, self.radius)));
        let slope = ((around[0] - around[1]).hypot(around[2] - around[3]) / (2.0 * SURFACE_STEP_M)).atan().to_degrees();
        // The slope's face, for the side it turns to the sun.
        let nrm = (d - e * ((around[0] - around[1]) / (2.0 * SURFACE_STEP_M)) - n * ((around[2] - around[3]) / (2.0 * SURFACE_STEP_M))).normalized();
        self.surface(&SurfaceAt {
            sunny: crate::treeline::sunny(d, nrm),
            soil_slope_deg: if self.recipe.pieces.borders { crate::treeline::Broadly::new(self, face).at(self, a, b).0 } else { slope },
            dir: d,
            h,
            fields: &fields,
            pair: self.biome_pair(h - self.sea, &fields, forced),
            plates: self.plates_ab(face, a, b),
            place,
            water: self.water_level_ab(face, a, b),
            slope_deg: slope,
            convexity: convexity(h, around, SURFACE_STEP_M),
            zones: None,
        })
    }
}
