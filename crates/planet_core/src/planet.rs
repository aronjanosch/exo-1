use crate::math::*;
use crate::recipe::*;
use crate::noise::Noise;
use serde::Serialize;
use std::collections::BTreeMap;
use std::path::Path;
use std::time::Instant;
use crate::coarse::{self, Coarse};
use crate::plates::{PlateGrid, PlateModel};
use crate::rain::{Ground, RainModel};
use crate::rivers::Carved;

pub fn make_noise(spec: &NoiseSpec, seed: i32) -> Noise {
    Noise::new(seed + spec.seed_offset, spec.frequency, spec.fractal, spec.octaves)
}

#[inline(always)]
pub fn nz(n: &Noise, p: [f32; 3]) -> f32 {
    n.get_noise_3d(p[0], p[1], p[2])
}

/// `nz(w, ..)` for the three axes of a domain warp, each `wa` strong: one noise read at three
/// shifted points.
#[inline]
fn warp_offset(w: &Noise, wa: f64, p: [f32; 3]) -> [f32; 3] {
    let wa = wa as f32;
    Noise::each([w; 3], [[p[0] + 1013.0, p[1], p[2]], [p[0], p[1] + 2027.0, p[2]], [p[0], p[1], p[2] + 3041.0]]).map(|v| wa * v)
}

/// Cells per face edge of the plate masks at most: chains are kilometres wide.
const PLATE_GRID: usize = 256;
/// The same for the moisture: climate zones are many kilometres wide.
const RAIN_GRID: usize = 128;

/// The ridged noise's values that count as no ridge and as a full ridge.
const RIDGE_NOISE_LOW: f64 = -0.2;
const RIDGE_NOISE_TOP: f64 = 0.8;

enum RidgeSplit {
    AllCoarse,
    AllFine,
    Coarse(Noise),
}

struct ReliefRt {
    ridge: Noise,
    /// Which of the ridge's octaves the coarse grid resolves (wavelength at least four cells).
    /// The drainage runs on those; the finer rest is relief a river's valley flattens, like a
    /// high band.
    ridge_split: RidgeSplit,
    warp: Option<(Noise, f64)>,
    /// Piece `alpine`: where the summits stand.
    summits: Option<Noise>,
    scale: f64,
}

struct BandRt {
    /// Finer than the coarse grid resolves (base frequency above a quarter cell): the relief a
    /// river's valley flattens. At 5 km none is.
    high: bool,
    noise: Noise,
    amp: f64,
    warp: Option<(Noise, f64)>,
    scale: BandScale,
}

use crate::landform::{ShapeRt, StampRt};

#[derive(Copy, Clone, Debug, Default)]
pub struct Fields {
    pub elev: f64, // macro elevation field (noise, -1..1), stamps not included
    pub temp: f64,
    pub moist: f64,
    pub land: f64,
    pub weird: f64,
    /// Erosion: -1..1, 0 without a `macro.erosion` noise.
    pub erosion: f64,
    /// With the `coasts` piece: how much the point lies on a beach, and at a cliff's foot
    /// (0..1 each). `None`: the biomes and the sand go by height alone.
    pub coast: Option<(f64, f64)>,
    /// How far a dune sea's sand covers the point (the `dunes` piece), 0 to 1.
    pub sand: f64,
    /// The small dunes there, at the vertex's spacing and its parent's (m).
    pub ripple: [f32; 2],
}

impl Fields {
    pub fn get(&self, f: FieldName) -> f64 {
        match f {
            FieldName::Elevation => self.elev,
            FieldName::Temperature => self.temp,
            FieldName::Moisture => self.moist,
            FieldName::Landform => self.land,
            FieldName::Weirdness => self.weird,
            FieldName::Erosion => self.erosion,
            FieldName::Peaks => 1.0 - (3.0 * self.weird.abs() - 2.0).abs(),
        }
    }
}

#[derive(Clone, Debug, Default, Serialize)]
pub struct Sample {
    pub height: f64,           // metres above the base radius
    pub height_above_sea: f64, // metres
    pub sea: f64,
    pub biome: i32,
    pub slope_deg: f64,
    /// Depth of the water over the ground: sea, lake or river (m, 0 when dry).
    pub water_depth: f64,
    pub temperature: f64,
    pub moisture: f64,
    pub landform: f64,
    pub weirdness: f64,
    pub macro_elevation: f64,
    pub stamp_height: f64,
}

#[derive(Clone, Debug, Default, Serialize)]
pub struct BakeStats {
    pub bake_ms: f64,
    pub macro_ms: f64,
    pub sea_ms: f64,
    pub stats_ms: f64,
    pub sites_ms: f64,
    pub drainage_ms: f64,
    pub plates_ms: f64,
    pub rain_ms: f64,
    pub threads: usize,
    pub sea_level_m: f64,
    pub land_fraction_macro: f64,
    pub land_fraction_full: f64,
    pub biome_area_share: BTreeMap<String, f64>,
    pub min_height_above_sea: f64,
    pub max_height_above_sea: f64,
    pub mean_height_above_sea: f64,
    pub basin_run_through_centre_m: [f64; 2],
    pub basin_span_below_sea_m: [f64; 2],
    pub basin_centre_height_above_sea: f64,
    pub plateau_stamp_height_m: f64,
    pub plateau_top_mean_above_sea_m: f64,
    pub escarpment_stamp_step_m: f64,
    pub escarpment_full_step_mean_m: f64,
    pub site_count: usize,
    pub site_min_pair_m: f64,
    pub site_mean_nn_m: f64,
    pub site_max_nn_m: f64,
    pub site_median_nn_m: f64,
    /// How far land is from the nearest site (20,000 random land points): the worst and the
    /// median (m). The worst is the largest hole: what a hike to the next site can take.
    pub site_cover_worst_m: f64,
    pub site_cover_median_m: f64,
    pub site_kind_counts: BTreeMap<String, usize>,
    pub landmark_count: usize,
    pub quota_misses: Vec<String>,
    pub landform_counts: BTreeMap<String, usize>,
    pub landform_tries: u32,
    /// Share of 200 random straight walks of 540 m (5 min at 1.8 m/s, on land) that cross at
    /// least two biome rows, and the median number of rows per walk (sizes by walking).
    pub walks_two_biomes_share: f64,
    pub walk_biomes_median: f64,
    pub river_nodes: usize,
    pub river_length_km: f64,
    pub rivers_to_sea: usize,
    pub rivers_to_lake: usize,
    pub largest_catchment_km2: f64,
    /// The longest river from source to mouth, and the longest waterway on through lakes that
    /// spill (km).
    pub longest_river_km: f64,
    pub longest_waterway_km: f64,
    pub lake_count: usize,
    pub lake_area_share: f64,
    pub largest_lake_km2: f64,
    pub deepest_lake_m: f64,
    pub erosion_max_m: f64,
    pub erosion_mean_m: f64,
    pub carve_max_m: f64,
    pub drainage_phases_ms: BTreeMap<String, f64>,
    pub coarse_from_cache: bool,
    pub coarse_ms: f64,
    pub coarse_bytes: usize,
}

/// One macro vertex on a river.
#[derive(Clone, Debug, PartialEq)]
pub struct River {
    pub dir: V3,
    /// Rain-weighted catchment (km²).
    pub catchment_km2: f64,
    /// Bed and water surface, metres above the base radius.
    pub bed_m: f64,
    pub level_m: f64,
    pub next: crate::drainage::Mouth,
    /// Where the water runs to (the next macro vertex, or this one at an end).
    pub to: V3,
    /// Depth of the bed under the ground and half its width (m).
    pub depth_m: f64,
    pub half_width_m: f64,
    /// Share of the channel's water that is there: 0 in a dry canyon, 1 elsewhere.
    pub wet: f64,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Lake {
    pub level_m: f64,
    pub area_m2: f64,
    pub depth_m: f64,
    pub deepest: V3,
    pub outlet: Option<V3>,
}

struct MacroCell {
    k: [usize; 4],
    fu: f64,
    fv: f64,
}

impl MacroCell {
    #[inline(always)]
    fn bil(&self, f: impl Fn(usize) -> f64) -> f64 {
        let [k00, k10, k01, k11] = self.k;
        let (a, b, cc, d) = (f(k00), f(k10), f(k01), f(k11));
        let x0 = a + (b - a) * self.fu;
        let x1 = cc + (d - cc) * self.fu;
        x0 + (x1 - x0) * self.fv
    }
}

pub struct Planet {
    pub recipe: Recipe,
    /// Spike 17, piece 6: the large forms, on a planet with the `cinder` piece's data.
    pub cinder: Option<crate::cinder::Cinder>,
    pub radius: f64,
    n_elev: Noise,
    n_moist: Noise,
    n_temp: Noise,
    n_land: Noise,
    n_weird: Noise,
    n_erosion: Option<Noise>,
    /// The relief's ridge noise and its warp, when the recipe has `relief`.
    relief_rt: Option<ReliefRt>,
    /// The plates of piece 2, when it is on.
    pub plate_model: Option<PlateModel>,
    /// The canyons of the `canyons` piece; empty without it.
    pub canyons: crate::canyons::Canyons,
    /// The region of the `badlands` piece; empty without it.
    /// Piece `regions`.
    pub regions: crate::regions::Regions,
    /// Their rock formations (`formations.rs`), laid at the end of the bake.
    pub formations: Vec<crate::site::Piece>,
    pub badlands: crate::badlands::Badlands,
    /// The wind of piece 3, when it is on.
    pub rain_model: Option<RainModel>,
    /// The factor on the climate's metres and temperature lapse: the relief's scale at
    /// this radius over the scale at `biome_space.tuned_radius_m`; 1 without relief.
    pub(crate) biome_scale: f64,
    bands: Vec<BandRt>,
    pub(crate) scatter: crate::scatter::ScatterRt,
    pub(crate) stamps: Vec<StampRt>,
    pub(crate) stamp_grid: crate::grid::Grid,
    pub(crate) site_grid: crate::grid::Grid,
    landform_tries: u32,
    placement_error: Option<String>,
    pub coarse: Coarse,
    pub river_idx: crate::rivers::RiverIndex,
    pub sea: f64,
    pub sites: Vec<crate::site::Site>,
    /// Room to fly around the landing places (`room.rs`), laid with the sites.
    pub(crate) rooms: Vec<crate::room::Room>,
    pub islands: Vec<crate::islands::Island>,
    /// The island group's middle, chosen before the drainage is laid out.
    pub island_site: Option<crate::islands::IslandSite>,
    /// Hand-placed places, set before the bake (`set_places`).
    pub places: Vec<crate::place::Place>,
    pub baked: bool,
    /// Highest ground above the base radius (m) the height function allows; infinite = none.
    pub ceiling_m: f64,
    /// (min, max) crust height above the base radius found by the bake statistics.
    pub height_range: (f64, f64),
    palettes: Vec<Palette>,
}

/// How far off the shore a river's channel ends (m).
const MOUTH_OFFSHORE_M: f64 = 100.0;
/// The farthest inland a river's end still counts as a mouth that can be run on to the sea (m).
const MOUTH_REACH_M: f64 = 900.0;
const PATCH_MAX_STEPS: usize = 8;
/// How far to the side of its place a patch point may read its height (m): on a slope of 10 that
/// is 1 mm of height.
/// A dune sea lies on ground this dry (the biomes' moisture), this far off a wet river (m), and
/// no steeper than this from one outline vertex to the next.
const DUNE_DRY: f64 = -0.2;
const DUNE_RIVER_M: f64 = 250.0;
const DUNE_SLOPE: f64 = 0.2;

const PATCH_SETTLED_M: f64 = 1e-4;

/// What the noise alone says at a vertex of the macro grid: the passes of the coarse bake all
/// start from it, so it is worked out once.
#[derive(Clone, Copy)]
struct Bare {
    elev: f32,
    temp: f32,
    moist: f32,
    land: f32,
    weird: f32,
    erosion: f32,
    /// The coarse parts of the relief's ridges and of the bands, and the stamps (m).
    ridge: f64,
    lo: f64,
    stamp: f64,
}

/// The palette of an id no biome row names: magenta, so a gap shows.
fn missing_palette() -> Palette {
    Palette { ground: [1.0, 0.0, 1.0], rock: [1.0, 0.0, 1.0], strata: 0.0, cap: 0.0 }
}

/// Water never rises downstream, and a bed neither: the canyons move beds after the drainage.
fn settle(rivers: &mut [River]) {
    use crate::drainage::Mouth;
    for _ in 0..rivers.len() {
        let mut moved = false;
        for i in 0..rivers.len() {
            let Mouth::River(j) = rivers[i].next else { continue };
            let (bed, level, wet) = (rivers[i].bed_m, rivers[i].level_m, rivers[i].wet);
            let down = &mut rivers[j as usize];
            // (A dried stretch's bed still hands the height on.)
            if (wet > 0.0 || down.wet > 0.0) && (down.bed_m > bed || wet >= 1.0 && down.level_m > level.max(down.bed_m)) {
                down.bed_m = down.bed_m.min(bed);
                if wet >= 1.0 {
                    down.level_m = down.level_m.min(level).max(down.bed_m);
                }
                moved = true;
            }
        }
        if !moved {
            break;
        }
    }
}

/// The height up to which the (height, weight) pairs, lowest first, reach `target` weight. Only
/// the slice of heights where that happens is sorted.
fn height_at_weight(pairs: &[(f32, f32)], target: f64) -> f64 {
    let slice = |h: f32| (crate::drainage::key(h) >> 16) as usize;
    let mut weight = vec![0.0f64; 1 << 16];
    for p in pairs {
        weight[slice(p.0)] += p.1 as f64;
    }
    let (mut at, mut acc) = (0, 0.0);
    while at + 1 < weight.len() && acc + weight[at] < target {
        acc += weight[at];
        at += 1;
    }
    let mut near: Vec<(f32, f32)> = pairs.iter().copied().filter(|p| slice(p.0) == at).collect();
    near.sort_unstable_by(|a, b| a.0.total_cmp(&b.0));
    for p in &near {
        acc += p.1 as f64;
        if acc >= target {
            return p.0 as f64;
        }
    }
    pairs.iter().map(|p| p.0).fold(f32::MIN, f32::max) as f64
}

/// The uphill slope of the ground at every vertex of the macro grid (`Coarse::slope`).
fn slopes(grid: &crate::drainage::MacroGrid, radius: f64, ground: impl Fn(usize) -> f32 + Sync, threads: usize) -> Vec<[i8; 4]> {
    use crate::drainage::Mesh;
    let w = grid.len() / 6;
    let side = (w as f64).sqrt() as usize;
    let mut out: Vec<[i8; 4]> = par_rows(6 * side, threads, |r0, r1| {
        let mut nb = Vec::with_capacity(16);
        (r0 * side..r1 * side)
            .map(|k| {
                if !grid.is_node(k) {
                    return [0; 4];
                }
                let (here, h) = (grid.dir(k), ground(k));
                grid.neighbours(k, &mut nb);
                let (mut sum, mut n) = (v3(0.0, 0.0, 0.0), 0.0);
                for &u in &nb {
                    let to = grid.dir(u) - here;
                    let len = to.length() * radius;
                    sum = sum + to * (((ground(u) - h) as f64) / (len * len) * radius);
                    n += 1.0;
                }
                // Least squares over neighbours spread all round: twice the mean.
                let g = sum * (2.0 / f64::max(n, 1.0));
                let g = g - here * here.dot(g);
                let q = |c: f64| (c / coarse::SLOPE_UNIT).round().clamp(-127.0, 127.0) as i8;
                [q(g.x), q(g.y), q(g.z), 0]
            })
            .collect::<Vec<_>>()
    })
    .into_iter()
    .flatten()
    .collect();
    for k in 0..out.len() {
        out[k] = out[grid.canon(k)];
    }
    // The foot of a cliff: steeper ground among the neighbours uphill, gentler here.
    let steep = |s: [i8; 4]| (s[0] as f64).hypot(s[1] as f64).hypot(s[2] as f64) * coarse::SLOPE_UNIT;
    let foot: Vec<i8> = par_map(out.len(), |k| {
        if !grid.is_node(k) {
            return 0;
        }
        let here = steep(out[k]);
        let up = v3(out[k][0] as f64, out[k][1] as f64, out[k][2] as f64);
        if here < 0.08 {
            return 0;
        }
        let mut nb = Vec::with_capacity(16);
        grid.neighbours(k, &mut nb);
        let above = nb.iter().filter(|&&u| (grid.dir(u) - grid.dir(k)).dot(up) > 0.0).map(|&u| steep(out[u])).fold(0.0f64, f64::max);
        (100.0 * smoothstep(0.55, 1.0, above) * smoothstep(0.05, 0.4, above - here)).round() as i8
    });
    for (s, f) in out.iter_mut().zip(foot) {
        s[3] = f;
    }
    for k in 0..out.len() {
        out[k] = out[grid.canon(k)];
    }
    out
}

/// `f(0..n)` on all cores, in order.
pub(crate) fn par_map<T: Send>(n: usize, f: impl Fn(usize) -> T + Sync) -> Vec<T> {
    let threads = std::thread::available_parallelism().map_or(1, |t| t.get());
    par_rows(n, threads, |r0, r1| (r0..r1).map(&f).collect::<Vec<_>>()).into_iter().flatten().collect()
}

/// `f` over the rows `0..rows` in blocks, on `threads` threads, the blocks' results in order.
/// Threads take the next block when they are done, so the dear rows (the regions cluster) and the
/// slow cores do not hold the others up. The blocks do not depend on the thread count.
pub(crate) fn par_rows<T: Send, F: Fn(usize, usize) -> T + Sync>(rows: usize, threads: usize, f: F) -> Vec<T> {
    const BLOCKS: usize = 192;
    let per = rows.div_ceil(BLOCKS).max(1);
    let blocks = rows.div_ceil(per);
    let next = std::sync::atomic::AtomicUsize::new(0);
    let work = || {
        let mut done = Vec::new();
        loop {
            let b = next.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
            if b >= blocks {
                break done;
            }
            done.push((b, f(b * per, ((b + 1) * per).min(rows))));
        }
    };
    let mut done = std::thread::scope(|s| {
        let helpers: Vec<_> = (1..threads.min(blocks)).map(|_| s.spawn(work)).collect();
        let mut done = work();
        done.extend(helpers.into_iter().flat_map(|h| h.join().unwrap()));
        done
    });
    done.sort_unstable_by_key(|d| d.0);
    done.into_iter().map(|d| d.1).collect()
}

impl Planet {
    pub fn new(recipe: Recipe) -> Planet {
        let seed = recipe.seed;
        let radius = recipe.radius;
        let m = &recipe.macro_;
        // With relief only the detail bands stay: the large ones are the relief's.
        let bands = recipe
            .bands
            .iter()
            .filter(|b| recipe.relief.is_none() || b.detail)
            .map(|b| BandRt {
                high: b.noise.frequency as f64 > 1.0 / (4.0 * std::f64::consts::FRAC_PI_2 * radius / m.resolution as f64),
                noise: make_noise(&b.noise, seed),
                amp: b.amplitude,
                warp: b.warp.as_ref().map(|w| {
                    let spec = NoiseSpec { seed_offset: w.seed_offset, frequency: w.frequency, wavelength_radii: None, fractal: Fractal::None, octaves: 1 };
                    (make_noise(&spec, seed), w.amplitude)
                }),
                scale: b.scale,
            })
            .collect();
        let scatter = crate::scatter::ScatterRt::new(&recipe, seed);
        let cell_m = std::f64::consts::FRAC_PI_2 * radius / m.resolution as f64;
        let relief_rt = recipe.relief.as_ref().map(|r| ReliefRt {
            ridge: make_noise(&r.ridge_noise, seed),
            summits: recipe.alpine().map(|a| {
                let frequency = (1.0 / (a.summit_wavelength_m * r.scale_at(radius))) as f32;
                Noise::new(seed.wrapping_add(r.ridge_noise.seed_offset + 100), frequency, Fractal::None, 1)
            }),
            ridge_split: {
                let top = 1.0 / r.ridge_noise.frequency as f64;
                let n = r.ridge_noise.octaves;
                match (0..n).take_while(|&i| top / 2f64.powi(i) >= 4.0 * cell_m).count() as i32 {
                    0 => RidgeSplit::AllFine,
                    lo if lo == n => RidgeSplit::AllCoarse,
                    lo => RidgeSplit::Coarse(make_noise(&NoiseSpec { octaves: lo, ..r.ridge_noise.clone() }, seed)),
                }
            },
            warp: r.ridge_warp.as_ref().map(|w| {
                let spec = NoiseSpec { seed_offset: w.seed_offset, frequency: w.frequency, wavelength_radii: None, fractal: Fractal::None, octaves: 1 };
                (make_noise(&spec, seed), w.amplitude * r.scale_at(radius))
            }),
            scale: r.scale_at(radius),
        });
        let plate_model = match (&recipe.piece_data.plates, &recipe.relief) {
            (Some(spec), Some(r)) if recipe.pieces.plates => Some(PlateModel::new(spec, seed, radius, r.scale_at(radius))),
            _ => None,
        };
        let rain_model = match (&recipe.piece_data.rain, &recipe.relief) {
            (Some(spec), Some(r)) if recipe.pieces.rain => Some(RainModel::new(spec, seed, r.scale_at(radius))),
            _ => None,
        };
        let n_erosion = m.erosion.as_ref().map(|e| make_noise(&e.noise, seed));
        let biome_scale = match &recipe.relief {
            // (The tuned radius's own scale, whatever radius the landforms are pinned to.)
            Some(r) => r.scale_at(radius) / (recipe.biome_space.tuned_radius_m / r.radius_m).powf(r.scale_exponent),
            None => 1.0,
        };
        let mut palettes = vec![missing_palette(); 256];
        for b in &recipe.biomes {
            palettes[b.id as usize] = b.palette.clone();
        }
        let mut p = Planet {
            cinder: recipe.cinder.as_ref().map(|c| crate::cinder::Cinder::new(c, recipe.seed as u64, radius)),
            palettes,
            n_elev: make_noise(&m.elevation.noise, seed),
            n_moist: make_noise(&m.moisture.noise, seed),
            n_temp: make_noise(&m.temperature.noise, seed),
            n_land: make_noise(&m.landform.noise, seed),
            n_weird: make_noise(&m.weirdness.noise, seed),
            n_erosion,
            relief_rt,
            plate_model,
            canyons: Default::default(),
            badlands: Default::default(),
            regions: Default::default(),
            formations: Vec::new(),
            rain_model,
            biome_scale,
            bands,
            scatter,
            stamps: Vec::new(),
            stamp_grid: crate::grid::Grid::new(1000.0, radius),
            site_grid: crate::grid::Grid::new(1000.0, radius),
            landform_tries: 0,
            placement_error: None,
            coarse: Coarse::default(),
            river_idx: Default::default(),
            sea: 0.0,
            sites: Vec::new(),
            rooms: Vec::new(),
            islands: Vec::new(),
            island_site: None,
            places: Vec::new(),
            baked: false,
            ceiling_m: f64::INFINITY,
            height_range: (0.0, 0.0),
            radius,
            recipe,
        };
        let (stamps, tries, ok) = p.place_landforms();
        let mut stamps = stamps;
        // With `borders` the strewn cones, the flat-topped discs and mesa fields and the short flat-floored
        // canyons are left out: they read as placed on the ground. Craters stay. Dropped after
        // the placement, so every other landform stays where it was.
        if p.recipe.pieces.borders {
            stamps.retain(|s| !matches!(s.shape, ShapeRt::Spire { .. } | ShapeRt::Plateau { .. } | ShapeRt::Canyon { .. } | ShapeRt::Mesa { .. }));
        }
        p.stamps = stamps;
        p.index_stamps();
        p.landform_tries = tries;
        p.placement_error = ok.err();
        p
    }

