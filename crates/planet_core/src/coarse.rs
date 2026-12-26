use crate::coast::ShoreGrid;
use crate::dunes::{DuneGrid, DuneSea};
use crate::foot::FootGrid;
use crate::drainage::Mouth;
use crate::layout::{Code, Layout, Spot};
use crate::math::*;
use crate::planet::{Lake, River};
use crate::plates::PlateGrid;
use crate::rain::RainGrid;
use crate::site::Piece;
use std::path::{Path, PathBuf};

/// Bump when the bake's output changes for the same recipe, seed and radius: an old cache is then
/// ignored and baked again.
pub const CODE_VERSION: u32 = 9;

pub const UNIT_M: f32 = 0.1;
/// Stored water level 0 = none; otherwise (level + WATER_OFFSET_M) / UNIT_M.
const WATER_OFFSET_M: f32 = 1000.0;
pub const NO_WATER_RAW: u16 = 0;

/// The generated sites of a planet (kind, direction, yaw, ground height): what the placement
/// found, the slowest part of a bake at a large radius. The rest of a site follows from its kind.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct SiteCache {
    pub sites: Vec<(u32, V3, f64, f64)>,
    /// What the placement reported as missed (quotas, places in water).
    pub misses: Vec<String>,
}

/// What the bake read off the finished ground, point by point: the heights' range and spread
/// and the biomes' shares of the area.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct GroundCache {
    /// The ceiling the ground was bent under.
    pub ceiling_m: f64,
    pub land_fraction: f64,
    /// Mean, lowest and highest height above the sea (m).
    pub mean_m: f64,
    pub min_m: f64,
    pub max_m: f64,
    /// (biome id, share of the area), by id.
    pub biomes: Vec<(u8, f64)>,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Coarse {
    /// Cells per face edge; the grid has (n + 1)² vertices per face.
    pub n: usize,
    pub sea: f64,
    /// Change of the ground per vertex (`(face * w + j) * w + i`), tenths of a metre.
    pub carve: Vec<i16>,
    /// Water surface per vertex, `NO_WATER_RAW` where none is defined.
    pub water: Vec<u16>,
    pub rivers: Vec<River>,
    pub lakes: Vec<Lake>,
    /// The sites, once placed (the cache key includes the hand-placed places).
    pub sites: Option<SiteCache>,
    /// The plates' chain and rift masks; empty without the piece.
    pub plates: PlateGrid,
    /// The rain shadow's moisture; empty without the piece.
    pub rain: RainGrid,
    /// Where the regions lie; empty without the piece.
    pub layout: Layout,
    /// The coarse ground's uphill slope per vertex, `SLOPE_UNIT` rise per metre per step, on
    /// the planet's axes, and fourth how much the vertex lies at the foot of a cliff (0..100);
    /// empty without the `regions` piece.
    pub slope: Vec<[i8; 4]>,
    /// The shore field; empty without the `coasts` piece.
    pub shore: ShoreGrid,
    /// The dune seas, with the `dunes` piece.
    pub dunes: DuneGrid,
    /// The distance to the mountains, with the `borders` piece.
    pub foot: FootGrid,
    /// The finished ground's statistics, once taken.
    pub ground: Option<GroundCache>,
    /// The rock formations, once laid out.
    pub formations: Option<Vec<Piece>>,
}

pub const SLOPE_UNIT: f64 = 1.0 / 60.0;

pub fn quantize_carve(m: f32) -> i16 {
    (m / UNIT_M).round().clamp(i16::MIN as f32, i16::MAX as f32) as i16
}

pub fn quantize_water(level_m: f32) -> u16 {
    if level_m <= crate::drainage::DRY_BELOW as f32 {
        return NO_WATER_RAW;
    }
    ((level_m + WATER_OFFSET_M) / UNIT_M).round().clamp(1.0, u16::MAX as f32) as u16
}

/// The stored water level as the f32 the drainage used (`NO_WATER` where none).
#[inline(always)]
pub fn dequantize_water(raw: u16) -> f32 {
    if raw == NO_WATER_RAW { crate::drainage::NO_WATER } else { raw as f32 * UNIT_M - WATER_OFFSET_M }
}

/// FNV-1a, 64 bit.
pub fn fnv(bytes: &[u8], mut h: u64) -> u64 {
    for &b in bytes {
        h ^= b as u64;
        h = h.wrapping_mul(0x0000_0100_0000_01b3);
    }
    h
}
pub const FNV_START: u64 = 0xcbf2_9ce4_8422_2325;

