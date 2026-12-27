//! Which plant stands where and how densely (the `regions` piece). A habitat grid per scatter
//! cell holds what the ground there is like; every candidate spot reads it, so a rejected spot
//! costs no height. Rocks keep the rules of `scatter.rs`.

use crate::math::*;
use crate::planet::Planet;
use crate::regions::Kind;
use crate::rivers::vnoise;

/// Metres between the habitat grid's nodes, at most.
const NODE_M: f64 = 32.0;
/// A shore or river bank reaches this far from water, and this high over it (m).
const BANK_M: f64 = 28.0;
const BANK_UP_M: f64 = 6.0;

#[derive(Clone, Copy, Default)]
struct Node {
    h: f64,
    moist: f64,
    temp: f64,
    /// Height above the sea, lake or river here.
    above: f64,
    /// 1 where a river or lake lies within `BANK_M`.
    water: f64,
    biome: u8,
    needles: f64,
    massif: f64,
    basalt: f64,
    /// The height trees end at.
    line: f64,
    /// Where on the sphere, for the slope's side.
    dir: V3,
}

/// The habitat at one spot.
#[derive(Clone, Copy)]
pub(crate) struct Habitat {
    pub h: f64,
    pub line: f64,
    pub biome: u8,
    /// -1 arid to 1 soaked: the climate's moisture, more in hollows and by water.
    wet: f64,
    warm: f64,
    /// Over the surroundings (+) or in a hollow (-), m.
    rise: f64,
    slope_deg: f64,
    above: f64,
    bank: f64,
    needles: f64,
    massif: f64,
    basalt: f64,
}

pub(crate) struct Cell {
    face: usize,
    a0: f64,
    b0: f64,
    step: f64,
    step_m: f64,
    /// Nodes per side, one beyond the cell on every edge included.
    w: usize,
    nodes: Vec<Node>,
}

impl Cell {
    pub fn new(planet: &Planet, face: usize, a0: f64, b0: f64, size: f64, edge_m: f64) -> Cell {
        let n = ((edge_m / NODE_M).ceil() as usize).max(2);
        let step = size / n as f64;
        let w = n + 3;
        let nodes = (0..w * w)
            .map(|k| {
                let a = a0 + ((k % w) as f64 - 1.0) * step;
                let b = b0 + ((k / w) as f64 - 1.0) * step;
                planet.habitat_node(face, a.clamp(-1.0, 1.0), b.clamp(-1.0, 1.0))
            })
            .collect();
        Cell { face, a0, b0, step, step_m: edge_m / n as f64, w, nodes }
    }