    /// Macro fields straight from the noise (before or without the baked image).
    pub fn fields_at(&self, dir: V3) -> Fields {
        self.fields_on(dir, None)
    }

    /// `fields_at` where the face coordinates of `dir` are known.
    pub(crate) fn fields_on(&self, dir: V3, at: Option<(usize, f64, f64)>) -> Fields {
        let p = self.p32(dir);
        let erosion = self.n_erosion.as_ref();
        // Without erosion its lane reads the temperature noise again and is dropped.
        let v = Noise::each(
            [&self.n_elev, &self.n_temp, &self.n_moist, &self.n_land, &self.n_weird, erosion.unwrap_or(&self.n_temp)],
            [p, p, self.moist_point(p), p, p, p],
        );
        let [elev, temp, moist, land, weird, eroded] = v.map(f64::from);
        self.fields_from(dir, at, [elev, temp, moist, land], [weird, erosion.map_or(0.0, |_| eroded)])
    }

    /// Where the moisture noise is read: with the rain shadow baked, at a finer scale.
    fn moist_point(&self, p: [f32; 3]) -> [f32; 3] {
        match &self.rain_model {
            Some(m) if !self.coarse.rain.is_empty() => p.map(|v| v * m.fine().1),
            _ => p,
        }
    }

    /// The macro noises of elevation, temperature, moisture and landform: waves of kilometres,
    /// so far chunks read them between grid nodes (`lattice.rs`).
    pub(crate) fn broad_noises(&self, p: [f32; 3]) -> [f64; 4] {
        Noise::each([&self.n_elev, &self.n_temp, &self.n_moist, &self.n_land], [p, p, self.moist_point(p), p]).map(f64::from)
    }

    /// The noises of weirdness and erosion. The relief's splines are steep in them: between
    /// grid nodes the far ground would move by centimetres.
    pub(crate) fn shape_noises(&self, p: [f32; 3]) -> [f64; 2] {
        match &self.n_erosion {
            Some(n) => Noise::each([&self.n_weird, n], [p, p]).map(f64::from),
            None => [nz(&self.n_weird, p) as f64, 0.0],
        }
    }

    /// The fields at `dir` from the noises there.
    pub(crate) fn fields_from(&self, dir: V3, at: Option<(usize, f64, f64)>, [elev, temp, moist, land]: [f64; 4], [weird, erosion]: [f64; 2]) -> Fields {
        let moist = match &self.rain_model {
            Some(m) if !self.coarse.rain.is_empty() => at.map_or_else(|| self.coarse.rain.at(dir), |(face, a, b)| self.coarse.rain.at_ab(face, a, b)) + m.fine().0 * moist,
            _ => moist,
        };
        Fields { elev, temp: self.temperature_noise(dir, temp), moist, land, weird, erosion, coast: None, sand: 0.0, ripple: [0.0; 2] }
    }

    fn temperature_noise(&self, dir: V3, noise: f64) -> f64 {
        let tm = &self.recipe.macro_.temperature;
        tm.base - tm.latitude_gain * dir.y.abs() + tm.noise_gain * noise
    }

    pub(crate) fn index_stamps(&mut self) {
        let mut reaches: Vec<f64> = self.stamps.iter().map(|s| s.reach_m).collect();
        reaches.sort_by(f64::total_cmp);
        let cell = reaches.get(reaches.len() / 2).map_or(1000.0, |m| (2.0 * m).max(500.0));
        let mut g = crate::grid::Grid::new(cell, self.radius);
        // Plus the widest site footprint: the sites keep that far from a stamp's reach.
        let margin = self.recipe.sites.kinds.iter().map(|k| k.footprint_m).fold(0.0, f64::max);
        for (i, s) in self.stamps.iter().enumerate() {
            g.insert_reach(i as u32, s.c, s.reach_m + margin);
        }
        self.stamp_grid = g;
    }

    /// The sites into their grid (after the placement).
    pub(crate) fn index_sites(&mut self) {
        let mut reaches: Vec<f64> = self.sites.iter().map(|s| s.reach_m).collect();
        reaches.sort_by(f64::total_cmp);
        let cell = reaches.get(reaches.len() / 2).map_or(1000.0, |m| (2.0 * m).max(200.0));
        let mut g = crate::grid::Grid::new(cell, self.radius);
        for (i, s) in self.sites.iter().enumerate() {
            g.insert_reach(i as u32, s.dir, s.reach_m);
        }
        self.site_grid = g;
    }

    /// How many of a kind a planet of this radius holds, as (at least, at most): its `count`, or
    /// its `per_100_km2` frequency times the surface (a kind with a frequency above 0 gets one at
    /// least). A recipe calibrated at 5 km gives the same counts there.
    pub(crate) fn count_range(&self, count: Option<[u32; 2]>, per_100_km2: Option<[f64; 2]>) -> (u32, u32) {
        match (count, per_100_km2) {
            (Some([c0, c1]), _) => (c0, c1),
            (None, Some([d0, d1])) => {
                let per = 4.0 * std::f64::consts::PI * self.radius * self.radius / 1e8;
                let lo = (per * d0).round() as u32;
                let lo = if d0 > 0.0 { lo.max(1) } else { lo };
                (lo, ((per * d1).round() as u32).max(lo))
            }
            (None, None) => (0, 0),
        }
    }

    /// A count from the range, by a uniform `u` in [0, 1).
    pub(crate) fn count_pick(&self, count: Option<[u32; 2]>, per_100_km2: Option<[f64; 2]>, u: f64) -> u32 {
        let (lo, hi) = self.count_range(count, per_100_km2);
        (lo + ((hi - lo + 1) as f64 * u) as u32).min(hi)
    }

    #[inline(always)]
    pub fn p32(&self, dir: V3) -> [f32; 3] {
        [(dir.x * self.radius) as f32, (dir.y * self.radius) as f32, (dir.z * self.radius) as f32]
    }

    /// Sum of the stamped features (metres) and the landform value they force, if any.
    pub fn stamp_height(&self, dir: V3) -> (f64, Option<f64>) {
        let mut h = 0.0;
        let mut lf = None;
        for &i in self.stamp_grid.at(dir) {
            let s = &self.stamps[i as usize];
            let (dh, w) = s.height(dir, self.radius);
            h += dh;
            if w > 0.5 && s.landform.is_some() {
                lf = s.landform;
            }
        }
        (h, lf)
    }

    /// The bands' height split into the part the coarse grid resolves and the finer relief.
    /// How far the warped band's noise is shifted at `p`; 0 without one.
    pub(crate) fn band_warp(&self, p: [f32; 3]) -> [f32; 3] {
        self.bands.iter().find_map(|b| b.warp.as_ref()).map_or([0.0; 3], |(w, wa)| warp_offset(w, *wa, p))
    }

    /// `warp` is `band_warp` at `p` where the caller knows it.
    fn bands_split(&self, p: [f32; 3], f: &Fields, chain: f64, warp: Option<[f32; 3]>) -> (f64, f64) {
        let sh = &self.recipe.shape;
        let stretch = sh.stretch.eval(f.get(sh.stretch.field));
        let rough = sh.roughness.eval(f.get(sh.roughness.field));
        let relief = self.recipe.relief.is_some();
        let flat = self.flatness(f).max(chain);
        let (mut lo, mut hi) = (0.0, 0.0);
        for b in &self.bands {
            let v = if let Some((w, wa)) = &b.warp {
                // (One warped band's offset may come in ready; another's is its own.)
                let first = self.bands.iter().find(|x| x.warp.is_some()).is_some_and(|x| std::ptr::eq(x, b));
                let off = warp.filter(|_| first).unwrap_or_else(|| warp_offset(w, *wa, p));
                nz(&b.noise, [p[0] + off[0], p[1] + off[1], p[2] + off[2]])
            } else {
                nz(&b.noise, p)
            };
            let k = match b.scale {
                BandScale::None => 1.0,
                BandScale::Stretch => stretch,
                BandScale::Roughness => rough,
            };
            let mut h = v as f64 * b.amp * k;
            if relief {
                h *= flat;
            }
            if b.high {
                hi += h;
            } else {
                lo += h;
            }
        }
        (lo, hi)
    }

    /// Height offset of the shape at the macro fields (metres, stamps and bands not included).
    /// With `relief` it is the continentalness spline.
    pub fn shape_offset(&self, f: &Fields) -> f64 {
        match (&self.recipe.relief, &self.relief_rt) {
            (Some(r), Some(rt)) => rt.scale * r.continent.eval(f.get(r.continent.field)),
            _ => {
                let o = &self.recipe.shape.offset;
                o.eval(f.get(o.field))
            }
        }
    }

    /// How much of the detail stays on this ground: 1 rugged .. 0.03 plain. 1 without relief.
    fn flatness(&self, f: &Fields) -> f64 {
        match &self.recipe.relief {
            Some(r) => r.flatness.eval(f.get(r.flatness.field)),
            None => 1.0,
        }
    }

    /// The plates' (chain, rift) at face coordinates; nothing without the piece or before the bake.
    pub fn plates_ab(&self, face: usize, a: f64, b: f64) -> (f64, f64) {
        if self.coarse.plates.is_empty() { (0.0, 0.0) } else { self.coarse.plates.at(face, a, b) }
    }

    /// The relief's ridges (m): the part the coarse grid resolves, and the finer rest. With
    /// plates the high ridges stand on the chains, only hills and lone massifs elsewhere, and
    /// the rifts are cut here.
    fn relief_ridge(&self, p: [f32; 3], f: &Fields, plates: (f64, f64), split: bool) -> (f64, f64) {
        let (Some(r), Some(rt)) = (&self.recipe.relief, &self.relief_rt) else {
            return (0.0, 0.0);
        };
        let q = match &rt.warp {
            Some((w, wa)) => {
                let off = warp_offset(w, *wa, p);
                [p[0] + off[0], p[1] + off[1], p[2] + off[2]]
            }
            None => p,
        };
        // Piece `alpine`, on chains only: summits, and a sharper profile.
        let alpine = self.recipe.alpine().filter(|_| plates.0 > 0.0);
        let summit = alpine.zip(rt.summits.as_ref()).map_or(1.0, |(a, n)| {
            let t = (nz(n, p) as f64 / 0.6).clamp(0.0, 1.0);
            let [lo, hi] = a.summit_factor;
            1.0 + (lo + (hi - lo) * t * t * (3.0 - 2.0 * t) - 1.0) * plates.0.min(1.0)
        });
        let sharp = alpine.map(|a| (a.sharpness, plates.0.min(1.0)));
        // The ridged fBm sits mostly between -0.2 and 0.8: that span is the ridge, 0..1.
        // On alpine chains nothing is clipped at the top: clipped ridge noise is a flat summit.
        let top = sharp.map_or(RIDGE_NOISE_TOP, |(_, w)| RIDGE_NOISE_TOP + (1.0 - RIDGE_NOISE_TOP) * w);
        let unit = |v: f32| {
            let u = ((v as f64 - RIDGE_NOISE_LOW) / (top - RIDGE_NOISE_LOW)).clamp(0.0, 1.0);
            sharp.map_or(u, |(e, w)| u + (u.powf(e) - u) * w)
        };
        let gate = r.land_gate.eval(f.get(r.land_gate.field));
        let (k, base) = match &self.recipe.piece_data.plates {
            Some(spec) if self.plate_model.is_some() => {
                let (chain, rift) = plates;
                let hills = spec.hills.eval(f.get(spec.hills.field)) * gate * self.flatness(f);
                let on_chain = chain * gate.max(spec.sea_gate);
                (rt.scale * (hills * (1.0 - chain) + spec.ridge_m * on_chain * summit), rt.scale * (spec.core_m * on_chain * (0.5 + 0.5 * summit) - spec.rift_m * rift))
            }
            _ => (rt.scale * r.ridge.eval(f.get(r.ridge.field)) * gate * self.flatness(f), 0.0),
        };
        // Only a river's valley treats the two parts differently; away from the rivers the coarse
        // octaves need not be combined a second time.
        let (full, lo) = match &rt.ridge_split {
            RidgeSplit::Coarse(n) if split => {
                let (all, coarse) = rt.ridge.with_fewer(n, q[0], q[1], q[2]);
                (k * unit(all), k * unit(coarse))
            }
            other => {
                let full = k * unit(nz(&rt.ridge, q));
                (full, if split && matches!(other, RidgeSplit::AllFine) { 0.0 } else { full })
            }
        };
        (base + lo, full - lo)
    }




