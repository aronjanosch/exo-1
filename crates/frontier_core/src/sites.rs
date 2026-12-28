//! Which ground to build on: random land points of a planet, sorted into terrain classes by the
//! shape of their patch. The classes are there to compare layouts on contrasting ground, `Steep`
//! on purpose where a port should fail.
use crate::Rng;
use crate::ground::{Ground, HALF};
use glam::{DVec2, dvec2};
use planet_core::{Planet, V3, look::tangent_frame, v3};
use serde::Serialize;

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize)]
pub enum Class {
    /// Under 3° everywhere that counts.
    Plain,
    /// Water in the patch, dry ground for a pad.
    Shore,
    /// An even slope of 7 to 16°.
    Hillside,
    /// Ground falls away on two opposite sides.
    Ridge,
    /// Ground rises on two opposite sides.
    Valley,
    /// Broken: heights change without one main direction.
    Rough,
    /// Over 20° on average.
    Steep,
}

pub const CLASSES: [Class; 7] = [Class::Plain, Class::Shore, Class::Hillside, Class::Ridge, Class::Valley, Class::Rough, Class::Steep];

#[derive(Clone, Copy, Debug, Serialize)]
pub struct Shape {
    pub mean_slope_deg: f64,
    pub relief_m: f64,
    /// Slope of the best-fitting plane.
    pub tilt_deg: f64,
    /// Mean height beside the centre line across the main axis, minus the height on it (m):
    /// negative on a ridge, positive in a valley.
    pub bowl_m: f64,
    pub water_share: f64,
}

pub fn shape(g: &Ground) -> Shape {
    let r = 100.0;
    let pts: Vec<DVec2> = (0..21).flat_map(|j| (0..21).map(move |i| dvec2(i as f64 - 10.0, j as f64 - 10.0) * r / 10.0)).filter(|p| p.length() <= r).collect();
    let n = pts.len() as f64;
    let hs: Vec<f64> = pts.iter().map(|&p| g.height(p)).collect();
    let mean = hs.iter().sum::<f64>() / n;
    // Least squares on a symmetric point set: the cross terms cancel.
    let sxx = pts.iter().map(|p| p.x * p.x).sum::<f64>();
    let tilt = pts.iter().zip(&hs).fold(DVec2::ZERO, |a, (p, h)| a + *p * (h - mean)) / sxx;
    let bowl = (0..8)
        .map(|k| {
            let across = DVec2::from_angle(k as f64 / 8.0 * std::f64::consts::PI);
            let along = across.perp();
            let line = |off: f64| (-3..=3).map(|i| { let p = across * off + along * i as f64 * 15.0; g.height(p) - tilt.dot(p) }).sum::<f64>() / 7.0;
            (line(60.0) + line(-60.0)) / 2.0 - line(0.0)
        })
        .fold(0.0, |a: f64, b| if b.abs() > a.abs() { b } else { a });
    Shape {
        mean_slope_deg: pts.iter().map(|&p| g.slope_deg(p, 5.0)).sum::<f64>() / n,
        relief_m: hs.iter().fold(f64::MIN, |a, &b| a.max(b)) - hs.iter().fold(f64::MAX, |a, &b| a.min(b)),
        tilt_deg: tilt.length().atan().to_degrees(),
        bowl_m: bowl,
        water_share: pts.iter().filter(|&&p| g.wet(p)).count() as f64 / n,
    }
}

pub fn classify(s: &Shape) -> Option<Class> {
    Some(match s {
        s if s.water_share > 0.45 => return None,
        s if s.water_share > 0.08 => Class::Shore,
        s if s.mean_slope_deg > 20.0 => Class::Steep,
        s if s.mean_slope_deg < 3.0 && s.relief_m < 8.0 => Class::Plain,
        s if s.bowl_m < -6.0 => Class::Ridge,
        s if s.bowl_m > 6.0 => Class::Valley,
        s if s.tilt_deg > 7.0 && s.tilt_deg > 0.75 * s.mean_slope_deg => Class::Hillside,
        s if s.mean_slope_deg > 6.0 => Class::Rough,
        _ => return None,
    })
}

#[derive(Clone)]
pub struct Site {
    pub class: Class,
    /// Counts up within a class.
    pub nr: usize,
    pub dir: V3,
    pub shape: Shape,
    pub ground: Ground,
}

impl Site {
    pub fn name(&self) -> String {
        format!("{:?}-{}", self.class, self.nr).to_lowercase()
    }
    pub fn lat_lon(&self) -> (f64, f64) {
        (self.dir.y.clamp(-1.0, 1.0).asin().to_degrees(), self.dir.z.atan2(self.dir.x).to_degrees())
    }
}

/// What the search met: how often each class turned up among the land points tried.
#[derive(Clone, Debug, Default, Serialize)]
pub struct Survey {
    pub tried: usize,
    pub sea: usize,
    pub taken: usize,
    pub unclassed: usize,
    pub found: Vec<(Class, usize)>,
}

