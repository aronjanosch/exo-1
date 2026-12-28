//! The recipe is data (`content/planet/<id>.json`, one per planet): no code, no expressions.
//! Unknown fields are rejected.
use serde::Deserialize;
use std::collections::{BTreeMap, HashMap};

#[derive(Deserialize, Clone, Copy, Debug)]
#[serde(rename_all = "lowercase")]
pub enum Fractal {
    None,
    Fbm,
    Ridged,
}

#[derive(Deserialize, Clone, Debug)]
#[serde(deny_unknown_fields)]
pub struct NoiseSpec {
    pub seed_offset: i32,
    /// Absolute frequency (per metre). Either this or `wavelength_radii` is given.
    #[serde(default)]
    pub frequency: f32,
    /// Wavelength in planet radii: the frequency becomes 1 / (wavelength_radii * radius),
    /// so the features scale with the planet. Set once by `Recipe::for_planet`.
    #[serde(default)]
    pub wavelength_radii: Option<f32>,
    pub fractal: Fractal,
    pub octaves: i32,
}

impl NoiseSpec {
    /// The frequency from the wavelength in radii, if one is given: the radii are `length_m` long
    /// (the planet's radius for the macro fields).
    pub fn resolve(&mut self, length_m: f64) {
        if let Some(wl) = self.wavelength_radii {
            self.frequency = (1.0 / (wl as f64 * length_m)) as f32;
        }
    }
}

#[derive(Deserialize, Clone, Debug)]
#[serde(deny_unknown_fields)]
pub struct Elevation {
    pub noise: NoiseSpec,
}
#[derive(Deserialize, Clone, Debug)]
#[serde(deny_unknown_fields)]
pub struct Moisture {
    pub noise: NoiseSpec,
}
#[derive(Deserialize, Clone, Debug)]
#[serde(deny_unknown_fields)]
pub struct Temperature {
    pub noise: NoiseSpec,
    pub base: f64,
    pub latitude_gain: f64,
    pub noise_gain: f64,
    /// Temperature drop per metre above sea level (applied per vertex).
    pub lapse_per_m: f64,
}
#[derive(Deserialize, Clone, Debug)]
#[serde(deny_unknown_fields)]
pub struct Landform {
    pub noise: NoiseSpec,
}
#[derive(Deserialize, Clone, Debug)]
#[serde(deny_unknown_fields)]
pub struct Weirdness {
    pub noise: NoiseSpec,
}
#[derive(Deserialize, Clone, Debug)]
#[serde(deny_unknown_fields)]
pub struct MacroSpec {
    pub resolution: usize,
    pub elevation: Elevation,
    pub moisture: Moisture,
    pub temperature: Temperature,
    pub landform: Landform,
    /// Variants: odd places where this field is high.
    pub weirdness: Weirdness,
    /// Erosion: how rugged the ground is, 1 rugged .. -1 smooth. Needed by `relief`.
    #[serde(default)]
    pub erosion: Option<Elevation>,
}

/// One of the shared macro fields. All are about -1..1 except temperature (its own scale).
#[derive(Deserialize, Clone, Copy, Debug, PartialEq)]
#[serde(rename_all = "snake_case")]
pub enum FieldName {
    Elevation,
    Temperature,
    Moisture,
    Landform,
    Weirdness,
    Erosion,
    /// Peaks and valleys, derived from weirdness: 1 - |3|W| - 2|, -1..1.
    Peaks,
}

/// Piecewise linear map from a field to a value; clamped at both ends.
#[derive(Deserialize, Clone, Debug)]
#[serde(deny_unknown_fields)]
pub struct Spline {
    pub field: FieldName,
    pub points: Vec<[f64; 2]>,
}

impl Spline {
    pub fn eval(&self, x: f64) -> f64 {
        let p = &self.points;
        if x <= p[0][0] {
            return p[0][1];
        }
        for w in p.windows(2) {
            if x <= w[1][0] {
                let t = (x - w[0][0]) / (w[1][0] - w[0][0]).max(1e-12);
                return w[0][1] + (w[1][1] - w[0][1]) * t;
            }
        }
        p[p.len() - 1][1]
    }
}

/// How the shared fields shape the ground: a height offset, a vertical stretch of the
/// bands marked `stretch`, a roughness of the bands marked `roughness`. Biomes read the same
/// fields, so a mountain biome and a mountain shape come together.
#[derive(Deserialize, Clone, Debug)]
#[serde(deny_unknown_fields)]
pub struct Shape {
    pub offset: Spline,
    pub stretch: Spline,
    pub roughness: Spline,
}

#[derive(Deserialize, Clone, Copy, Debug, Default, PartialEq)]
#[serde(rename_all = "lowercase")]
pub enum BandScale {
    #[default]
    None,
    Stretch,
    Roughness,
}

#[derive(Deserialize, Clone, Debug)]
#[serde(deny_unknown_fields)]
pub struct Warp {
    pub seed_offset: i32,
    #[serde(default)]
    pub frequency: f32,
    #[serde(default)]
    pub wavelength_radii: Option<f32>,
    pub amplitude: f64,
}
#[derive(Deserialize, Clone, Debug)]
#[serde(deny_unknown_fields)]
pub struct Band {
    pub name: String,
    pub amplitude: f64,
    pub noise: NoiseSpec,
    #[serde(default)]
    pub warp: Option<Warp>,
    #[serde(default)]
    pub scale: BandScale,
    /// With `relief`: a detail band, metres scale, kept and multiplied by the flatness.
    /// The other bands are the large-scale ground and are dropped when `relief` is given.
    #[serde(default)]
    pub detail: bool,
}

/// The relief of a planet (draft "terrain v2" section 3): the ground from continentalness
/// (metres), flattened by erosion, plus ridged mountains on the peaks and valleys of weirdness
/// and gated to land. Each spline gives metres or a factor, linear between points.
#[derive(Deserialize, Clone, Debug)]
#[serde(deny_unknown_fields)]
pub struct Relief {
    /// Field `elevation` (continentalness) -> metres above the base radius.
    pub continent: Spline,
    /// Field `erosion` -> factor 0..1 on the ridges and the detail bands.
    pub flatness: Spline,
    /// Field `peaks` -> metres of ridge height.
    pub ridge: Spline,
    /// Field `elevation` -> factor 0..1 on the ridges: none in the sea.
    pub land_gate: Spline,
    /// The ridged fBm of the mountains: 0..1 on the ridge spline's metres.
    pub ridge_noise: NoiseSpec,
    /// Domain warp of the ridge noise (metres).
    #[serde(default)]
    pub ridge_warp: Option<Warp>,
    /// The radius (m) at which the metres above are as written. Other radii scale every metre
    /// by radius / this: the ground grows with the planet, as the ceilings do.
    #[serde(default = "default_relief_radius")]
    pub radius_m: f64,
    /// Exponent k of the scale: the metres are multiplied by (radius / radius_m)^k (TODO(initiator):
    /// 1 = linear; 0.5 keeps the 5 km planets near their old relief, see #221).
    #[serde(default = "default_scale_exponent")]
    pub scale_exponent: f64,
    /// Exponent of the lake depth's scale; missing = `scale_exponent` (TODO(initiator): lakes
    /// and relief may scale differently, see #221).
    #[serde(default)]
    pub lake_scale_exponent: Option<f64>,
    /// Landforms keep their metres on every planet: the scale is the one of this radius (m),
    /// whatever the planet's. Missing: the planet's own radius.
    #[serde(default)]
    pub fixed_radius_m: Option<f64>,
}

impl Relief {
    /// The factor on the metres of the relief and on its wavelengths at this radius.
    pub fn scale_at(&self, radius: f64) -> f64 {
        (self.fixed_radius_m.unwrap_or(radius) / self.radius_m).powf(self.scale_exponent)
    }

    pub fn lake_scale_at(&self, radius: f64) -> f64 {
        (self.fixed_radius_m.unwrap_or(radius) / self.radius_m).powf(self.lake_scale_exponent.unwrap_or(self.scale_exponent))
    }
}

fn default_relief_radius() -> f64 {
    100_000.0
}

fn default_scale_exponent() -> f64 {
    1.0
}