    /// The grid vertices around face coordinates (a, b in [-1, 1]). Vertex-centred grid: edge
    /// samples sit exactly on the cube edges, so both faces interpolate the same samples along a
    /// shared edge and there is no seam.
    fn macro_cell(&self, face: usize, a: f64, b: f64) -> MacroCell {
        let n = self.recipe.macro_.resolution;
        let nn = n as f64;
        let u = ((a + 1.0) * 0.5 * nn).clamp(0.0, nn);
        let v = ((b + 1.0) * 0.5 * nn).clamp(0.0, nn);
        let i0 = (u.floor() as usize).min(n - 1);
        let j0 = (v.floor() as usize).min(n - 1);
        let w = n + 1;
        let idx = |i: usize, j: usize| (face * w + j) * w + i;
        MacroCell { k: [idx(i0, j0), idx(i0 + 1, j0), idx(i0, j0 + 1), idx(i0 + 1, j0 + 1)], fu: u - i0 as f64, fv: v - j0 as f64 }
    }

    /// The coarse ground's uphill slope (rise per metre), tangent to the sphere.
    pub(crate) fn slope_ab(&self, face: usize, a: f64, b: f64) -> (V3, f64) {
        if self.coarse.slope.is_empty() {
            return (v3(0.0, 0.0, 0.0), 0.0);
        }
        let c = self.macro_cell(face, a, b);
        let at = |i: usize| c.bil(|k| self.coarse.slope[k][i] as f64);
        (v3(at(0), at(1), at(2)) * coarse::SLOPE_UNIT, at(3) * 0.01)
    }

    /// The `regions` piece's rock detail on the ground `h` (`detail.rs`), for the two vertex
    /// spacings. None in rivers, on the badlands (they cut their own) and near the sea.
    #[allow(clippy::too_many_arguments)]
    fn detail_at(&self, face: usize, a: f64, b: f64, dir: V3, loc: Option<crate::regions::Loc>, f: &Fields, h: f64, relief: f64, spacing: [f64; 2]) -> [f64; 2] {
        use crate::layout::Code;
        let badlands = self.regions.weight_of(loc, Code::Badlands);
        // (The foothills are round backs of soil: no broken rock on them.)
        let foot = if self.coarse.foot.is_empty() { 0.0 } else { smoothstep(2.0, 25.0, self.coarse.foot.rise_at(face, a, b)) };
        let keep = relief * (1.0 - badlands) * (1.0 - foot) * smoothstep(self.sea + 1.0, self.sea + 9.0, h);
        // Nothing shows on a mesh this wide.
        if keep <= 0.0 || spacing[0].min(spacing[1]) > 75.0 {
            return [0.0; 2];
        }
        let (slope, below) = self.slope_ab(face, a, b);
        if slope.dot(slope) < 0.16 * 0.16 {
            return [0.0; 2];
        }
        let mut rocks = self.rock_of(dir, f, self.plates_ab(face, a, b));
        for (code, kind) in [(Code::Needles, crate::surface::rock::GRANITE), (Code::Basalt, crate::surface::rock::BASALT), (Code::Mountains, crate::surface::rock::SLATE)] {
            crate::surface::towards(&mut rocks, kind, self.regions.weight_of(loc, code));
        }
        let ground = crate::detail::Ground { p: dir * self.radius, up: dir, slope, h, rock: &rocks };
        // Under the cliffs the fallen rock lies in smooth fans that cover the breaking.
        let tongue = if below > 0.0 { below * smoothstep(-0.35, 0.45, crate::rivers::vnoise(dir * (self.radius / 55.0))) } else { 0.0 };
        let [own, up] = crate::detail::detail(&ground, spacing);
        [own, up].map(|m| (m * (1.0 - 0.75 * tongue) + 7.0 * tongue) * keep)
    }

    /// The drainage's change of the ground at face coordinates (m); 0 before the bake.
    fn carve_ab(&self, face: usize, a: f64, b: f64, smooth: f64) -> f64 {
        if self.coarse.carve.is_empty() {
            return 0.0;
        }
        let c = &self.coarse.carve;
        let straight = self.macro_cell(face, a, b).bil(|k| c[k] as f64 * coarse::UNIT_M as f64);
        if smooth <= 0.0 {
            return straight;
        }
        // A cubic spline over the grid rounds the crests and floors (not at a face's edge,
        // where the faces would disagree).
        let n = self.coarse.n;
        let u = (a + 1.0) * 0.5 * n as f64;
        let v = (b + 1.0) * 0.5 * n as f64;
        let edge = u.min(v).min(n as f64 - u).min(n as f64 - v);
        let share = smooth * ((edge - 1.0) / 3.0).clamp(0.0, 1.0);
        if share <= 0.0 {
            return straight;
        }
        let (i, j) = (u.floor() as usize, v.floor() as usize);
        let weights = |t: f64| [(1.0 - t).powi(3), 3.0 * t * t * t - 6.0 * t * t + 4.0, -3.0 * t * t * t + 3.0 * t * t + 3.0 * t + 1.0, t * t * t].map(|w| w / 6.0);
        let (wu, wv) = (weights(u - i as f64), weights(v - j as f64));
        let w = n + 1;
        let mut round = 0.0;
        for (y, wy) in wv.iter().enumerate() {
            for (x, wx) in wu.iter().enumerate() {
                round += wx * wy * c[(face * w + j + y - 1) * w + i + x - 1] as f64 * coarse::UNIT_M as f64;
            }
        }
        straight + (round - straight) * share
    }

    /// Water surface at face coordinates (m above the base radius), lakes and rivers only;
    /// None where no surface is defined. Wet where it lies above the ground.
    pub fn water_level_ab(&self, face: usize, a: f64, b: f64) -> Option<f64> {
        self.water_ab(face, a, b, None).0
    }

    /// `water_level_ab` and the lakes' share of it. `known` is the rivers' carve at this very
    /// point where the caller has it: the water does not depend on the ground it was given.
    pub(crate) fn water_ab(&self, face: usize, a: f64, b: f64, known: Option<Carved>) -> (Option<f64>, Option<f64>) {
        if self.coarse.water.is_empty() || self.dry() {
            return (None, None);
        }
        let dir = cube_to_sphere(face, a, b);
        let lake = self.lake_at(face, a, b, dir);
        let river = if self.river_idx.is_empty() { None } else { known.unwrap_or_else(|| self.river_idx.carve(self.rivers(), dir * self.radius, 0.0)).level };
        let level = match (lake, river) {
            (Some(x), Some(y)) => Some(x.max(y)),
            (x, y) => x.or(y),
        };
        // (With the `regions` piece the badlands' canyon has a river.)
        if level.is_some() && !self.badlands.outlined && self.badlands.covers(dir) {
            return (None, lake);
        }
        (level, lake)
    }

    /// The lakes' share of `water_level_ab`: the coarse water grid.
    pub(crate) fn lake_level_ab(&self, face: usize, a: f64, b: f64) -> Option<f64> {
        if self.coarse.water.is_empty() || self.dry() {
            return None;
        }
        self.lake_at(face, a, b, cube_to_sphere(face, a, b))
    }

    fn lake_at(&self, face: usize, a: f64, b: f64, dir: V3) -> Option<f64> {
        let w = &self.coarse.water;
        let cell = self.macro_cell(face, a, b);
        let l = cell.bil(|k| coarse::dequantize_water(w[k]) as f64);
        // A corner with next to no weight but no water still pulls the blend hundreds of metres
        // down: a level far under the wet corners is no level. (Gated: the planet without the
        // piece stays as it was.)
        let torn = self.recipe.pieces.regions && cell.k.iter().any(|&k| w[k] != coarse::NO_WATER_RAW && l < coarse::dequantize_water(w[k]) as f64 - 5.0) && cell.k.iter().any(|&k| w[k] == coarse::NO_WATER_RAW);
        (l > crate::drainage::DRY_BELOW && !torn && !self.badlands.covers(dir)).then_some(l)
    }

    /// The surface of a river's water at `dir` (m above the base radius), `None` outside every
    /// channel: the river's share of `water_level_ab`.
    pub fn river_surface(&self, dir: V3) -> Option<f64> {
        if self.river_idx.is_empty() || self.dry() {
            return None;
        }
        let d = dir.normalized();
        let face = face_of(d);
        let (a, b) = sphere_to_face_ab(face, d);
        let lake = self.lake_level_ab(face, a, b).unwrap_or(f64::MIN);
        self.river_idx.carve(self.rivers(), d * self.radius, 0.0).level.filter(|&l| l > lake + 0.01)
    }

    /// How much `dir` is a dry canyon's gravel bed (0..1), and the gravel's colour.
    pub(crate) fn dry_bed(&self, dir: V3) -> (f32, [f32; 3]) {
        if self.canyons.dryness(dir) <= 0.0 {
            return (0.0, [0.0; 3]);
        }
        let gravel = self.river_idx.carve(self.rivers(), dir * self.radius, 0.0).gravel;
        (gravel as f32, self.canyons.bed_color)
    }

    /// The point of river `i`'s curve at `t` (0 at its node, 1 where it runs to), a direction.
    pub fn river_point(&self, i: usize, t: f64) -> V3 {
        self.river_idx.curve_point(self.rivers(), self.radius, i, t).normalized()
    }

    /// Whether a lake or river is near: any macro vertex within about `radius_m` (a square on the
    /// face of the direction) with a water surface defined, its shore ring included.
    pub fn water_within(&self, dir: V3, radius_m: f64) -> bool {
        if self.coarse.water.is_empty() {
            return false;
        }
        let d = dir.normalized();
        if self.river_idx.within(self.rivers(), d * self.radius, radius_m) {
            return true;
        }
        let face = face_of(d);
        let (a, b) = sphere_to_face_ab(face, d);
        let n = self.recipe.macro_.resolution;
        let e = 1e-4;
        // Metres per unit of a and b here.
        let ma = (cube_to_sphere(face, a + e, b) - cube_to_sphere(face, a - e, b)).length() / (2.0 * e) * self.radius;
        let mb = (cube_to_sphere(face, a, b + e) - cube_to_sphere(face, a, b - e)).length() / (2.0 * e) * self.radius;
        let at = |x: f64| ((x + 1.0) * 0.5 * n as f64).round() as isize;
        let (ri, rj) = ((radius_m / ma * 0.5 * n as f64).ceil() as isize, (radius_m / mb * 0.5 * n as f64).ceil() as isize);
        let (i0, j0) = (at(a), at(b));
        let w = n + 1;
        for j in (j0 - rj).max(0)..=(j0 + rj).min(n as isize) {
            for i in (i0 - ri).max(0)..=(i0 + ri).min(n as isize) {
                if coarse::dequantize_water(self.coarse.water[(face * w + j as usize) * w + i as usize]) as f64 > crate::drainage::DRY_BELOW {
                    return true;
                }
            }
        }
        false
    }

    pub fn water_depth_ab(&self, face: usize, a: f64, b: f64, h: f64) -> f64 {
        let lake = self.water_level_ab(face, a, b).unwrap_or(f64::MIN);
        (lake.max(self.water_sea()) - h).max(0.0)
    }

    /// THE height function: metres above the base radius, from face coordinates. The noise
    /// ground (shape, stamps, bands), then the ground edits of the sites.
    pub fn height_ab(&self, face: usize, a: f64, b: f64, dir: V3) -> (f64, Fields) {
        let (h, f, _, _) = self.height_lf_ab(face, a, b, dir);
        (h, f)
    }

    /// `height_ab` with the stamps' forced landform too (the stamps are summed once).
    pub(crate) fn height_lf_ab(&self, face: usize, a: f64, b: f64, dir: V3) -> (f64, Fields, Option<f64>, crate::badlands::Place) {
        let (h, f, lf, place, _, _) = self.height_spaced(face, a, b, dir, [0.0; 2], None, &mut None);
        (h, f, lf, place)
    }

    /// `height_lf_ab` as a mesh with vertices `spacing[0]` apart draws it; how much higher one
    /// with `spacing[1]` would (rock detail fades with the spacing; 0 is all of it); and how
    /// much of the height is rock detail, which climate, biome and surface data look past so
    /// they are the same at every spacing.
    pub(crate) fn height_spaced(&self, face: usize, a: f64, b: f64, dir: V3, spacing: [f64; 2], broad: Option<crate::lattice::Broad>, river: &mut Option<Carved>) -> (f64, Fields, Option<f64>, crate::badlands::Place, f64, f64) {
        let loc = match &broad {
            Some(b) => b.loc,
            None => self.regions.locate(dir),
        };
        // Where a region's plateau replaces the ground, the ground under it is not built.
        let replaced = if self.badlands.is_empty() { None } else { self.badlands.replaces(dir) };
        let (g, mut f, lf, floor, parent, own) = match replaced {
            Some(top) => (top, self.fields_on(dir, Some((face, a, b))), None, 1.0, 0.0, 0.0),
            None => self.ground_ab(face, a, b, dir, loc, spacing, broad.as_ref(), river),
        };
        let mut place = crate::badlands::Place::default();
        let mut g = g;
        if !self.badlands.is_empty() {
            let outline = self.regions.weight_of(loc, crate::layout::Code::Badlands);
            // (The rivers' `relief` there, from the carve of the ground.)
            let dry = if outline > 0.0 { river.map_or(1.0, |c| c.relief) } else { 1.0 };
            (g, place) = self.badlands.apply(dir, g, outline, dry);
            place.weight = place.weight.max(self.regions.remnant(loc));
        }
        let w = place.weight;
        let mut lf = lf;
        if w > 0.0 {
            // Desert from rim to floor, whatever the grid and the height say: the plateau would
            // otherwise be cold enough for snow.
            let mix = |a: f64, b: f64| a + (b - a) * w;
            f.moist = mix(f.moist, -0.6);
            f.land = mix(f.land, -0.3);
            f.temp = mix(f.temp, 0.9 + self.recipe.macro_.temperature.lapse_per_m / self.biome_scale * (g - own - self.sea).max(0.0));
            if w > 0.5 {
                lf = None;
            }
        } else {
            place.region = self.regions.place(loc, g, floor);
            if let Some(p) = place.region {
                self.region_climate(p, g - own, &mut f);
                if p.weight > 0.5 {
                    lf = None;
                }
            }
        }
        // A region's landing spot, then the room to fly around the placed ones.
        let finish = |g: f64| self.room(dir, self.on_pad(loc, dir, g));
        let h = finish(g);
        let changed = h != g || self.in_room(dir);
        let own = if own != 0.0 && changed { h - finish(g - own) } else { own };
        // (A landing spot is level at every spacing.)
        let parent = if parent != 0.0 && changed { finish(g + parent) - h } else { parent };
        (h, f, lf, place, parent, own)
    }

    /// The regions' share of the climate.
    fn region_climate(&self, p: crate::regions::RegionPlace, g: f64, f: &mut Fields) {
        let mix = |a: f64, b: f64| a + (b - a) * p.weight;
        let lapse = self.recipe.macro_.temperature.lapse_per_m / self.biome_scale;
        match p.kind {
            // Forest from the floor to the towers' tops.
            crate::regions::Kind::Needles => {
                f.moist = mix(f.moist, 0.5);
                f.temp = mix(f.temp, 0.55 + lapse * (g - self.sea).max(0.0));
                f.weird = mix(f.weird, 0.0);
            }
            // Bare high up: the climate follows the new ground, and nothing but rock and snow
            // over the valleys.
            crate::regions::Kind::Mountains => {
                let high = ((g - p.base - 340.0) / 220.0).clamp(0.0, 1.0);
                // No colder than the country around until high up: rock shows below the snow.
                f.temp = mix(f.temp, 0.85 + lapse * (g - self.sea).max(0.0) - 0.75 * high);
                f.moist = mix(f.moist, 0.1 - 0.7 * high);
                f.weird = mix(f.weird, 0.0);
            }
            crate::regions::Kind::Basalt => {}
        }
    }

    /// A levelled landing spot of a region, if `dir` lies on one.
    fn on_pad(&self, loc: Option<crate::regions::Loc>, dir: V3, g: f64) -> f64 {
        loc.map_or(g, |l| self.regions.pad(l, dir, g))
    }

    /// The ground without the badlands: the noise, the regions, the edits and the canyons; and
    /// how much it is a region's floor.
    fn ground_ab(&self, face: usize, a: f64, b: f64, dir: V3, loc: Option<crate::regions::Loc>, spacing: [f64; 2], broad: Option<&crate::lattice::Broad>, river: &mut Option<Carved>) -> (f64, Fields, Option<f64>, f64, f64, f64) {
        let (sh, lf) = self.stamp_height(dir);
        let (h, mut f, floor, relief) = self.base_height_with(face, a, b, dir, sh, loc, spacing, broad, river);
        let [mine, up] = if self.coarse.slope.is_empty() { [0.0; 2] } else if f.sand >= 1.0 { [0.0; 2] } else { self.detail_at(face, a, b, dir, loc, &f, h, relief, spacing) };
        let [mine, up] = if f.sand > 0.0 {
            let ripple = f.ripple.map(f64::from);
            [mine * (1.0 - f.sand) + ripple[0], up * (1.0 - f.sand) + ripple[1]]
        } else {
            [mine, up]
        };
        // What the detail is worth after the ground's edits and canyons.
        let under = self.canyons.floor_under(dir);
        let finish = |g: f64| self.soft_ceiling(self.apply_edits(dir, g)).min(under);
        let whole = finish(h + mine);
        let own = if mine == 0.0 { 0.0 } else { whole - finish(h) };
        // Through the same edits and ceiling: under a ceiling that bends the ground, the bare
        // difference of the details stepped by metres between a level and the next.
        let parent = if up == mine { 0.0 } else { finish(h + up) - whole };
        // A dry canyon is steppe down to its floor, whatever the climate grid says in a corner.
        let dry = self.canyons.dryness(dir);
        if dry > 0.0 {
            f.moist += (f.moist.min(self.canyons.dry_moisture) - f.moist) * dry;
        }
        (whole, f, lf, floor, parent, own)
    }

    /// What the regions make of the ground before water cuts into it: their broad shapes.
    /// The calm country's ground: flatter than `full`, held on its side of the sea so the coasts
    /// stay where they were.
    fn calmed(&self, full: f64, damped: f64) -> f64 {
        let keep = 0.85 * (full - self.sea).abs();
        full - (full - damped).clamp(-keep, keep)
    }

    pub(crate) fn regional(&self, loc: Option<crate::regions::Loc>, g: f64) -> f64 {
        if loc.is_none() {
            return g;
        }
        let g = self.regions.broad(loc, g);
        match self.badlands_top() {
            Some(top) => self.regions.plateau(loc, g, top),
            None => g,
        }
    }

