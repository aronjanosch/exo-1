//! The look harness's planet side: an equirectangular atlas per layer (height, biome,
//! landform, scatter density) and named spots for fixed viewpoints. No window, no GPU.
use crate::math::*;
use crate::landform::ShapeRt;
use crate::planet::*;
use crate::recipe::FieldName;
use serde::Deserialize;

/// A fixed viewpoint (`content/look/viewpoints.json`). `spot` names a place from
/// `Planet::spot`, or `orbit`: then the camera is `height_m` from the centre along `from`,
/// looking at the centre. On the ground the camera stands `back_m` behind the spot (against its
/// facing), `height_m` above the ground there, turned by `turn_deg` and pitched by `pitch_deg`
/// (in orbit `pitch_deg` turns the view up from the centre towards the horizon). An orbit
/// viewpoint with `radii` stands that many planet radii from the centre instead (the
/// same picture at 5 and 100 km).
#[derive(Deserialize, Clone, Debug)]
#[serde(deny_unknown_fields)]
pub struct Viewpoint {
    pub id: String,
    pub spot: String,
    pub height_m: f64,
    #[serde(default)]
    pub back_m: f64,
    #[serde(default)]
    pub pitch_deg: f64,
    #[serde(default)]
    pub turn_deg: f64,
    #[serde(default)]
    pub from: Option<[f64; 3]>,
    #[serde(default)]
    pub radii: Option<f64>,
    /// The camera looks down at the spot from `back_m` behind it, `height_m` above the SPOT's
    /// ground (50 m over its own at least); the sun stands in the spot's frame.
    #[serde(default)]
    pub aim: bool,
    /// This viewpoint's sun elevation instead of the file's.
    #[serde(default)]
    pub sun_elevation_deg: Option<f64>,
    /// This viewpoint's sun azimuth instead of the file's.
    #[serde(default)]
    pub sun_azimuth_deg: Option<f64>,
    /// A ship for scale this far ahead of the spot, `ship_up_m` over the ground there.
    #[serde(default)]
    pub ship_m: Option<f64>,
    #[serde(default)]
    pub ship_up_m: f64,
}

#[derive(Deserialize, Clone, Debug)]
#[serde(deny_unknown_fields)]
pub struct Viewpoints {
    #[serde(rename = "_comment", default)]
    pub comment: String,
    /// Sun for every ground viewpoint, in the spot's frame: degrees above the horizon and
    /// degrees clockwise from the facing. Orbit viewpoints get the sun behind the camera's left.
    pub sun_elevation_deg: f64,
    pub sun_azimuth_deg: f64,
    pub atlas_width: usize,
    pub viewpoints: Vec<Viewpoint>,
    /// Time-of-day shots: one viewpoint per planet at clock times instead of the fixed sun.
    #[serde(default)]
    pub times: Vec<TimeShot>,
}

/// A time-of-day shot from `viewpoint`: at local `hour` (12 = noon), or when the sun stands at
/// `sun_elevation_deg` in the evening (`evening`) or morning over the spot.
#[derive(Deserialize, Clone, Debug)]
#[serde(deny_unknown_fields)]
pub struct TimeShot {
    pub id: String,
    pub viewpoint: String,
    #[serde(default)]
    pub hour: Option<f64>,
    #[serde(default)]
    pub sun_elevation_deg: Option<f64>,
    #[serde(default)]
    pub evening: bool,
}

impl Viewpoints {
    pub fn from_json(s: &str) -> Result<Viewpoints, String> {
        let v: Viewpoints = serde_json::from_str(s).map_err(|e| e.to_string())?;
        let known = ["orbit", "basin", "rim", "plateau", "crater", "canyon", "mesa", "spire", "caldera", "signature", "site", "forest_edge", "coast", "river", "lake", "plain", "valley", "gorge", "gorge_rim", "gorge_bank", "drygorge", "drygorge_rim", "drygorge_bank", "badlands_rim", "badlands_narrow", "badlands_bowl", "badlands_fly", "badlands_side", "needles_floor", "needles_high", "needles_fly", "needles_far", "needles_pad", "mountains_pad", "basalt_pad", "plateau_pad", "mountains_floor", "mountains_high", "mountains_fly", "mountains_far", "mountains_tarn", "form_arch", "form_overhang", "form_balanced", "form_stack", "regions_pair", "basalt_floor", "basalt_high", "basalt_fly", "basalt_far", "river_source", "river_middle", "river_mouth", "river_mouth_2", "river_mouth_3", "dunes", "dunes_2", "dunes_crest", "dunes_hollow", "dunes_edge", "tree_line", "island", "island_edge", "group", "group_from", "group_wall", "rift_high", "rift_rim", "rift_floor", "rift_fly", "rift_plain", "rift_start", "impact_rim", "impact_peak", "impact_horizon", "pan", "cinder_start"];
        for p in &v.viewpoints {
            let region = ["needles", "mountains", "basalt", "plateau", "coast_"].iter().any(|r| p.spot.starts_with(r));
            if !region && !known.contains(&p.spot.as_str()) && !p.spot.starts_with("site:") && !p.spot.starts_with("pin:") && p.spot != "landmark" {
                return Err(format!("viewpoint {}: unknown spot {}", p.id, p.spot));
            }
            if p.spot == "orbit" && p.from.is_none() {
                return Err(format!("viewpoint {}: orbit needs `from`", p.id));
            }
        }
        for t in &v.times {
            if !v.viewpoints.iter().any(|p| p.id == t.viewpoint) {
                return Err(format!("time shot {}: unknown viewpoint {}", t.id, t.viewpoint));
            }
            if t.hour.is_some() == t.sun_elevation_deg.is_some() {
                return Err(format!("time shot {}: needs either `hour` or `sun_elevation_deg`", t.id));
            }
        }
        Ok(v)
    }
}

#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub enum AtlasLayer {
    Height,
    Biome,
    Landform,
    Scatter,
    /// Sea, lakes and rivers: rivers drawn by catchment over a grey hillshade.
    Water,
}

impl AtlasLayer {
    pub const ALL: [AtlasLayer; 5] = [AtlasLayer::Height, AtlasLayer::Biome, AtlasLayer::Landform, AtlasLayer::Scatter, AtlasLayer::Water];
    pub fn name(self) -> &'static str {
        match self {
            AtlasLayer::Height => "height",
            AtlasLayer::Biome => "biome",
            AtlasLayer::Landform => "landform",
            AtlasLayer::Scatter => "scatter",
            AtlasLayer::Water => "water",
        }
    }
}

/// Equirectangular maps of one planet, RGB8 rows from the north pole down, longitude -180..180.
pub struct Atlas {
    pub width: usize,
    pub height: usize,
    pub layers: Vec<(AtlasLayer, Vec<u8>)>,
}

/// A place a viewpoint stands at: a unit direction from the planet centre and the direction
/// (unit tangent) the camera faces there.
#[derive(Copy, Clone, Debug)]
pub struct Spot {
    pub dir: V3,
    pub facing: V3,
}

pub fn pixel_dir(x: usize, y: usize, w: usize, h: usize) -> V3 {
    let lon = (x as f64 + 0.5) / w as f64 * std::f64::consts::TAU - std::f64::consts::PI;
    let lat = std::f64::consts::FRAC_PI_2 - (y as f64 + 0.5) / h as f64 * std::f64::consts::PI;
    v3(lat.cos() * lon.cos(), lat.sin(), lat.cos() * lon.sin())
}