    /// The habitat at face coordinates inside the cell.
    pub fn at(&self, planet: &Planet, a: f64, b: f64) -> Habitat {
        let (u, v) = ((a - self.a0) / self.step + 1.0, (b - self.b0) / self.step + 1.0);
        let top = (self.w - 3) as f64;
        let (i, j) = (u.floor().clamp(1.0, top) as usize, v.floor().clamp(1.0, top) as usize);
        let (fu, fv) = ((u - i as f64).clamp(0.0, 1.0), (v - j as f64).clamp(0.0, 1.0));
        let w = self.w;
        let get = |i: usize, j: usize| &self.nodes[j * w + i];
        let mix = |f: fn(&Node) -> f64| {
            let lo = f(get(i, j)) + (f(get(i + 1, j)) - f(get(i, j))) * fu;
            let hi = f(get(i, j + 1)) + (f(get(i + 1, j + 1)) - f(get(i, j + 1))) * fu;
            lo + (hi - lo) * fv
        };
        // Slope and hollow from the nodes around the nearest.
        let (ni, nj) = (i + usize::from(fu > 0.5), j + usize::from(fv > 0.5));
        let (l, r, d, up) = (get(ni - 1, nj).h, get(ni + 1, nj).h, get(ni, nj - 1).h, get(ni, nj + 1).h);
        let slope = ((r - l).hypot(up - d) / (2.0 * self.step_m)).atan().to_degrees();
        let rise = get(ni, nj).h - (l + r + d + up) / 4.0;
        // With `borders` the line also goes by the side the slope faces (`treeline.rs`).
        let line = if planet.recipe.pieces.borders {
            let along = (get(ni + 1, nj).dir - get(ni - 1, nj).dir).normalized() * (r - l) + (get(ni, nj + 1).dir - get(ni, nj - 1).dir).normalized() * (up - d);
            let here = get(ni, nj).dir;
            let nrm = (here - along * (1.0 / (2.0 * self.step_m))).normalized();
            let h = mix(|n| n.h);
            planet.tree_line(cube_to_sphere(self.face, a, b), mix(|n| n.moist), crate::treeline::sunny(here, nrm), planet.massif_at(cube_to_sphere(self.face, a, b), h).as_ref())
        } else {
            mix(|n| n.line)
        };
        // A biome border is frayed: the row of a place some metres off.
        let dir = cube_to_sphere(self.face, a, b) * (planet.radius / 23.0);
        let fray = |p: V3| if vnoise(p) > 0.0 { 1 } else { 0 };
        let (bi, bj) = (i + fray(dir), j + fray(dir + v3(7.7, 3.1, 5.3)));
        let biome = get(bi, bj).biome;
        let (h, above, water) = (mix(|n| n.h), mix(|n| n.above), mix(|n| n.water));
        let bank = water * (1.0 - smoothstep(BANK_UP_M * 0.5, BANK_UP_M, above));
        let moist = mix(|n| n.moist);
        let wet = (moist + 0.45 * smoothstep(0.3, 4.0, -rise) - 0.25 * smoothstep(0.5, 5.0, rise) + 0.5 * bank).clamp(-1.0, 1.0);
        Habitat {
            h,
            line,
            biome,
            wet,
            warm: mix(|n| n.temp) - planet.recipe.macro_.temperature.lapse_per_m / planet.biome_scale * (h - planet.sea).max(0.0),
            rise,
            slope_deg: slope,
            above,
            bank,
            needles: mix(|n| n.needles),
            massif: mix(|n| n.massif),
            basalt: mix(|n| n.basalt),
        }
    }
}

/// The plants' biome rows by name in the recipe.
const FOREST: u8 = 0;
const DESERT: u8 = 1;
const SNOW: u8 = 3;
const BEACH: u8 = 4;
const SEABED: u8 = 5;
const VIOLET: u8 = 7;
const MEADOW: u8 = 6;
const STEPPE: u8 = 8;

impl Planet {
    fn habitat_node(&self, face: usize, a: f64, b: f64) -> Node {
        let dir = cube_to_sphere(face, a, b);
        let (h, f) = self.height_ab(face, a, b, dir);
        let level = self.water_level_ab(face, a, b).map_or(self.sea, |l| l.max(self.sea));
        let near = self.river_idx.within(self.rivers(), dir * self.radius, BANK_M) || level - h > -1.5;
        let mut line = self.sea + (self.recipe.material.cap_height_m + self.recipe.material.cap_fade_m) as f64 * self.look_scale();
        let mut n = Node { h, moist: f.moist, temp: f.temp, above: h - level, water: f64::from(near), biome: self.biome_for(h - self.sea, &f, self.stamp_height(dir).1), ..Node::default() };
        if let Some(p) = self.regions.place_at(dir, h) {
            match p.kind {
                Kind::Needles => n.needles = p.weight,
                Kind::Basalt => n.basalt = p.weight,
                Kind::Mountains => {
                    n.massif = p.weight;
                    line += (p.base + 380.0 - line) * p.weight;
                }
            }
        }
        n.line = line;
        n.dir = dir;
        n
    }