    /// The badlands plateau's height, with both pieces on.
    fn badlands_top(&self) -> Option<f64> {
        let spec = self.recipe.piece_data.badlands.as_ref().filter(|_| self.recipe.pieces.badlands && self.recipe.pieces.regions)?;
        let high = (self.sea + spec.top_over_sea_m).min(self.ceiling_m * 0.9);
        // Not so high above its river that the canyon gets deeper than the data says.
        Some(self.regions.canyon_floor().map_or(high, |floor| high.min(floor + spec.depth_m[1] - 40.0)))
    }

    /// The tallest terrain is planet data (ceilings first): above 70 % of `ceiling_m` the
    /// height bends towards it and never reaches it. Infinite = no ceiling.
    /// No water anywhere. `sea` stays the level heights are measured from.
    pub fn dry(&self) -> bool {
        self.cinder.is_some()
    }

    /// The sea's surface; far below everything on a dry planet.
    pub fn water_sea(&self) -> f64 {
        if self.dry() { f64::NEG_INFINITY } else { self.sea }
    }

    /// The sea level for what draws the planet (shore shading, the air's inner edge): below the
    /// lowest ground on a dry planet.
    pub fn drawn_sea(&self) -> f64 {
        if self.dry() { self.height_range.0.min(self.sea) - 20.0 } else { self.sea }
    }

    pub fn sea_m(&self) -> f64 {
        self.sea
    }

    pub fn soft_ceiling(&self, h: f64) -> f64 {
        let c = self.ceiling_m;
        // The room is written out: `1.0 - 0.7` is not `0.3` to the last bit, and the ground of a
        // planet without the piece must not move.
        let (share, rest) = self.recipe.alpine().map_or((0.7, 0.3), |a| (a.ceiling_knee, 1.0 - a.ceiling_knee));
        let (knee, room) = (share * c, rest * c);
        if h <= knee || !c.is_finite() { h } else { knee + room * ((h - knee) / room).tanh() }
    }

    pub fn base_height_ab(&self, face: usize, a: f64, b: f64, dir: V3) -> (f64, Fields) {
        let (h, f, _, _) = self.base_height_with(face, a, b, dir, self.stamp_height(dir).0, self.regions.locate(dir), [0.0; 2], None, &mut None);
        (h, f)
    }

    fn base_height_with(&self, face: usize, a: f64, b: f64, dir: V3, stamp_m: f64, loc: Option<crate::regions::Loc>, spacing: [f64; 2], broad: Option<&crate::lattice::Broad>, river: &mut Option<Carved>) -> (f64, Fields, f64, f64) {
        let f = broad.map_or_else(|| self.fields_on(dir, Some((face, a, b))), |x| x.f);
        let plates = self.plates_ab(face, a, b);
        let (lo, hi) = self.bands_split(self.p32(dir), &f, plates.0, broad.map(|x| x.band_warp));
        let split = self.river_idx.near(dir * self.radius);
        let (ridge_lo, ridge_hi) = self.relief_ridge(self.p32(dir), &f, plates, split);
        // Near a river the ridge comes in two parts, so that a valley can damp the upper one, and
        // "near" goes by the river index's cells. All that bends the ground therefore bends it
        // with the whole ridge, the upper part set aside again before the river's cut: else the
        // ground steps at the cells' edges. (With spike 17's pieces; the older planet as it was.)
        let pieces = &self.recipe.pieces;
        let seamless = pieces.coasts || pieces.dunes || pieces.borders || pieces.islands;
        let (hi, ridge_lo, aside) = if seamless { (hi, ridge_lo + ridge_hi, ridge_hi) } else { (hi + ridge_hi, ridge_lo, 0.0) };
        let massif = self.regions.weight_of(loc, crate::layout::Code::Mountains);
        let calm = self.regions.calm_of(loc, broad.map_or_else(|| self.regions.calm_noise(dir), |x| x.calm), plates.0);
        let calm = self.cinder.as_ref().map_or(calm, |c| calm.max(c.calm(dir)));
        let hi = hi * (1.0 - 0.75 * calm);
        let aside = aside * (1.0 - 0.92 * calm);
        let base = self.shape_offset(&f);
        let g = self.calmed(base + ridge_lo + stamp_m + lo, base + ridge_lo * (1.0 - 0.92 * calm) + stamp_m + lo * (1.0 - 0.85 * calm));
        let (g, keep, side, shore) = self.shore_ground(face, a, b, dir, loc, plates.0, Some((&f, plates)), self.regional(loc, g));
        let g = g + self.foot_rise(face, a, b, loc, g);
        let g = self.basin(dir, g);
        let mut f = f;
        f.coast = shore.map_or_else(|| self.coast_cover(face, a, b, dir), |x| Some(Self::cover_of(x.0, &x.1)));
        // Under a dune sea the fine ground is buried: the flats between the dunes are firm and even.
        let sand = self.sand(face, a, b, dir, spacing);
        f.sand = sand.cover;
        f.ripple = sand.ripple_m.map(|m| m as f32);
        if sand.cover > 0.0 {
            let mix = |a: f64, b: f64| a + (b - a) * sand.cover;
            f.moist = mix(f.moist, -0.75);
            f.temp = mix(f.temp, 0.9 + self.recipe.macro_.temperature.lapse_per_m / self.biome_scale * (g - self.sea).max(0.0));
            f.land = mix(f.land, -0.3);
            f.weird = mix(f.weird, 0.0);
            f.erosion = mix(f.erosion, 0.0);
        }
        let buried = 1.0 - 0.9 * sand.cover;
        let hi = hi * keep * buried;
        let g = g + self.carve_ab(face, a, b, 0.5 * massif);
        let (fine, floor) = self.regions.fine(loc, dir, g);
        let fine = fine * buried;
        // Fine relief and erosion must not make ponds and crumbs again: each side of the shore
        // stays on its side (lakes keep their floors).
        let (g, hi) = match side {
            Some((dist, share)) => {
                let at = g + hi + fine;
                let held = crate::coast::hold(at, self.sea, dist);
                // (The lake is asked only where the hold would move something.)
                if held == at || (dist >= 0.0 && self.lake_level_ab(face, a, b).is_some()) { (g, hi) } else { (g, hi + (held - at) * share) }
            }
            None => (g, hi),
        };
        let (g, hi) = (g - aside, hi + aside);
        // Cinder's large forms go on the finished ground: the water's bake never sees them.
        let forms = self.cinder.as_ref().map_or(0.0, |c| c.height(dir));
        if self.river_idx.is_empty() {
            let h = self.fjords(g + hi + fine, dir) + sand.dune_m + forms;
            // (Cinder's pans and dry valleys lie on top of all of it.)
            return (self.cinder.as_ref().map_or(h, |c| c.finish(dir, h)), f, floor, 1.0);
        }
        let c = self.river_idx.carve(self.rivers(), dir * self.radius, g);
        *river = Some(c);
        let h = self.fjords(c.ground + (hi + fine) * c.relief, dir) + sand.dune_m + forms;
        (self.cinder.as_ref().map_or(h, |x| x.finish(dir, h)), f, floor, c.relief)
    }

    /// The fjords' cut on the finished ground `h`.
    fn fjords(&self, h: f64, dir: V3) -> f64 {
        crate::coast::fjord_cut(&self.coarse.shore.fjords, h, self.sea, dir, self.radius)
    }

    /// The coasts' part of the ground: `g` bent to the shore, how much of the fine relief stays,
    /// and the distance to the shore with the coasts' share here. Regions keep their own shape to
    /// the water (the basalt wall at the sea).
    fn shore_ground(&self, face: usize, a: f64, b: f64, dir: V3, loc: Option<crate::regions::Loc>, chain: f64, rock: Option<(&Fields, (f64, f64))>, g: f64) -> (f64, f64, Option<(f64, f64)>, Option<(f64, crate::coast::Shore)>) {
        if self.coarse.shore.is_empty() {
            return (g, 1.0, None, None);
        }
        use crate::layout::Code;
        let own: f64 = if loc.is_some() { [Code::Mountains, Code::Needles, Code::Basalt, Code::Badlands].map(|c| self.regions.weight_of(loc, c)).iter().sum() } else { 0.0 };
        let share = 1.0 - own.min(1.0);
        if share <= 0.0 {
            return (g, 1.0, None, None);
        }
        let (dist, s) = self.shore_at(face, a, b, dir);
        let w = share * crate::coast::clean_share(g, self.sea, chain);
        let cliff = s.cliff;
        let bent = crate::coast::bend(g, self.sea, dist, cliff);
        let mut keep = crate::coast::keep(dist, cliff);
        let at = g + (bent - g) * w;
        let p = dir * self.radius;
        let sand = crate::coast::beach_presence(s.beach) * w;
        let at = crate::coast::beach(at, self.sea, dist, s.beach_m, sand, p);
        // Sand is smooth.
        keep *= 1.0 - 0.9 * sand * (1.0 - smoothstep(s.beach_m + 70.0, s.beach_m + 180.0, dist.abs()));
        let (_, steep) = crate::coast::cliff_form(s.cliff, s.behind_m);
        let at = if steep > 0.0 && (-250.0..800.0).contains(&dist) {
            let soft = rock.filter(|_| dist >= 0.0).map_or(0.0, |(f, plates)| smoothstep(0.3, 0.7, f64::from(self.rock_of(dir, f, plates)[crate::surface::rock::SEDIMENT])));
            // The face and its foot keep their shape.
            keep *= 1.0 - 0.7 * steep * (1.0 - smoothstep(60.0, 180.0, dist.abs()));
            at + (crate::coast::cliff(at, self.sea, &s, dist, soft, p) - at) * share
        } else {
            at
        };
        let at = at + (crate::coast::island(at, self.sea, dist, s.island_m, p) - at) * share;
        (at, 1.0 + (keep - 1.0) * w, Some((dist, w)), Some((dist, s)))
    }

    /// The shore field at a point, its distance with the outline's detail. Far from any shore
    /// one lookup, and the field's other values are zero.
    fn shore_at(&self, face: usize, a: f64, b: f64, dir: V3) -> (f64, crate::coast::Shore) {
        let smooth = self.coarse.shore.dist_at(face, a, b);
        if smooth.abs() >= 900.0 {
            // (A large island's middle lies farther in than that.)
            let island_m = if smooth > 0.0 { self.coarse.shore.island_at(face, a, b) } else { 0.0 };
            return (smooth, crate::coast::Shore { island_m, ..Default::default() });
        }
        let mut s = self.coarse.shore.at(face, a, b);
        let even = self.coarse.shore.smooth_at(face, a, b);
        let p = dir * self.radius;
        let dist = crate::coast::outline(even, p, s.beach, s.cliff);
        s.cove_m = even - dist;
        s.beach_m = if crate::coast::beach_presence(s.beach) > 0.0 { crate::coast::beach_width(p, s.exposure) } else { 0.0 };
        (dist, s)
    }

    /// The dune sea's sand at a point; nothing off the seas.
    fn sand(&self, face: usize, a: f64, b: f64, dir: V3, spacing: [f64; 2]) -> crate::dunes::Sand {
        if let Some(c) = &self.cinder {
            return c.laid.sand(dir, self.radius, c.spec().dunes.size, self.recipe.seed, spacing);
        }
        match self.coarse.dunes.at(face, a, b) {
            Some((inside, sea)) => crate::dunes::Shape::new(self.recipe.seed).sand(sea, inside, dir, self.radius, spacing),
            None => Default::default(),
        }
    }

    pub(crate) fn bare_sand_allows(&self, dir: V3) -> bool {
        let face = face_of(dir);
        let (a, b) = sphere_to_face_ab(face, dir);
        let sand = self.sand(face, a, b, dir, [0.0; 2]);
        if sand.cover <= 0.0 {
            return true;
        }
        let pick = crate::rivers::vnoise(dir * (self.radius / 9.0));
        pick > 2.0 * sand.cover - 1.0 || (sand.dune_m < 0.5 && pick > 0.55)
    }

    /// Picks the dune seas on the finished coarse ground, so no river has to run round them.
    fn lay_dunes(&mut self, threads: usize) {
        use crate::drainage::{MacroGrid, Mesh};
        let grid = MacroGrid::new(crate::dunes::GRID_N, self.radius, threads);
        let w = crate::dunes::GRID_N + 1;
        let at = |k: usize| {
            let (face, j, i) = (k / (w * w), (k / w) % w, k % w);
            let step = 2.0 / crate::dunes::GRID_N as f64;
            (face, -1.0 + i as f64 * step, -1.0 + j as f64 * step)
        };
        // Per node the height over the sea, and whether all but the slope allows sand.
        let ground: Vec<(f64, bool)> = {
            let this = &*self;
            par_map(grid.len(), |k| {
                if !grid.is_node(k) {
                    return (0.0, false);
                }
                let (face, a, b) = at(k);
                let dir = grid.dir(k);
                let (h, f) = this.base_height_ab(face, a, b, dir);
                let over = h - this.sea;
                let own = this.regions.locate(dir).is_some_and(|l| [crate::layout::Code::Mountains, crate::layout::Code::Needles, crate::layout::Code::Basalt, crate::layout::Code::Badlands].into_iter().any(|c| this.regions.weight_of(Some(l), c) > 0.0));
                let may = (3.0..220.0).contains(&over)
                    && f.moist < DUNE_DRY
                    && !own
                    && this.badlands.place(dir).weight <= 0.0
                    && this.canyons.dryness(dir) <= 0.0
                    && (this.coarse.shore.is_empty() || this.coarse.shore.dist_at(face, a, b) > 500.0)
                    && this.water_level_ab(face, a, b).is_none()
                    && this.island_site.is_none_or(|s| (s.dir - dir).length() * this.radius > s.apart_m + 900.0)
                    && this.places.iter().all(|p| (p.dir() - dir).length() * this.radius > p.site(0.0, this.radius).reach_m + 900.0);
                (over, may)
            })
        };
        // Off the wet rivers.
        let mut may: Vec<bool> = ground.iter().map(|g| g.1).collect();
        let (mut ring, mut far) = (Vec::new(), Vec::new());
        for r in self.coarse.rivers.iter().filter(|r| r.wet >= 1.0) {
            let face = face_of(r.dir);
            let (a, b) = sphere_to_face_ab(face, r.dir);
            let cell = |x: f64| (((x + 1.0) * 0.5 * (w - 1) as f64).round() as usize).min(w - 1);
            let v = (face * w + cell(b)) * w + cell(a);
            grid.neighbours(v, &mut ring);
            ring.push(v);
            for &u in &ring {
                grid.neighbours(u, &mut far);
                far.push(u);
                for &t in &far {
                    if may[t] && (grid.dir(t) - r.dir).length() * self.radius < DUNE_RIVER_M {
                        may[t] = false;
                    }
                }
            }
        }
        let mut near = Vec::new();
        let gentle: Vec<bool> = (0..grid.len())
            .map(|v| {
                if !may[v] || !grid.is_node(v) {
                    return false;
                }
                grid.neighbours(v, &mut near);
                near.iter().all(|&u| (ground[u].0 - ground[v].0).abs() < DUNE_SLOPE * grid.dist_m(u, v))
            })
            .collect();
        let Some(model) = &self.rain_model else { return };
        self.coarse.dunes = crate::dunes::select(&grid, &gentle, self.recipe.seed, |d| model.wind(d));
    }

    /// `Fields::coast` at a point.
    fn coast_cover(&self, face: usize, a: f64, b: f64, dir: V3) -> Option<(f64, f64)> {
        if self.coarse.shore.is_empty() {
            return None;
        }
        // (Most points are far from any shore and pay the one lookup.)
        let far = self.coarse.shore.dist_at(face, a, b);
        if far.abs() > 700.0 {
            return Some((0.0, 0.0));
        }
        let (dist, s) = self.shore_at(face, a, b, dir);
        Some(Self::cover_of(dist, &s))
    }

    fn cover_of(dist: f64, s: &crate::coast::Shore) -> (f64, f64) {
        let beach = crate::coast::beach_presence(s.beach) * (1.0 - smoothstep(s.beach_m + 40.0, s.beach_m + 75.0, dist));
        let foot = s.cliff * (1.0 - smoothstep(20.0, 70.0, dist.abs()));
        (beach, foot)
    }

    /// The noise ground alone (shape, stamps, bands) and the regions' broad shapes: what the
    /// drainage starts from.
    pub(crate) fn noise_height_ab(&self, face: usize, a: f64, b: f64) -> (f64, Fields) {
        let dir = cube_to_sphere(face, a, b);
        let f = self.fields_on(dir, Some((face, a, b)));
        let plates = self.plates_ab(face, a, b);
        let stamp = self.stamp_height(dir).0;
        let (ridge, lo) = (self.relief_ridge(self.p32(dir), &f, plates, true).0, self.bands_split(self.p32(dir), &f, plates.0, None).0);
        self.noise_ground(dir, f, plates.0, ridge, lo, stamp)
    }

    /// `noise_height_ab` from what is kept of the vertex.
    fn noise_height_bare(&self, face: usize, a: f64, b: f64, bare: &Bare) -> (f64, Fields) {
        if !self.bare_outlives_rain() {
            return self.noise_height_ab(face, a, b);
        }
        let dir = cube_to_sphere(face, a, b);
        // (Without the rain grid the moisture is the noise, which is kept.)
        let moist = match &self.rain_model {
            Some(_) if !self.coarse.rain.is_empty() => {
                let [x, y, z] = self.moist_point(self.p32(dir));
                self.n_moist.get_noise_3d(x, y, z)
            }
            _ => bare.moist,
        };
        let f = self.fields_from(dir, Some((face, a, b)), [bare.elev, bare.temp, moist, bare.land].map(f64::from), [bare.weird, bare.erosion].map(f64::from));
        self.noise_ground(dir, f, self.plates_ab(face, a, b).0, bare.ridge, bare.lo, bare.stamp)
    }