/// Local east and north at a direction (north towards +y; near the poles east follows +x).
pub fn tangent_frame(d: V3) -> (V3, V3) {
    let up = if d.y.abs() < 0.99 { v3(0.0, 1.0, 0.0) } else { v3(1.0, 0.0, 0.0) };
    let east = up.cross(d).normalized();
    (east, d.cross(east))
}

pub fn walk(d: V3, t: V3, metres: f64, radius: f64) -> V3 {
    let a = metres / radius;
    (d * a.cos() + t * a.sin()).normalized()
}

pub(crate) fn lerp3(a: [f32; 3], b: [f32; 3], t: f32) -> [f32; 3] {
    let t = t.clamp(0.0, 1.0);
    [a[0] + (b[0] - a[0]) * t, a[1] + (b[1] - a[1]) * t, a[2] + (b[2] - a[2]) * t]
}

fn to_u8(c: [f32; 3]) -> [u8; 3] {
    [(c[0].clamp(0.0, 1.0) * 255.0) as u8, (c[1].clamp(0.0, 1.0) * 255.0) as u8, (c[2].clamp(0.0, 1.0) * 255.0) as u8]
}

struct Px {
    ha: f64,
    biome: u8,
    land: f64,
    scatter: f32,
    /// Depth of lake or river water (m).
    inland: f64,
}

/// Depth (and height above the water) over which the orbit map's dryness goes from 0.5 to 0 (1),
/// at the radius the look was tuned on (scaled by `Planet::look_scale`).
pub const ORBIT_SHORE_M: f64 = 10.0;

impl Planet {
    /// A north-up picture (RGB8, `px` x `px`) of the ground within `radius_m` of `centre`: water
    /// by depth, land in its biome colour shaded by height and slope. Meant for a small
    /// area (a map of what is around the player), so it is cheap to make when the map opens.
    pub fn local_map(&self, centre: V3, radius_m: f64, px: usize) -> Vec<u8> {
        let mut out = Vec::with_capacity(px * px * 3);
        for y in 0..px {
            for x in 0..px {
                out.extend(self.map_colour(local_map_dir(centre, self.radius, radius_m, px, x, y)));
            }
        }
        out
    }

    /// One pixel of a local map (RGB8) at direction `d`: water by depth, land in its biome colour
    /// shaded by height and slope. For maps in another projection than `local_map`'s.
    pub fn map_colour(&self, d: V3) -> [u8; 3] {
        let s = self.sample(d);
        let c = if s.water_depth > 0.0 {
            let k = (1.0 - (s.water_depth / 40.0).min(1.0) * 0.6) as f32;
            [0.10 * k, 0.32 * k, 0.78 * k + 0.1]
        } else {
            let b = self.biome_color(s.biome.clamp(0, 255) as u8);
            let shade = (0.85 + (s.height_above_sea / 600.0).clamp(-0.2, 0.3) - (s.slope_deg / 60.0).min(0.35)) as f32;
            [b[0] * shade, b[1] * shade, b[2] * shade]
        };
        c.map(|v| (v.clamp(0.0, 1.0) * 255.0) as u8)
    }

    /// The planet seen from far away: one equirectangular colour map of `width` x
    /// `width / 2` RGBA8 pixels (sRGB, rows from the north pole down, longitude -180..180) with
    /// what the terrain would show from orbit: the land's biome ground colour (rock where the
    /// landform is steep, the cap colour on the heights), under water too, and in alpha how dry
    /// the point is: 0.5 at a shore, 1 from `ORBIT_SHORE_M` above any water, 0 from as deep below
    /// The impostor shader draws the water and its shore per pixel from that, so a coast
    /// is no stair step of the map's pixels. No sites, no hillshade.
    pub fn orbit_map(&self, width: usize, threads: usize) -> Vec<u8> {
        let (w, h) = (width, width / 2);
        let threads = if threads == 0 { std::thread::available_parallelism().map(|n| n.get()).unwrap_or(1) } else { threads };
        let m = &self.recipe.material;
        let rows = par_rows(h, threads, |y0, y1| {
            let mut out = Vec::with_capacity((y1 - y0) * w * 4);
            for y in y0..y1 {
                for x in 0..w {
                    let d = pixel_dir(x, y, w, h);
                    let face = face_of(d);
                    let (a, b) = sphere_to_face_ab(face, d);
                    let (hh, f) = self.height_ab(face, a, b, d);
                    let lf = self.stamp_height(d).1;
                    let ha = hh - self.sea;
                    // How far below the sea or a lake or river the ground is (negative above).
                    let wet = self.water_level_ab(face, a, b).map_or(-ha, |l| (-ha).max(l - hh));
                    let dry = (0.5 - wet / (ORBIT_SHORE_M * self.look_scale())).clamp(0.0, 1.0);
                    let ha = ha.max(0.0);
                    let c = {
                        // The two nearest biomes blended by their share, as the terrain
                        // does at its borders; the snow line in the look's scaled metres.
                        let pair = self.biome_pair(ha, &f, lf);
                        let rock = lf.unwrap_or(f.land).clamp(0.0, 1.0) as f32 * 0.5;
                        let (pa, pb) = self.palettes_at(pair, self.plates_ab(face, a, b).0, ha);
                        let colour = |p: &crate::recipe::Palette| lerp3(p.ground, p.rock, rock * p.strata);
                        let g = lerp3(colour(&pa), colour(&pb), pair.hi_share);
                        let k = self.look_scale();
                        let cap_share = pa.cap + (pb.cap - pa.cap) * pair.hi_share;
                        let cap = ((ha - m.cap_height_m as f64 * k) / (m.cap_fade_m as f64 * k).max(1.0)).clamp(0.0, 1.0) as f32 * cap_share;
                        lerp3(g, m.cap_color, cap)
                    };
                    let [r, g, b] = to_u8(c);
                    out.extend([r, g, b, (dry * 255.0).round() as u8]);
                }
            }
            out
        });
        rows.into_iter().flatten().collect()
    }