/// The terrain pieces of spike 15 that are switched on (`--terrain-pieces=relief`). All off is the
/// recipe's own planet. They are part of the coarse cache key (`Planet::cache_key`).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Pieces {
    pub relief: bool,
    /// Needs `relief`.
    pub plates: bool,
    /// Needs `plates`.
    pub rain: bool,
    /// Valleys cut into the chains. Needs `plates`.
    pub valleys: bool,
    /// Higher, sharper chains under a higher ceiling. Needs `valleys`.
    pub alpine: bool,
    /// Canyons along river courses through high dry ground. Needs `rain`.
    pub canyons: bool,
    /// One hand-made region with a great canyon (`badlands.rs`). Needs `rain`.
    pub badlands: bool,
    /// Regions with their own shape and rock (`regions.rs`). Needs `plates` and `rain`.
    pub regions: bool,
    /// Coasts (`coast.rs`): a cleaned map, a shore field and coast types. Needs `rain`.
    pub coasts: bool,
    /// Spike 17, piece 3: the dune sea. Not one of `bits`, as `coasts`.
    pub dunes: bool,
    /// Spike 17, piece 4: living borders and mountain feet. Not one of `bits`, as `coasts`.
    pub borders: bool,
    /// Spike 17, piece 5: floating islands (`islands.rs`). Models over the ground; no terrain.
    pub islands: bool,
    /// Spike 17, piece 6: the large forms of a dry world (`cinder.rs`). Only a recipe with data
    /// for it changes.
    pub cinder: bool,
    /// Far relief maps. Needs no other piece. View only, so it is not part of `bits`.
    pub farmap: bool,
}

impl Pieces {
    /// A comma list of piece names; empty = none.
    pub fn parse(s: &str) -> Result<Pieces, String> {
        let mut p = Pieces::default();
        for name in s.split(',').map(str::trim).filter(|n| !n.is_empty()) {
            match name {
                "relief" => p.relief = true,
                "plates" => p.plates = true,
                "rain" => p.rain = true,
                "valleys" => p.valleys = true,
                "alpine" => p.alpine = true,
                "canyons" => p.canyons = true,
                "badlands" => p.badlands = true,
                "regions" => p.regions = true,
                "farmap" => p.farmap = true,
                "coasts" => p.coasts = true,
                "dunes" => p.dunes = true,
                "borders" => p.borders = true,
                "islands" => p.islands = true,
                "cinder" => p.cinder = true,
                _ => return Err(format!("unknown terrain piece '{name}' (known: relief, plates, rain, valleys, alpine, canyons, badlands, regions, farmap, coasts, dunes, borders, islands, cinder)")),
            }
        }
        if p.plates && !p.relief {
            return Err("terrain piece 'plates' needs 'relief'".into());
        }
        if p.rain && !p.plates {
            return Err("terrain piece 'rain' needs 'plates'".into());
        }
        if p.dunes && !p.rain {
            return Err("terrain piece 'dunes' needs 'rain'".into());
        }
        if p.borders && !p.rain {
            return Err("terrain piece 'borders' needs 'rain'".into());
        }
        if p.valleys && !p.plates {
            return Err("terrain piece 'valleys' needs 'plates'".into());
        }
        if p.alpine && !p.valleys {
            return Err("terrain piece 'alpine' needs 'valleys'".into());
        }
        if p.regions && !(p.plates && p.rain) {
            return Err("terrain piece 'regions' needs 'plates' and 'rain'".into());
        }
        if p.badlands && !p.rain {
            return Err("terrain piece 'badlands' needs 'rain'".into());
        }
        if p.coasts && !p.rain {
            return Err("terrain piece 'coasts' needs 'rain'".into());
        }
        if p.canyons && !p.rain {
            return Err("terrain piece 'canyons' needs 'rain'".into());
        }
        Ok(p)
    }

    pub fn bits(&self) -> u8 {
        self.relief as u8 | (self.plates as u8) << 1 | (self.rain as u8) << 2 | (self.valleys as u8) << 3 | (self.alpine as u8) << 4 | (self.canyons as u8) << 5 | (self.badlands as u8) << 6 | (self.regions as u8) << 7
    }
}

/// What the pieces bring as data (`pieces` in the recipe); read only when their switch is on.
#[derive(Deserialize, Clone, Debug, Default)]
#[serde(deny_unknown_fields)]
pub struct PieceData {
    #[serde(rename = "_comment", default)]
    pub comment: String,
    /// Piece `cinder`.
    #[serde(default)]
    pub cinder: Option<crate::cinder::CinderSpec>,
    /// Piece `regions`.
    #[serde(default)]
    pub regions: Option<RegionsSpec>,
    /// Piece 1: takes the place of `relief`, to the same rules.
    #[serde(default)]
    pub relief: Option<Relief>,
    /// Look corrections that go with piece 1's taller ground.
    #[serde(default)]
    pub relief_look: Option<ReliefLook>,
    /// Piece 2.
    #[serde(default)]
    pub plates: Option<PlateSpec>,
    #[serde(default)]
    pub alpine: Option<AlpineSpec>,
    #[serde(default)]
    pub canyons: Option<CanyonSpec>,
    #[serde(default)]
    pub badlands: Option<BadlandsSpec>,
    /// Piece 3.
    #[serde(default)]
    pub rain: Option<RainSpec>,
    /// The far relief maps.
    #[serde(default)]
    pub farmap: Option<FarSpec>,
    /// How piece 2's chains are told apart from other high ground.
    #[serde(default)]
    pub plates_look: Option<PlatesLook>,
    #[serde(default)]
    pub valleys: Option<ValleySpec>,
}

/// The far relief maps (`farmap.rs`).
#[derive(Deserialize, Clone, Debug)]
#[serde(deny_unknown_fields, default)]
pub struct FarSpec {
    /// Texels along a cube face's edge; a power of two.
    pub resolution: usize,
    /// Exaggeration of the far normal's slope.
    pub normal_strength: f32,
    /// How much a closed valley darkens (0..1).
    pub occlusion: f32,
    /// A point this far below the mean ground around it (radius and depth in m) is fully closed.
    pub occlusion_radius_m: f64,
    pub occlusion_depth_m: f64,
    /// The camera distance where the maps start to show and where they are all, in texels. A
    /// chunk's vertex spacing is about 1/48 to 1/96 of its distance.
    pub fade_texels: [f64; 2],
}

impl Default for FarSpec {
    fn default() -> Self {
        FarSpec { resolution: 512, normal_strength: 1.8, occlusion: 0.5, occlusion_radius_m: 700.0, occlusion_depth_m: 120.0, fade_texels: [48.0, 96.0] }
    }
}

#[derive(Deserialize, Clone, Debug)]
#[serde(deny_unknown_fields)]
pub struct ClimateRow {
    pub id: u8,
    pub climate: Climate,
}

/// Piece 3: the wind and what it carries. Lengths are in planet radii and rates per radius, so
/// the climate has the same shape at every radius.
#[derive(Deserialize, Clone, Debug)]
#[serde(deny_unknown_fields)]
pub struct RainSpec {
    pub seed_offset: i32,
    /// Where the wind blows to by latitude (degrees from the equator): 0 = eastward,
    /// 90 = towards the pole, 180 = westward.
    pub heading: Vec<[f64; 2]>,
    /// Noise on the heading (degrees) and its wavelength.
    pub wander_deg: f64,
    pub wander_radii: f64,
    /// How far upwind a cell looks, in steps of `step_radii`.
    pub walk_radii: f64,
    pub step_radii: f64,
    /// How fast the air fills over water and dries over land, per radius of way.
    pub sea_gain: f64,
    pub land_loss: f64,
    /// A rise of this height takes 63 % of the water (m at the relief's `radius_m`).
    pub rise_m: f64,
    /// The air never gets drier than this (0..1).
    pub floor: f64,
    /// How much of the rain on rising ground counts as moisture there, and how far it carries.
    pub lift_gain: f64,
    pub lift_fade_radii: f64,
    pub smooth_passes: usize,
    /// How often the ground is smoothed before the wind meets it.
    pub ground_passes: usize,
    /// Biome rows whose `climate` this piece replaces, by id.
    pub climate: Vec<ClimateRow>,
    /// This much of the old moisture noise joins the air before it is ranked.
    pub broad_noise: f64,
    /// The result's spread as a share of the old moisture noise's (1 = the same).
    pub spread: f64,
    /// Per point: this much of the old moisture noise, `fine_scale` times finer.
    pub fine_noise: f64,
    pub fine_scale: f32,
}

#[derive(Deserialize, Clone, Copy, Debug)]
#[serde(deny_unknown_fields)]
pub struct PlatesLook {
    /// Dark rock of the chain flanks, under all biomes.
    pub chain_rock: [f32; 3],
    /// The chain rock starts and is full this high above the sea (m at the tuned radius).
    pub chain_rock_height_m: [f32; 2],
    /// Takes the place of the material's snow line: only the crests reach it.
    pub cap_height_m: f32,
    pub cap_fade_m: f32,
    /// How much of the snow steep faces lose (0..1); crests are steep.
    pub cap_steep_cut: f32,
    /// Share of the sky that is cloud.
    pub cloud_coverage: f32,
}