    /// The vertex's `Bare`, before the rain: `fields_at` and the coarse noise terms.
    fn bare_ab(&self, face: usize, a: f64, b: f64, dir: V3) -> Bare {
        let p = self.p32(dir);
        let (broad, shape) = (self.broad_noises(p), self.shape_noises(p));
        let f = self.fields_from(dir, Some((face, a, b)), broad, shape);
        // (Each came from an f32: nothing is lost.)
        let [elev, temp, moist, land] = broad.map(|v| v as f32);
        let [weird, erosion] = shape.map(|v| v as f32);
        let plates = self.plates_ab(face, a, b);
        let (ridge, lo) = (self.relief_ridge(p, &f, plates, true).0, self.bands_split(p, &f, plates.0, None).0);
        Bare { elev, temp, moist, land, weird, erosion, ridge, lo, stamp: self.stamp_height(dir).0 }
    }

    /// False if a recipe shapes the ground by moisture: the rain then changes what `Bare` keeps.
    fn bare_outlives_rain(&self) -> bool {
        let r = &self.recipe;
        let wet = |f: FieldName| f == FieldName::Moisture;
        !(wet(r.shape.offset.field) || wet(r.shape.stretch.field) || wet(r.shape.roughness.field))
            && r.relief.as_ref().is_none_or(|x| !(wet(x.flatness.field) || wet(x.ridge.field) || wet(x.land_gate.field)))
            && r.piece_data.plates.as_ref().is_none_or(|x| !wet(x.hills.field))
    }

    /// The noise ground from its terms: the calm country and the regions' broad shapes.
    fn noise_ground(&self, dir: V3, f: Fields, chain: f64, ridge: f64, lo: f64, stamp: f64) -> (f64, Fields) {
        let loc = self.regions.locate(dir);
        let calm = self.regions.calm(loc, dir, chain);
        let calm = self.cinder.as_ref().map_or(calm, |c| calm.max(c.calm(dir)));
        let base = self.shape_offset(&f);
        let g = self.calmed(base + ridge + stamp + lo, base + ridge * (1.0 - 0.92 * calm) + stamp + lo * (1.0 - 0.85 * calm));
        (self.basin(dir, self.regions.canyon_for_drainage(loc, self.regional(loc, g))), f)
    }

    pub fn base_height_at(&self, dir: V3) -> f64 {
        let d = dir.normalized();
        let face = face_of(d);
        let (a, b) = sphere_to_face_ab(face, d);
        self.base_height_ab(face, a, b, d).0
    }

    pub fn height_at(&self, dir: V3) -> f64 {
        let d = dir.normalized();
        let face = face_of(d);
        let (a, b) = sphere_to_face_ab(face, d);
        self.height_ab(face, a, b, d).0
    }

    pub fn temperature_at(&self, f: &Fields, h_above_sea: f64) -> f64 {
        f.temp - self.recipe.macro_.temperature.lapse_per_m / self.biome_scale * h_above_sea.max(0.0)
    }

    /// The biome row nearest to the point in parameter space: per row the sum of squared
    /// distances to its points or intervals over the axes it names, plus its offset. Ties go to
    /// the row listed first.
    pub fn biome_for(&self, h_above_sea: f64, f: &Fields, forced_landform: Option<f64>) -> u8 {
        self.biome_pair(h_above_sea, f, forced_landform).nearest
    }

    pub fn biome_pair(&self, h_above_sea: f64, f: &Fields, forced_landform: Option<f64>) -> BiomePair {
        // Dry: ground below the reference level is ground like any other, no shore and no seabed.
        let h_above_sea = if self.dry() { h_above_sea.max(0.2 * self.recipe.biome_space.height_scale_m * self.biome_scale) } else { h_above_sea };
        let temp = self.temperature_at(f, h_above_sea);
        let land = forced_landform.unwrap_or(f.land);
        let hs = (self.recipe.biome_space.height_scale_m * self.biome_scale).max(1e-6);
        let mut best = (f64::MAX, self.recipe.biomes[0].id);
        let mut second = best;
        for row in &self.recipe.biomes {
            let c = &row.climate;
            let mut d = row.offset;
            let mut height = c.height_above_sea;
            // With coasts the shore row goes by the shore field, and the seabed stays below.
            if let Some((beach, _)) = f.coast {
                if row.id == crate::coast::SEABED_BIOME && h_above_sea > 0.3 {
                    continue;
                }
                if row.id == crate::coast::BEACH_BIOME {
                    let x = 2.0 * (1.0 - beach) + (-h_above_sea).max(0.0) / 4.0 + (h_above_sea - crate::coast::BEACH_HEIGHT_M).max(0.0) / 4.0;
                    d += x * x;
                    height = None;
                }
            }
            for (r, v) in [(c.elevation, f.elev), (c.temperature, temp), (c.moisture, f.moist), (c.landform, land), (c.weirdness, f.weird), (c.erosion, f.erosion), (height, h_above_sea / hs)] {
                if let Some(r) = r {
                    let x = r.distance(v);
                    d += x * x;
                    // It only grows: out of the two nearest is out.
                    if d >= second.0 {
                        break;
                    }
                }
            }
            if d < best.0 {
                second = best;
                best = (d, row.id);
            } else if d < second.0 {
                second = (d, row.id);
            }
        }
        BiomePair::new(best.1, second.1, second.0 - best.0, self.recipe.biome_space.blend)
    }

    pub fn sample(&self, dir: V3) -> Sample {
        let d = dir.normalized();
        let face = face_of(d);
        let (a, b) = sphere_to_face_ab(face, d);
        let (h, f) = self.height_ab(face, a, b, d);
        let (sh, lf) = self.stamp_height(d);
        let ha = h - self.sea;
        Sample {
            height: h,
            height_above_sea: ha,
            sea: self.sea,
            biome: self.biome_for(ha, &f, lf) as i32,
            slope_deg: self.slope_deg(d),
            water_depth: self.water_depth_ab(face, a, b, h),
            temperature: self.temperature_at(&f, ha),
            moisture: f.moist,
            landform: lf.unwrap_or(f.land),
            weirdness: f.weird,
            macro_elevation: f.elev,
            stamp_height: sh,
        }
    }

    /// The slope of the ground at the unit direction `d`, from its heights 2 m around.
    pub(crate) fn slope_deg(&self, d: V3) -> f64 {
        let up = if d.y.abs() < 0.99 { v3(0.0, 1.0, 0.0) } else { v3(1.0, 0.0, 0.0) };
        let east = d.cross(up).normalized();
        let north = east.cross(d);
        let e = 2.0 / self.radius;
        let hh = |v: V3| self.height_at(v);
        let gx = (hh(d + east * e) - hh(d - east * e)) / 4.0;
        let gy = (hh(d + north * e) - hh(d - north * e)) / 4.0;
        gx.hypot(gy).atan().to_degrees()
    }

    /// Collision patch heights in a tangent frame: for each grid point (x, z) the height y
    /// where the vertical line through it meets the terrain,
    /// |C + xT + zB + y*up| = R + h(dir). Frame centre C = up * R. Row-major, z outer.
    pub fn patch_heights(&self, up: V3, t: V3, b: V3, n: usize) -> Vec<f32> {
        let r = self.radius;
        let c = up * r;
        let half = (n as f64 - 1.0) * 0.5;
        let mut out = Vec::with_capacity(n * n);
        for j in 0..n {
            let z = j as f64 - half;
            for i in 0..n {
                let x = i as f64 - half;
                let flat = c + t * x + b * z;
                // The fixed point y = f(y) starts from the ground beside it, run on by its
                // slope. A guess that is wrong by dy reads the ground x * dy / r to the side, so
                // near the patch's middle even a rough one will do: a little over one height per
                // point instead of three. Capped for ground that never settles.
                let at = out.len();
                let near = |back: usize| f64::from(out[at - back]);
                let mut y = match (i, j) {
                    (0, 0) => 0.0,
                    (0, _) => near(n),
                    (_, 0) => near(1),
                    _ => near(1) + near(n) - near(n + 1),
                };
                let settled_m = PATCH_SETTLED_M * r / x.hypot(z).max(1.0);
                for _ in 0..PATCH_MAX_STEPS {
                    let dir = (flat + up * y).normalized();
                    let surface = r + self.height_at(dir);
                    let next = (surface * surface - x * x - z * z).sqrt() - r;
                    let settled = (next - y).abs() < settled_m;
                    y = next;
                    if settled {
                        break;
                    }
                }
                out.push(y as f32);
            }
        }
        out
    }

    /// How much taller this planet's relief is than the one its looks were tuned on: the
    /// look's metres (snow line, rock strata) grow with it.
    pub fn look_scale(&self) -> f64 {
        self.biome_scale
    }

    /// The two biomes' palettes at a point; on a chain (piece 2) their ground and rock turn to
    /// the dark chain rock with height, without strata, and take the cap. One function for the
    /// chunks and the far map, so both agree.
    pub(crate) fn palettes_at(&self, pair: BiomePair, chain: f64, h_above_sea: f64) -> (Palette, Palette) {
        let (mut a, mut b) = (self.palette(pair.lo), self.palette(pair.hi));
        let Some(l) = self.recipe.piece_data.plates_look.filter(|_| self.plate_model.is_some()) else {
            return (a, b);
        };
        let smooth = |a: f64, b: f64, x: f64| {
            let t = ((x - a) / (b - a).max(1e-9)).clamp(0.0, 1.0);
            t * t * (3.0 - 2.0 * t)
        };
        let [lo, hi] = l.chain_rock_height_m.map(|m| m as f64 * self.biome_scale);
        let w = (smooth(0.08, 0.35, chain) * smooth(lo, hi, h_above_sea)) as f32;
        if w == 0.0 {
            return (a, b);
        }
        for p in [&mut a, &mut b] {
            p.ground = crate::look::lerp3(p.ground, l.chain_rock, w);
            p.rock = crate::look::lerp3(p.rock, l.chain_rock, w);
            p.strata *= 1.0 - w;
            p.cap += (1.0 - p.cap) * w;
        }
        (a, b)
    }

    pub fn palette(&self, id: u8) -> Palette {
        self.palettes[id as usize].clone()
    }

    pub fn biome_color(&self, id: u8) -> [f32; 3] {
        self.recipe.biomes.iter().find(|b| b.id == id).map(|b| b.color).unwrap_or([1.0, 0.0, 1.0])
    }

    pub fn sites_near(&self, dir: V3, radius_m: f64) -> Vec<&crate::site::Site> {
        let d = dir.normalized();
        self.sites.iter().filter(|s| self.radius * s.dir.dot(d).clamp(-1.0, 1.0).acos() <= radius_m + s.footprint_m).collect()
    }

    /// Coarse layer, sites, statistics. `threads` = 0 means all cores.
    pub fn bake(&mut self, threads: usize) -> BakeStats {
        self.bake_with(threads, None, true)
    }

    /// The coarse cache's key. With a terrain piece on it also holds the switches and the
    /// ceiling (the cached sites keep a ground height that the ceiling bends).
    pub fn cache_key(&self, places_hash: u64) -> u64 {
        let r = &self.recipe;
        let key = coarse::cache_key(r.source_hash, r.seed, self.radius, r.macro_.resolution, places_hash);
        let key = match r.pieces.bits() {
            0 => key,
            // (The dune seas keep away from the island group.)
            bits => coarse::fnv(&self.ceiling_m.to_bits().to_le_bytes(), coarse::fnv(&[bits, r.pieces.islands as u8], key)),
        };
        // (Not one of `bits`: its eight are taken, and the other planets keep their keys.)
        let key = if r.pieces.coasts { coarse::fnv(b"coasts", key) } else { key };
        let key = if r.pieces.dunes { coarse::fnv(b"dunes", key) } else { key };
        let key = if r.cinder.is_some() { coarse::fnv(b"cinder", key) } else { key };
        if r.pieces.borders { coarse::fnv(b"borders", key) } else { key }
    }

    /// `bake` with the coarse layer cached in `cache` (loaded when one fits, else baked and
    /// written), and `full_stats` = false skipping the statistics a game never reads (walks, the
    /// site coverage, the stamp features); the sea, the drainage and the sites stay.
    pub fn bake_with(&mut self, threads: usize, cache: Option<&Path>, full_stats: bool) -> BakeStats {
        let t_all = Instant::now();
        let threads = if threads == 0 { std::thread::available_parallelism().map(|n| n.get()).unwrap_or(1) } else { threads };
        let mut st = BakeStats { threads, ..Default::default() };
        let n = self.recipe.macro_.resolution;
        let w = n + 1;

        // The places' own heights are read off the ground without any limit, as in the first bake.
        self.rooms.clear();
        let t0 = Instant::now();
        let places_hash = coarse::fnv(format!("{:?}", self.places).as_bytes(), coarse::FNV_START);
        let key = self.cache_key(places_hash);
        let cached = cache.and_then(|d| Coarse::load(d, key)).filter(|c| c.n == n && c.plates.is_empty() == self.plate_model.is_none() && c.rain.is_empty() == self.rain_model.is_none() && c.shore.is_empty() != self.recipe.pieces.coasts && c.dunes.is_empty() != self.recipe.pieces.dunes && c.foot.is_empty() != self.recipe.pieces.borders && c.carve.len() == 6 * w * w && c.water.len() == 6 * w * w);
        if let Some(c) = cached {
            self.sea = c.sea;
            self.coarse = c;
            self.index_rivers();
            self.island_site = None;
            self.island_site = self.choose_island_site();
            st.coarse_from_cache = true;
            st.sea_level_m = self.sea;
        } else {
            self.bake_coarse(threads, &mut st);
            self.index_rivers();
            if self.recipe.pieces.dunes {
                let t = Instant::now();
                self.lay_dunes(threads);
                st.drainage_phases_ms.insert("9 dunes".into(), t.elapsed().as_secs_f64() * 1e3);
            }
            // The drainage measures a lake on the coarse ground; with the relief's detail on top
            // the deepest point lies a little higher or lower, so its depth is read off the full
            // ground.
            for i in 0..self.coarse.lakes.len() {
                let deep = self.base_height_at(self.coarse.lakes[i].deepest);
                self.coarse.lakes[i].depth_m = self.coarse.lakes[i].level_m - deep;
            }
        }
        // Cinder's pans, valleys and dune seas go by the finished ground. (Not cached: the
        // same from the same ground, and quick.)
        if let Some(mut c) = self.cinder.take() {
            let t = Instant::now();
            c.laid = Default::default();
            self.cinder = Some(c.clone());
            c.laid = crate::cinder_ground::lay(&c, self.recipe.seed as u64, self.radius, threads, |d| self.base_height_at(d));
            self.cinder = Some(c);
            st.drainage_phases_ms.insert("9 cinder".into(), t.elapsed().as_secs_f64() * 1e3);
        }
        st.coarse_ms = t0.elapsed().as_secs_f64() * 1e3;
        st.coarse_bytes = self.coarse.bytes();
        // Landing spots, levelled into the finished ground of the regions.
        if !self.regions.is_empty() {
            let mut laid = self.regions.clone();
            laid.lay_pads(|d| self.height_at(d), |d| self.water_within(d, 140.0));
            self.regions = laid;
        }

        let t0 = Instant::now();
        // The placement is the slowest part at a large radius: the cache keeps what it found.
        // Whether this bake learned something the cache does not hold yet.
        let fresh = self.coarse.sites.is_none() || self.coarse.formations.is_none() || self.coarse.ground.as_ref().is_none_or(|g| g.ceiling_m.to_bits() != self.ceiling_m.to_bits());
        let (sites, misses) = match self.coarse.sites.clone() {
            Some(c) => (self.restore_sites(&c), c.misses),
            None => {
                let (sites, misses, generated) = self.place_sites_v2();
                self.coarse.sites = Some(coarse::SiteCache { sites: generated, misses: misses.clone() });
                (sites, misses)
            }
        };
        self.sites = sites;
        self.index_sites();
        self.rooms = self.lay_rooms();
        st.quota_misses.extend(misses);
        if full_stats {
            self.site_stats(&mut st);
        }
        st.sites_ms = t0.elapsed().as_secs_f64() * 1e3;

        let t0 = Instant::now();
        if fresh {
            self.coarse.ground = Some(self.ground_stats(n, threads));
        }
        let ground = self.coarse.ground.as_ref().expect("taken above or cached");
        st.land_fraction_full = ground.land_fraction;
        st.mean_height_above_sea = ground.mean_m;
        st.min_height_above_sea = ground.min_m;
        st.max_height_above_sea = ground.max_m;
        let mut hr = (ground.min_m + self.sea, ground.max_m + self.sea);
        if !self.regions.is_empty() {
            hr.1 = hr.1.max(self.regions.top_m());
        }
        for row in &self.recipe.biomes {
            let share = ground.biomes.iter().find(|b| b.0 == row.id).map_or(0.0, |b| b.1);
            st.biome_area_share.insert(row.id.to_string(), share);
            if let Some(min) = row.min_share
                && share < min
            {
                st.quota_misses.push(format!("biome row {}: area share {:.2} % below its quota {:.2} %", row.id, share * 100.0, min * 100.0));
            }
        }
        if !self.badlands.is_empty() {
            hr.1 = hr.1.max(self.badlands.top_m + 20.0);
        }
        if let Some(c) = &self.cinder {
            let (deep, high) = c.range();
            // (Dunes on a crater's rim.)
            let high = high + 150.0;
            hr = (hr.0 + deep, hr.1 + high);
        }
        self.height_range = hr;
        if full_stats {
            self.feature_stats(&mut st);
            self.walk_stats(&mut st, threads);
        }
        st.stats_ms = t0.elapsed().as_secs_f64() * 1e3;

        self.baked = true;
        self.formations = match self.coarse.formations.take() {
            Some(f) if !fresh => f,
            _ => self.lay_formations(),
        };
        self.coarse.formations = Some(self.formations.clone());
        self.islands = self.lay_islands();
        if fresh
            && let Some(d) = cache
            && let Err(e) = self.coarse.save(d, key)
        {
            eprintln!("planet_core: coarse layer not cached in {}: {e}", d.display());
        }
        st.bake_ms = t_all.elapsed().as_secs_f64() * 1e3;
        st
    }