    /// The atlas at `width` x `width / 2` pixels. Sites are white dots on the biome layer.
    pub fn atlas(&self, width: usize, threads: usize) -> Atlas {
        let (w, h) = (width, width / 2);
        let threads = if threads == 0 { std::thread::available_parallelism().map(|n| n.get()).unwrap_or(1) } else { threads };
        let rows = par_rows(h, threads, |y0, y1| {
            let mut out = Vec::with_capacity((y1 - y0) * w);
            for y in y0..y1 {
                for x in 0..w {
                    let d = pixel_dir(x, y, w, h);
                    let face = face_of(d);
                    let (a, b) = sphere_to_face_ab(face, d);
                    let (hh, f) = self.height_ab(face, a, b, d);
                    let lf = self.stamp_height(d).1;
                    let ha = hh - self.sea;
                    let biome = self.biome_for(ha, &f, lf);
                    let level = self.water_level_ab(face, a, b);
                    let above_water = hh - level.map_or(self.sea, |l| l.max(self.sea));
                    let inland = level.map_or(0.0, |l| (l - hh).max(0.0));
                    out.push(Px { ha, biome, land: lf.unwrap_or(f.land), scatter: self.scatter_density_at(d, biome, above_water, None), inland });
                }
            }
            out
        });
        let px: Vec<Px> = rows.into_iter().flatten().collect();
        let (lo, hi) = (self.height_range.0 - self.sea, self.height_range.1 - self.sea);
        let mut height = Vec::with_capacity(w * h * 3);
        let mut biome = Vec::with_capacity(w * h * 3);
        let mut land = Vec::with_capacity(w * h * 3);
        let mut scatter = Vec::with_capacity(w * h * 3);
        let mut water = Vec::with_capacity(w * h * 3);
        let my = std::f64::consts::PI * self.radius / h as f64;
        for y in 0..h {
            let lat = std::f64::consts::FRAC_PI_2 - (y as f64 + 0.5) / h as f64 * std::f64::consts::PI;
            let mx = (std::f64::consts::TAU * self.radius * lat.cos() / w as f64).max(1.0);
            for x in 0..w {
                let p = &px[y * w + x];
                let at = |dx: isize, dy: isize| {
                    let xx = (x as isize + dx).rem_euclid(w as isize) as usize;
                    let yy = (y as isize + dy).clamp(0, h as isize - 1) as usize;
                    px[yy * w + xx].ha
                };
                let gx = (at(1, 0) - at(-1, 0)) / (2.0 * mx);
                let gy = (at(0, -1) - at(0, 1)) / (2.0 * my);
                // Light from the north-west, 45 degrees up.
                let n = v3(-gx, -gy, 1.0).normalized();
                let shade = (0.55 + 0.45 * n.dot(v3(-0.5, 0.5, 0.707).normalized())).clamp(0.25, 1.0) as f32;
                let c = if p.ha <= 0.0 {
                    let t = (p.ha / lo.min(-1.0)) as f32;
                    lerp3([0.35, 0.55, 0.80], [0.05, 0.12, 0.35], t)
                } else {
                    let t = (p.ha / hi.max(1.0)) as f32;
                    if t < 0.5 { lerp3([0.25, 0.55, 0.25], [0.65, 0.55, 0.35], t * 2.0) } else { lerp3([0.65, 0.55, 0.35], [0.97, 0.97, 0.97], t * 2.0 - 1.0) }
                };
                height.extend(to_u8([c[0] * shade, c[1] * shade, c[2] * shade]));
                let bc = self.biome_color(p.biome);
                let bs = if p.ha <= 0.0 { 0.55 } else { shade };
                biome.extend(to_u8([bc[0] * bs, bc[1] * bs, bc[2] * bs]));
                let lc = lerp3([0.2, 0.35, 0.75], [0.95, 0.55, 0.25], ((p.land + 1.0) * 0.5) as f32);
                land.extend(to_u8([lc[0] * shade, lc[1] * shade, lc[2] * shade]));
                let s = if p.ha <= 0.0 { [0.05, 0.08, 0.2] } else { lerp3([0.12, 0.10, 0.08], [0.3, 1.0, 0.35], p.scatter) };
                scatter.extend(to_u8(s));
                let wc = if p.ha <= 0.0 {
                    [0.10, 0.22, 0.45]
                } else if p.inland > 0.0 {
                    lerp3([0.35, 0.75, 1.0], [0.10, 0.40, 0.85], (p.inland / 10.0) as f32)
                } else {
                    let g = 0.35 + 0.35 * (p.ha / hi.max(1.0)) as f32;
                    [g * shade, g * shade, g * shade]
                };
                water.extend(to_u8(wc));
            }
        }
        // Sites by kind on the biome layer (landmarks larger), black outline first.
        const KIND: [[u8; 3]; 6] = [[255, 255, 255], [255, 80, 200], [80, 230, 255], [255, 200, 40], [140, 255, 120], [255, 120, 60]];
        for s in &self.sites {
            let big = s.category == crate::recipe::SiteCategory::Landmark;
            mark_n(&mut biome, w, h, s.dir, [0, 0, 0], if big { 5 } else { 3 });
            mark_n(&mut biome, w, h, s.dir, KIND[s.kind.unwrap_or(0) % KIND.len()], if big { 4 } else { 2 });
        }
        for rv in &self.coarse.rivers {
            let k = (rv.catchment_km2.max(1e-3).log10() / 2.0).clamp(0.0, 1.0);
            let c = lerp3([0.45, 0.85, 1.0], [0.05, 0.30, 0.90], k as f32);
            mark_n(&mut water, w, h, rv.dir, to_u8(c), if k > 0.6 { 1 } else { 0 });
        }
        for l in &self.coarse.lakes {
            mark_n(&mut water, w, h, l.deepest, [255, 255, 255], 1);
        }
        // Landforms on the height layer: red, the signature yellow.
        for s in &self.stamps {
            mark(&mut height, w, h, s.c, if s.signature { [255, 230, 0] } else { [230, 30, 30] });
        }
        Atlas {
            width: w,
            height: h,
            layers: vec![(AtlasLayer::Height, height), (AtlasLayer::Biome, biome), (AtlasLayer::Landform, land), (AtlasLayer::Scatter, scatter), (AtlasLayer::Water, water)],
        }
    }

    /// The steepest slope (rise over run) over the ship and the player beside it; `None` on wet
    /// ground.
    fn slope_dry(&self, d: V3) -> Option<f64> {
        let h = self.height_at(d);
        if h <= self.sea + 2.0 || self.sample(d).water_depth > 0.0 {
            return None;
        }
        let (e, n) = tangent_frame(d);
        let mut worst = 0.0f64;
        for m in [6.0, 14.0, 24.0] {
            for k in 0..8 {
                let t = k as f64 * std::f64::consts::FRAC_PI_4;
                let p = walk(d, e * t.cos() + n * t.sin(), m, self.radius);
                if self.sample(p).water_depth > 0.0 {
                    return None;
                }
                worst = worst.max((self.height_at(p) - h).abs() / m);
            }
        }
        Some(worst)
    }

    fn level_dry(&self, d: V3) -> bool {
        self.slope_dry(d).is_some_and(|s| s < 0.07)
    }

    /// Where the player stands at a `badlands` start: just short of the brink ahead of the
    /// ship, or the far wall is all flat horizon. `None` without the piece or a brink ahead.
    pub fn lookout(&self, from: &Spot) -> Option<V3> {
        if self.badlands.is_empty() {
            return None;
        }
        let here = self.height_at(from.dir);
        let brink = (20..150).find(|&m| self.height_at(walk(from.dir, from.facing, f64::from(m), self.radius)) < here - 4.0)?;
        Some(walk(from.dir, from.facing, f64::from(brink - 3), self.radius))
    }

    /// The `badlands` rim: the first level ground back from the brink, still facing in.
    fn badlands_start(&self) -> Option<Spot> {
        let view = self.spot("badlands_rim")?;
        let right = view.facing.cross(view.dir).normalized();
        for k in 2..40 {
            let back = k as f64 * 10.0;
            for off in [0.0, 30.0, -30.0, 60.0, -60.0] {
                let p = walk(walk(view.dir, view.facing * -1.0, back, self.radius), right, off, self.radius);
                if self.height_at(p) > self.badlands.top_m - 30.0 && self.level_dry(p) {
                    return Some(Spot { dir: p, facing: (view.facing - p * p.dot(view.facing)).normalized() });
                }
            }
        }
        None
    }