    /// 0 on the lanes some 25 m wide that run out from the middle of each group of needles,
    /// 1 between them: whoever stands on one sees the towers.
    fn sight_lane(&self, p: V3) -> f64 {
        const LANES: f64 = 40.0;
        let dir = p.normalized();
        self.regions.spots(crate::layout::Code::Needles).fold(1.0, |open, (_, centre, radius)| {
            let cos = dir.dot(centre);
            if cos < (1.6 * radius / self.radius).cos() {
                return open;
            }
            let (e, n) = crate::look::tangent_frame(centre);
            let turn = dir.dot(n).atan2(dir.dot(e)) / std::f64::consts::TAU * LANES;
            let off = (turn - turn.round()).abs() / LANES * std::f64::consts::TAU * self.radius * cos.clamp(-1.0, 1.0).acos();
            open * smoothstep(9.0, 16.0, off)
        })
    }

    /// The chance of a plant of entry `id` (its group entry in the recipe) at a spot of this
    /// habitat, per spot of its storey; `p` is the spot in metres.
    pub(crate) fn plant_weight(&self, id: &str, at: &Habitat, p: V3) -> f64 {
        // (With `borders` the tree line says where trees end, not the snow biome, which begins
        // under it on high ground.)
        let timbered = self.recipe.pieces.borders && at.h < at.line + 80.0;
        if at.biome == SEABED || (at.biome == SNOW && at.massif < 0.5 && !timbered) || at.above < 0.15 {
            return 0.0;
        }
        // Winding paths a few metres wide through trees and bushes: a walker finds a way and
        // sees along it.
        let path = smoothstep(0.025, 0.055, vnoise(p * (1.0 / 140.0) + v3(31.0, 5.0, 17.0)).abs());
        // (Full openness from a mixed zone's middle on.)
        let needles = smoothstep(0.05, 0.4, at.needles);
        // Trees thin out over the last 150 m under their line.
        // (With `borders` the line wavers by itself: forest closed up to 70 m under it, then
        // dwarfs, and none on sharp crests.)
        // (With `borders` dense up to the line; over it only single dwarfs, below.)
        let alive = if self.recipe.pieces.borders {
            (1.0 - smoothstep(at.line - 8.0, at.line + 8.0, at.h)) * (1.0 - 0.9 * smoothstep(1.5, 4.0, at.rise) * smoothstep(at.line - 250.0, at.line - 150.0, at.h))
        } else {
            1.0 - smoothstep(at.line - 150.0, at.line + 10.0, at.h + 25.0 * vnoise(p * (1.0 / 90.0)))
        };
        // Forest where it is damp: cores some hundred metres wide, soft edges, glades inside.
        let patch = vnoise(p * (1.0 / 260.0)) + 0.45 * vnoise(p * (1.0 / 95.0) + v3(3.0, 11.0, 7.0));
        let lush = at.wet + match at.biome {
            FOREST | VIOLET => 0.2,
            MEADOW => -0.25,
            STEPPE => -0.45,
            DESERT => -0.6,
            _ => 0.0,
        // (The massif's slopes carry forest up to the line, however dry the air is up there.)
        } + 0.65 * at.massif;
        let cover = smoothstep(-0.12, 0.22, patch + 1.15 * lush - 0.2);
        // (More and wider glades among the needles: the towers stay in sight.)
        let glade = smoothstep(0.28 - 0.3 * needles, 0.45 - 0.3 * needles, vnoise(p * (1.0 / 55.0) + v3(13.0, 2.0, 29.0)));
        let forest = cover * (1.0 - glade);
        // Under the tree line forest closes wherever there is water for it.
        let forest = if self.recipe.pieces.borders {
            let watered = smoothstep(-0.45, -0.1, at.wet).max(at.massif);
            forest.max(watered * (1.0 - 0.3 * glade) * smoothstep(at.line - 150.0, at.line - 80.0, at.h))
        } else {
            forest
        };
        // Along water trees stand even where the country is dry.
        let gallery = if at.biome == DESERT { 0.15 } else { 0.7 } * at.bank * smoothstep(0.5, 1.5, at.above) * smoothstep(-0.5, 0.1, patch + 0.2);
        // Bare rock and scree carry no forest, lava hardly.
        // (Mountain forest holds on steeper slopes.)
        // (With `borders` forest holds up to about 35 degrees anywhere, more on a massif.)
        let soil = if self.recipe.pieces.borders {
            1.0 - smoothstep(36.0 + 2.0 * at.massif, 42.0 + 6.0 * at.massif, at.slope_deg)
        } else {
            1.0 - smoothstep(24.0 + 10.0 * at.massif, 34.0 + 10.0 * at.massif, at.slope_deg)
        };
        // (Half as close among the needles: a walker sees the towers between the trunks.)
        let stand = (forest.max(gallery) * soil * (1.0 - 0.85 * at.basalt) * (1.0 - 0.55 * needles)) * alive * path * if needles > 0.0 { self.sight_lane(p) } else { 1.0 };
        // Single trees in the dry steppe's hollows.
        // (A few on lava too, and on the desert's damp floors, which `scatter.rs` picks.)
        let lone = (if at.wet < 0.1 && at.rise < -0.6 && at.biome != DESERT { 0.06 } else { 0.0 } + 0.02 * at.basalt + if at.biome == DESERT { 0.02 } else { 0.0 }) * alive * path * soil;

        // Single dwarfs over the line, thinning out over 80 m.
        let lone = lone + if self.recipe.pieces.borders {
            0.05 * smoothstep(at.line - 8.0, at.line + 8.0, at.h) * (1.0 - smoothstep(at.line + 30.0, at.line + 80.0, at.h)) * soil * path
        } else {
            0.0
        };

        // Which trees: round ones where it is warm and damp, conifers where it is cold and high,
        // crooked ones where it is dry and windy.
        let cold = 1.0 - smoothstep(0.1, 0.6, at.warm);
        let windy = smoothstep(1.0, 6.0, at.rise);
        let mut round = (0.55 + at.wet).max(0.05) * (1.0 - cold) * (1.0 - 0.9 * at.massif);
        let mut conifer = 0.12 + 1.3 * cold + 0.5 * at.needles + 2.0 * at.massif;
        let mut crooked = 0.04 + 0.9 * (-at.wet).max(0.0) + 0.5 * windy + 1.5 * at.basalt;
        let violet = if at.biome == VIOLET { 2.0 } else { 0.0 };
        round *= 1.0 - 0.6 * at.basalt;
        conifer *= 1.0 - 0.7 * at.basalt;
        crooked *= 1.0 - 0.5 * at.needles;
        let sum = round + conifer + crooked + violet;
        let tree = |share: f64| 0.92 * stand * share / sum;

        // The forest's soft edge, where bushes crowd.
        let edge = 4.0 * cover * (1.0 - cover);
        let shore = at.bank * (1.0 - smoothstep(0.8, 2.2, at.above));
        // Pioneers on scree and young lava.
        let pioneer = smoothstep(22.0, 30.0, at.slope_deg).max(at.basalt) * (1.0 - smoothstep(38.0, 46.0, at.slope_deg));
        let meadow = smoothstep(-0.35, 0.25, at.wet) * (1.0 - 0.75 * stand) * soil;
        let dry = smoothstep(0.0, 0.3, -at.wet);
        match id {
            "tree_round" => tree(round),
            "tree_crooked" => tree(conifer),
            "crooked" => tree(crooked) + lone,
            "violet" => tree(violet),
            "tree_lone" => 0.0,
            "shrub" => path * alive.max(0.3) * soil * ((0.05 + 0.3 * edge + 0.35 * shore + 0.06 * stand) * smoothstep(-0.6, -0.1, at.wet) + 0.1 * at.basalt),
            "spiky" => path * (0.05 * dry * soil + 0.22 * pioneer),
            "wrack" => if at.biome == BEACH { 0.05 } else { 0.0 },
            "tuft" => (0.6 * meadow + 0.2 * at.basalt * soil) * (1.0 - smoothstep(at.line - 40.0, at.line + 60.0, at.h)),
            // Reeds at the water, dry grass in the steppe.
            "grass" => (0.85 * shore + 0.22 * dry * soil) * (1.0 - at.massif),
            "flower" => 0.07 * meadow * (1.0 - stand) * smoothstep(-0.2, 0.2, vnoise(p * (1.0 / 45.0))),
            _ => 0.0,
        }
    }
}