    /// The finished ground at every second vertex of the macro grid.
    fn ground_stats(&self, n: usize, threads: usize) -> coarse::GroundCache {
        let stride = 2usize;
        #[derive(Default)]
        struct Acc {
            w: f64,
            land: f64,
            hsum: f64,
            min: f64,
            max: f64,
            biomes: BTreeMap<u8, f64>,
        }
        let parts = par_rows(6 * (n / stride + 1), threads, |r0, r1| {
            let mut acc = Acc { min: f64::MAX, max: f64::MIN, ..Default::default() };
            let g = n / stride + 1;
            for row in r0..r1 {
                let (face, jj) = (row / g, row % g);
                let j = jj * stride;
                let b = -1.0 + j as f64 * 2.0 / n as f64;
                for ii in 0..g {
                    let a = -1.0 + (ii * stride) as f64 * 2.0 / n as f64;
                    let dir = cube_to_sphere(face, a, b);
                    let (h, f) = self.height_ab(face, a, b, dir);
                    let ha = h - self.sea;
                    let wgt = self.area_weight(face, a, b);
                    let lf = self.stamp_height(dir).1;
                    acc.w += wgt;
                    acc.hsum += wgt * ha;
                    if ha > 0.0 {
                        acc.land += wgt;
                    }
                    acc.min = acc.min.min(ha);
                    acc.max = acc.max.max(ha);
                    *acc.biomes.entry(self.biome_for(ha, &f, lf)).or_insert(0.0) += wgt;
                }
            }
            acc
        });
        let mut tot = Acc { min: f64::MAX, max: f64::MIN, ..Default::default() };
        for p in parts {
            tot.w += p.w;
            tot.land += p.land;
            tot.hsum += p.hsum;
            tot.min = tot.min.min(p.min);
            tot.max = tot.max.max(p.max);
            for (k, v) in p.biomes {
                *tot.biomes.entry(k).or_insert(0.0) += v;
            }
        }
        coarse::GroundCache {
            ceiling_m: self.ceiling_m,
            land_fraction: tot.land / tot.w,
            mean_m: tot.hsum / tot.w,
            min_m: tot.min,
            max_m: tot.max,
            biomes: tot.biomes.iter().map(|(&k, &v)| (k, v / tot.w)).collect(),
        }
    }

    /// `bake`, failing when a biome row misses its quota (`min_share`).
    pub fn bake_checked(&mut self, threads: usize) -> Result<BakeStats, String> {
        self.bake_checked_with(threads, None, true)
    }

    pub fn placement_error(&self) -> Option<&str> {
        self.placement_error.as_deref()
    }

    pub fn bake_checked_with(&mut self, threads: usize, cache: Option<&Path>, full_stats: bool) -> Result<BakeStats, String> {
        let st = self.bake_with(threads, cache, full_stats);
        if let Some(e) = &self.placement_error {
            return Err(format!("bake: {e}"));
        }
        if st.quota_misses.is_empty() { Ok(st) } else { Err(format!("bake: {}", st.quota_misses.join("; "))) }
    }

    fn index_rivers(&mut self) {
        let spacing = std::f64::consts::FRAC_PI_2 * self.radius / self.recipe.macro_.resolution as f64;
        let fill = self.recipe.drainage.as_ref().map_or(0.0, |d| d.river_fill);
        self.river_idx = crate::rivers::RiverIndex::build(&self.coarse.rivers, self.radius, spacing, fill, self.recipe.pieces.regions, self.recipe.pieces.coasts, self.sea);
        self.river_idx.banks = self.recipe.pieces.bits() != 0;
        self.canyons = Default::default();
        self.badlands = Default::default();
        self.regions = Default::default();
        let mut avoid: Vec<(V3, f64)> = self.places.iter().map(|p| (p.dir(), p.site(0.0, self.radius).reach_m)).collect();
        if let Some(spec) = self.recipe.piece_data.regions.clone().filter(|_| self.recipe.pieces.regions) {
            self.regions = crate::regions::Regions::build(&spec, self.coarse.layout.clone(), self.recipe.seed as u64, self.radius, self.sea, self.ceiling_m);
            avoid.extend(self.coarse.layout.spots.iter().map(|s| (s.centre, (s.area_m2 / std::f64::consts::PI).sqrt() * 1.3)));
        }
        if let Some(spec) = self.recipe.piece_data.badlands.clone().filter(|_| self.recipe.pieces.badlands) {
            if self.recipe.pieces.regions {
                self.badlands = self.canyon_on_rivers(&spec);
            } else {
                let nodes: Vec<V3> = self.coarse.rivers.iter().map(|r| r.dir).collect();
                self.badlands = crate::badlands::Badlands::build(&spec, self.recipe.seed as u64, self.radius, self.sea, self.ceiling_m, &Planetside(self), &nodes, &avoid);
                if !self.badlands.is_empty() {
                    avoid.push((self.badlands.centre, self.badlands.radius_m * 1.3));
                }
            }
        }
        let Some(spec) = self.recipe.piece_data.canyons.clone().filter(|_| self.recipe.pieces.canyons) else {
            if self.recipe.pieces.regions {
                self.drop_into_canyons();
            }
            return;
        };
        self.canyons = crate::canyons::Canyons::build(&spec, &self.coarse.rivers, &self.river_idx, self.radius, self.sea, &Planetside(self), &avoid);
        if self.recipe.pieces.regions {
            self.drop_into_canyons();
        }
    }

    /// The rivers as the ground sees them: on the canyon floors where there are canyons.
    pub fn rivers(&self) -> &[River] {
        if self.canyons.rivers.is_empty() { &self.coarse.rivers } else { &self.canyons.rivers }
    }

    /// The coarse global layer from recipe and seed: the sea level (an area-weighted percentile of
    /// the noise ground at the grid vertices), then the rivers and lakes of the drainage.
    /// The badlands canyon along the rivers the drainage sent through the plateau.
    fn canyon_on_rivers(&self, spec: &crate::recipe::BadlandsSpec) -> crate::badlands::Badlands {
        use crate::drainage::Mouth;
        let Some((spot, centre, radius)) = self.regions.spots(crate::layout::Code::Badlands).next() else { return Default::default() };
        let Some(top) = self.badlands_top() else { return Default::default() };
        let rivers = &self.coarse.rivers;
        let inside: Vec<bool> = rivers.iter().map(|r| self.regions.layout.at(r.dir).is_some_and(|(k, sd)| k == spot && sd > -900.0)).collect();
        // The main stem: the biggest river inside, up by its largest inflow and down to where
        // it leaves.
        let mut inflow: Vec<Vec<usize>> = vec![Vec::new(); rivers.len()];
        for (j, r) in rivers.iter().enumerate() {
            if let Mouth::River(i) = r.next {
                inflow[i as usize].push(j);
            }
        }
        let largest = |list: &[usize]| list.iter().copied().filter(|&j| inside[j]).max_by(|&a, &b| rivers[a].catchment_km2.total_cmp(&rivers[b].catchment_km2));
        // How far a way runs inside, from a vertex down.
        let down = |mut at: usize| {
            let mut line = vec![at];
            while let Mouth::River(j) = rivers[at].next {
                at = j as usize;
                if !inside[at] || line.len() > 600 {
                    break;
                }
                line.push(at);
            }
            line
        };
        // The main stem: the way through with the most water over the most ground.
        let worth = |line: &[usize]| line.iter().map(|&i| rivers[i].catchment_km2.sqrt()).sum::<f64>();
        let Some(main) = (0..rivers.len()).filter(|&i| inside[i] && !inflow[i].iter().any(|&j| inside[j])).map(down).max_by(|a, b| worth(a).total_cmp(&worth(b))) else { return Default::default() };
        let course = |nodes: &[usize]| -> Vec<(V3, f64, f64)> {
            nodes.iter().map(|&i| (self.river_point(i, 0.0), rivers[i].bed_m + rivers[i].depth_m, rivers[i].half_width_m)).collect()
        };
        let mut courses = vec![course(&main)];
        // Tributaries that run a while inside.
        for &m in &main {
            for &j in &inflow[m] {
                if main.contains(&j) || !inside[j] || courses.len() > 4 {
                    continue;
                }
                let mut side = vec![j, m];
                while let Some(u) = largest(&inflow[side[0]]) {
                    side.insert(0, u);
                }
                if side.len() > 10 {
                    courses.push(course(&side));
                }
            }
        }
        crate::badlands::Badlands::on_rivers(spec, self.recipe.seed as u64, self.radius, self.sea, top, centre, radius, &courses)
    }

    /// The drainage ends a river at its own shore; the drawn one swings round it by up to some
    /// hundred metres. Runs every mouth near sea level on, down the shore field, into deep water.
    fn open_mouths(&mut self) {
        use crate::drainage::Mouth;
        let (step, sea, radius) = (30.0, self.sea, self.radius);
        let dist = |d: V3| {
            let face = face_of(d);
            let (a, b) = sphere_to_face_ab(face, d);
            self.shore_at(face, a, b, d).0
        };
        let ends: Vec<(usize, V3)> = self
            .coarse
            .rivers
            .iter()
            .enumerate()
            .filter(|(_, r)| r.next == Mouth::Sea && r.level_m < sea + 4.0)
            .map(|(i, r)| {
                let mut to = r.to;
                // (A basin under the sea's level far inland is no mouth: nothing to run to.)
                let steps = if dist(to) < MOUTH_REACH_M { 30 } else { 0 };
                for _ in 0..steps {
                    if dist(to) < -MOUTH_OFFSHORE_M {
                        break;
                    }
                    let up = if to.y.abs() < 0.99 { v3(0.0, 1.0, 0.0) } else { v3(1.0, 0.0, 0.0) };
                    let (east, e) = (to.cross(up).normalized(), 20.0 / radius);
                    let north = east.cross(to);
                    let mut down = east * (dist(to - east * e) - dist(to + east * e)) + north * (dist(to - north * e) - dist(to + north * e));
                    // Flat field: straight on.
                    if down.length() < 1.0 {
                        down = to - r.dir;
                    }
                    let down = down - to * to.dot(down);
                    to = (to * radius + down.normalized() * step).normalized();
                }
                (i, to)
            })
            .collect();
        for (i, to) in ends {
            self.coarse.rivers[i].to = to;
        }
    }

    /// The biggest rivers part into two more arms before the sea.
    fn lay_deltas(&mut self) {
        use crate::drainage::Mouth;
        let rivers = &self.coarse.rivers;
        let mut mouths: Vec<usize> = (0..rivers.len()).filter(|&i| rivers[i].next == Mouth::Sea && rivers[i].catchment_km2 > 25.0).collect();
        mouths.sort_by(|&a, &b| rivers[b].catchment_km2.total_cmp(&rivers[a].catchment_km2));
        let mut arms = Vec::new();
        for &m in mouths.iter().take(5) {
            // The vertex two steps above the mouth is where the arms leave.
            let above = |i: usize| (0..rivers.len()).filter(|&j| rivers[j].next == Mouth::River(i as u32)).max_by(|&a, &b| rivers[a].catchment_km2.total_cmp(&rivers[b].catchment_km2));
            let Some(fork) = above(m).and_then(above) else { continue };
            let (from, end) = (rivers[fork].dir, rivers[m].to);
            let along = (end - from * from.dot(end)).normalized();
            let across = from.cross(along).normalized();
            let reach = self.radius * from.dot(end).clamp(-1.0, 1.0).acos() * 1.15;
            for side in [-1.0, 1.0] {
                let to = crate::look::walk(from, (along + across * (side * 0.75)).normalized(), reach, self.radius);
                if self.height_at_noise(to) < self.sea {
                    let r = &rivers[fork];
                    arms.push(River { dir: from, to, next: Mouth::Sea, half_width_m: r.half_width_m * 0.6, bed_m: r.bed_m.min(self.sea - 0.5), level_m: r.level_m, ..*r });
                }
            }
        }
        self.coarse.rivers.extend(arms);
    }

    /// The coarse ground at `dir`, before any river.
    fn height_at_noise(&self, dir: V3) -> f64 {
        let face = face_of(dir);
        let (a, b) = sphere_to_face_ab(face, dir);
        self.shore_ground(face, a, b, dir, self.regions.locate(dir), self.plates_ab(face, a, b).0, None, self.noise_height_ab(face, a, b).0).0
    }

    /// A river starts at the first grid node past its lake, so nothing would cut what rises
    /// between the two: the channel is laid on from the lake's last nodes to it.
    fn lay_outflows(&mut self, grid: &crate::drainage::MacroGrid, lakes: &[crate::drainage::LakeOut]) {
        use crate::drainage::{Mouth, NONE};
        for lake in lakes {
            if lake.outlet == NONE {
                continue;
            }
            let out = grid.dir(lake.outlet as usize);
            let Some(into) = self.coarse.rivers.iter().position(|r| r.dir.dot(out) > 1.0 - 1e-12) else { continue };
            let river = self.coarse.rivers[into].clone();
            let fill = self.recipe.drainage.as_ref().map_or(0.0, |d| d.river_fill as f64);
            // At the lake's level, and never uphill into the river.
            let level = (lake.level_m as f64).max(river.level_m);
            let bed = (level - river.depth_m * fill).max(river.bed_m);
            let mut next = into;
            for &v in lake.spill.iter().rev().take_while(|&&v| v != NONE) {
                let dir = grid.dir(v as usize);
                self.coarse.rivers.push(River { dir, bed_m: bed, level_m: level, next: Mouth::River(next as u32), to: self.coarse.rivers[next].dir, ..river.clone() });
                next = self.coarse.rivers.len() - 1;
            }
        }
    }

    /// Small lakes at the head of streams in the massifs, each drained by its stream.
    fn lay_tarns(&mut self, grid: &crate::drainage::MacroGrid) {
        use crate::drainage::{Mesh, Mouth};
        let n = self.recipe.macro_.resolution;
        let w = n + 1;
        let mut fed = vec![false; self.coarse.rivers.len()];
        for r in &self.coarse.rivers {
            if let Mouth::River(j) = r.next {
                fed[j as usize] = true;
            }
        }
        let mut taken: Vec<V3> = Vec::new();
        let mut nb = Vec::with_capacity(16);
        // Canonical node: (depth below the lake's level, level).
        let mut wet = std::collections::HashMap::<usize, (f32, f64)>::new();
        // A river's vertex is its node's direction to the bit: the first stream that starts at each.
        let bits = |d: V3| [d.x.to_bits(), d.y.to_bits(), d.z.to_bits()];
        let mut heads = std::collections::HashMap::<[u64; 3], usize>::new();
        for (i, r) in self.coarse.rivers.iter().enumerate() {
            if !fed[i] {
                heads.entry(bits(r.dir)).or_insert(i);
            }
        }
        for k in 0..6 * w * w {
            if !grid.is_node(k) {
                continue;
            }
            let dir = grid.dir(k);
            // A stream's first vertex, with no other water at it.
            // (The dot product also drops the nodes whose stored direction is short of unit length.)
            let Some(&at) = heads.get(&bits(dir)).filter(|_| dir.dot(dir) > 1.0 - 1e-12) else { continue };
            if self.regions.weight_of(self.regions.locate(dir), crate::layout::Code::Mountains) < 0.9 || taken.iter().any(|&t| self.radius * dir.dot(t).clamp(-1.0, 1.0).acos() < 900.0) {
                continue;
            }
            let level = self.coarse.rivers[at].level_m;
            taken.push(dir);
            grid.neighbours(k, &mut nb);
            wet.insert(k, (7.0, level));
            for &u in &nb {
                wet.entry(u).or_insert((1.5, level));
            }
            self.coarse.lakes.push(Lake { level_m: level, area_m2: grid.area_m2(k) * 3.0, depth_m: 7.0, deepest: dir, outlet: Some(dir) });
        }
        // Every entry of a node, on every face.
        let mut marked = vec![false; 6 * w * w];
        wet.keys().for_each(|&k| marked[k] = true);
        for e in 0..6 * w * w {
            if marked[grid.canon(e)] {
                let (depth, level) = wet[&grid.canon(e)];
                let h = self.height_at_noise(grid.dir(e)) + self.coarse.carve[e] as f64 * coarse::UNIT_M as f64;
                self.coarse.carve[e] = self.coarse.carve[e].saturating_add(coarse::quantize_carve((level - depth as f64 - h).min(0.0) as f32));
                self.coarse.water[e] = coarse::quantize_water(level as f32);
            }
        }
    }

    /// Water that crosses a canyon falls to its floor: the canyons are cut after the drainage
    /// has run, so they know ways it did not.
    fn drop_into_canyons(&mut self) {
        let list = self.rivers();
        // Judged along the drawn course, which leaves the drainage's vertex by up to a cell.
        let floors: Vec<Option<f64>> = par_map(list.len(), |i| {
            [0.0, 0.25, 0.5, 0.75, 1.0]
                .iter()
                .filter_map(|&t| {
                    let d = self.river_point(i, t);
                    let side = Some(self.canyons.cut(d, f64::MAX)).filter(|&z| z < f64::MAX);
                    [side, self.badlands.floor_at(d)].into_iter().flatten().min_by(f64::total_cmp)
                })
                .min_by(f64::total_cmp)
        });
        let rivers = if self.canyons.rivers.is_empty() { &mut self.coarse.rivers } else { &mut self.canyons.rivers };
        for (r, floor) in rivers.iter_mut().zip(floors) {
            if let Some(floor) = floor
                && floor < r.level_m
                && r.wet > 0.0
            {
                r.bed_m = r.bed_m.min(floor - r.depth_m);
                r.level_m = r.bed_m + 0.75 * r.depth_m * r.wet;
            }
        }
        settle(rivers);
    }