pub fn cache_key(recipe_hash: u64, seed: i32, radius: f64, n: usize, places_hash: u64) -> u64 {
    let mut h = recipe_hash;
    for part in [&seed.to_le_bytes()[..], &radius.to_bits().to_le_bytes(), &(n as u64).to_le_bytes(), &CODE_VERSION.to_le_bytes(), &places_hash.to_le_bytes()] {
        h = fnv(part, h);
    }
    h
}

pub fn cache_path(dir: &Path, key: u64) -> PathBuf {
    dir.join(format!("coarse-{key:016x}.bin"))
}

const MAGIC: &[u8; 4] = b"EXOC";
const TAIL: &[u8; 8] = b"EXOGROUN";
const SHORE: &[u8; 8] = b"EXOSHORE";
const DUNES: &[u8; 8] = b"EXODUNES";
const FEET: &[u8; 8] = b"EXOFEET_";

struct W(Vec<u8>);
impl W {
    fn u32(&mut self, v: u32) {
        self.0.extend(v.to_le_bytes());
    }
    fn u64(&mut self, v: u64) {
        self.0.extend(v.to_le_bytes());
    }
    fn f64(&mut self, v: f64) {
        self.0.extend(v.to_le_bytes());
    }
    fn v3(&mut self, v: V3) {
        self.f64(v.x);
        self.f64(v.y);
        self.f64(v.z);
    }
}

struct R<'a>(&'a [u8], usize);
impl R<'_> {
    fn take(&mut self, n: usize) -> Result<&[u8], String> {
        let s = self.0.get(self.1..self.1 + n).ok_or("cache: truncated")?;
        self.1 += n;
        Ok(s)
    }
    fn u32(&mut self) -> Result<u32, String> {
        Ok(u32::from_le_bytes(self.take(4)?.try_into().unwrap()))
    }
    fn u64(&mut self) -> Result<u64, String> {
        Ok(u64::from_le_bytes(self.take(8)?.try_into().unwrap()))
    }
    fn f64(&mut self) -> Result<f64, String> {
        Ok(f64::from_le_bytes(self.take(8)?.try_into().unwrap()))
    }
    fn v3(&mut self) -> Result<V3, String> {
        Ok(v3(self.f64()?, self.f64()?, self.f64()?))
    }
}

fn put_mouth(w: &mut W, m: Mouth) {
    match m {
        Mouth::River(i) => {
            w.u32(0);
            w.u32(i);
        }
        Mouth::Lake(i) => {
            w.u32(1);
            w.u32(i);
        }
        Mouth::Sea => {
            w.u32(2);
            w.u32(0);
        }
        Mouth::Sink(i) => {
            w.u32(3);
            w.u32(i);
        }
    }
}

fn get_mouth(r: &mut R) -> Result<Mouth, String> {
    let (k, i) = (r.u32()?, r.u32()?);
    match k {
        0 => Ok(Mouth::River(i)),
        1 => Ok(Mouth::Lake(i)),
        2 => Ok(Mouth::Sea),
        3 => Ok(Mouth::Sink(i)),
        _ => Err("cache: bad river mouth".into()),
    }
}

impl Coarse {
    pub fn bytes(&self) -> usize {
        self.carve.len() * 2 + self.water.len() * 2 + self.rivers.len() * std::mem::size_of::<River>() + self.lakes.len() * std::mem::size_of::<Lake>() + self.plates.bytes() + self.rain.bytes() + self.shore.bytes() + self.dunes.bytes() + self.foot.bytes()
    }