/// Piece `valleys`: lengths in metres at the relief's radius, scaled like the plates'.
#[derive(Deserialize, Clone, Debug)]
#[serde(deny_unknown_fields)]
pub struct ValleySpec {
    /// In place of the plates' `core_m` and `ridge_m`.
    pub core_m: f64,
    pub ridge_m: f64,
    /// Ground up to this far above the sea is the chains' foot: not lifted, not cut.
    pub foot_m: f64,
    /// Cutting steps, each with its own routing.
    pub rounds: u32,
    /// The catchment from which water cuts (km²).
    pub channel_km2: f64,
    /// The steepest wall left above a cut (metres up per metre).
    pub wall_slope: f64,
    /// Stream power per step, as `drainage.erosion.strength` (catchment exponent 0.5).
    pub strength: f64,
    /// The most a node sinks in one step.
    pub max_step_m: f64,
}

/// Piece `alpine`: what it changes on top of `plates` and `valleys`. Metres are as written at the
/// relief's `radius_m`, like theirs.
#[derive(Deserialize, Clone, Debug)]
#[serde(deny_unknown_fields)]
pub struct AlpineSpec {
    /// Tallest terrain as a share of the atmosphere height, in place of `ceilings::TERRAIN_SHARE`.
    pub terrain_share: f64,
    /// The share of the ceiling from which it bends the ground (0.7 without the piece): higher
    /// leaves the summits pointed.
    pub ceiling_knee: f64,
    /// And never above this share of the radius.
    #[serde(default)]
    pub radius_share: Option<f64>,
    pub core_m: f64,
    pub ridge_m: f64,
    /// Exponent on the chains' ridge profile (1 = as it is): narrower crests, broader troughs.
    pub sharpness: f64,
    /// A broad noise that lets a few summits stand above their neighbours: its wavelength, and
    /// the factor on the chain's height between and on the summits.
    pub summit_wavelength_m: f64,
    pub summit_factor: [f64; 2],
    pub wall_slope: f64,
    pub strength: f64,
    pub max_step_m: f64,
    /// Snow line and how much steep faces shed, in place of the plates look's.
    pub cap_height_m: f32,
    pub cap_steep_cut: f32,
}

/// Piece `badlands`: metres as they are on the planet.
#[derive(Deserialize, Clone, Debug)]
#[serde(deny_unknown_fields)]
pub struct BadlandsSpec {
    /// The plateau's radius and its height over the sea.
    pub radius_m: f64,
    pub top_over_sea_m: f64,
    /// The great canyon's depth at the head and at the mouth, and half its floor's width in
    /// the narrows and in the bowls.
    pub depth_m: [f64; 2],
    pub floor_half_m: [f64; 2],
    /// The region goes where the air is drier than this.
    pub dry_below: f64,
    /// Plateau dust, floor gravel, the talus slopes and the rock layers (sRGB).
    pub ground_color: [f32; 3],
    pub gravel_color: [f32; 3],
    pub talus_color: [f32; 3],
    pub strata_colors: Vec<[f32; 3]>,
}

/// Piece `regions`: metres as they are on the planet, colours sRGB.
#[derive(Deserialize, Clone, Debug)]
#[serde(deny_unknown_fields)]
pub struct RegionsSpec {
    /// In a region's plate the general strata stay only on dry hills, this strong.
    pub desert_strata: f32,
    /// Ground between two regions (m).
    pub gap_m: f64,
    /// Land share the sea level is solved for, in place of the planet's.
    pub land_fraction: f64,
    pub badlands: RegionSize,
    pub trees: TreeSizes,
    pub needles: NeedlesSpec,
    pub mountains: MountainsSpec,
    pub basalt: BasaltSpec,
}

/// How many regions of a kind and how large (km2).
#[derive(Deserialize, Clone, Copy, Debug)]
#[serde(deny_unknown_fields)]
pub struct RegionSize {
    pub count: usize,
    pub area_km2: [f64; 2],
}

/// Heights (m) trees are grown to with the `regions` piece, and the models' own heights.
#[derive(Deserialize, Clone, Debug)]
#[serde(deny_unknown_fields)]
pub struct TreeSizes {
    pub normal_m: [f64; 2],
    pub giant_m: [f64; 2],
    /// Share of the trees of damp forest that are giants.
    pub giant_share: f64,
    pub dwarf_m: [f64; 2],
    pub model_m: std::collections::BTreeMap<String, f64>,
}

/// A rock type's id and name (`surface::rock`).
#[derive(Deserialize, Clone, Debug)]
#[serde(deny_unknown_fields)]
pub struct RockType {
    pub id: u8,
    pub name: String,
}

impl RegionsSpec {
    pub fn rock(&self, kind: crate::regions::Kind) -> &RockSpec {
        match kind {
            crate::regions::Kind::Needles => &self.needles.rock,
            crate::regions::Kind::Basalt => &self.basalt.rock,
            crate::regions::Kind::Mountains => &self.mountains.rock,
        }
    }
}

/// A rock type and the ground that goes with it.
#[derive(Deserialize, Clone, Debug)]
#[serde(deny_unknown_fields)]
pub struct RockSpec {
    pub color: [f32; 3],
    pub dark: [f32; 3],
    /// The ground on the rock's ledges and slopes, and on the region's floors.
    pub ground: [f32; 3],
    pub floor: [f32; 3],
    /// Trees and shrubs in the region, instead of the biome's tint.
    #[serde(default)]
    pub foliage: Option<[f32; 3]>,
}

#[derive(Deserialize, Clone, Debug)]
#[serde(deny_unknown_fields)]
pub struct NeedlesSpec {
    pub count: usize,
    pub area_km2: [f64; 2],
    /// One tower at most per square of this side.
    pub spacing_m: f64,
    pub height_m: [f64; 2],
    pub rock: RockSpec,
}

#[derive(Deserialize, Clone, Debug)]
#[serde(deny_unknown_fields)]
pub struct MountainsSpec {
    pub count: usize,
    pub area_km2: [f64; 2],
    /// The peaks over the massif's foot.
    pub rise_m: [f64; 2],
    pub rock: RockSpec,
    /// Glacial valleys cut into the uplift before the drainage runs.
    pub valleys: ValleySpec,
}

#[derive(Deserialize, Clone, Debug)]
#[serde(deny_unknown_fields)]
pub struct BasaltSpec {
    pub count: usize,
    pub area_km2: [f64; 2],
    pub rock: RockSpec,
}

/// Piece `canyons` (#154). Metres as they are on the planet: a ship flies these, at any radius.
#[derive(Deserialize, Clone, Debug)]
#[serde(deny_unknown_fields)]
pub struct CanyonSpec {
    /// The channel under the floor (m): the water stands the drainage's `river_fill` of it high.
    pub bed_m: f64,
    /// A canyon whose median moisture lies under this is dry (the rain piece's steppe edge).
    pub dry_below: f64,
    /// The moisture of a dry canyon's ground at most, and the colour of its bed.
    pub dry_to: f64,
    pub bed_color: [f32; 3],
    /// Canyons on a planet, the signature one counted, where enough courses qualify.
    pub count: usize,
    pub length_m: [f64; 2],
    /// The depth a course must reach to count, and the most the cut is made for.
    pub depth_m: [f64; 2],
    /// Floor width: the smaller canyons' and the signature one's.
    pub floor_m: [f64; 2],
    /// Share of a course that has to be at least the least depth.
    pub deep_share: f64,
    /// Rise of the floor per metre upstream.
    pub grade: f64,
    /// The walls' mean rise per metre out, and the height of one ledge.
    pub wall_slope: f64,
    pub step_m: f64,
    /// Side canyons up the tributaries: floor width, longest, rise per metre.
    pub side_floor_m: f64,
    pub side_length_m: f64,
    pub side_grade: f64,
    /// Moisture under which ground counts as dry (the courses prefer it).
    pub dry_moisture: f64,
}