/// The first `per_class` sites of each class from a seeded random walk over the planet, away from
/// the places and settlements that already stand there.
pub fn find(p: &Planet, seed: u64, per_class: usize, max_tries: usize) -> (Vec<Site>, Survey) {
    let mut rng = Rng::derive(seed, 0x51_7e);
    let mut out: Vec<Site> = Vec::new();
    let mut survey = Survey::default();
    let mut seen = [0usize; CLASSES.len()];
    for _ in 0..max_tries {
        let d = rng.direction();
        let dir = v3(d.x, d.y, d.z);
        survey.tried += 1;
        if p.sample(dir).height_above_sea < 1.5 {
            survey.sea += 1;
            continue;
        }
        if !p.sites_near(dir, HALF * 1.5).is_empty() {
            survey.taken += 1;
            continue;
        }
        // Cheap look first: most points need no full patch.
        let coarse = coarse_patch(p, dir);
        let Some(guess) = classify(&shape(&coarse)) else {
            survey.unclassed += 1;
            continue;
        };
        let c = CLASSES.iter().position(|&c| c == guess).expect("listed");
        seen[c] += 1;
        if out.iter().filter(|s| s.class == guess).count() >= per_class {
            if CLASSES.iter().all(|c| out.iter().filter(|s| s.class == *c).count() >= per_class) {
                break;
            }
            continue;
        }
        let ground = Ground::from_planet(p, dir);
        let shape = shape(&ground);
        if classify(&shape) == Some(guess) {
            let nr = out.iter().filter(|s| s.class == guess).count();
            out.push(Site { class: guess, nr, dir, shape, ground });
        }
    }
    survey.found = CLASSES.into_iter().zip(seen).collect();
    out.sort_by_key(|s| (s.class, s.nr));
    (out, survey)
}

/// The patch from a 10 m grid, filled in between: 35² instead of 171² samples.
fn coarse_patch(p: &Planet, dir: V3) -> Ground {
    const M: usize = 35;
    let step = 2.0 * HALF / (M - 1) as f64;
    let (east, north) = tangent_frame(dir);
    let s: Vec<_> = (0..M * M)
        .map(|k| {
            let q = dvec2((k % M) as f64, (k / M) as f64) * step - HALF;
            let s = p.sample((dir * p.radius + east * q.x + north * q.y).normalized());
            (s.height, s.water_depth)
        })
        .collect();
    let mut g = Ground::from_fn(|q| {
        let g = ((q + HALF) / step).clamp(DVec2::ZERO, DVec2::splat((M - 1) as f64 - 1e-9));
        let (i, j) = (g.x as usize, g.y as usize);
        let (u, v) = (g.x - i as f64, g.y - j as f64);
        let h = |i: usize, j: usize| s[j * M + i].0;
        (h(i, j) * (1.0 - u) + h(i + 1, j) * u) * (1.0 - v) + (h(i, j + 1) * (1.0 - u) + h(i + 1, j + 1) * u) * v
    });
    for (k, w) in g.water.iter_mut().enumerate() {
        let q = (Ground::at(k) + HALF) / step;
        *w = s[(q.y.round() as usize).min(M - 1) * M + (q.x.round() as usize).min(M - 1)].1;
    }
    g
}

/// The planets the spike builds on.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum World {
    /// Hearth as the game ships it: 5 km, no terrain pieces, with its places.
    Hearth,
    /// Hearth at 30 km with the terrain pieces of spike 15.
    HearthBig,
    /// Cinder as the game ships it: another biome set.
    Cinder,
}

impl World {
    pub fn parse(s: &str) -> Option<World> {
        Some(match s {
            "hearth" => World::Hearth,
            "hearth30" => World::HearthBig,
            "cinder" => World::Cinder,
            _ => return None,
        })
    }

    /// Bakes the planet. `content` is the content folder; `cache` keeps the coarse layer.
    pub fn bake(self, content: &std::path::Path, planet_seed: Option<i32>, cache: Option<&std::path::Path>) -> Result<Planet, String> {
        use planet_core::{Ceilings, Pieces, Place, Recipe};
        let read = |f: std::path::PathBuf| std::fs::read_to_string(&f).map_err(|e| format!("{}: {e}", f.display()));
        let (recipe, seed, radius, pieces) = match self {
            World::Hearth => ("hearth", 1337, 5_000.0, ""),
            World::HearthBig => ("hearth", 1337, 30_000.0, "relief,plates,rain,valleys,alpine,canyons,badlands,regions"),
            World::Cinder => ("cinder", 4242, 5_000.0, ""),
        };
        let text = read(content.join(format!("planet/{recipe}.json")))?;
        let mut p = Planet::new(Recipe::for_planet_with(&text, planet_seed.unwrap_or(seed), radius, Pieces::parse(pieces)?)?);
        // As the game does it: the 5 km planets of `system.json` have no ceiling.
        if self == World::HearthBig {
            p.ceiling_m = p.recipe.terrain_ceiling(Ceilings::with_atmosphere(radius, 10_000.0).terrain_max);
        }
        let mut files: Vec<_> = std::fs::read_dir(content.join("place")).map_err(|e| e.to_string())?.flatten().map(|e| e.path()).collect();
        files.sort();
        let mut places: Vec<Place> = Vec::new();
        for f in files.into_iter().filter(|f| f.extension().is_some_and(|x| x == "json")) {
            let place: Place = content_core::parse_strict(&f.display().to_string(), &read(f.clone())?)?;
            // The port this spike exports is not there yet when its own site is chosen.
            if place.planet == recipe && !place.id.starts_with("frontier_port") {
                places.push(place);
            }
        }
        p.set_places(places)?;
        p.bake_with(0, cache, false);
        // Biome quotas and places under water are reported, not fatal: at 30 km the shipped places
        // were never fitted to this ground, and the port looks for its own.
        if let Some(e) = p.placement_error() {
            eprintln!("bake warning: {e}");
        }
        Ok(p)
    }
}