    fn canyon_mouth_start(&self) -> Option<Spot> {
        if !self.badlands.is_empty() {
            return self.badlands_start();
        }
        let c = self.canyons.list.first()?;
        for k in 1..c.course.len().saturating_sub(1) {
            let (d, floor) = c.course[k];
            let next = c.course[k + 1].0;
            let along = (next - d * d.dot(next)).normalized();
            let side = d.cross(along).normalized();
            for m in [40.0, 55.0, 70.0, 85.0] {
                for s in [side, -side] {
                    let p = walk(d, s, m, self.radius);
                    if (self.height_at(p) - floor).abs() < 8.0 && self.level_dry(p) {
                        return Some(Spot { dir: p, facing: (along - p * p.dot(along)).normalized() });
                    }
                }
            }
        }
        None
    }

    /// The country above a canyon is often mountain, so not the first level spot but the best one:
    /// flat and near the edge.
    fn canyon_rim_start(&self) -> Option<Spot> {
        if !self.badlands.is_empty() {
            return self.badlands_start();
        }
        const STEEPEST: f64 = 0.2;
        let c = self.canyons.list.first()?;
        let mut best: Option<(f64, Spot)> = None;
        for k in (1..c.course.len().saturating_sub(1)).step_by(2) {
            let (d, floor) = c.course[k];
            let ahead = c.course[k - 1].0;
            let along = (ahead - d * d.dot(ahead)).normalized();
            for side in [d.cross(along).normalized(), -d.cross(along).normalized()] {
                let mut m = c.floor_m * 0.5;
                while m < 900.0 && self.height_at(walk(d, side, m, self.radius)) < floor + 0.85 * c.median_depth_m {
                    m += 10.0;
                }
                for extra in (2..16).map(|i| i as f64 * 15.0) {
                    let p = walk(d, side, m + extra, self.radius);
                    if self.height_at(p) <= floor + 0.6 * c.median_depth_m {
                        continue;
                    }
                    let Some(slope) = self.slope_dry(p).filter(|&s| s < STEEPEST) else { continue };
                    let score = slope + extra / 2000.0;
                    if best.as_ref().is_none_or(|b| score < b.0) {
                        let f = along - side;
                        best = Some((score, Spot { dir: p, facing: (f - p * p.dot(f)).normalized() }));
                    }
                }
            }
        }
        best.map(|b| b.1)
    }

    /// The foot of the chain with the most mountain above it, among the places `lit` accepts (the
    /// caller knows the sun: far from the equator a foot can lie in polar night).
    pub fn chain_foot_start(&self, lit: impl Fn(V3) -> bool) -> Option<Spot> {
        const POINTS: usize = 60_000;
        self.plate_model.as_ref()?;
        let golden = std::f64::consts::PI * (3.0 - 5f64.sqrt());
        let chain = |d: V3| {
            let face = face_of(d);
            let (a, b) = sphere_to_face_ab(face, d);
            self.plates_ab(face, a, b).0
        };
        let mut found: Vec<(f64, Spot)> = Vec::new();
        for i in 0..POINTS {
            let y = 1.0 - 2.0 * (i as f64 + 0.5) / POINTS as f64;
            let q = (1.0 - y * y).sqrt();
            let d = v3(q * (golden * i as f64).cos(), y, q * (golden * i as f64).sin());
            if chain(d) > 0.1 || !lit(d) {
                continue;
            }
            let (e, n) = tangent_frame(d);
            let towards: Vec<(V3, V3)> = (0..8)
                .map(|k| {
                    let t = k as f64 * std::f64::consts::FRAC_PI_4;
                    let dir = e * t.cos() + n * t.sin();
                    (dir, walk(d, dir, 2500.0, self.radius))
                })
                .filter(|&(_, p)| chain(p) > 0.5)
                .collect();
            if towards.is_empty() {
                continue;
            }
            let h = self.height_at(d);
            if h < self.sea + 3.0 {
                continue;
            }
            if let Some((rise, facing)) = towards.iter().map(|&(dir, p)| (self.height_at(p) - h, dir)).max_by(|a, b| a.0.total_cmp(&b.0)) {
                found.push((rise, Spot { dir: d, facing }));
            }
        }
        found.sort_by(|a, b| b.0.total_cmp(&a.0));
        found.into_iter().map(|f| f.1).find(|s| self.level_dry(s.dir))
    }

    /// The point of the chains (of all land without plates) with the highest walls on two opposite sides and an open axis
    /// between them, facing up that axis.
    fn valley_spot(&self) -> Option<Spot> {
        const POINTS: usize = 40_000;
        let golden = std::f64::consts::PI * (3.0 - 5f64.sqrt());
        let mut best: Option<(f64, Spot)> = None;
        for i in 0..POINTS {
            let y = 1.0 - 2.0 * (i as f64 + 0.5) / POINTS as f64;
            let q = (1.0 - y * y).sqrt();
            let d = v3(q * (golden * i as f64).cos(), y, q * (golden * i as f64).sin());
            let face = face_of(d);
            let (a, b) = sphere_to_face_ab(face, d);
            // Without plates there are no chains: any land will do.
            if self.plate_model.is_some() && self.plates_ab(face, a, b).0 < 0.4 {
                continue;
            }
            let h = self.height_at(d);
            if h < self.sea + 30.0 {
                continue;
            }
            let (e, n) = tangent_frame(d);
            let at = |k: usize, m: f64| {
                let t = k as f64 * std::f64::consts::FRAC_PI_4;
                let dir = e * t.cos() + n * t.sin();
                (dir, self.height_at(walk(d, dir, m, self.radius)) - h)
            };
            let rise: Vec<(V3, f64)> = (0..8).map(|k| at(k, 500.0)).collect();
            for k in 0..4 {
                let walls = rise[(k + 2) % 8].1.min(rise[(k + 6) % 8].1);
                let (up, down) = if rise[k].1 > rise[k + 4].1 { (k, k + 4) } else { (k + 4, k) };
                let score = walls - rise[up].1.abs() * 0.5 - rise[down].1.abs() * 0.5;
                if best.as_ref().is_none_or(|(s, _)| score > *s) {
                    best = Some((score, Spot { dir: d, facing: rise[up].0 }));
                }
            }
        }
        best.map(|b| b.1)
    }

    /// Beside the first formation whose prop ends in `name`: where the ground is lowest around
    /// it, some way off.
    fn formation_spot(&self, name: &str) -> Option<Spot> {
        let found = self.formations.iter().filter(|f| f.prop.contains(name));
        // The overhang with the deepest drop before it, the others as they come.
        let f = if name == "overhang" {
            found.max_by(|a, b| {
                let drop = |f: &crate::site::Piece| f.ground_m - self.height_at(walk(f.pos.normalized(), f.basis[0], 60.0, self.radius));
                drop(a).total_cmp(&drop(b))
            })?
        } else {
            { found }.next()?
        };
        let at = f.pos.normalized();
        let off = match name {
            "arch" => 85.0,
            "overhang" => 70.0,
            _ => 55.0,
        } * f.scale;
        let e = if at.y.abs() < 0.9 { v3(0.0, 1.0, 0.0) } else { v3(1.0, 0.0, 0.0) }.cross(at).normalized();
        let n = at.cross(e);
        // An overhang is looked at from below and beside: out over its drop.
        let towards = |k: u32| {
            let a = k as f64 * std::f64::consts::FRAC_PI_6;
            walk(at, e * a.cos() + n * a.sin(), off, self.radius)
        };
        let dry = |d: &V3| !self.water_within(*d, 8.0);
        let stand = if name == "overhang" {
            // Along the brink, a little out: the shelf stands in profile against the drop.
            let side = (f.basis[2] * 1.0 + f.basis[0] * 0.25).normalized();
            walk(at, (side - at * at.dot(side)).normalized(), 34.0 * f.scale, self.radius)
        } else {
            (0..12).map(towards).filter(dry).min_by(|&a, &b| self.height_at(a).total_cmp(&self.height_at(b)))?
        };
        let aim = if name == "overhang" { walk(at, f.basis[0] - at * at.dot(f.basis[0]), 9.0 * f.scale, self.radius) } else { at };
        Some(Spot { dir: stand, facing: (aim - stand * stand.dot(aim)).normalized() })
    }