/// Piece 2: plates that raise chains and open rifts. Metres are as written at the relief's
/// `radius_m` and scale with it, like the relief's own.
#[derive(Deserialize, Clone, Debug)]
#[serde(deny_unknown_fields)]
pub struct PlateSpec {
    pub seed_offset: i32,
    pub count: usize,
    /// How far the borders are bent, in radii: broad curves and a finer jag.
    pub warp: f64,
    pub warp_fine: f64,
    pub chain_half_width_m: f64,
    pub rift_half_width_m: f64,
    /// Height of the massive under a chain's crest, and of the ridged noise on it.
    pub core_m: f64,
    pub ridge_m: f64,
    pub rift_m: f64,
    pub crest_wavelength_m: f64,
    /// Share of the height the crest loses at its low places (0..1).
    pub crest_variation: f64,
    pub pass_wavelength_m: f64,
    pub pass_depth: f64,
    /// The least land gate under a chain: chains out at sea show as islands.
    pub sea_gate: f64,
    /// In place of `drainage.lake_min_depth_m`: chains dam many valleys, and every dam would
    /// hold a lake.
    pub lake_min_depth_m: f64,
    /// Ridges away from the chains, on the peaks field: in place of `relief.ridge`.
    pub hills: Spline,
}

#[derive(Deserialize, Clone, Copy, Debug)]
#[serde(deny_unknown_fields)]
pub struct ReliefLook {
    pub strata_strength: f32,
    pub strata_irregular: f32,
    /// Cloud shell height as a share of the atmosphere.
    pub cloud_altitude: f32,
    /// How high the air's density reaches, as a share of the recipe's scale heights: below 1
    /// the blue rim from orbit is thinner. The densities rise to match, so the sky straight up
    /// holds as much air.
    #[serde(default = "one")]
    pub air_height: f32,
}

/// A value drawn per placement from [min, max] (or a fixed number).
#[derive(Deserialize, Clone, Copy, Debug)]
#[serde(untagged)]
pub enum Span {
    Fixed(f64),
    Between([f64; 2]),
}

impl Span {
    pub fn pick(&self, u: f64) -> f64 {
        match *self {
            Span::Fixed(v) => v,
            Span::Between([a, b]) => a + (b - a) * u,
        }
    }
    pub fn max(&self) -> f64 {
        match *self {
            Span::Fixed(v) => v,
            Span::Between([a, b]) => a.max(b),
        }
    }
}

/// The shape of a landform stamp; every size is drawn per placement from its span.
#[derive(Deserialize, Clone, Debug)]
#[serde(tag = "type", rename_all = "snake_case", deny_unknown_fields)]
pub enum StampShape {
    Basin { radius_m: Span, depth_m: Span },
    /// A straight step: the upper shelf on one side, a slope, the lower ground on the other.
    Escarpment { length_m: Span, height_m: Span, slope_width_m: Span, shelf_depth_m: Span, end_taper_m: Span },
    Plateau { radius_m: Span, height_m: Span, falloff_m: Span },
    Crater { radius_m: Span, depth_m: Span, rim_height_m: Span, rim_width_m: Span },
    /// A cut with walls and a floor, along a meandering line.
    Canyon { length_m: Span, floor_width_m: Span, wall_width_m: Span, depth_m: Span, meander_m: Span, end_taper_m: Span },
    /// Several flat-topped buttes inside a radius.
    MesaField { radius_m: Span, buttes: [u32; 2], butte_radius_m: Span, height_m: Span, falloff_m: Span },
    Spire { height_m: Span, base_radius_m: Span },
    Caldera { ring_radius_m: Span, ring_height_m: Span, ring_width_m: Span, centre_depth_m: Span },
}

/// Macro fields a landform may be placed in (temperature without the lapse).
#[derive(Deserialize, Clone, Debug, Default)]
#[serde(deny_unknown_fields)]
pub struct Where {
    #[serde(default)]
    pub elevation: Option<[f64; 2]>,
    #[serde(default)]
    pub temperature: Option<[f64; 2]>,
    #[serde(default)]
    pub moisture: Option<[f64; 2]>,
    #[serde(default)]
    pub landform: Option<[f64; 2]>,
    #[serde(default)]
    pub weirdness: Option<[f64; 2]>,
}

#[derive(Deserialize, Clone, Debug)]
#[serde(deny_unknown_fields)]
pub struct LandformKind {
    pub id: String,
    pub shape: StampShape,
    #[serde(default)]
    pub count: Option<[u32; 2]>,
    /// No other stamp centre closer than this (the larger of the two kinds' values counts).
    pub min_separation_m: f64,
    #[serde(default, rename = "where")]
    pub where_: Where,
    /// Forces the landform field to this value where the stamp is high (rim biomes).
    #[serde(default)]
    pub landform: Option<f64>,
    /// The planet's signature landform: placed first, bigger than the global relief.
    #[serde(default)]
    pub signature: bool,
    /// Expected count range per 100 km2 of surface; when present replaces `count`.
    #[serde(default)]
    pub per_100_km2: Option<[f64; 2]>,
}

#[derive(Deserialize, Clone, Debug)]
#[serde(deny_unknown_fields)]
pub struct Landforms {
    pub retry_limit: u32,
    pub candidates: u32,
    pub kinds: Vec<LandformKind>,
}

#[derive(Deserialize, Clone, Debug)]
#[serde(deny_unknown_fields)]
pub struct SeaLevel {
    pub land_fraction: f64,
}

/// A point or an interval on one axis of the biome parameter space.
#[derive(Deserialize, Clone, Copy, Debug)]
#[serde(untagged)]
pub enum Range {
    Point(f64),
    Interval([f64; 2]),
}

impl Range {
    /// Distance from a value to the point or interval (0 inside).
    pub fn distance(&self, v: f64) -> f64 {
        match *self {
            Range::Point(p) => (v - p).abs(),
            Range::Interval([lo, hi]) => (lo - v).max(v - hi).max(0.0),
        }
    }
}

/// Where a biome row sits in parameter space. Missing axes do not count.
#[derive(Deserialize, Clone, Debug, Default)]
#[serde(deny_unknown_fields)]
pub struct Climate {
    #[serde(default)]
    pub elevation: Option<Range>,
    #[serde(default)]
    pub temperature: Option<Range>,
    #[serde(default)]
    pub moisture: Option<Range>,
    #[serde(default)]
    pub landform: Option<Range>,
    #[serde(default)]
    pub weirdness: Option<Range>,
    /// Field `erosion`: -1..1, the flat ground's field.
    #[serde(default)]
    pub erosion: Option<Range>,
    /// Metres; divided by `biome_space.height_scale_m` before it counts.
    #[serde(default)]
    pub height_above_sea: Option<Range>,
}

#[derive(Deserialize, Clone, Debug)]
#[serde(deny_unknown_fields)]
pub struct BiomeSpace {
    /// Metres of height above sea that weigh like one unit of a field, at `tuned_radius_m`.
    pub height_scale_m: f64,
    /// The radius (m) at which `height_scale_m` and the temperature lapse were tuned. At
    /// other radii both scale with the relief's factor (`Relief::scale_at`), so the same climate
    /// pattern sits on the taller ground of a bigger planet.
    #[serde(default = "default_tuned_radius_m")]
    pub tuned_radius_m: f64,
    /// Width of the border band between two biomes (#235), in the parameter space's squared
    /// distance: where the nearest two rows are closer than this, the ground colour blends
    /// towards the second and the shader draws a frayed border. 0 = hard borders.
    /// TODO(initiator): value.
    #[serde(default = "default_biome_blend")]
    pub blend: f64,
}

fn default_tuned_radius_m() -> f64 {
    5000.0
}

fn default_biome_blend() -> f64 {
    0.004
}

/// Terrain colours of a biome row: flat ground, steep rock, and how much of the planet's
/// strata and cap shows (0..1). Blended at borders by the mesh.
#[derive(Deserialize, Clone, Debug)]
#[serde(deny_unknown_fields)]
pub struct Palette {
    pub ground: [f32; 3],
    pub rock: [f32; 3],
    pub strata: f32,
    pub cap: f32,
}

#[derive(Deserialize, Clone, Debug)]
#[serde(deny_unknown_fields)]
pub struct TerrainLook {
    /// Slope (degrees) where rock starts and where it is full.
    pub rock_slope_deg: [f32; 2],
    /// Band colours, bottom to top, repeating (1 to 4).
    pub strata_colors: Vec<[f32; 3]>,
    pub strata_band_m: f32,
    /// Bands wobble up and down by this much (m).
    pub strata_jitter_m: f32,
    pub cap_color: [f32; 3],
    /// Cap starts this high above the sea (m) and is full `cap_fade_m` higher.
    pub cap_height_m: f32,
    pub cap_fade_m: f32,
    /// Brightness variation of the grain near the camera (0..1), and where it has faded (m).
    pub detail_strength: f32,
    pub detail_far_m: f32,
    /// How strongly the bands show on steep rock (0..1).
    #[serde(default = "default_strata_strength")]
    pub strata_strength: f32,
    /// 0 = even bands; 1 = bands of uneven thickness that break up along a slope.
    #[serde(default)]
    pub strata_irregular: f32,
    /// How much of the cap steep faces lose (0..1).
    #[serde(default = "default_cap_steep_cut")]
    pub cap_steep_cut: f32,
}