    fn bake_coarse(&mut self, threads: usize, st: &mut BakeStats) {
        let n = self.recipe.macro_.resolution;
        let w = n + 1;
        let t0 = Instant::now();
        self.regions = Default::default();
        self.badlands = Default::default();
        // The plates come first: the sea level and the drainage see their chains.
        self.coarse = Coarse::default();
        if let Some(model) = &self.plate_model {
            self.coarse.plates = PlateGrid::bake(model, n.min(PLATE_GRID), threads);
        }
        st.plates_ms = t0.elapsed().as_secs_f64() * 1e3;
        let parts = {
            let this = &*self;
            par_rows(6 * w, threads, |r0, r1| {
                let mut out = Vec::with_capacity((r1 - r0) * w);
                for row in r0..r1 {
                    let (face, j) = (row / w, row % w);
                    let b = -1.0 + j as f64 * 2.0 / n as f64;
                    for i in 0..w {
                        let a = -1.0 + i as f64 * 2.0 / n as f64;
                        let dir = cube_to_sphere(face, a, b);
                        let bare = this.bare_ab(face, a, b, dir);
                        let shape = this.shape_offset(&Fields { elev: bare.elev as f64, temp: this.temperature_noise(dir, f64::from(bare.temp)), moist: bare.moist as f64, land: bare.land as f64, weird: bare.weird as f64, erosion: bare.erosion as f64, coast: None, sand: 0.0, ripple: [0.0; 2] });
                        out.push((bare, (shape + bare.ridge + bare.stamp) as f32, this.area_weight(face, a, b) as f32));
                    }
                }
                out
            })
        };
        let mut pairs = Vec::with_capacity(6 * w * w);
        let mut bare = Vec::with_capacity(6 * w * w);
        // The wind needs the ground where it is, and sorting for the sea level loses that.
        let mut ground: Vec<Ground> = Vec::with_capacity(if self.rain_model.is_some() { 6 * w * w } else { 0 });
        for (vertex, height, weight) in parts.into_iter().flatten() {
            if self.rain_model.is_some() {
                ground.push(Ground { height, noise: vertex.moist });
            }
            pairs.push((height, weight));
            bare.push(vertex);
        }
        st.macro_ms = t0.elapsed().as_secs_f64() * 1e3;

        let t0 = Instant::now();
        // (Sums of `f32` weights in `f64` are exact, whatever their order.)
        let total: f64 = pairs.iter().map(|p| p.1 as f64).sum();
        // (With regions the calm country keeps every bit of land above the sea, and broad shapes
        // add some: less of it is asked for.)
        let asked = self.recipe.piece_data.regions.as_ref().filter(|_| self.recipe.pieces.regions).map_or(self.recipe.sea_level.land_fraction, |r| r.land_fraction);
        self.sea = height_at_weight(&pairs, total * (1.0 - asked));
        let above: f64 = pairs.iter().filter(|p| p.0 as f64 > self.sea).map(|p| p.1 as f64).sum();
        st.sea_level_m = self.sea;
        st.land_fraction_macro = above / total;
        drop(pairs);
        st.sea_ms = t0.elapsed().as_secs_f64() * 1e3;

        let t0 = Instant::now();
        let mut rain = match &self.rain_model {
            Some(model) => model.bake(&ground, n, n.min(RAIN_GRID), self.sea, threads),
            None => Default::default(),
        };
        st.rain_ms = t0.elapsed().as_secs_f64() * 1e3;
        let plates = std::mem::take(&mut self.coarse.plates);
        self.coarse = Coarse { n, sea: self.sea, carve: vec![0; 6 * w * w], water: vec![coarse::NO_WATER_RAW; 6 * w * w], plates, ..Default::default() };
        if self.recipe.pieces.regions {
            let t0 = Instant::now();
            self.coarse.rain = rain;
            self.lay_out_regions(threads, &bare);
            // The wind meets the regions' ground.
            if let Some(model) = &self.rain_model {
                let ground: Vec<Ground> = par_map(ground.len(), |k| {
                    let (row, i) = (k / w, k % w);
                    let dir = cube_to_sphere(row / w, -1.0 + i as f64 * 2.0 / n as f64, -1.0 + (row % w) as f64 * 2.0 / n as f64);
                    let height = self.regional(self.regions.locate(dir), ground[k].height as f64) as f32;
                    Ground { height, noise: ground[k].noise }
                });
                self.coarse.rain = model.bake(&ground, n, n.min(RAIN_GRID), self.sea, threads);
            }
            rain = std::mem::take(&mut self.coarse.rain);
            st.drainage_phases_ms.insert("0 regions".into(), t0.elapsed().as_secs_f64() * 1e3);
        }
        self.coarse.rain = rain;
        // The island group's basin is part of the ground the rivers find.
        self.island_site = None;
        self.island_site = self.choose_island_site();
        // rivers and lakes: cut into the noise ground before the sites look for space
        let t0 = Instant::now();
        if let Some(spec) = self.recipe.drainage.clone() {
            self.drain(&spec, &bare, threads, st);
        }
        st.drainage_ms = t0.elapsed().as_secs_f64() * 1e3;
    }

    /// Chooses where the regions lie, from the ground without them.
    fn lay_out_regions(&mut self, threads: usize, bare: &[Bare]) {
        use crate::drainage::{self, Mesh};
        use crate::layout::{Code, Land, Layout, Want, GRID};
        let Some(spec) = self.recipe.piece_data.regions.clone() else { return };
        let grid = drainage::MacroGrid::new(GRID, self.radius, threads);
        let w = GRID + 1;
        // The calm country is part of the ground the layout reads.
        self.regions = crate::regions::Regions::build(&spec, Default::default(), self.recipe.seed as u64, self.radius, self.sea, self.ceiling_m);
        let places: Vec<(V3, f64)> = self.places.iter().map(|p| (p.dir(), p.site(0.0, self.radius).reach_m + 1500.0)).collect();
        let parts = {
            let (this, grid, places) = (&*self, &grid, &places);
            par_rows(6 * w, threads, |r0, r1| {
                let mut out = Vec::with_capacity((r1 - r0) * w);
                for row in r0..r1 {
                    let (face, j) = (row / w, row % w);
                    let b = -1.0 + j as f64 * 2.0 / GRID as f64;
                    for i in 0..w {
                        if !grid.is_node(row * w + i) {
                            out.push(Land::default());
                            continue;
                        }
                        let a = -1.0 + i as f64 * 2.0 / GRID as f64;
                        let dir = cube_to_sphere(face, a, b);
                        // Every vertex of this grid is one of the macro grid's, when that is finer by a power of two.
                        let (h, f) = match this.recipe.macro_.resolution {
                            n if n.is_power_of_two() && n >= GRID => this.noise_height_bare(face, a, b, &bare[(face * (n + 1) + j * (n / GRID)) * (n + 1) + i * (n / GRID)]),
                            _ => this.noise_height_ab(face, a, b),
                        };
                        let (chain, rift) = this.plates_ab(face, a, b);
                        let taken = places.iter().any(|&(d, r)| this.radius * dir.dot(d).clamp(-1.0, 1.0).acos() < r);
                        out.push(Land { h: h - this.sea, chain, rift, moist: f.moist, flow: 0.0, taken });
                    }
                }
                out
            })
        };
        let mut lands: Vec<Land> = parts.into_iter().flatten().collect();
        let h: Vec<f32> = lands.iter().map(|l| (l.h + self.sea) as f32).collect();
        let rain: Vec<f32> = (0..grid.len()).map(|k| if grid.is_node(k) { grid.area_m2(k) as f32 } else { 0.0 }).collect();
        let sea_area = self.recipe.drainage.as_ref().map_or(0.0, |d| d.sea_min_area_km2 * 1e6);
        let sea = drainage::ocean(&grid, &h, self.sea as f32, sea_area);
        let routing = drainage::route(&grid, &h, &sea, &[]);
        let flow = drainage::accumulate(&routing, &rain);
        for (l, f) in lands.iter_mut().zip(flow) {
            l.flow = f as f64;
        }
        let want = |code, s: (usize, [f64; 2])| Want { code, count: s.0, area_km2: s.1 };
        let mut wants = vec![want(Code::Mountains, (spec.mountains.count, spec.mountains.area_km2))];
        if self.recipe.pieces.badlands {
            wants.push(want(Code::Badlands, (spec.badlands.count.min(1), spec.badlands.area_km2)));
        }
        wants.push(want(Code::Needles, (spec.needles.count, spec.needles.area_km2)));
        wants.push(want(Code::Basalt, (spec.basalt.count, spec.basalt.area_km2)));
        self.coarse.layout = Layout::grow(&grid, self.recipe.seed as u64, self.radius, &lands, &routing.rcv, &wants, spec.gap_m);
        self.regions = crate::regions::Regions::build(&spec, self.coarse.layout.clone(), self.recipe.seed as u64, self.radius, self.sea, self.ceiling_m);
    }

    fn drain(&mut self, spec: &DrainageSpec, bare: &[Bare], threads: usize, st: &mut BakeStats) {
        use crate::drainage::{self, Mesh, Mouth};
        let n = self.recipe.macro_.resolution;
        let w = n + 1;
        let t0 = Instant::now();
        let grid = drainage::MacroGrid::new(n, self.radius, threads);
        st.drainage_phases_ms.insert("0 grid".into(), t0.elapsed().as_secs_f64() * 1e3);
        let t0 = Instant::now();
        let (h0, rain) = {
            let (this, grid) = (&*self, &grid);
            let parts = par_rows(6 * w, threads, |r0, r1| {
                let mut h = Vec::with_capacity((r1 - r0) * w);
                let mut rain = Vec::with_capacity((r1 - r0) * w);
                for row in r0..r1 {
                    let (face, j) = (row / w, row % w);
                    let b = -1.0 + j as f64 * 2.0 / n as f64;
                    for i in 0..w {
                        let k = row * w + i;
                        if !grid.is_node(k) {
                            h.push(0.0);
                            rain.push(0.0);
                            continue;
                        }
                        let a = -1.0 + i as f64 * 2.0 / n as f64;
                        let (hh, f) = this.noise_height_bare(face, a, b, &bare[k]);
                        h.push(hh as f32);
                        rain.push((grid.area_m2(k) * (spec.rain_base + spec.rain_moisture_gain * f.moist).max(0.0)) as f32);
                    }
                }
                (h, rain)
            });
            let (mut h, mut rain) = (Vec::with_capacity(6 * w * w), Vec::with_capacity(6 * w * w));
            for (a, b) in parts {
                h.extend(a);
                rain.extend(b);
            }
            (h, rain)
        };
        st.drainage_phases_ms.insert("1 ground".into(), t0.elapsed().as_secs_f64() * 1e3);
        let h0 = if self.recipe.pieces.coasts { self.lay_coasts(&grid, h0, st) } else { h0 };
        let h0 = if self.recipe.pieces.borders { self.lay_feet(&grid, h0, threads, st) } else { h0 };
        // With valleys the drainage starts from the ground they are cut into.
        let cut = self.valley_ground(&grid, &h0);
        if cut.is_some() {
            st.drainage_phases_ms.insert("1 valleys".into(), t0.elapsed().as_secs_f64() * 1e3 - st.drainage_phases_ms["1 ground"]);
        }
        let d = drainage::drain(&grid, cut.as_deref().unwrap_or(&h0), &rain, self.sea as f32, spec);
        for (i, (name, ms)) in d.phases_ms.iter().enumerate() {
            st.drainage_phases_ms.insert(format!("{} {name}", i + 2), *ms);
        }
        for k in 0..6 * w * w {
            let c = grid.canon(k);
            // The grid keeps the erosion and the lakes; the rivers' cross-sections are polylines.
            let valley = cut.as_ref().map_or(0.0, |h| h[c] - h0[c]);
            // The island basin keeps its own floor: the erosion of the coarse grid would cut
            // it into blocks. Rivers and lakes still find it.
            let keep = if self.island_site.is_some() && grid.is_node(c) { 1.0 - self.basin_floor(grid.dir(c)) as f32 } else { 1.0 };
            self.coarse.carve[k] = coarse::quantize_carve((d.erosion[c] + valley) * keep);
            self.coarse.water[k] = coarse::quantize_water(d.lake_water[c]);
        }
        if self.recipe.pieces.regions {
            self.coarse.slope = slopes(&grid, self.radius, |v| h0[v] + self.coarse.carve[v] as f32 * coarse::UNIT_M, threads);
        }
        self.coarse.lakes = d
            .lakes
            .iter()
            .map(|l| Lake {
                level_m: l.level_m as f64,
                area_m2: l.area_m2,
                depth_m: l.depth_m as f64,
                deepest: grid.dir(l.deepest as usize),
                outlet: (l.outlet != drainage::NONE).then(|| grid.dir(l.outlet as usize)),
            })
            .collect();
        self.coarse.rivers = d
            .rivers
            .iter()
            .map(|r| {
                let dir = grid.dir(r.node as usize);
                River {
                    dir,
                    catchment_km2: r.catchment_m2 * 1e-6,
                    bed_m: r.bed_m as f64,
                    level_m: r.level_m as f64,
                    next: r.next,
                    to: if r.rcv == drainage::NONE { dir } else { grid.dir(r.rcv as usize) },
                    depth_m: r.depth_m as f64,
                    half_width_m: r.half_width_m as f64,
                    wet: 1.0,
                }
            })
            .collect();

        if self.recipe.pieces.regions {
            self.lay_deltas();
            if self.recipe.pieces.coasts {
                self.open_mouths();
            }
            self.lay_tarns(&grid);
            self.lay_outflows(&grid, &d.lakes);
        }

        let spacing = std::f64::consts::FRAC_PI_2 * self.radius / n as f64;
        st.river_nodes = d.rivers.len();
        st.river_length_km = d
            .rivers
            .iter()
            .map(|r| match r.next {
                Mouth::River(j) => grid.dist_m(r.node as usize, d.rivers[j as usize].node as usize),
                _ => spacing,
            })
            .sum::<f64>()
            * 1e-3
            + 0.0; // an empty float sum is -0.0
        st.rivers_to_sea = d.rivers.iter().filter(|r| r.next == Mouth::Sea).count();
        st.rivers_to_lake = d.rivers.iter().filter(|r| matches!(r.next, Mouth::Lake(_))).count();
        st.largest_catchment_km2 = d.max_catchment_m2 * 1e-6;
        st.longest_river_km = d.longest_river_m * 1e-3;
        st.longest_waterway_km = d.longest_waterway_m * 1e-3;
        st.lake_count = d.lakes.len();
        st.lake_area_share = d.lakes.iter().map(|l| l.area_m2).sum::<f64>() / (4.0 * std::f64::consts::PI * self.radius * self.radius);
        st.largest_lake_km2 = d.lakes.iter().map(|l| l.area_m2 * 1e-6).fold(0.0, f64::max);
        st.deepest_lake_m = d.lakes.iter().map(|l| l.depth_m as f64).fold(0.0, f64::max);
        st.erosion_max_m = d.erosion_max_m;
        st.erosion_mean_m = d.erosion_mean_m;
        st.carve_max_m = -d.carve.iter().copied().fold(0.0f32, f32::min) as f64;
    }

    /// The shore field from the ground without it, and that ground bent to it: the drainage
    /// runs on the cleaned map.
    fn lay_coasts(&mut self, grid: &crate::drainage::MacroGrid, h0: Vec<f32>, st: &mut BakeStats) -> Vec<f32> {
        use crate::drainage::Mesh;
        let t0 = Instant::now();
        let n = self.recipe.macro_.resolution;
        let w = n + 1;
        let shore = crate::coast::lay(grid, &h0, self.sea, self.radius, self.recipe.seed, &Planetside(self));
        self.coarse.shore = shore;
        let bent = par_map(h0.len(), |k| {
            if !grid.is_node(k) {
                return h0[k];
            }
            let (face, j, i) = (k / (w * w), (k / w) % w, k % w);
            let (a, b) = (-1.0 + i as f64 * 2.0 / n as f64, -1.0 + j as f64 * 2.0 / n as f64);
            let dir = cube_to_sphere(face, a, b);
            self.shore_ground(face, a, b, dir, self.regions.locate(dir), self.plates_ab(face, a, b).0, None, f64::from(h0[k])).0 as f32
        });
        let over: Vec<f32> = bent.iter().map(|&x| x - self.sea as f32).collect();
        self.coarse.shore.fjords = crate::coast::fjords(grid, &over, self.radius, &Planetside(self));
        // Before the drainage, so the water knows the arms of the sea.
        let fjords = &self.coarse.shore.fjords;
        let bent = par_map(bent.len(), |k| if grid.is_node(k) { crate::coast::fjord_cut(fjords, f64::from(bent[k]), self.sea, grid.dir(k), self.radius) as f32 } else { bent[k] });
        st.drainage_phases_ms.insert("1 coasts".into(), t0.elapsed().as_secs_f64() * 1e3);
        bent
    }

    /// The foothills in front of the chains' mountains, on the ground `h0`.
    fn lay_feet(&mut self, grid: &crate::drainage::MacroGrid, mut h0: Vec<f32>, threads: usize, st: &mut BakeStats) -> Vec<f32> {
        use crate::drainage::Mesh;
        let t0 = Instant::now();
        let n = self.recipe.macro_.resolution;
        let w = n + 1;
        let at = |k: usize| (k / (w * w), -1.0 + (k % w) as f64 * 2.0 / n as f64, -1.0 + ((k / w) % w) as f64 * 2.0 / n as f64);
        let mountain: Vec<bool> = par_map(grid.len(), |k| {
            let (face, a, b) = at(k);
            grid.is_node(k) && f64::from(h0[k]) - self.sea > crate::foot::MOUNTAIN_M && self.plates_ab(face, a, b).0 > crate::foot::MOUNTAIN_CHAIN
        });
        // Old worn ground: the bedrock no chain lifted and no sediment buries.
        let worn: Vec<f32> = par_map(grid.len(), |k| {
            if !grid.is_node(k) || !(0.0..450.0).contains(&(f64::from(h0[k]) - self.sea)) {
                return 0.0;
            }
            let (face, a, b) = at(k);
            let dir = cube_to_sphere(face, a, b);
            self.rock_of(dir, &self.fields_on(dir, Some((face, a, b))), self.plates_ab(face, a, b))[crate::surface::rock::GRANITE]
        });
        self.coarse.foot = crate::foot::FootGrid::lay(grid, n, &mountain, &worn, self.radius, self.recipe.seed);
        let rise = par_rows(grid.len(), threads, |r0, r1| {
            (r0..r1)
                .map(|k| {
                    if !grid.is_node(k) {
                        return 0.0;
                    }
                    let (face, a, b) = at(k);
                    let dir = cube_to_sphere(face, a, b);
                    self.foot_rise(face, a, b, self.regions.locate(dir), f64::from(h0[k])) as f32
                })
                .collect::<Vec<_>>()
        });
        for (h, r) in h0.iter_mut().zip(rise.into_iter().flatten()) {
            *h += r;
        }
        st.drainage_phases_ms.insert("1 feet".into(), t0.elapsed().as_secs_f64() * 1e3);
        h0
    }