    /// The mouths of the biggest rivers after the longest one's, each well away from the others,
    /// seen from a few nodes upstream.
    fn mouth_spot(&self, nth: usize) -> Option<Spot> {
        use crate::drainage::Mouth;
        let rivers = self.rivers();
        let mut mouths: Vec<usize> = (0..rivers.len()).filter(|&i| rivers[i].next == Mouth::Sea && rivers[i].wet >= 1.0).collect();
        mouths.sort_by(|&a, &b| rivers[b].catchment_km2.total_cmp(&rivers[a].catchment_km2).then(a.cmp(&b)));
        let apart = 4000.0 / self.radius;
        let mut taken: Vec<V3> = self.river_spot("river_mouth").map(|s| s.dir).into_iter().collect();
        let had = taken.len();
        let mouth = *mouths.iter().find(|&&m| {
            if taken.iter().any(|&t| (rivers[m].dir - t).length() < apart) {
                return false;
            }
            taken.push(rivers[m].dir);
            taken.len() - had > nth
        })?;
        let mut i = mouth;
        for _ in 0..4 {
            let above = (0..rivers.len()).filter(|&j| rivers[j].next == Mouth::River(i as u32)).max_by(|&a, &b| rivers[a].catchment_km2.total_cmp(&rivers[b].catchment_km2));
            i = above.unwrap_or(i);
        }
        let (dir, ahead) = (self.river_point(i, 0.0), self.river_point(mouth, 0.9));
        Some(Spot { dir, facing: (ahead - dir * dir.dot(ahead)).normalized() })
    }

    /// Where to see the first dune sea (`dunes_2`: the second): deep in it, facing downwind,
    /// across the crests; on a crest and in a hollow there; and on the ground outside its edge,
    /// facing the sand.
    fn dune_spot(&self, kind: &str) -> Option<Spot> {
        let r = self.radius;
        let sea = self.coarse.dunes.seas.get(usize::from(kind == "dunes_2"))?;
        let inside = |d: V3| {
            let face = face_of(d);
            let (a, b) = sphere_to_face_ab(face, d);
            self.coarse.dunes.at(face, a, b).filter(|x| std::ptr::eq(x.1, sea)).map_or(0.0, |x| x.0)
        };
        let (e, n) = tangent_frame(sea.centre);
        let grid = (-40..=40).flat_map(|j| (-40..=40).map(move |i| (i, j))).map(|(i, j)| (sea.centre + e * (f64::from(i) * 250.0 / r) + n * (f64::from(j) * 250.0 / r)).normalized());
        let deep = grid.max_by(|&a, &b| inside(a).total_cmp(&inside(b)))?;
        let facing = |d: V3| (sea.wind - d * sea.wind.dot(d)).normalized();
        let spot = |d: V3| Some(Spot { dir: d, facing: facing(d) });
        match kind {
            "dunes_crest" | "dunes_hollow" => {
                let along = (0..200).map(|k| walk(deep, facing(deep), f64::from(k - 100) * 8.0, r));
                let by = |a: &V3, b: &V3| self.height_at(*a).total_cmp(&self.height_at(*b));
                spot(if kind == "dunes_crest" { along.max_by(by)? } else { along.min_by(by)? })
            }
            "dunes_edge" => {
                // Out along the eight points of the compass to the first way that ends on
                // higher dry ground beyond the edge.
                let mut best: Option<(f64, Spot)> = None;
                for k in 0..16 {
                    let (s, c) = (f64::from(k) * std::f64::consts::TAU / 16.0).sin_cos();
                    let way = (e * c + n * s - deep * deep.dot(e * c + n * s)).normalized();
                    let Some(edge) = (1..600).map(|m| f64::from(m) * 25.0).find(|&m| inside(walk(deep, way, m, r)) <= 0.0) else { continue };
                    let d = walk(deep, way, edge + 900.0, r);
                    let over = self.height_at(d) - self.height_at(walk(deep, way, edge, r));
                    if self.height_at(d) > self.sea_m() + 2.0 && best.is_none_or(|b| over > b.0) {
                        best = Some((over, Spot { dir: d, facing: (deep - d * deep.dot(d)).normalized() }));
                    }
                }
                best.map(|b| b.1)
            }
            _ => spot(deep),
        }
    }

    /// Where to see the longest river: its source, its middle or its mouth.
    fn river_spot(&self, kind: &str) -> Option<Spot> {
        use crate::drainage::Mouth;
        let rivers = self.rivers();
        let mut run = vec![0usize; rivers.len()];
        let mut best: Vec<usize> = Vec::new();
        for start in 0..rivers.len() {
            run[start] += 1;
            if let Mouth::River(j) = rivers[start].next {
                run[j as usize] = 0;
            }
        }
        for start in 0..rivers.len() {
            let mut line = vec![start];
            while let Mouth::River(j) = rivers[line[line.len() - 1]].next {
                line.push(j as usize);
                if line.len() > 4000 {
                    break;
                }
            }
            if rivers[line[line.len() - 1]].next == Mouth::Sea && line.len() > best.len() {
                best = line;
            }
        }
        let i = *match kind {
            "river_source" => best.get(3),
            "river_middle" => best.get(best.len() / 2),
            _ => best.get(best.len().saturating_sub(5)),
        }?;
        let (dir, ahead) = (self.river_point(i, 0.0), self.river_point(i, 0.9));
        Some(Spot { dir, facing: (ahead - dir * dir.dot(ahead)).normalized() })
    }

    /// Between the closest two regions, facing one of them.
    fn pair_spot(&self) -> Option<Spot> {
        let mut centres: Vec<V3> = self.regions.list.iter().map(|r| r.centre).collect();
        if !self.badlands.is_empty() {
            centres.push(self.badlands.centre);
        }
        let mut best: Option<(f64, V3, V3)> = None;
        for (i, &a) in centres.iter().enumerate() {
            for &b in &centres[i + 1..] {
                if best.is_none_or(|x| a.dot(b) > x.0) {
                    best = Some((a.dot(b), a, b));
                }
            }
        }
        let (_, a, b) = best?;
        // The horizon hides one from the other near the ground: over the middle, high up,
        // the two to the left and right.
        let mid = (a + b).normalized();
        Some(Spot { dir: mid, facing: mid.cross(b).normalized() })
    }