fn default_cap_steep_cut() -> f32 {
    0.8
}

fn default_strata_strength() -> f32 {
    0.6
}

/// Sky and haze of a planet, for Bevy's `Atmosphere`: scattering per kilometre (our
/// atmosphere is 1.2 km, so about 80 times Earth's per-metre values for a similar look), the
/// share of the atmosphere height each term falls off over, and a distance haze.
#[derive(Deserialize, Clone, Debug)]
#[serde(deny_unknown_fields)]
pub struct Sky {
    /// Rayleigh scattering per km (r, g, b): the colour of the sky.
    pub rayleigh_per_km: [f32; 3],
    pub rayleigh_scale: f32,
    pub mie_per_km: f32,
    pub mie_absorption_per_km: f32,
    pub mie_asymmetry: f32,
    pub mie_scale: f32,
    /// Absorption per km (r, g, b) of a layer in the middle of the atmosphere (Earth: ozone).
    pub absorption_per_km: [f32; 3],
    pub ground_albedo: f32,
    pub haze_color: [f32; 3],
    /// Exponential distance fog density per metre at the ground (fades out with height).
    pub haze_density: f32,
    #[serde(default)]
    pub clouds: Option<Clouds>,
}

/// A cheap cloud layer: a shell around the planet with noise in the fragment shader.
#[derive(Deserialize, Clone, Debug)]
#[serde(deny_unknown_fields)]
pub struct Clouds {
    /// Height of the shell as a share of the atmosphere height (so it scales with the planet).
    pub altitude: f32,
    /// Share of the sky that is cloud (0..1).
    pub coverage: f32,
    /// Size of the largest cloud patches in metres.
    pub scale_m: f32,
    pub color: [f32; 3],
    /// How fast the pattern drifts, in metres per second at the shell.
    pub drift_m_s: f32,
    /// No clouds on a planet smaller than this (m): the shell would be one soft wall over a 5 km
    /// planet. 0: on every planet.
    #[serde(default)]
    pub min_radius_m: f64,
}

/// Water of a planet: surface colour and opacity, the ground tint below it by depth
/// (shallow lighter), a wet band along the shore, the ripple of the surface.
#[derive(Deserialize, Clone, Debug)]
#[serde(deny_unknown_fields)]
pub struct Water {
    pub surface: [f32; 3],
    pub alpha: f32,
    pub deep: [f32; 3],
    /// Depth (m) at which the ground below has turned into `deep`.
    pub depth_m: f32,
    pub shore: [f32; 3],
    pub shore_width_m: f32,
    /// Ripple pattern size (m) and speed (m/s).
    pub ripple_m: f32,
    pub ripple_speed: f32,
}

/// Erosion steps on the macro shell, stream power: per step a node sinks towards its
/// downstream neighbour by `strength * catchment^area_exponent / distance` (implicit, catchment
/// in m²), never more than `max_m` in all and never below the sea.
#[derive(Deserialize, Clone, Debug)]
#[serde(deny_unknown_fields)]
pub struct Erosion {
    pub iterations: u32,
    pub strength: f64,
    pub area_exponent: f64,
    pub max_m: f64,
}

/// How a river crosses a sink that holds no lake.
#[derive(Deserialize, Clone, Copy, Debug, PartialEq, Eq)]
#[serde(rename_all = "lowercase")]
pub enum SinkCrossing {
    /// Its bed cuts the way out down to the sink's floor (a gorge through the sill).
    Cut,
    /// Sediment fills the sink to its spill point and the river runs across the flat.
    Fill,
}

#[derive(Deserialize, Clone, Debug)]
#[serde(deny_unknown_fields)]
pub struct DrainageSpec {
    #[serde(rename = "_comment", default)]
    pub comment: String,
    /// Rain per square metre, relative: `rain_base + rain_moisture_gain * moisture`, at least 0.
    pub rain_base: f64,
    pub rain_moisture_gain: f64,
    /// Rain-weighted catchment (km²) where a river starts.
    pub river_min_catchment_km2: f64,
    /// Bed depth at the river's start and at most (m); grows with the catchment^0.4.
    pub river_depth_m: [f64; 2],
    /// Bed width at the start and at most (m); grows with the square root of the catchment.
    pub river_width_m: [f64; 2],
    /// Share of the bed depth that holds water.
    pub river_fill: f64,
    /// A sink holds a lake when it is at least this deep, and this large or fed by a river; a
    /// river cuts through shallower ones.
    pub lake_min_depth_m: f64,
    pub lake_min_area_m2: f64,
    /// Rain-weighted catchment (m²) a lake needs per m² of its surface: a sink that gathers less
    /// holds a smaller lake that never spills, or stays dry. 0 = every sink fills to its spill.
    pub lake_evaporation: f64,
    /// Areas below the sea level count as the sea for the water from this size on (km²); smaller
    /// pockets fill to a lake or a river cuts through them. 0 = every one is sea.
    pub sea_min_area_km2: f64,
    pub river_sinks: SinkCrossing,
    pub erosion: Erosion,
}

#[derive(Deserialize, Clone, Debug)]
#[serde(deny_unknown_fields)]
pub struct BiomeRow {
    pub id: u8,
    /// Stable name, for whoever attaches materials to the id.
    #[serde(default)]
    pub name: String,
    /// Map colour (atlas, orbit impostor).
    pub color: [f32; 3],
    pub palette: Palette,
    #[serde(default)]
    pub tints: HashMap<String, [f32; 3]>,
    /// Scatter multipliers by entry or group id (0 = off, missing = 1).
    #[serde(default)]
    pub scatter: BTreeMap<String, f32>,
    /// Its point or intervals in parameter space; the nearest row wins.
    pub climate: Climate,
    /// Added to the row's distance (a row that should win less often gets a positive offset).
    #[serde(default)]
    pub offset: f64,
    /// Smallest area share the bake accepts for this row (quota), 0..1.
    #[serde(default)]
    pub min_share: Option<f64>,
    /// Site kinds allowed in this row; missing = all.
    #[serde(default)]
    pub sites: Option<Vec<String>>,
}

/// A named noise mask for scatter (a forest, a rock field): weight 0 below `threshold`, rising to
/// 1 over `edge` above it, so a wood has an inside and an edge.
#[derive(Deserialize, Clone, Debug)]
#[serde(deny_unknown_fields)]
pub struct ScatterMask {
    pub noise: NoiseSpec,
    pub threshold: f32,
    #[serde(default = "default_edge")]
    pub edge: f32,
}
fn default_edge() -> f32 {
    0.05
}

/// A storey of the scatter: its own grid spacing and view range. Ground cover, shrubs and
#[derive(Deserialize, Clone, Debug)]
#[serde(deny_unknown_fields)]
pub struct Storey {
    pub spacing_m: f64,
    /// Drawn up to this distance from the camera on the ground (m)...
    pub range_m: f64,
    /// ...and up to this one from 200 m above the ground up.
    pub elevated_range_m: f64,
}

#[derive(Deserialize, Clone, Debug)]
#[serde(deny_unknown_fields)]
pub struct ClusterShape {
    pub weight: f32,
    /// Extra instances around the first one, min and max.
    pub count: [u32; 2],
    /// Distance between neighbours, min and max (m).
    pub spacing_m: [f64; 2],
}

/// How an entry clusters: with `chance` a placed instance gets company, shaped by a weighted
/// pick of `shapes`. A lone rock and a boulder field are the same mesh with different presets.
#[derive(Deserialize, Clone, Debug)]
#[serde(deny_unknown_fields)]
pub struct ClusterPreset {
    pub chance: f32,
    #[serde(default)]
    pub shapes: Vec<ClusterShape>,
}

/// A second roll on a placed instance: a rare look (another mesh, a scale, a tint).
#[derive(Deserialize, Clone, Debug)]
#[serde(deny_unknown_fields)]
pub struct Rare {
    pub chance: f32,
    pub mesh: String,
    #[serde(default = "one")]
    pub scale: f32,
    #[serde(default)]
    pub tint: Option<[f32; 3]>,
}
fn one() -> f32 {
    1.0
}

