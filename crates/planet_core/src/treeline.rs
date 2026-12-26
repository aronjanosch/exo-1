//! Spike 17 piece 4, the tree line (`borders`): closed forest, scattered dwarfs, meadow, bare
//! rock, snow. One height per point, under the snow, higher where it is moist and on the slope that
//! faces the sun, wavering at two scales so it is never a contour. The ground's colour carries it
//! as far as the planet is seen; the plants (`vegetation.rs`) read the same height.

use crate::math::*;
use crate::planet::Planet;
use crate::regions::{Kind, RegionPlace};
use crate::rivers::vnoise;

/// How far the trees end under the snow (m): on open country, and on a massif.
const GAP_M: [f64; 2] = [85.0, 150.0];
/// How far the meadow reaches over the line (m); rock lies above.
const MEADOW_M: f64 = 75.0;
/// How far under the line the ground is forest-coloured (m): a narrow belt on open country,
/// where the lowland keeps its colour, and the whole flank on a massif.
const BAND_M: [f64; 2] = [90.0, 650.0];

/// Slopes (degrees) over which soil, and with it forest and meadow, gives way to rock.
pub(crate) const SOIL_DEG: [f64; 2] = [44.0, 56.0];

/// What the tree line makes of the ground at a point.
pub(crate) struct Timber {
    pub colour: [f32; 3],
    /// How much of the colour the ground takes.
    pub weight: f32,
    /// The share under forest or meadow: no rock is painted there.
    pub green: f32,
}

const FOREST: [f32; 3] = [0.13, 0.27, 0.12];
const MEADOW: [f32; 3] = [0.56, 0.60, 0.28];
const ROCK: [f32; 3] = [0.47, 0.45, 0.43];

/// How far a slope faces the sun, -1..1: towards the equator. 0 on flat ground.
pub(crate) fn sunny(dir: V3, nrm: V3) -> f64 {
    let north = (v3(0.0, 1.0, 0.0) - dir * dir.y).normalized();
    let out = nrm - dir * nrm.dot(dir);
    // (Fully from 15 degrees on.)
    (-out.dot(north) * dir.y.signum() / 0.26).clamp(-1.0, 1.0)
}

impl Planet {
    /// The height (m over the base radius) trees end at. `massif`: the mountains region here.
    pub(crate) fn tree_line(&self, dir: V3, moist: f64, sunny: f64, massif: Option<&RegionPlace>) -> f64 {
        let open = self.sea + self.recipe.material.cap_height_m as f64 * self.look_scale() - GAP_M[0];
        let line = match massif {
            Some(p) => open + (p.base + 380.0 - GAP_M[1] - open) * p.weight,
            None => open,
        };
        let p = dir * self.radius;
        line + 45.0 * moist.clamp(-1.0, 1.0) + 35.0 * sunny + 50.0 * vnoise(p * (1.0 / 380.0) + v3(17.0, 3.0, 11.0)) + 25.0 * vnoise(p * (1.0 / 90.0))
    }

    pub(crate) fn massif_at(&self, dir: V3, h: f64) -> Option<RegionPlace> {
        self.regions.place_at(dir, h).filter(|p| p.kind == Kind::Mountains)
    }

    /// What the tree line makes of the ground here: a colour and how much of it. `crest` 0..1
    /// keeps forest off sharp backs; `bare` 0..1 is ground that is something else (badlands,
    /// dune sand, snow is painted over it anyway).
    #[allow(clippy::too_many_arguments)]
    pub(crate) fn timber(&self, dir: V3, h: f64, moist: f64, sunny: f64, slope: f64, crest: f64, bare: f64, region: Option<RegionPlace>) -> Option<Timber> {
        if !self.recipe.pieces.borders || bare >= 1.0 || h - self.sea < 2.0 {
            return None;
        }
        // (Cheap first: most of the land lies far under any line.)
        let lowest = self.sea + self.recipe.material.cap_height_m as f64 * self.look_scale() - GAP_M[0] - 130.0 - BAND_M[0];
        if h < lowest && region.is_none() {
            return None;
        }
        // (The caller already knows the region: asking again is dear.)
        let massif = region.filter(|p| p.kind == Kind::Mountains);
        let line = self.tree_line(dir, moist, sunny, massif.as_ref());
        let band = BAND_M[0] + (BAND_M[1] - BAND_M[0]) * massif.map_or(0.0, |p| p.weight);
        if h < line - band {
            return None;
        }
        // Forest needs water, except on a massif; nothing holds on a face.
        let wet = smoothstep(-0.45, -0.1, moist).max(massif.map_or(0.0, |p| p.weight));
        let soil = 1.0 - smoothstep(SOIL_DEG[0], SOIL_DEG[1], slope);
        // The dwarf zone: forest breaking into patches over the last metres under the line.
        let patch = vnoise(dir * (self.radius / 34.0) + v3(5.0, 29.0, 2.0));
        let open = smoothstep(-0.15, 0.15, (h - (line - 25.0)) / 45.0 + 0.6 * patch).max(crest);
        let forest = 0.85 * (1.0 - open) * wet * soil * smoothstep(line - band, line - band + 60.0, h);
        let rocky = smoothstep(line + MEADOW_M - 15.0, line + MEADOW_M + 15.0, h + 20.0 * patch).max(1.0 - soil);
        let meadow = 0.75 * open * (1.0 - rocky) * wet.max(0.3) * smoothstep(line - 60.0, line - 20.0, h);
        let rock = 0.8 * rocky * smoothstep(line - 10.0, line + 30.0, h);
        let sum = forest + meadow + rock;
        if sum <= 0.0 {
            return None;
        }
        let colour = [0, 1, 2].map(|c| ((FOREST[c] as f64 * forest + MEADOW[c] as f64 * meadow + ROCK[c] as f64 * rock) / sum) as f32);
        let weight = (sum.min(1.0) * (1.0 - bare)) as f32;
        let green = (((forest + meadow) / sum.max(1.0)).min(1.0) * (1.0 - bare)) as f32;
        Some(Timber { colour, weight, green })
    }
}