    /// A named spot for the look harness: `basin` (its shore, facing the centre), `rim` (on
    /// top of the escarpment, facing down it), `plateau` (near the top's edge, facing out),
    /// `site` (30 m from the first site, facing it), `forest_edge` (outside a forest, facing
    /// in), `coast` (just above the sea, facing it), `river` (on the bank of the biggest river
    /// well above the sea, facing downstream), `lake` (on the shore of the largest lake, facing
    /// its deepest point). None when the planet has no such place.
    pub fn spot(&self, kind: &str) -> Option<Spot> {
        let r = self.radius;
        match kind {
            // A gentle spot a little under the tree line, facing up the massif.
            "tree_line" => {
                for (_, c, reach) in self.regions.spots(crate::layout::Code::Mountains) {
                    let (e, n) = tangent_frame(c);
                    for step in (1..(reach * 1.4 / 25.0) as usize).rev() {
                        for k in 0..16 {
                            let t = f64::from(k) * std::f64::consts::TAU / 16.0;
                            let d = walk(c, e * t.cos() + n * t.sin(), step as f64 * 25.0, r);
                            let h = self.height_at(d);
                            let Some(massif) = self.massif_at(d, h).filter(|p| p.weight > 0.6) else { continue };
                            let line = self.tree_line(d, self.fields_at(d).moist, 0.0, Some(&massif));
                            if !(line - 40.0..line - 15.0).contains(&h) {
                                continue;
                            }
                            let up = (c - d * c.dot(d)).normalized();
                            let (near, far) = (self.height_at(walk(d, up, 40.0, r)), self.height_at(walk(d, up, 300.0, r)));
                            if (near - h).abs() < 14.0 && far > h + 60.0 && self.water_level_ab(face_of(d), sphere_to_face_ab(face_of(d), d).0, sphere_to_face_ab(face_of(d), d).1).is_none() {
                                return Some(Spot { dir: d, facing: up });
                            }
                        }
                    }
                }
                None
            }
            // Without the cones (`borders`) the signature view looks at the mountains.
            "signature" if self.recipe.pieces.borders => self.spot("mountains_out"),
            "basin" | "rim" | "plateau" | "crater" | "canyon" | "mesa" | "spire" | "caldera" | "signature" => {
                let towards = |c: V3, m: f64| {
                    let (e, _) = tangent_frame(c);
                    let d = walk(c, e, m, r);
                    Spot { dir: d, facing: (c - d * c.dot(d)).normalized() }
                };
                for s in &self.stamps {
                    let c = s.c;
                    match (kind, &s.shape) {
                        ("basin", ShapeRt::Basin { r: br, .. }) => {
                            let (e, _) = tangent_frame(c);
                            // From the centre outwards until the ground is 3 m above the sea.
                            let mut m = 0.0;
                            while m < br * 1.5 {
                                let d = walk(c, e, m, r);
                                if self.height_at(d) - self.sea > 3.0 {
                                    return Some(Spot { dir: d, facing: (c - d * c.dot(d)).normalized() });
                                }
                                m += 10.0;
                            }
                            return Some(towards(c, br * 0.6));
                        }
                        ("rim", ShapeRt::Esc { n, sw, .. }) => {
                            let d = walk(c, *n, sw * 0.5 + 15.0, r);
                            let down = -(*n - d * n.dot(d)).normalized();
                            return Some(Spot { dir: d, facing: down });
                        }
                        ("plateau", ShapeRt::Plateau { r: pr, fall, .. }) => {
                            let (e, _) = tangent_frame(c);
                            let d = walk(c, e, (pr - fall - 20.0).max(0.0), r);
                            return Some(Spot { dir: d, facing: (e - d * e.dot(d)).normalized() });
                        }
                        ("crater", ShapeRt::Crater { r: cr, .. }) => return Some(towards(c, *cr)),
                        ("canyon", ShapeRt::Canyon { t, .. }) => return Some(Spot { dir: c, facing: *t }),
                        ("mesa", ShapeRt::Mesa { .. }) => return Some(towards(c, s.reach_m + 150.0)),
                        ("spire", ShapeRt::Spire { r: sr, .. }) if !s.signature => return Some(towards(c, sr * 3.0 + 150.0)),
                        ("caldera", ShapeRt::Caldera { rr, w, .. }) => return Some(towards(c, rr + w * 1.5)),
                        ("signature", _) if s.signature => return Some(towards(c, s.reach_m + 400.0)),
                        _ => {}
                    }
                }
                None
            }
            // Fixed coordinates, direction then facing: the same ground whatever terrain moves.
            _ if kind.starts_with("pin:") => {
                let v: Vec<f64> = kind["pin:".len()..].split(',').filter_map(|x| x.trim().parse().ok()).collect();
                (v.len() == 6).then(|| {
                    // Squared up: rounded coordinates are a hair off a right angle.
                    let (d, f) = (v3(v[0], v[1], v[2]).normalized(), v3(v[3], v[4], v[5]));
                    Spot { dir: d, facing: (f - d * d.dot(f)).normalized() }
                })
            }
            // The coasts' forms, each found by what the shore field says (spike 17).
            "coast_cliff" | "coast_beach" | "coast_fjord" | "coast_arch" => match self.coast_spot(&kind["coast_".len()..]) {
                Some(s) => Some(s),
                None => return self.spot("coast"),
            },
            // Spike 15: a mountain valley, looking up it. `valley:x,y,z,x,y,z` pins the dir and
            // facing, so runs with other pieces stand on the same spot.
            _ if kind == "valley" || kind.starts_with("valley:") => {
                if let Some(pin) = kind.strip_prefix("valley:") {
                    let v: Vec<f64> = pin.split(',').filter_map(|x| x.trim().parse().ok()).collect();
                    return (v.len() == 6).then(|| Spot { dir: v3(v[0], v[1], v[2]).normalized(), facing: v3(v[3], v[4], v[5]).normalized() });
                }
                self.valley_spot()
            }
            // Spike 15, the signature canyon: `gorge` on its floor looking down it, `gorge_rim`
            // on its rim looking across and along. Without canyons, a river.
            // `drygorge*`: the same on the first dry canyon. `*_bank`: low beside the bed, looking
            // across it.
            // The `badlands` piece: on the brink looking in, on the floor in a narrow and in a
            // bowl, and the start of the low flight through. Without the piece, the gorge.
            // The longest river at its source, half way and at its mouth, looking downstream.
            "dunes" if self.cinder.is_some() => self.cinder.as_ref().and_then(|c| c.spot(kind, |d| self.height_at(d))),
            "dunes" | "dunes_2" | "dunes_crest" | "dunes_hollow" | "dunes_edge" => self.dune_spot(kind),
            "river_mouth_2" | "river_mouth_3" => match self.mouth_spot(usize::from(kind.ends_with('3'))) {
                Some(s) => Some(s),
                None => return self.spot("river"),
            },
            "river_source" | "river_middle" | "river_mouth" => match self.river_spot(kind) {
                Some(s) => Some(s),
                None => return self.spot("river"),
            },
            k if ["needles", "mountains", "basalt", "plateau"].iter().any(|r| k.starts_with(r)) && k.contains('_') => // (River and lake water counts as sea, so no walk starts in it.)
            match self.regions.view(kind, |d| {
                let h = self.height_at(d);
                let face = crate::math::face_of(d);
                let (a, b) = crate::math::sphere_to_face_ab(face, d);
                if self.water_level_ab(face, a, b).is_some_and(|w| w > h) { self.sea } else { h }
            }) {
                Some((dir, facing)) => Some(Spot { dir, facing }),
                None => return self.spot("river"),
            },
            // Near a rock formation of each kind, looking at it.
            "form_arch" | "form_overhang" | "form_balanced" | "form_stack" => match self.formation_spot(&kind["form_".len()..]) {
                Some(s) => Some(s),
                None => return self.spot("river"),
            },
            // Over one region, looking at its nearest neighbour.
            "regions_pair" => match self.pair_spot() {
                Some(s) => Some(s),
                None => return self.spot("river"),
            },
            "badlands_rim" | "badlands_narrow" | "badlands_bowl" | "badlands_fly" | "badlands_side" => match self.badlands.view(&kind["badlands_".len()..], |d| self.height_at(d)) {
                Some((dir, facing)) => Some(Spot { dir, facing }),
                None => return self.spot("river"),
            },
            "gorge" | "gorge_rim" | "gorge_bank" | "drygorge" | "drygorge_rim" | "drygorge_bank" => {
                let canyon = if kind.starts_with("dry") { self.canyons.list.iter().find(|c| c.dry) } else { self.canyons.list.first() };
                let Some(c) = canyon else { return self.spot("river") };
                let k = c.course.len() / 2;
                let (d, floor) = c.course[k];
                // Downstream, towards the mouth.
                let ahead = c.course[k.saturating_sub(3)].0;
                let along = (ahead - d * d.dot(ahead)).normalized();
                if kind.ends_with("gorge") {
                    return Some(Spot { dir: d, facing: along });
                }
                let side = d.cross(along).normalized();
                if kind.ends_with("_bank") {
                    let at = walk(d, side, 24.0, self.radius);
                    let f = along * 0.6 - side;
                    return Some(Spot { dir: at, facing: (f - at * at.dot(f)).normalized() });
                }
                let mut m = c.floor_m * 0.5;
                while m < 900.0 && self.height_at(walk(d, side, m, self.radius)) < floor + 0.9 * c.median_depth_m {
                    m += 10.0;
                }
                let at = walk(d, side, m + 25.0, self.radius);
                Some(Spot { dir: at, facing: ((along - side) - at * at.dot(along - side)).normalized() })
            }
            // Spike 15, where a flight begins (`--start`): ground flat and dry enough for the
            // ship and the player, beside the signature canyon's mouth, on its rim, or at the foot
            // of a chain. `facing` points at what there is to see.
            // Beside a region's landing spot (the `regions` piece): on its level square.
            "start_needles" | "start_massif" | "start_basalt" => {
                let region = match kind {
                    "start_needles" => "needles_pad",
                    "start_massif" => "mountains_pad",
                    _ => "basalt_pad",
                };
                let (dir, facing) = self.regions.view(region, |d| self.height_at(d))?;
                // (The view's camera stands 32 m short of the spot's middle.)
                let at = walk(dir, facing, 32.0, self.radius);
                Some(Spot { dir: at, facing: (facing - at * at.dot(facing)).normalized() })
            }
            "start_canyon" => self.canyon_mouth_start(),
            "start_canyon_rim" => self.canyon_rim_start(),
            // `site`: the first site proper; `site:<kind>`: the first of a kind; `landmark`: the
            // first landmark. Standing outside the footprint, facing the centre.
            _ if kind == "site" || kind == "landmark" || kind.starts_with("site:") => {
                use crate::recipe::SiteCategory;
                let s = self.sites.iter().find(|s| match kind {
                    "site" => s.category == SiteCategory::Site,
                    "landmark" => s.category == SiteCategory::Landmark,
                    k => s.id == k["site:".len()..],
                })?;
                let (e, _) = tangent_frame(s.dir);
                let d = walk(s.dir, e, s.footprint_m + if s.category == SiteCategory::Landmark { 120.0 } else { 12.0 }, r);
                Some(Spot { dir: d, facing: (s.dir - d * s.dir.dot(d)).normalized() })
            }
            "plain" => self.landing_plain().map(|p| p.spot),
            // The floating island, looking north; `island_edge` stands on its northern edge.
            "rift_high" | "rift_rim" | "rift_floor" | "rift_fly" | "rift_plain" | "rift_start" | "impact_rim" | "impact_peak" | "impact_horizon" | "pan" | "cinder_start" => self.cinder.as_ref().and_then(|c| c.spot(kind, |d| self.height_at(d))),
            "island" | "island_edge" | "group" | "group_from" | "group_wall" => self.islands.first().map(|i| Spot { dir: i.origin.normalized(), facing: -i.axes[2] }),
            // A pinned plain, `plain:<lattice index>:<bearing>`: the same camera on two planets.
            _ if kind.starts_with("plain:") => {
                let (i, b) = kind["plain:".len()..].split_once(':')?;
                let (i, b) = (i.parse().ok().filter(|&i| i < PLAIN_LATTICE)?, b.parse::<f64>().ok()?.to_radians());
                let d = plain_candidate(i);
                let (e, n) = tangent_frame(d);
                Some(Spot { dir: d, facing: e * b.cos() + n * b.sin() })
            }
            "river" => {
                use crate::drainage::Mouth;
                let downstream = |i: usize, steps: usize| {
                    let mut at = i;
                    for _ in 0..steps {
                        match self.coarse.rivers[at].next {
                            Mouth::River(j) => at = j as usize,
                            _ => break,
                        }
                    }
                    self.coarse.rivers[at].dir
                };
                let (i, rv) = self
                    .coarse.rivers
                    .iter()
                    .enumerate()
                    .filter(|(i, rv)| rv.bed_m - self.sea > 8.0 && downstream(*i, 6) != rv.dir)
                    .max_by(|a, b| a.1.catchment_km2.total_cmp(&b.1.catchment_km2))?;
                let c = rv.dir;
                let ahead = downstream(i, 6);
                let down = (ahead - c * c.dot(ahead)).normalized();
                let side = c.cross(down).normalized();
                let mut m = 5.0;
                let mut d = walk(c, side, m, r);
                while m < 150.0 && (self.sample(d).water_depth > 0.0 || self.height_at(d) < rv.level_m + 0.5) {
                    m += 5.0;
                    d = walk(c, side, m, r);
                }
                let f = down - side * 0.5;
                Some(Spot { dir: d, facing: (f - d * f.dot(d)).normalized() })
            }
            "lake" => {
                let l = self.coarse.lakes.iter().max_by(|a, b| a.area_m2.total_cmp(&b.area_m2))?;
                let c = l.deepest;
                let (e, n) = tangent_frame(c);
                // The nearest dry shore over eight headings, a metre above the level.
                let mut best: Option<(f64, V3)> = None;
                for k in 0..8 {
                    let a = k as f64 * std::f64::consts::TAU / 8.0;
                    let t = e * a.cos() + n * a.sin();
                    let mut m = 10.0;
                    while m < 4000.0 {
                        let d = walk(c, t, m, r);
                        if self.height_at(d) > l.level_m + 1.0 {
                            if best.is_none_or(|b| m < b.0) {
                                best = Some((m, d));
                            }
                            break;
                        }
                        m += 10.0;
                    }
                }
                let (_, d) = best?;
                Some(Spot { dir: d, facing: (c - d * c.dot(d)).normalized() })
            }
            "forest_edge" | "coast" => {
                let mut rng = 0x2545F4914F6CDD1Du64 ^ (self.recipe.seed as u64);
                let mut next = || {
                    rng ^= rng << 13;
                    rng ^= rng >> 7;
                    rng ^= rng << 17;
                    (rng >> 11) as f64 / (1u64 << 53) as f64
                };
                for _ in 0..20_000 {
                    let z = next() * 2.0 - 1.0;
                    let phi = next() * std::f64::consts::TAU;
                    let rr = (1.0 - z * z).sqrt();
                    let d = v3(rr * phi.cos(), z, rr * phi.sin());
                    let (e, _) = tangent_frame(d);
                    let s = self.sample(d);
                    if s.height_above_sea < 2.0 || s.slope_deg > 15.0 {
                        continue;
                    }
                    let ahead = walk(d, e, 40.0, r);
                    if kind == "coast" {
                        if s.height_above_sea < 6.0 && self.height_at(ahead) - self.sea < -1.0 {
                            return Some(Spot { dir: d, facing: e });
                        }
                    } else {
                        let here = self.scatter_density_at(d, s.biome as u8, s.height_above_sea, Some("tree"));
                        let sa = self.sample(ahead);
                        let there = self.scatter_density_at(ahead, sa.biome as u8, sa.height_above_sea, Some("tree"));
                        if here < 0.1 && there > 0.5 && sa.height_above_sea > 0.0 {
                            return Some(Spot { dir: d, facing: e });
                        }
                    }
                }
                None
            }
            _ => None,
        }
    }
}