/// One thing that can stand on the ground. Its weight is a chance per candidate spot of its
/// storey (times the group weight, the biome multiplier and the mask).
#[derive(Deserialize, Clone, Debug)]
#[serde(deny_unknown_fields)]
pub struct ScatterEntry {
    pub id: String,
    pub weight: f32,
    pub storey: String,
    /// Mesh set; the planet's `meshes` map picks the prop (the variant).
    pub mesh: String,
    /// Key into the biome row's `tints` (falls back to the row colour).
    pub tint: String,
    #[serde(default)]
    pub cluster: Option<String>,
    #[serde(default)]
    pub mask: Option<String>,
    #[serde(default = "slope_any")]
    pub slope_deg: [f64; 2],
    #[serde(default = "height_any")]
    pub height_above_sea_m: [f64; 2],
    /// 0 = upright along the radius, 1 = along the ground's normal.
    #[serde(default)]
    pub align: f64,
    pub scale: [f32; 2],
    /// Sunk into the ground by this much (m, at scale 1).
    #[serde(default)]
    pub sink_m: f64,
    /// Kept out of a site's clear radius.
    #[serde(default = "yes")]
    pub clear_sites: bool,
    #[serde(default)]
    pub rare: Option<Rare>,
}
fn slope_any() -> [f64; 2] {
    [0.0, 90.0]
}
fn height_any() -> [f64; 2] {
    [-1.0e9, 1.0e9]
}
fn yes() -> bool {
    true
}

#[derive(Deserialize, Clone, Debug)]
#[serde(deny_unknown_fields)]
pub struct ScatterGroup {
    pub id: String,
    pub weight: f32,
    pub entries: Vec<ScatterEntry>,
}

/// The planet's scatter: planet-wide groups of entries; biome rows only multiply them.
#[derive(Deserialize, Clone, Debug)]
#[serde(deny_unknown_fields)]
pub struct ScatterSpec {
    pub storeys: BTreeMap<String, Storey>,
    pub masks: BTreeMap<String, ScatterMask>,
    pub clusters: BTreeMap<String, ClusterPreset>,
    /// Mesh set -> prop id (`content/props/<id>.glb`): the planet's variant of each set.
    pub meshes: BTreeMap<String, String>,
    pub groups: Vec<ScatterGroup>,
}

/// One way of `Edit::Ways`.
#[derive(Clone, Debug, PartialEq, serde::Deserialize, serde::Serialize)]
#[serde(deny_unknown_fields)]
pub struct GroundWay {
    pub half_width_m: f64,
    /// x, y, level.
    pub pts: Vec<[f64; 3]>,
}

/// A ground edit under a site, applied after the noise in `order`. The height function
/// includes it, so mesh, collision and scatter agree.
#[derive(Deserialize, Clone, Debug)]
#[serde(tag = "type", rename_all = "snake_case", deny_unknown_fields)]
pub enum Edit {
    /// Level to the ground height at the site centre: a disc (`radius_m`) or a rectangle
    /// (`half_extent_m`, along the site's yaw), blending out over `rolloff_m`; `dish_m` sinks the
    /// middle a little.
    Flatten {
        order: i32,
        #[serde(default)]
        radius_m: Option<f64>,
        #[serde(default)]
        half_extent_m: Option<[f64; 2]>,
        rolloff_m: f64,
        #[serde(default)]
        dish_m: f64,
    },
    /// Pull the height towards the mean of a ring around it (the noise below, not earlier edits).
    Smooth { order: i32, radius_m: f64, strength: f64 },
    /// Raise (positive) or lower (negative) a disc, with an optional rim at its edge.
    Raise {
        order: i32,
        radius_m: f64,
        rolloff_m: f64,
        amount_m: f64,
        #[serde(default)]
        rim_m: f64,
        #[serde(default = "two")]
        rim_width_m: f64,
    },
    /// Spike frontier-port: ways and level spots given by their own heights (m above the base
    /// radius), so a planned way is dug and filled, not laid on top. x east, y north of the site.
    Ways {
        order: i32,
        /// x, y, radius, level, rolloff. Levelled first, one after the other; no way changes them.
        spots: Vec<[f64; 5]>,
        ways: Vec<GroundWay>,
        /// Width of the bank on either side.
        rolloff_m: f64,
    },
}
fn two() -> f64 {
    2.0
}

impl Edit {
    pub fn order(&self) -> i32 {
        match self {
            Edit::Flatten { order, .. } | Edit::Smooth { order, .. } | Edit::Raise { order, .. } | Edit::Ways { order, .. } => *order,
        }
    }
}

#[derive(Deserialize, Clone, Debug)]
#[serde(deny_unknown_fields)]
pub struct PieceScatter {
    pub count: [u32; 2],
    pub radius_m: [f64; 2],
}

/// One piece of a site's kit: a prop at an offset (metres east/north in the site's turned
/// frame), or several scattered around it.
#[derive(Deserialize, Clone, Debug)]
#[serde(deny_unknown_fields)]
pub struct KitPiece {
    pub prop: String,
    #[serde(default)]
    pub at: [f64; 2],
    #[serde(default)]
    pub yaw_deg: Option<f64>,
    #[serde(default = "span_one")]
    pub scale: Span,
    #[serde(default)]
    pub sink_m: f64,
    #[serde(default)]
    pub align: f64,
    pub tint: [f32; 3],
    #[serde(default)]
    pub scatter: Option<PieceScatter>,
}
fn span_one() -> Span {
    Span::Fixed(1.0)
}

#[derive(Deserialize, Clone, Copy, Debug, PartialEq, Eq)]
#[serde(rename_all = "lowercase")]
pub enum SiteCategory {
    Site,
    Landmark,
    Find,
    /// A hand-placed place (`content/place/`), not from a kind.
    Place,
    /// A small town on a plain: a level plot, a landing pad and city pieces.
    Settlement,
}

/// A kind of site. Placeholder kinds until the initiator picks (ids, no fiction names).
#[derive(Deserialize, Clone, Debug)]
#[serde(deny_unknown_fields)]
pub struct SiteKind {
    pub id: String,
    pub category: SiteCategory,
    #[serde(default)]
    pub count: Option<[u32; 2]>,
    /// Ordinary scatter stays out of this radius (m).
    pub footprint_m: f64,
    /// To sites of the same kind, and to every site (the larger value of the two kinds counts).
    pub min_separation_m: f64,
    pub min_separation_all_m: f64,
    /// Allowed biome rows (and the row's own `sites` list must allow the kind); missing = all.
    #[serde(default)]
    pub biomes: Option<Vec<u8>>,
    #[serde(default = "slope_flat")]
    pub slope_deg: [f64; 2],
    #[serde(default = "height_land")]
    pub height_above_sea_m: [f64; 2],
    /// Pick the highest of the candidates (landmarks: seen above the horizon) instead of the
    /// one farthest from all sites so far.
    #[serde(default)]
    pub prefer_high: bool,
    /// The ground must be a plain: see `PlainRule`. Missing = no requirement.
    #[serde(default)]
    pub plain: Option<PlainRule>,
    #[serde(default)]
    pub edits: Vec<Edit>,
    pub kit: String,
    #[serde(default)]
    pub per_100_km2: Option<[f64; 2]>,
}
/// A plain: the noise ground (before edits) rises by at most `max_rise_m` across the span
/// of `2 * radius_m` through the site's centre, in each of its two tangent directions.
#[derive(Deserialize, Clone, Debug)]
#[serde(deny_unknown_fields)]
pub struct PlainRule {
    pub radius_m: f64,
    pub max_rise_m: f64,
}
fn slope_flat() -> [f64; 2] {
    [0.0, 20.0]
}
fn height_land() -> [f64; 2] {
    [2.0, 1.0e9]
}

/// At most `max` sites of `category` within `radius_m` of each other.
#[derive(Deserialize, Clone, Debug)]
#[serde(deny_unknown_fields)]
pub struct Budget {
    pub category: SiteCategory,
    pub radius_m: f64,
    pub max: u32,
}

#[derive(Deserialize, Clone, Debug)]
#[serde(deny_unknown_fields)]
pub struct SiteRule {
    pub best_of: u32,
    /// Random spots tried per site kind before it gives up.
    pub candidates: u32,
    pub kinds: Vec<SiteKind>,
    pub budgets: Vec<Budget>,
    pub kits: BTreeMap<String, Vec<KitPiece>>,
}

