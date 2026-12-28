//! The planet as the simulation sees it: generator, centre (world, f64) and the field model.
use bevy::math::DVec3;
use bevy::prelude::*;
use flight_core::{Field, PlanetEnv};
use planet_core::{BakeStats, Planet, Recipe, V3};
use std::sync::Arc;
use warp_core::{PlanetDef, PlanetId};

/// Every planet recipe, embedded at build time: `content/planet/<id>.json`.
pub const RECIPES: &[(&str, &str)] = &[
    ("hearth", include_str!("../../../content/planet/hearth.json")),
    ("cinder", include_str!("../../../content/planet/cinder.json")),
];

pub fn recipe_for(def: &PlanetDef) -> Result<Recipe, String> {
    let text = RECIPES.iter().find(|(id, _)| *id == def.recipe).map(|(_, t)| *t).ok_or_else(|| format!("planet {}: no recipe '{}' in content/planet", def.name, def.recipe))?;
    let pieces = planet_core::Pieces::parse(&def.terrain_pieces.join(",")).map_err(|e| format!("planet {}: {e}", def.name))?;
    Recipe::for_planet_with(text, def.seed, def.radius, pieces).map_err(|e| format!("content/planet/{}.json: {e}", def.recipe))
}

pub fn places_for(recipe: &str) -> Vec<planet_core::Place> {
    crate::content_files("place")
        .iter()
        .map(|f| content_core::parse_strict::<planet_core::Place>(&format!("content/place/{}", f.path), &f.text).unwrap_or_else(|e| panic!("{e}")))
        .filter(|p| p.planet == recipe)
        .collect()
}

/// Where the coarse layers are cached:`EXO_CACHE_DIR`, else `target/terrain-cache`.
pub fn cache_dir() -> std::path::PathBuf {
    std::env::var_os("EXO_CACHE_DIR").map(Into::into).unwrap_or_else(|| "target/terrain-cache".into())
}

pub fn to_v3(d: DVec3) -> V3 {
    planet_core::v3(d.x, d.y, d.z)
}
pub fn from_v3(v: V3) -> DVec3 {
    DVec3::new(v.x, v.y, v.z)
}

#[derive(Resource, Clone)]
pub struct PlanetRes {
    pub pgen: Arc<Planet>,
    // Resolve terrain heights once per bake, shared between sensor sweeps.
    pub(crate) ridge_sites: Arc<[crate::starter_ship::wreck::Site]>,
    /// World position of the centre (f64, never shifted: physics runs in f64 world space).
    pub centre: DVec3,
    pub radius: f64,
    pub sea: f64,
    /// Largest |height| over the planet, for chunk bounds.
    pub relief: f64,
    pub field: Field,
    pub bake_ms: f64,
    pub id: PlanetId,
}

impl PlanetRes {
    pub fn load(id: PlanetId, def: &PlanetDef) -> PlanetRes {
        Self::load_with_stats(id, def).0
    }
    pub fn load_with_stats(id: PlanetId, def: &PlanetDef) -> (PlanetRes, BakeStats) {
        Self::load_for_run(id, def, false)
    }

    pub fn load_for_run(id: PlanetId, def: &PlanetDef, ridge: bool) -> (PlanetRes, BakeStats) {
        let recipe = recipe_for(def).unwrap_or_else(|e| panic!("{e}"));
        let mut p = Planet::new(recipe);
        p.ceiling_m = def.terrain_ceiling_m.map_or(f64::INFINITY, |c| p.recipe.terrain_ceiling(c));
        if p.recipe.alpine().is_some() {
            println!("alpine: {} has a terrain ceiling of {:.0} m", def.name, p.ceiling_m);
        }
        p.set_places(places_for(&def.recipe)).unwrap_or_else(|e| panic!("content/place: {e}"));
        if ridge {
            crate::starter_ship::wreck::place_sites(&mut p);
        }
        let st = p.bake_with(0, Some(&cache_dir()), false);
        if let Some(e) = p.placement_error() {
            panic!("content/planet/{}.json: bake: {e}", def.recipe);
        }
        // The quotas are tuned to 5 km (landform counts do not grow with the area until the density
        // rules step 5); at another radius a miss is a warning, `cargo test -p planet_core` checks them at 5 km.
        for m in &st.quota_misses {
            eprintln!("content/planet/{}.json: {m}", def.recipe);
        }
        let (lo, hi) = p.height_range;
        let mut res = PlanetRes {
            ridge_sites: Arc::default(),
            radius: p.radius,
            sea: p.drawn_sea(),
            relief: lo.abs().max(hi.abs()),
            pgen: Arc::new(p),
            centre: def.centre(),
            // Gravity reaches at least two atmospheres up: a drive starts at 1.5 atmospheres, and a
            // walker in the cabin needs the field there (6000 m ends inside the atmosphere of a big planet).
            field: Field { atmosphere_height: def.atmosphere_height, gravity_end_height: Field::default().gravity_end_height.max(2.0 * def.atmosphere_height), ..Field::default() },
            bake_ms: st.bake_ms,
            id,
        };
        if ridge {
            res.ridge_sites = crate::starter_ship::wreck::resolve_sites(&res).into();
        }
        (res, st)
    }
    pub fn surface(&self, dir: DVec3) -> f64 {
        self.radius + self.pgen.height_at(to_v3(dir.normalize()))
    }
    pub fn up(&self, world: DVec3) -> DVec3 {
        (world - self.centre).normalize()
    }
    /// The air outside any hull at a world point, 0..1: full on the ground, none above the
    /// atmosphere, and none anywhere on a planet without one (`atmosphere_height` 0).
    pub fn ambient_air(&self, world: DVec3) -> f64 {
        if self.field.atmosphere_height <= 0.0 {
            return 0.0;
        }
        self.density_at(world).clamp(0.0, 1.0)
    }
    pub fn above_ground(&self, world: DVec3) -> f64 {
        let p = world - self.centre;
        p.length() - self.radius - self.pgen.ground_under(to_v3(p))
    }
}

impl PlanetEnv for PlanetRes {
    fn to_planet(&self, world: DVec3) -> DVec3 {
        world - self.centre
    }
    fn radius(&self) -> f64 {
        self.radius
    }
    fn ground_under(&self, p: DVec3) -> f64 {
        self.pgen.ground_under(to_v3(p))
    }
    fn height_at(&self, dir: DVec3) -> f64 {
        self.pgen.height_at(to_v3(dir.normalize()))
    }
    fn field(&self) -> &Field {
        &self.field
    }
}