/// Lattice of the landing plain's candidates.
const PLAIN_LATTICE: usize = 6000;

fn plain_candidate(i: usize) -> V3 {
    let golden = std::f64::consts::PI * (3.0 - 5f64.sqrt());
    let y = 1.0 - 2.0 * (i as f64 + 0.5) / PLAIN_LATTICE as f64;
    let k = (1.0 - y * y).sqrt();
    let th = golden * i as f64;
    v3(k * th.cos(), y, k * th.sin())
}

/// The landing plain a planet picks: its lattice index and the bearing of its skyline (degrees
/// from east towards north) pin it for another run.
#[derive(Copy, Clone, Debug)]
pub struct LandingPlain {
    pub index: usize,
    pub bearing_deg: f64,
    pub spot: Spot,
}

impl Planet {
    /// Flat inland ground next to rugged country, facing the highest thing on its skyline.
    /// Candidates are judged by fields the terrain pieces leave alone (continentalness, erosion,
    /// weirdness); "dry and level" and the skyline are read off the ground itself, so another
    /// planet may pick another plain: pin it (`plain:<index>:<bearing>`) to compare.
    pub fn landing_plain(&self) -> Option<LandingPlain> {
        let r = self.radius;
        let ring = |c: V3, m: f64, k: usize| {
            let (e, n) = tangent_frame(c);
            let a = k as f64 * std::f64::consts::TAU / 16.0;
            walk(c, e * a.cos() + n * a.sin(), m, r)
        };
        let mut candidates: Vec<(f64, usize)> = (0..PLAIN_LATTICE)
            .filter_map(|i| {
                let d = plain_candidate(i);
                let f = self.fields_at(d);
                if d.y.abs() > 0.6 || f.erosion < 0.4 || !(0.08..0.6).contains(&f.elev) {
                    return None;
                }
                let mut rugged = 0.0;
                for m in [2000.0, 3500.0, 5000.0] {
                    for k in 0..16 {
                        let f = self.fields_at(ring(d, m, k));
                        if f.erosion < 0.2 && f.elev > 0.0 {
                            rugged += f.get(FieldName::Peaks).max(0.0);
                        }
                    }
                }
                Some((rugged, i))
            })
            .collect();
        candidates.sort_by(|a, b| b.0.total_cmp(&a.0).then(a.1.cmp(&b.1)));
        let level = |d: V3| {
            let h = self.height_at(d);
            h - self.sea > 3.0
                && [60.0, 250.0].iter().all(|&m| {
                    (0..16).step_by(2).all(|k| {
                        let p = ring(d, m, k);
                        (self.height_at(p) - h).abs() < m * 0.1 && self.sample(p).water_depth <= 0.0
                    })
                })
        };
        let index = candidates.iter().map(|c| c.1).find(|&i| level(plain_candidate(i)))?;
        let d = plain_candidate(index);
        // The skyline: the bearing whose ground stands highest above the eye's horizontal.
        let eye = r + self.height_at(d) + 1.7;
        let (e, n) = tangent_frame(d);
        let mut best = (f64::MIN, e);
        for k in 0..72 {
            let a = k as f64 * std::f64::consts::TAU / 72.0;
            let t = e * a.cos() + n * a.sin();
            let mut m = 500.0;
            while m <= 8000.0 {
                let top = r + self.height_at(walk(d, t, m, r));
                let th = m / r;
                let angle = (top * th.cos() - eye).atan2(top * th.sin());
                if angle > best.0 {
                    best = (angle, t);
                }
                m += 100.0;
            }
        }
        let bearing_deg = best.1.dot(n).atan2(best.1.dot(e)).to_degrees();
        Some(LandingPlain { index, bearing_deg, spot: Spot { dir: d, facing: best.1 } })
    }
}