#[derive(Deserialize, Clone, Debug)]
#[serde(deny_unknown_fields)]
pub struct Recipe {
    #[serde(rename = "_comment", default)]
    pub comment: String,
    /// From the planet system (`content/system/system.json`), not from the recipe file.
    #[serde(skip)]
    pub seed: i32,
    #[serde(skip)]
    pub radius: f64,
    /// Hash of the recipe's JSON text: part of the coarse layer's cache key.
    #[serde(skip)]
    pub source_hash: u64,
    #[serde(rename = "macro")]
    pub macro_: MacroSpec,
    pub bands: Vec<Band>,
    pub landforms: Landforms,
    pub shape: Shape,
    pub biome_space: BiomeSpace,
    pub sea_level: SeaLevel,
    pub material: TerrainLook,
    pub sky: Sky,
    pub water: Water,
    #[serde(default)]
    pub drainage: Option<DrainageSpec>,
    /// The relief; missing = the shape and large bands are the whole ground.
    #[serde(default)]
    pub relief: Option<Relief>,
    #[serde(default, rename = "pieces")]
    pub piece_data: PieceData,
    /// The pieces switched on for this planet (`for_planet_with`).
    #[serde(skip)]
    pub pieces: Pieces,
    /// The `cinder` piece's data when its switch is on and this recipe has some.
    #[serde(skip)]
    pub cinder: Option<crate::cinder::CinderSpec>,
    /// The rock types of `surface.rs`, by id.
    #[serde(default)]
    pub rock_types: Vec<RockType>,
    pub biomes: Vec<BiomeRow>,
    pub scatter: ScatterSpec,
    pub sites: SiteRule,
}

impl Recipe {
    pub fn for_planet(s: &str, seed: i32, radius: f64) -> Result<Recipe, String> {
        Recipe::for_planet_with(s, seed, radius, Pieces::default())
    }

    pub fn for_planet_with(s: &str, seed: i32, radius: f64, pieces: Pieces) -> Result<Recipe, String> {
        let mut r = Recipe::from_json(s)?;
        r.pieces = pieces;
        // (The switch is set for every planet; only one with data for it changes.)
        r.cinder = r.piece_data.cinder.clone().filter(|_| pieces.cinder);
        if let Some(c) = &r.cinder {
            r.landforms.kinds.retain(|k| c.keep_landforms.iter().any(|id| *id == k.id));
        }
        if pieces.plates {
            let p = r.piece_data.plates.as_ref().ok_or("pieces.plates: this recipe has no data for the piece")?;
            if let Some(d) = &mut r.drainage {
                d.lake_min_depth_m = p.lake_min_depth_m;
            }
        }
        if pieces.valleys {
            let v = r.piece_data.valleys.clone().ok_or("pieces.valleys: this recipe has no data for the piece")?;
            if v.rounds == 0 {
                return Err("pieces.valleys.rounds: at least 1".into());
            }
            // The chains stand lower before the ceiling bends them: crests that the ceiling
            // squashes are flat whatever is cut below them.
            if let Some(p) = &mut r.piece_data.plates {
                p.core_m = v.core_m;
                p.ridge_m = v.ridge_m;
            }
        }
        if pieces.rain && r.piece_data.rain.is_none() {
            return Err("pieces.rain: this recipe has no data for the piece".into());
        }
        if let Some(f) = &r.piece_data.farmap
            && !(f.resolution.is_power_of_two() && f.resolution >= 16)
        {
            return Err("pieces.farmap.resolution: a power of two from 16".into());
        }
        if pieces.relief {
            r.relief = Some(r.piece_data.relief.clone().ok_or("pieces.relief: this recipe has no data for the piece")?);
            if let Some(l) = r.piece_data.relief_look {
                r.material.strata_strength = l.strata_strength;
                r.material.strata_irregular = l.strata_irregular;
                let k = l.air_height.max(0.05);
                r.sky.rayleigh_scale *= k;
                r.sky.mie_scale *= k;
                r.sky.rayleigh_per_km = r.sky.rayleigh_per_km.map(|v| v / k);
                r.sky.mie_per_km /= k;
                r.sky.mie_absorption_per_km /= k;
                if let Some(c) = &mut r.sky.clouds {
                    c.altitude = l.cloud_altitude;
                }
            }
        }
        if pieces.plates
            && let Some(l) = r.piece_data.plates_look
        {
            r.material.cap_height_m = l.cap_height_m;
            r.material.cap_fade_m = l.cap_fade_m;
            r.material.cap_steep_cut = l.cap_steep_cut;
            if let Some(c) = &mut r.sky.clouds {
                c.coverage = l.cloud_coverage;
            }
        }
        if pieces.rain
            && let Some(p) = &r.piece_data.rain
        {
            for c in &p.climate {
                let row = r.biomes.iter_mut().find(|b| b.id == c.id).ok_or(format!("pieces.rain.climate: no biome {}", c.id))?;
                row.climate = c.climate.clone();
            }
        }
        if pieces.canyons {
            let c = r.piece_data.canyons.as_ref().ok_or("pieces.canyons: this recipe has no data for the piece")?;
            if !(c.count > 0 && c.wall_slope > 0.0 && c.step_m > 0.0 && c.length_m[0] <= c.length_m[1] && c.depth_m[0] <= c.depth_m[1]) {
                return Err("pieces.canyons: count, wall_slope and step_m above 0, ranges from low to high".into());
            }
        }
        if pieces.regions {
            let g = r.piece_data.regions.as_ref().ok_or("pieces.regions: this recipe has no data for the piece")?;
            let sizes = [g.needles.area_km2, g.mountains.area_km2, g.basalt.area_km2, g.badlands.area_km2];
            if !(sizes.iter().all(|a| a[0] > 0.0 && a[0] <= a[1]) && g.needles.spacing_m > 0.0 && g.needles.height_m[0] <= g.needles.height_m[1] && g.mountains.rise_m[0] <= g.mountains.rise_m[1]) {
                return Err("pieces.regions: sizes above 0, ranges from low to high".into());
            }
        }
        if pieces.badlands {
            let b = r.piece_data.badlands.as_ref().ok_or("pieces.badlands: this recipe has no data for the piece")?;
            if !(b.radius_m > 0.0 && b.depth_m[0] <= b.depth_m[1] && b.floor_half_m[0] <= b.floor_half_m[1] && !b.strata_colors.is_empty()) {
                return Err("pieces.badlands: radius_m above 0, ranges from low to high, some strata_colors".into());
            }
        }
        if pieces.alpine {
            let a = r.piece_data.alpine.clone().ok_or("pieces.alpine: this recipe has no data for the piece")?;
            // A third of the atmosphere is where the obstruction radius lies: paths stay above it.
            if !(a.terrain_share > 0.0 && a.terrain_share < 1.0 / 3.0 && a.ceiling_knee > 0.0 && a.ceiling_knee < 1.0) {
                return Err("pieces.alpine: terrain_share between 0 and 1/3, ceiling_knee between 0 and 1".into());
            }
            if let Some(p) = &mut r.piece_data.plates {
                p.core_m = a.core_m;
                p.ridge_m = a.ridge_m;
            }
            if let Some(v) = &mut r.piece_data.valleys {
                v.wall_slope = a.wall_slope;
                v.strength = a.strength;
                v.max_step_m = a.max_step_m;
            }
            r.material.cap_height_m = a.cap_height_m;
            r.material.cap_steep_cut = a.cap_steep_cut;
        }
        r.seed = seed;
        r.radius = radius;
        r.resolve_wavelengths(radius);
        Ok(r)
    }

    /// The `alpine` piece's data when its switch is on.
    pub fn alpine(&self) -> Option<&AlpineSpec> {
        self.piece_data.alpine.as_ref().filter(|_| self.pieces.alpine)
    }

    /// The planet's ceiling in metres, from the ceiling the ceilings' rule gives.
    pub fn terrain_ceiling(&self, by_rule_m: f64) -> f64 {
        self.alpine().map_or(by_rule_m, |a| {
            let by_air = by_rule_m * a.terrain_share / crate::ceilings::TERRAIN_SHARE;
            a.radius_share.map_or(by_air, |s| by_air.min(s * self.radius))
        })
    }