    /// The `borders` piece's foothills on the ground `g`: none in the sea, by the shore, high up
    /// or in a region with its own shape.
    fn foot_rise(&self, face: usize, a: f64, b: f64, loc: Option<crate::regions::Loc>, g: f64) -> f64 {
        let over = g - self.sea;
        if self.coarse.foot.is_empty() || !(0.0..450.0).contains(&over) {
            return 0.0;
        }
        let hill = self.coarse.foot.rise_at(face, a, b);
        if hill <= 0.0 {
            return 0.0;
        }
        use crate::layout::Code;
        let own: f64 = [Code::Mountains, Code::Needles, Code::Basalt, Code::Badlands].into_iter().map(|c| self.regions.weight_of(loc, c)).sum();
        let shore = if self.coarse.shore.is_empty() { 1.0 } else { smoothstep(100.0, 900.0, self.coarse.shore.dist_at(face, a, b)) };
        hill * smoothstep(0.0, 25.0, over) * (1.0 - smoothstep(150.0, 450.0, over)) * shore * (1.0 - own.min(1.0))
    }

    /// The drainage's starting ground with the chains' valleys cut into it, when the piece is on.
    fn valley_ground(&self, grid: &crate::drainage::MacroGrid, h0: &[f32]) -> Option<Vec<f32>> {
        use crate::drainage::Mesh;
        let (spec, relief) = (self.recipe.piece_data.valleys.as_ref()?, self.recipe.relief.as_ref()?);
        if !self.recipe.pieces.valleys {
            return None;
        }
        let n = self.recipe.macro_.resolution;
        let w = n + 1;
        let chain: Vec<f32> = par_map(grid.len(), |k| {
            let (row, i) = (k / w, k % w);
            self.plates_ab(row / w, -1.0 + i as f64 * 2.0 / n as f64, -1.0 + (row % w) as f64 * 2.0 / n as f64).0 as f32
        });
        let k = relief.scale_at(self.radius);
        let spec = crate::recipe::ValleySpec { foot_m: spec.foot_m * k, max_step_m: spec.max_step_m * k, ..spec.clone() };
        let mut cut = crate::valleys::grow(grid, h0, &chain, self.sea as f32, &spec);
        // The massifs stand on uplift of their own, and their valleys cut into that.
        if let Some(regions) = self.recipe.piece_data.regions.as_ref().filter(|_| !self.regions.is_empty()) {
            let own = &regions.mountains.valleys;
            let massif: Vec<f32> = par_map(grid.len(), |k| {
                let (row, i) = (k / w, k % w);
                let dir = cube_to_sphere(row / w, -1.0 + i as f64 * 2.0 / n as f64, -1.0 + (row % w) as f64 * 2.0 / n as f64);
                self.regions.weight_of(self.regions.locate(dir), crate::layout::Code::Mountains) as f32
            });
            let own = crate::recipe::ValleySpec { foot_m: own.foot_m * k, max_step_m: own.max_step_m, ..own.clone() };
            cut = crate::valleys::grow(grid, &cut, &massif, self.sea as f32, &own);
        }
        Some(cut)
    }

    /// Area element of the cube-sphere mapping at (a, b), relative units.
    fn area_weight(&self, face: usize, a: f64, b: f64) -> f64 {
        let e = 1e-4;
        let da = cube_to_sphere(face, a + e, b) - cube_to_sphere(face, a - e, b);
        let db = cube_to_sphere(face, a, b + e) - cube_to_sphere(face, a, b - e);
        da.cross(db).length() / (4.0 * e * e)
    }

    /// Contiguous run (m) around the start point along a great circle where the
    /// height is below sea level, and the total span first-to-last below-sea sample.
    fn run_below_sea(&self, c: V3, t: V3, half_range_m: f64) -> (f64, f64) {
        let step = 5.0;
        let n = (half_range_m / step) as i32;
        let below = |k: i32| {
            let ang = k as f64 * step / self.radius;
            let d = c * ang.cos() + t * ang.sin();
            self.height_at(d) < self.sea
        };
        let mut run = 0.0;
        if below(0) {
            let (mut lo, mut hi) = (0, 0);
            while lo > -n && below(lo - 1) {
                lo -= 1;
            }
            while hi < n && below(hi + 1) {
                hi += 1;
            }
            run = (hi - lo + 1) as f64 * step;
        }
        let (mut first, mut last) = (i32::MAX, i32::MIN);
        for k in -n..=n {
            if below(k) {
                first = first.min(k);
                last = last.max(k);
            }
        }
        let span = if first <= last { (last - first + 1) as f64 * step } else { 0.0 };
        (run, span)
    }

    fn feature_stats(&self, st: &mut BakeStats) {
        st.landform_tries = self.landform_tries;
        for k in &self.recipe.landforms.kinds {
            st.landform_counts.insert(k.id.clone(), self.stamps.iter().filter(|s| s.kind == k.id).count());
        }
        let first = |name: &str| self.stamps.iter().find(|s| match (&s.shape, name) {
            (ShapeRt::Basin { .. }, "basin") | (ShapeRt::Plateau { .. }, "plateau") | (ShapeRt::Esc { .. }, "esc") => true,
            _ => false,
        });
        if let Some(s) = first("basin")
            && let ShapeRt::Basin { r, .. } = s.shape
        {
            let c = s.c;
            let t1 = c.cross(v3(0.0, 1.0, 0.0)).normalized();
            let t2 = c.cross(t1).normalized();
            st.basin_centre_height_above_sea = self.height_at(c) - self.sea;
            let (r1, s1) = self.run_below_sea(c, t1, r * 1.5);
            let (r2, s2) = self.run_below_sea(c, t2, r * 1.5);
            st.basin_run_through_centre_m = [r1, r2];
            st.basin_span_below_sea_m = [s1, s2];
        }
        if let Some(s) = first("plateau")
            && let ShapeRt::Plateau { r, .. } = s.shape
        {
            let c = s.c;
            st.plateau_stamp_height_m = self.stamp_height(c).0;
            let t1 = c.cross(v3(0.0, 1.0, 0.0)).normalized();
            let t2 = c.cross(t1);
            let (mut sum, mut cnt) = (0.0, 0.0);
            for ia in -5..=5 {
                for ib in -5..=5 {
                    let (x, y) = (ia as f64 * r * 0.1, ib as f64 * r * 0.1);
                    if x.hypot(y) <= r * 0.5 {
                        let d = (c + t1 * (x / self.radius) + t2 * (y / self.radius)).normalized();
                        sum += self.height_at(d) - self.sea;
                        cnt += 1.0;
                    }
                }
            }
            st.plateau_top_mean_above_sea_m = sum / cnt;
        }
        if let Some(s) = first("esc")
            && let ShapeRt::Esc { t, n, len, .. } = s.shape
        {
            let c = s.c;
            let off = 200.0 / self.radius;
            let step_at = |l: f64| {
                let base = c * (l / self.radius).cos() + t * (l / self.radius).sin();
                let hi = (base + n * off).normalized();
                let lo = (base - n * off).normalized();
                (self.stamp_height(hi).0 - self.stamp_height(lo).0, self.height_at(hi) - self.height_at(lo))
            };
            st.escarpment_stamp_step_m = step_at(0.0).0;
            let k = 11;
            st.escarpment_full_step_mean_m = (0..k).map(|i| step_at((i as f64 / (k - 1) as f64 - 0.5) * len * 0.6).1).sum::<f64>() / k as f64;
        }
    }

    fn walk_stats(&self, st: &mut BakeStats, threads: usize) {
        const WALKS: usize = 200;
        // One walk per index, its own random start (on land) and heading: parallel and the same
        // result for any thread count.
        let parts = par_rows(WALKS, threads, |i0, i1| {
            let mut out = Vec::with_capacity(i1 - i0);
            for i in i0..i1 {
                let mut rng = 0x5DEECE66Du64 ^ (self.recipe.seed as u64).wrapping_mul(0x9E3779B97F4A7C15) ^ (i as u64 + 1).wrapping_mul(0xBF58476D1CE4E5B9);
                let mut next = || {
                    rng ^= rng << 13;
                    rng ^= rng >> 7;
                    rng ^= rng << 17;
                    (rng >> 11) as f64 / (1u64 << 53) as f64
                };
                let d = loop {
                    let z = next() * 2.0 - 1.0;
                    let phi = next() * std::f64::consts::TAU;
                    let rr = (1.0 - z * z).sqrt();
                    let d = v3(rr * phi.cos(), z, rr * phi.sin());
                    if self.height_at(d) > self.sea {
                        break d;
                    }
                };
                let (e, n) = crate::look::tangent_frame(d);
                let a = next() * std::f64::consts::TAU;
                let t = e * a.cos() + n * a.sin();
                let mut seen: Vec<u8> = Vec::new();
                for k in 0..=54 {
                    let p = crate::look::walk(d, t, k as f64 * 10.0, self.radius);
                    let face = face_of(p);
                    let (a, b) = sphere_to_face_ab(face, p);
                    let (h, f) = self.height_ab(face, a, b, p);
                    let row = self.biome_for(h - self.sea, &f, self.stamp_height(p).1);
                    if !seen.contains(&row) {
                        seen.push(row);
                    }
                }
                out.push(seen.len());
            }
            out
        });
        let mut counts: Vec<usize> = parts.into_iter().flatten().collect();
        counts.sort();
        st.walks_two_biomes_share = counts.iter().filter(|c| **c >= 2).count() as f64 / WALKS as f64;
        st.walk_biomes_median = counts[WALKS / 2] as f64;
    }

    fn site_stats(&self, st: &mut BakeStats) {
        for k in &self.recipe.sites.kinds {
            st.site_kind_counts.insert(k.id.clone(), self.sites.iter().filter(|s| s.id == k.id).count());
        }
        st.landmark_count = self.sites.iter().filter(|s| s.category == SiteCategory::Landmark).count();
        // Gaps between sites proper (not landmarks or finds).
        let sites: Vec<V3> = self.sites.iter().filter(|s| s.category == SiteCategory::Site).map(|s| s.dir).collect();
        let n = sites.len();
        st.site_count = n;
        if n < 2 {
            return;
        }
        let dist = |a: &V3, b: &V3| self.radius * a.dot(*b).clamp(-1.0, 1.0).acos();
        let mut min_pair = f64::MAX;
        let (mut sum, mut max) = (0.0, 0.0f64);
        let mut nns = Vec::with_capacity(n);
        for (i, a) in sites.iter().enumerate() {
            let mut nn = f64::MAX;
            for (j, b) in sites.iter().enumerate() {
                if i != j {
                    let d = dist(a, b);
                    nn = nn.min(d);
                    min_pair = min_pair.min(d);
                }
            }
            sum += nn;
            max = max.max(nn);
            nns.push(nn);
        }
        nns.sort_by(f64::total_cmp);
        st.site_median_nn_m = nns[n / 2];
        let mut rng = 0x243F6A8885A308D3u64 ^ (self.recipe.seed as u64);
        let mut next = || {
            rng ^= rng << 13;
            rng ^= rng >> 7;
            rng ^= rng << 17;
            (rng >> 11) as f64 / (1u64 << 53) as f64
        };
        let mut cover = Vec::with_capacity(20_000);
        while cover.len() < 20_000 {
            let z = next() * 2.0 - 1.0;
            let phi = next() * std::f64::consts::TAU;
            let rr = (1.0 - z * z).sqrt();
            let d = v3(rr * phi.cos(), z, rr * phi.sin());
            // Land by the macro height (cheap; the sea level is the macro percentile).
            let f = self.fields_at(d);
            let face = face_of(d);
            let (a, b) = sphere_to_face_ab(face, d);
            if self.shape_offset(&f) + self.relief_ridge(self.p32(d), &f, self.plates_ab(face, a, b), true).0 + self.stamp_height(d).0 <= self.sea {
                continue;
            }
            cover.push(sites.iter().map(|s| dist(s, &d)).fold(f64::MAX, f64::min));
        }
        cover.sort_by(f64::total_cmp);
        st.site_cover_worst_m = cover[cover.len() - 1];
        st.site_cover_median_m = cover[cover.len() / 2];
        st.site_min_pair_m = min_pair;
        st.site_mean_nn_m = sum / n as f64;
        st.site_max_nn_m = max;
    }
}

/// What the choice of canyon courses reads: the planet before its canyons.
struct Planetside<'a>(&'a Planet);

impl crate::coast::Land for Planetside<'_> {
    fn wind(&self, d: V3) -> V3 {
        self.0.rain_model.as_ref().map_or(v3(0.0, 0.0, 0.0), |m| m.wind(d))
    }
    fn chain_hard_fjord(&self, d: V3, behind_m: f64) -> (f64, f64, f64) {
        let face = face_of(d);
        let (a, b) = sphere_to_face_ab(face, d);
        let plates = self.0.plates_ab(face, a, b);
        let f = self.0.fields_on(d, Some((face, a, b)));
        let rock = self.0.rock_of(d, &f, plates);
        let hard = 1.0 - f64::from(rock[crate::surface::rock::SEDIMENT]);
        // Cold and wet enough for ice to have dug the valleys.
        // (The land behind is higher and colder than the shore.)
        let temp = self.0.temperature_at(&f, behind_m);
        let cold_wet = (1.0 - smoothstep(0.45, 0.85, temp)) * smoothstep(-0.35, 0.1, f.moist);
        (plates.0, hard, cold_wet)
    }
}

impl crate::canyons::Land for Planetside<'_> {
    fn ground(&self, dir: V3) -> f64 {
        self.0.soft_ceiling(self.0.base_height_at(dir))
    }

    fn moisture(&self, dir: V3) -> f64 {
        self.0.fields_at(dir).moist
    }

    fn rift(&self, dir: V3) -> f64 {
        let face = face_of(dir);
        let (a, b) = sphere_to_face_ab(face, dir);
        self.0.plates_ab(face, a, b).1
    }
}

impl crate::badlands::Country for Planetside<'_> {
    fn ground(&self, dir: V3) -> f64 {
        crate::canyons::Land::ground(self, dir)
    }

    fn moisture(&self, dir: V3) -> f64 {
        crate::canyons::Land::moisture(self, dir)
    }

    fn plates(&self, dir: V3) -> (f64, f64) {
        let face = face_of(dir);
        let (a, b) = sphere_to_face_ab(face, dir);
        self.0.plates_ab(face, a, b)
    }

    fn lake(&self, dir: V3) -> bool {
        let face = face_of(dir);
        let (a, b) = sphere_to_face_ab(face, dir);
        self.0.lake_level_ab(face, a, b).is_some()
    }
}

#[cfg(test)]
mod grid_tests {
    use super::*;

    #[test]
    fn the_grids_give_the_linear_scan_s_heights() {
        let text = include_str!("../../../content/planet/hearth.json").replace("\"resolution\": 512", "\"resolution\": 64");
        let mut p = Planet::new(Recipe::for_planet(&text, 1337, 8000.0).unwrap());
        p.bake_with(0, None, false);
        assert!(p.stamps.len() > 5 && p.sites.len() > 20);
        let mut rng = 0x9E3779B97F4A7C15u64;
        let mut next = || {
            rng ^= rng << 13;
            rng ^= rng >> 7;
            rng ^= rng << 17;
            (rng >> 11) as f64 / (1u64 << 53) as f64
        };
        let mut near_site = 0;
        for k in 0..4000 {
            let d = match k % 4 {
                0 => p.stamps[(next() * p.stamps.len() as f64) as usize].c,
                1 => p.sites[(next() * p.sites.len() as f64) as usize].dir,
                _ => {
                    let z = next() * 2.0 - 1.0;
                    let phi = next() * std::f64::consts::TAU;
                    let r = (1.0 - z * z).sqrt();
                    v3(r * phi.cos(), z, r * phi.sin())
                }
            };
            let d = if k % 4 < 2 { crate::look::walk(d, crate::look::tangent_frame(d).0, next() * 300.0, p.radius) } else { d };
            let (mut h, mut lf) = (0.0, None);
            for s in &p.stamps {
                let (dh, w) = s.height(d, p.radius);
                h += dh;
                if w > 0.5 && s.landform.is_some() {
                    lf = s.landform;
                }
            }
            assert_eq!((h, lf), p.stamp_height(d), "stamps at {d:?}");
            let mut linear = 5.0;
            for s in &p.sites {
                if d.dot(s.dir) > s.cos_reach {
                    near_site += 1;
                }
                linear = p.apply_edits_one(s, d, linear);
            }
            assert_eq!(linear, p.apply_edits(d, 5.0), "site edits at {d:?}");
        }
        assert!(near_site > 30, "the test reaches sites: {near_site}");
    }
}

/// The nearest two biome rows at a point, in a fixed order (`lo` < `hi` by id) so the pair
/// interpolates between mesh vertices, and the share of `hi`: 0.5 on the border, 0 or 1 at the
/// band's edge and beyond. The drawn border is where the interpolated share crosses 0.5.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct BiomePair {
    pub nearest: u8,
    pub lo: u8,
    pub hi: u8,
    pub hi_share: f32,
}

impl BiomePair {
    /// From the nearest and second rows and the second's extra squared distance (`margin`).
    pub fn new(nearest: u8, second: u8, margin: f64, band: f64) -> Self {
        // The second's share: 0.5 on the border, 0 at the band's edge.
        let s = if band <= 0.0 || nearest == second { 0.0 } else { 0.5 * (1.0 - smoothstep(0.0, band, margin)) };
        let (lo, hi) = (nearest.min(second), nearest.max(second));
        let hi_share = if nearest == hi { 1.0 - s } else { s };
        BiomePair { nearest, lo, hi, hi_share: hi_share as f32 }
    }
}

#[cfg(test)]
mod biome_pair_tests {
    use super::BiomePair;

    #[test]
    fn the_share_is_half_on_the_border_and_whole_beyond_the_band() {
        // Nearest 3, second 7: the pair is (3, 7) whichever is nearer.
        let on = BiomePair::new(3, 7, 0.0, 0.02);
        assert_eq!((on.lo, on.hi, on.hi_share), (3, 7, 0.5));
        let beyond = BiomePair::new(3, 7, 0.05, 0.02);
        assert_eq!((beyond.nearest, beyond.hi_share), (3, 0.0));
        let swapped = BiomePair::new(7, 3, 0.05, 0.02);
        assert_eq!((swapped.lo, swapped.hi, swapped.hi_share), (3, 7, 1.0));
        let inside = BiomePair::new(7, 3, 0.01, 0.02);
        assert!(inside.hi_share > 0.5 && inside.hi_share < 1.0, "{inside:?}");
        assert_eq!(BiomePair::new(3, 7, 0.0, 0.0).hi_share, 0.0, "band 0: hard borders");
    }
}