    /// The layer as bytes: header, payload, and a checksum of both.
    pub fn encode(&self, key: u64) -> Vec<u8> {
        let mut w = W(Vec::with_capacity(self.bytes() + 64));
        w.0.extend(MAGIC);
        w.u32(CODE_VERSION);
        w.u64(key);
        w.u64(self.n as u64);
        w.f64(self.sea);
        w.u64(self.carve.len() as u64);
        for &c in &self.carve {
            w.0.extend(c.to_le_bytes());
        }
        w.u64(self.water.len() as u64);
        for &c in &self.water {
            w.0.extend(c.to_le_bytes());
        }
        w.u64(self.rivers.len() as u64);
        for r in &self.rivers {
            w.v3(r.dir);
            w.v3(r.to);
            w.f64(r.catchment_km2);
            w.f64(r.bed_m);
            w.f64(r.level_m);
            w.f64(r.depth_m);
            w.f64(r.half_width_m);
            put_mouth(&mut w, r.next);
        }
        w.u64(self.lakes.len() as u64);
        for l in &self.lakes {
            w.f64(l.level_m);
            w.f64(l.area_m2);
            w.f64(l.depth_m);
            w.v3(l.deepest);
            match l.outlet {
                Some(o) => {
                    w.u32(1);
                    w.v3(o);
                }
                None => {
                    w.u32(0);
                    w.v3(V3::default());
                }
            }
        }
        match &self.sites {
            None => w.u32(0),
            Some(c) => {
                w.u32(1);
                w.u64(c.sites.len() as u64);
                for &(k, d, yaw, g) in &c.sites {
                    w.u32(k);
                    w.v3(d);
                    w.f64(yaw);
                    w.f64(g);
                }
                w.u64(c.misses.len() as u64);
                for m in &c.misses {
                    w.u64(m.len() as u64);
                    w.0.extend(m.as_bytes());
                }
            }
        }
        // Last and only when there: without the piece the bytes are what they were.
        if !self.plates.is_empty() {
            w.u64(self.plates.n as u64);
            for &c in self.plates.chain.iter().chain(&self.plates.rift) {
                w.0.extend(c.to_le_bytes());
            }
        }
        // After the plates, which the piece needs.
        if !self.rain.is_empty() {
            w.u64(self.rain.n as u64);
            for &m in &self.rain.moisture {
                w.0.extend(m.to_le_bytes());
            }
        }
        // After the rain, which the piece needs.
        if !self.layout.id.is_empty() {
            w.u64(self.layout.spots.len() as u64);
            for s in &self.layout.spots {
                w.u32(s.code as u32);
                w.v3(s.centre);
                w.f64(s.area_m2);
                w.f64(s.mean_m);
                w.f64(s.low_m);
                w.v3(s.towards);
                w.u64(s.path.len() as u64);
                for &(d, h) in &s.path {
                    w.v3(d);
                    w.f64(h);
                }
            }
            w.u64(self.layout.id.len() as u64);
            w.0.extend_from_slice(&self.layout.id);
            for &d in &self.layout.sd {
                w.0.extend(d.to_le_bytes());
            }
        }
        // Last, with the layout.
        if !self.slope.is_empty() {
            w.u64(self.slope.len() as u64);
            w.0.extend(self.slope.iter().flatten().map(|&c| c as u8));
        }
        // After its own mark, like the tail: only with the `coasts` piece.
        if !self.shore.is_empty() {
            w.0.extend(SHORE);
            w.u64(self.shore.n as u64);
            w.0.extend(self.shore.dist.iter().flat_map(|d| d.to_le_bytes()));
            w.0.extend(self.shore.kind.iter().flatten());
            w.u64(self.shore.fjords.len() as u64);
            for f in &self.shore.fjords {
                w.u64(f.path.len() as u64);
                for v in [f.centre.x, f.centre.y, f.centre.z, f.cos] {
                    w.f64(v);
                }
                for s in &f.path {
                    for v in [s.dir.x, s.dir.y, s.dir.z, s.half_m, s.deep_m] {
                        w.f64(v);
                    }
                }
            }
        }
        // Likewise only with the `dunes` piece.
        if !self.dunes.is_empty() {
            w.0.extend(DUNES);
            w.u64(self.dunes.n as u64);
            w.0.extend(self.dunes.depth.iter().flat_map(|d| d.to_le_bytes()));
            w.0.extend(&self.dunes.sea);
            w.u64(self.dunes.seas.len() as u64);
            for s in &self.dunes.seas {
                for v in [s.centre.x, s.centre.y, s.centre.z, s.wind.x, s.wind.y, s.wind.z, s.area_km2] {
                    w.f64(v);
                }
            }
        }
        // Likewise only with the `borders` piece.
        if !self.foot.is_empty() {
            w.0.extend(FEET);
            w.u64(self.foot.n as u64);
            w.0.extend(self.foot.dist.iter().flat_map(|d| d.to_le_bytes()));
        }
        // At the end, after their marks: a layer without them stops above.
        if let (Some(g), Some(f)) = (&self.ground, &self.formations) {
            w.0.extend(TAIL);
            for v in [g.ceiling_m, g.land_fraction, g.mean_m, g.min_m, g.max_m] {
                w.f64(v);
            }
            w.u64(g.biomes.len() as u64);
            for &(id, share) in &g.biomes {
                w.u32(id as u32);
                w.f64(share);
            }
            w.u64(f.len() as u64);
            for p in f {
                w.u64(p.prop.len() as u64);
                w.0.extend(p.prop.as_bytes());
                w.v3(p.pos);
                p.basis.iter().for_each(|&b| w.v3(b));
                w.f64(p.scale);
                p.tint.iter().for_each(|&c| w.u32(c.to_bits()));
                w.f64(p.ground_m);
                w.f64(p.sink_m);
            }
        }
        let sum = fnv(&w.0, FNV_START);
        w.u64(sum);
        w.0
    }