/// The direction of pixel (x, y) of a local map: `px` x `px` pixels covering `radius_m` metres to
/// each side of `centre`, north up, east to the right. Metres are metres on the surface:
/// the pixel is walked to from the centre along its bearing.
pub fn local_map_dir(centre: V3, planet_radius: f64, radius_m: f64, px: usize, x: usize, y: usize) -> V3 {
    let half = px as f64 / 2.0;
    let east_m = (x as f64 + 0.5 - half) / half * radius_m;
    let north_m = (half - y as f64 - 0.5) / half * radius_m;
    let (east, north) = tangent_frame(centre);
    let m = east_m.hypot(north_m);
    if m < 1e-9 {
        return centre;
    }
    walk(centre, (east * east_m + north * north_m) * (1.0 / m), m, planet_radius)
}

/// Where a direction lies from a map's centre, in metres east and north (the inverse of
/// `local_map_dir`, used to put pins on the picture). Exact on the surface.
pub fn local_offset(centre: V3, planet_radius: f64, d: V3) -> (f64, f64) {
    let (east, north) = tangent_frame(centre);
    let t = d - centre * d.dot(centre);
    let m = planet_radius * centre.dot(d).clamp(-1.0, 1.0).acos();
    let len = t.length();
    if len < 1e-12 {
        return (0.0, 0.0);
    }
    (t.dot(east) / len * m, t.dot(north) / len * m)
}

/// A 5 x 5 pixel dot at a direction.
pub fn mark(img: &mut [u8], w: usize, h: usize, d: V3, c: [u8; 3]) {
    mark_n(img, w, h, d, c, 2)
}

/// A (2n+1) square dot at a direction.
pub fn mark_n(img: &mut [u8], w: usize, h: usize, d: V3, c: [u8; 3], n: isize) {
    let lon = d.z.atan2(d.x);
    let lat = d.y.clamp(-1.0, 1.0).asin();
    let x = ((lon + std::f64::consts::PI) / std::f64::consts::TAU * w as f64) as isize;
    let y = ((std::f64::consts::FRAC_PI_2 - lat) / std::f64::consts::PI * h as f64) as isize;
    for dy in -n..=n {
        for dx in -n..=n {
            let xx = (x + dx).rem_euclid(w as isize) as usize;
            let yy = (y + dy).clamp(0, h as isize - 1) as usize;
            let k = (yy * w + xx) * 3;
            img[k..k + 3].copy_from_slice(&c);
        }
    }
}