    /// Relative wavelengths become frequencies at this radius. The relief is self-similar:
    /// its wavelengths and its detail bands scale with the same factor s as its metres (so the
    /// slopes do not change with the radius); the macro fields stay relative to the radius.
    fn resolve_wavelengths(&mut self, radius: f64) {
        let (s, lake_s) = match &self.relief {
            Some(rl) => (rl.scale_at(radius), rl.lake_scale_at(radius)),
            None => (1.0, 1.0),
        };
        if let Some(d) = &mut self.drainage {
            if self.relief.is_some() {
                d.lake_min_depth_m *= lake_s;
            }
        }
        // Where hills and highland lie are landforms: in metres when the relief is. Continents
        // and climate stay relative to the planet.
        let ground = self.relief.as_ref().and_then(|r| r.fixed_radius_m).unwrap_or(radius);
        let m = &mut self.macro_;
        for s in [&mut m.elevation.noise, &mut m.moisture.noise, &mut m.temperature.noise, &mut m.weirdness.noise] {
            s.resolve(radius);
        }
        m.landform.noise.resolve(ground);
        if let Some(e) = &mut m.erosion {
            e.noise.resolve(ground);
        }
        let relief = self.relief.is_some();
        for b in &mut self.bands {
            b.noise.resolve(radius);
            if let Some(w) = b.warp.as_mut() {
                if let Some(wl) = w.wavelength_radii {
                    w.frequency = (1.0 / (wl as f64 * radius)) as f32;
                }
            }
            // A detail band under the relief: the same self-similar scale as the relief.
            if relief && b.detail {
                b.noise.frequency /= s as f32;
                b.amplitude *= s;
                if let Some(w) = b.warp.as_mut() {
                    w.frequency /= s as f32;
                    w.amplitude *= s;
                }
            }
        }
        if let Some(rl) = &mut self.relief {
            rl.ridge_noise.resolve(rl.radius_m * s);
            if let Some(w) = rl.ridge_warp.as_mut() {
                if let Some(wl) = w.wavelength_radii {
                    w.frequency = (1.0 / (wl as f64 * rl.radius_m * s)) as f32;
                }
            }
        }
    }

    pub fn from_json(s: &str) -> Result<Recipe, String> {
        let mut r: Recipe = serde_json::from_str(s).map_err(|e| e.to_string())?;
        r.source_hash = crate::coarse::fnv(s.as_bytes(), crate::coarse::FNV_START);
        if r.biomes.is_empty() {
            return Err("at least one biome row".into());
        }
        for (name, sp) in [("offset", &r.shape.offset), ("stretch", &r.shape.stretch), ("roughness", &r.shape.roughness)] {
            if sp.points.len() < 2 || sp.points.windows(2).any(|w| w[1][0] <= w[0][0]) {
                return Err(format!("shape.{name}: at least two points with rising x"));
            }
        }
        let mut ids: Vec<u8> = r.biomes.iter().map(|b| b.id).collect();
        ids.sort();
        ids.dedup();
        if ids.len() != r.biomes.len() {
            return Err("duplicate biome ids".into());
        }
        r.check_scatter()?;
        for k in &r.sites.kinds {
            if !r.sites.kits.contains_key(&k.kit) {
                return Err(format!("site kind {}: kit '{}' is not defined", k.id, k.kit));
            }
            if let Some([c0, c1]) = k.count {
                if c0 > c1 {
                    return Err(format!("site kind {}: count min above max", k.id));
                }
            }
            if k.per_100_km2.is_some() && k.count.is_some() {
                return Err(format!("site kind {}: cannot have both count and per_100_km2", k.id));
            }
            if k.per_100_km2.is_none() && k.count.is_none() {
                return Err(format!("site kind {}: must have either count or per_100_km2", k.id));
            }
            for e in &k.edits {
                if let Edit::Flatten { radius_m: None, half_extent_m: None, .. } = e {
                    return Err(format!("site kind {}: flatten needs radius_m or half_extent_m", k.id));
                }
            }
        }
        if r.landforms.kinds.iter().filter(|k| k.signature).count() > 1 {
            return Err("landforms: at most one signature landform".into());
        }
        for k in &r.landforms.kinds {
            if let Some([c0, c1]) = k.count {
                if c0 > c1 {
                    return Err(format!("landform {}: count min above max", k.id));
                }
            }
            if k.per_100_km2.is_some() && k.count.is_some() {
                return Err(format!("landform {}: cannot have both count and per_100_km2", k.id));
            }
            if k.per_100_km2.is_none() && k.count.is_none() {
                return Err(format!("landform {}: must have either count or per_100_km2", k.id));
            }
        }
        if r.material.strata_colors.is_empty() || r.material.strata_colors.len() > 4 {
            return Err("material.strata_colors: 1 to 4 colours".into());
        }
        if r.macro_.resolution < 8 {
            return Err("macro resolution too small".into());
        }
        let mut noises: Vec<(&str, &NoiseSpec)> = vec![("macro elevation", &r.macro_.elevation.noise), ("macro moisture", &r.macro_.moisture.noise), ("macro temperature", &r.macro_.temperature.noise), ("macro landform", &r.macro_.landform.noise), ("macro weirdness", &r.macro_.weirdness.noise)];
        for b in &r.bands {
            noises.push((&b.name, &b.noise));
        }
        for (what, n) in &noises {
            if n.frequency <= 0.0 && n.wavelength_radii.is_none() {
                return Err(format!("{what}: a frequency or a wavelength_radii"));
            }
        }
        if let Some(p) = &r.piece_data.plates {
            if p.hills.points.len() < 2 || p.hills.points.windows(2).any(|w| w[1][0] <= w[0][0]) {
                return Err("pieces.plates.hills: at least two points with rising x".into());
            }
            if !(2..=32).contains(&p.count) {
                return Err("pieces.plates.count: 2 to 32".into());
            }
        }
        if let Some(p) = &r.piece_data.rain {
            if p.heading.len() < 2 || p.heading.windows(2).any(|w| w[1][0] <= w[0][0]) {
                return Err("pieces.rain.heading: at least two points with rising x".into());
            }
            if !(p.step_radii > 0.0 && p.walk_radii / p.step_radii <= 500.0) {
                return Err("pieces.rain: step_radii above 0, at most 500 steps".into());
            }
        }
        for rl in r.relief.iter().chain(&r.piece_data.relief) {
            if r.macro_.erosion.is_none() {
                return Err("relief needs macro.erosion".into());
            }
            for (name, sp) in [("continent", &rl.continent), ("flatness", &rl.flatness), ("ridge", &rl.ridge), ("land_gate", &rl.land_gate)] {
                if sp.points.len() < 2 || sp.points.windows(2).any(|w| w[1][0] <= w[0][0]) {
                    return Err(format!("relief.{name}: at least two points with rising x"));
                }
            }
        }
        if let Some(d) = &r.drainage {
            if d.river_min_catchment_km2 <= 0.0 {
                return Err("drainage.river_min_catchment_km2: above 0".into());
            }
            if d.river_depth_m[0] > d.river_depth_m[1] || d.river_width_m[0] > d.river_width_m[1] || d.river_width_m[0] <= 0.0 {
                return Err("drainage: river depth and width are [start, max] with start <= max, width above 0".into());
            }
            if !(0.0..=1.0).contains(&d.river_fill) {
                return Err("drainage.river_fill: 0..1".into());
            }
        }
        Ok(r)
    }

    fn check_scatter(&self) -> Result<(), String> {
        let sc = &self.scatter;
        for (k, m) in &sc.masks {
            if m.noise.frequency <= 0.0 || m.noise.wavelength_radii.is_some() {
                return Err(format!("scatter mask {k}: an absolute frequency above 0 (wavelength_radii is for the terrain)"));
            }
        }
        let mut ids: Vec<&str> = Vec::new();
        for g in &sc.groups {
            ids.push(&g.id);
            for e in &g.entries {
                ids.push(&e.id);
                let at = |what: &str, name: &str| format!("scatter entry {}: {what} '{name}' is not defined", e.id);
                if !sc.storeys.contains_key(&e.storey) {
                    return Err(at("storey", &e.storey));
                }
                if !sc.meshes.contains_key(&e.mesh) {
                    return Err(at("mesh", &e.mesh));
                }
                if let Some(c) = &e.cluster
                    && !sc.clusters.contains_key(c)
                {
                    return Err(at("cluster preset", c));
                }
                if let Some(m) = &e.mask
                    && !sc.masks.contains_key(m)
                {
                    return Err(at("mask", m));
                }
                if let Some(r) = &e.rare
                    && !sc.meshes.contains_key(&r.mesh)
                {
                    return Err(at("rare mesh", &r.mesh));
                }
            }
        }
        let n = ids.len();
        ids.sort();
        ids.dedup();
        if ids.len() != n {
            return Err("scatter group and entry ids must be unique".into());
        }
        for b in &self.biomes {
            for k in b.scatter.keys() {
                if !ids.contains(&k.as_str()) {
                    return Err(format!("biome row {}: scatter multiplier for unknown entry or group '{k}'", b.id));
                }
            }
        }
        Ok(())
    }
}