    pub fn hash(&self) -> u64 {
        fnv(&self.encode(0), FNV_START)
    }

    pub fn decode(bytes: &[u8], key: u64) -> Result<Coarse, String> {
        if bytes.len() < 8 {
            return Err("cache: too short".into());
        }
        let (body, sum) = bytes.split_at(bytes.len() - 8);
        if fnv(body, FNV_START) != u64::from_le_bytes(sum.try_into().unwrap()) {
            return Err("cache: checksum".into());
        }
        let mut r = R(body, 0);
        if r.take(4)? != MAGIC {
            return Err("cache: not a coarse layer".into());
        }
        if r.u32()? != CODE_VERSION {
            return Err("cache: other code version".into());
        }
        if r.u64()? != key {
            return Err("cache: other recipe, seed or radius".into());
        }
        let n = r.u64()? as usize;
        let sea = r.f64()?;
        let len = r.u64()? as usize;
        let carve = r.take(len * 2)?.chunks_exact(2).map(|c| i16::from_le_bytes([c[0], c[1]])).collect();
        let len = r.u64()? as usize;
        let water = r.take(len * 2)?.chunks_exact(2).map(|c| u16::from_le_bytes([c[0], c[1]])).collect();
        let len = r.u64()? as usize;
        let mut rivers = Vec::with_capacity(len);
        for _ in 0..len {
            rivers.push(River {
                dir: r.v3()?,
                to: r.v3()?,
                catchment_km2: r.f64()?,
                bed_m: r.f64()?,
                level_m: r.f64()?,
                depth_m: r.f64()?,
                half_width_m: r.f64()?,
                next: get_mouth(&mut r)?,
                wet: 1.0,
            });
        }
        let len = r.u64()? as usize;
        let mut lakes = Vec::with_capacity(len);
        for _ in 0..len {
            let (level_m, area_m2, depth_m, deepest) = (r.f64()?, r.f64()?, r.f64()?, r.v3()?);
            let (has, o) = (r.u32()?, r.v3()?);
            lakes.push(Lake { level_m, area_m2, depth_m, deepest, outlet: (has == 1).then_some(o) });
        }
        let sites = if r.u32()? == 1 {
            let len = r.u64()? as usize;
            let mut sites = Vec::with_capacity(len);
            for _ in 0..len {
                sites.push((r.u32()?, r.v3()?, r.f64()?, r.f64()?));
            }
            let len = r.u64()? as usize;
            let mut misses = Vec::with_capacity(len);
            for _ in 0..len {
                let l = r.u64()? as usize;
                misses.push(String::from_utf8(r.take(l)?.to_vec()).map_err(|_| "cache: text")?);
            }
            Some(SiteCache { sites, misses })
        } else {
            None
        };
        // The tail is found from the end of what precedes it, so the optional grids end at it.
        let tail = |r: &R| body[r.1..].starts_with(TAIL) || body[r.1..].starts_with(SHORE);
        let mut plates = PlateGrid::default();
        if r.1 < body.len() && !tail(&r) {
            plates.n = r.u64()? as usize;
            let len = 6 * (plates.n + 1) * (plates.n + 1);
            let mut grid = || -> Result<Vec<u16>, String> { Ok(r.take(len * 2)?.chunks_exact(2).map(|c| u16::from_le_bytes([c[0], c[1]])).collect()) };
            plates.chain = grid()?;
            plates.rift = grid()?;
        }
        let mut rain = RainGrid::default();
        if r.1 < body.len() && !tail(&r) {
            rain.n = r.u64()? as usize;
            let len = 6 * (rain.n + 1) * (rain.n + 1);
            rain.moisture = r.take(len * 2)?.chunks_exact(2).map(|c| i16::from_le_bytes([c[0], c[1]])).collect();
        }
        let mut layout = Layout::default();
        if r.1 < body.len() && !tail(&r) {
            for _ in 0..r.u64()? {
                let code = Code::from_u32(r.u32()?).ok_or("cache: bad region")?;
                let (centre, area_m2, mean_m, low_m, towards) = (r.v3()?, r.f64()?, r.f64()?, r.f64()?, r.v3()?);
                let mut path = Vec::new();
                for _ in 0..r.u64()? {
                    path.push((r.v3()?, r.f64()?));
                }
                layout.spots.push(Spot { code, centre, area_m2, mean_m, low_m, towards, path });
            }
            let len = r.u64()? as usize;
            layout.id = r.take(len)?.to_vec();
            layout.sd = r.take(len * 2)?.chunks_exact(2).map(|c| i16::from_le_bytes([c[0], c[1]])).collect();
        }
        let mut slope = Vec::new();
        if r.1 < body.len() && !tail(&r) {
            let len = r.u64()? as usize;
            slope = r.take(len * 4)?.chunks_exact(4).map(|c| [c[0] as i8, c[1] as i8, c[2] as i8, c[3] as i8]).collect();
        }
        let mut shore = ShoreGrid::default();
        if body[r.1..].starts_with(SHORE) {
            r.take(SHORE.len())?;
            shore.n = r.u64()? as usize;
            let len = 6 * (shore.n + 1) * (shore.n + 1);
            shore.dist = r.take(len * 2)?.chunks_exact(2).map(|c| i16::from_le_bytes([c[0], c[1]])).collect();
            shore.kind = r.take(len * 6)?.chunks_exact(6).map(|c| [c[0], c[1], c[2], c[3], c[4], c[5]]).collect();
            for _ in 0..r.u64()? {
                let len = r.u64()?;
                let centre = v3(r.f64()?, r.f64()?, r.f64()?);
                let cos = r.f64()?;
                let mut path = Vec::new();
                for _ in 0..len {
                    path.push(crate::coast::Station { dir: v3(r.f64()?, r.f64()?, r.f64()?), half_m: r.f64()?, deep_m: r.f64()? });
                }
                shore.fjords.push(crate::coast::Fjord { path, centre, cos });
            }
        }
        let mut dunes = DuneGrid::default();
        if body[r.1..].starts_with(DUNES) {
            r.take(DUNES.len())?;
            dunes.n = r.u64()? as usize;
            let len = 6 * (dunes.n + 1) * (dunes.n + 1);
            dunes.depth = r.take(len * 2)?.chunks_exact(2).map(|c| u16::from_le_bytes([c[0], c[1]])).collect();
            dunes.sea = r.take(len)?.to_vec();
            for _ in 0..r.u64()? {
                let centre = v3(r.f64()?, r.f64()?, r.f64()?);
                let wind = v3(r.f64()?, r.f64()?, r.f64()?);
                dunes.seas.push(DuneSea { centre, wind, area_km2: r.f64()? });
            }
        }
        let mut foot = FootGrid::default();
        if body[r.1..].starts_with(FEET) {
            r.take(FEET.len())?;
            foot.n = r.u64()? as usize;
            let len = 6 * (foot.n + 1) * (foot.n + 1);
            foot.dist = r.take(len * 2)?.chunks_exact(2).map(|c| u16::from_le_bytes([c[0], c[1]])).collect();
        }
        let (mut ground, mut formations) = (None, None);
        if r.1 < body.len() {
            r.take(TAIL.len())?;
            let mut g = GroundCache { ceiling_m: r.f64()?, land_fraction: r.f64()?, mean_m: r.f64()?, min_m: r.f64()?, max_m: r.f64()?, biomes: Vec::new() };
            for _ in 0..r.u64()? {
                g.biomes.push((r.u32()? as u8, r.f64()?));
            }
            ground = Some(g);
            let mut list = Vec::new();
            for _ in 0..r.u64()? {
                let l = r.u64()? as usize;
                let prop = String::from_utf8(r.take(l)?.to_vec()).map_err(|_| "cache: text")?;
                let (pos, basis, scale) = (r.v3()?, [r.v3()?, r.v3()?, r.v3()?], r.f64()?);
                let tint = [f32::from_bits(r.u32()?), f32::from_bits(r.u32()?), f32::from_bits(r.u32()?)];
                list.push(Piece { prop, pos, basis, scale, tint, ground_m: r.f64()?, sink_m: r.f64()? });
            }
            formations = Some(list);
        }
        Ok(Coarse { n, sea, carve, water, rivers, lakes, sites, plates, rain, layout, slope, shore, dunes, foot, ground, formations })
    }

    /// Loads the layer cached under `key`, or None when there is none or it does not fit.
    pub fn load(dir: &Path, key: u64) -> Option<Coarse> {
        let bytes = std::fs::read(cache_path(dir, key)).ok()?;
        Coarse::decode(&bytes, key).ok()
    }

    /// Writes the layer to the cache (a temporary file first, so a half-written one never loads).
    pub fn save(&self, dir: &Path, key: u64) -> std::io::Result<()> {
        std::fs::create_dir_all(dir)?;
        let path = cache_path(dir, key);
        let tmp = path.with_extension("tmp");
        std::fs::write(&tmp, self.encode(key))?;
        std::fs::rename(tmp, path)
    }
}
