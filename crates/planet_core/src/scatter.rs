use crate::math::*;
use crate::noise::Noise;
use crate::planet::*;
use crate::recipe::*;

pub(crate) struct EntryRt {
    pub storey: usize,
    pub mask: Option<usize>,
    pub cluster: Option<usize>,
    /// Group weight x entry weight.
    pub weight: f32,
    /// Prop ids (the planet's variant of the mesh set), plain and rare.
    pub prop: String,
    pub rare_prop: Option<String>,
    pub cos_slope: [f64; 2],
}

pub(crate) struct ScatterRt {
    pub storeys: Vec<(String, Storey)>,
    pub masks: Vec<(Noise, f32, f32)>,
    pub clusters: Vec<ClusterPreset>,
    pub entries: Vec<EntryRt>,
    /// Per biome row id: multiplier per entry (group x entry multipliers).
    pub mult: Vec<(u8, Vec<f32>)>,
}

impl ScatterRt {
    pub fn new(recipe: &Recipe, seed: i32) -> ScatterRt {
        let sc = &recipe.scatter;
        let storeys: Vec<(String, Storey)> = sc.storeys.iter().map(|(k, v)| (k.clone(), v.clone())).collect();
        let mask_names: Vec<&String> = sc.masks.keys().collect();
        let cluster_names: Vec<&String> = sc.clusters.keys().collect();
        let mut entries = Vec::new();
        let mut keys: Vec<(String, String)> = Vec::new(); // (group id, entry id)
        for g in &sc.groups {
            for e in &g.entries {
                let c = |d: f64| d.to_radians().cos();
                entries.push(EntryRt {
                    storey: storeys.iter().position(|(k, _)| *k == e.storey).unwrap(),
                    mask: e.mask.as_ref().map(|m| mask_names.iter().position(|k| *k == m).unwrap()),
                    cluster: e.cluster.as_ref().map(|m| cluster_names.iter().position(|k| *k == m).unwrap()),
                    weight: g.weight * e.weight,
                    prop: sc.meshes[&e.mesh].clone(),
                    rare_prop: e.rare.as_ref().map(|r| sc.meshes[&r.mesh].clone()),
                    // Slope range as cosines of the normal against the radius (cos falls with slope).
                    cos_slope: [c(e.slope_deg[1]), c(e.slope_deg[0])],
                });
                keys.push((g.id.clone(), e.id.clone()));
            }
        }
        let mult = recipe
            .biomes
            .iter()
            .map(|b| {
                let m = keys.iter().map(|(g, e)| b.scatter.get(g).copied().unwrap_or(1.0) * b.scatter.get(e).copied().unwrap_or(1.0)).collect();
                (b.id, m)
            })
            .collect();
        ScatterRt {
            storeys,
            masks: sc.masks.values().map(|m| (make_noise(&m.noise, seed), m.threshold, m.edge)).collect(),
            clusters: sc.clusters.values().cloned().collect(),
            entries,
            mult,
        }
    }
}

/// One placed prop. Basis columns are unit vectors (x, up, z); position relative to the cell.
#[derive(Clone, Debug, PartialEq)]
pub struct Instance {
    /// Index into `Planet::scatter_entries()` (recipe order, groups flattened).
    pub entry: u16,
    pub rare: bool,
    pub pos: [f32; 3],
    pub basis: [[f32; 3]; 3],
    pub scale: f32,
    pub tint: [f32; 3],
}

#[derive(Default, Clone, Debug)]
pub struct ScatterCell {
    /// Cell centre on the base sphere, world planet space (f32-exact, like a chunk centre).
    pub center: [f64; 3],
    pub instances: Vec<Instance>,
}

#[derive(Clone, Debug)]
pub struct EntryInfo {
    pub id: String,
    pub storey: String,
    pub prop: String,
    pub rare_prop: Option<String>,
}

struct Ground {
    dir: V3,
    h: f64,
    /// The water surface the entry's height band counts from: the sea, or a lake or river
    /// above it.
    water: f64,
    nrm: V3,
    biome: u8,
}

impl Planet {
    pub fn scatter_entries(&self) -> Vec<EntryInfo> {
        let sc = &self.recipe.scatter;
        let ids = sc.groups.iter().flat_map(|g| g.entries.iter().map(|e| e.id.clone()));
        ids.zip(&self.scatter.entries)
            .map(|(id, e)| EntryInfo { id, storey: self.scatter.storeys[e.storey].0.clone(), prop: e.prop.clone(), rare_prop: e.rare_prop.clone() })
            .collect()
    }

    pub fn storeys(&self) -> &[(String, Storey)] {
        &self.scatter.storeys
    }

    pub(crate) fn mask_weight(&self, mask: Option<usize>, p: [f32; 3]) -> f32 {
        let Some(m) = mask else { return 1.0 };
        let (n, thr, edge) = &self.scatter.masks[m];
        let v = nz(n, p);
        ((v - thr) / edge.max(1e-6)).clamp(0.0, 1.0)
    }

    fn mults(&self, biome: u8) -> &[f32] {
        self.scatter.mult.iter().find(|(id, _)| *id == biome).map(|(_, m)| m.as_slice()).unwrap_or(&[])
    }

    fn ground(&self, face: usize, a: f64, b: f64, step: f64) -> Ground {
        let a = a.clamp(-1.0, 1.0);
        let b = b.clamp(-1.0, 1.0);
        let dir = cube_to_sphere(face, a, b);
        let (h, f) = self.height_ab(face, a, b, dir);
        let lf = self.stamp_height(dir).1;
        let at = |a: f64, b: f64| {
            let (a, b) = (a.clamp(-1.0, 1.0), b.clamp(-1.0, 1.0));
            let d = cube_to_sphere(face, a, b);
            d * (self.radius + self.height_ab(face, a, b, d).0)
        };
        // (With the `regions` piece a height is dear: one side each way, from the spot itself.)
        let (ta, tb) = if self.recipe.pieces.regions {
            let here = dir * (self.radius + h);
            (at(a + step, b) - here, at(a, b + step) - here)
        } else {
            (at(a + step, b) - at(a - step, b), at(a, b + step) - at(a, b - step))
        };
        let mut nrm = ta.cross(tb).normalized();
        if nrm.dot(dir) < 0.0 {
            nrm = -nrm;
        }
        let water = self.water_level_ab(face, a, b).map_or(self.sea, |l| l.max(self.sea));
        Ground { dir, h, water, nrm, biome: self.biome_for(h - self.sea, &f, lf) }
    }

    fn passes(&self, e: &EntryRt, spec: &ScatterEntry, g: &Ground, sites: &[&crate::site::Site]) -> bool {
        let ha = g.h - g.water;
        let c = g.nrm.dot(g.dir);
        // Trees hold on steeper ground in the mountains, as a mountain forest does.
        let mut steepest = e.cos_slope[0];
        if c < steepest && self.recipe.pieces.regions && self.scatter.storeys[e.storey].0 == "tree" && self.regions.place_at(g.dir, g.h).is_some_and(|p| p.kind == crate::regions::Kind::Mountains && p.weight > 0.5) {
            steepest = steepest.min(if self.recipe.pieces.borders { 46f64 } else { 40.0 }.to_radians().cos());
        }
        if self.recipe.pieces.borders && self.scatter.storeys[e.storey].0 == "tree" {
            steepest = steepest.min(38f64.to_radians().cos());
        }
        // With `borders` the tree line says how high trees stand (`vegetation.rs`).
        let highest = if self.recipe.pieces.borders && self.scatter.storeys[e.storey].0 == "tree" { f64::INFINITY } else { spec.height_above_sea_m[1] };
        if ha < spec.height_above_sea_m[0] || ha > highest || c < steepest - 1e-9 || c > e.cos_slope[1] + 1e-9 {
            return false;
        }
        // Badlands: rock on the floors and talus; plants only where it is damp, on the floor and
        // at its shaded foot.
        let place = self.badlands.place(g.dir);
        if place.weight > 0.5 {
            let rock = is_rock(spec);
            // Boulders lie in heaps under the cliffs, few in the open or on the plateau.
            let under = place.from_floor > -35.0 && place.from_floor < 90.0;
            if rock && !damp(g.dir, self.radius * if under { 0.8 } else { 0.25 }) {
                return false;
            }
            if !rock && !((place.bed > 0.3 || place.from_floor > -18.0) && place.from_floor < 30.0 && damp(g.dir, self.radius)) {
                return false;
            }
        }
        // A dune sea is nearly bare: a few plants, on the flats between the dunes.
        if (!self.coarse.dunes.is_empty() || self.cinder.is_some()) && !self.bare_sand_allows(g.dir) {
            return false;
        }
        // A salt pan is bare: the landing ground.
        if self.cinder.as_ref().is_some_and(|c| c.salt(g.dir, g.h) > 0.2) {
            return false;
        }
        // Nothing grows in a dry canyon's bed: the water that would keep it clear is not there.
        if self.dry_bed(g.dir).0 > 0.5 {
            return false;
        }
        !(spec.clear_sites && sites.iter().any(|s| self.radius * s.dir.dot(g.dir).clamp(-1.0, 1.0).acos() < s.footprint_m))
    }

    /// Chance per spot of the storeys `which` (all but ground cover when None) at a point,
    /// mask and biome row included, filters left out: the atlas's scatter layer. The height
    /// counts from the water surface (the sea, or a lake or river above it).
    pub fn scatter_density_at(&self, dir: V3, biome: u8, h_above_water: f64, which: Option<&str>) -> f32 {
        let p = self.p32(dir);
        let m = self.mults(biome);
        let specs = self.recipe.scatter.groups.iter().flat_map(|g| g.entries.iter());
        let mut sum = 0.0;
        for (i, (e, spec)) in self.scatter.entries.iter().zip(specs).enumerate() {
            let name = self.scatter.storeys[e.storey].0.as_str();
            if which.map_or(name == "ground", |w| w != name) || h_above_water < spec.height_above_sea_m[0] || h_above_water > spec.height_above_sea_m[1] {
                continue;
            }
            sum += e.weight * m.get(i).copied().unwrap_or(1.0) * self.mask_weight(e.mask, p);
        }
        sum.min(1.0)
    }

    /// Instances of storey `storey` for the quadtree cell (face, a0, b0, size).
    pub fn build_scatter(&self, face: usize, a0: f64, b0: f64, size: f64, storey: usize) -> ScatterCell {
        let r = self.radius;
        let centre_dir = cube_to_sphere(face, a0 + size * 0.5, b0 + size * 0.5);
        let c64 = centre_dir * r;
        let centre = v3(c64.x as f32 as f64, c64.y as f32 as f64, c64.z as f32 as f64);
        let mut out = ScatterCell { center: centre.arr(), instances: Vec::new() };
        let Some((_, st)) = self.scatter.storeys.get(storey) else { return out };
        let edge_m = self.chunk_edge_m(face, a0, b0, size);
        let n = ((edge_m / st.spacing_m).round() as u32).max(1);
        // One metre in face coordinates, for the normals.
        let step = size / edge_m;
        let sites = self.sites_near(centre_dir, edge_m * 1.5);
        let (ix, iy) = (((a0 + 1.0) / size).round() as u32, ((b0 + 1.0) / size).round() as u32);
        let depth = (2.0 / size).log2().round() as u32;
        let key = hash(self.recipe.seed as u32 ^ (storey as u32).wrapping_mul(0x632BE5AB), face as u32, ix, iy, depth);
        let specs: Vec<&ScatterEntry> = self.recipe.scatter.groups.iter().flat_map(|g| g.entries.iter()).collect();
        let mine: Vec<usize> = (0..self.scatter.entries.len()).filter(|&i| self.scatter.entries[i].storey == storey).collect();
        if mine.is_empty() {
            return out;
        }
        let mut w = vec![0.0f32; mine.len()];
        // With the `regions` piece plants follow the habitat (`vegetation.rs`) instead of the
        // biome's multipliers and the masks.
        let habitat = self.recipe.pieces.regions.then(|| crate::vegetation::Cell::new(self, face, a0, b0, size, edge_m));
        let ids: Vec<&str> = self.recipe.scatter.groups.iter().flat_map(|g| g.entries.iter().map(|e| e.id.as_str())).collect();
        for ci in 0..n {
            for cj in 0..n {
                let h = |salt: u32| hash01(key, 0, ci, cj, salt);
                let s = (ci as f64 + h(0) as f64) / n as f64;
                let t = (cj as f64 + h(1) as f64) / n as f64;
                let (a, b) = (a0 + s * size, b0 + t * size);
                let dir = cube_to_sphere(face, a, b);
                let p = self.p32(dir);
                // Cheap part first: weights from the biome at the point and the masks. (With the
                // habitat grid no spot needs its own height for that.)
                let here = habitat.as_ref().map(|c| c.at(self, a.clamp(-1.0, 1.0), b.clamp(-1.0, 1.0)));
                let biome = match &here {
                    Some(at) => at.biome,
                    None => {
                        let (hh, fl) = self.height_ab(face, a.clamp(-1.0, 1.0), b.clamp(-1.0, 1.0), dir);
                        self.biome_for(hh - self.sea, &fl, self.stamp_height(dir).1)
                    }
                };
                let m = self.mults(biome);
                let mut total = 0.0;
                for (k, &i) in mine.iter().enumerate() {
                    let e = &self.scatter.entries[i];
                    w[k] = match &here {
                        Some(at) if !is_rock(specs[i]) => self.plant_weight(ids[i], at, dir * self.radius) as f32,
                        _ => e.weight * m.get(i).copied().unwrap_or(1.0) * self.mask_weight(e.mask, p),
                    };
                    total += w[k];
                }
                // Heaps of boulders under the badlands' cliffs.
                if !self.badlands.is_empty() {
                    let place = self.badlands.place(dir);
                    if place.weight > 0.5 && place.from_floor > -35.0 && place.from_floor < 90.0 {
                        total = 0.0;
                        for (k, &i) in mine.iter().enumerate() {
                            if is_rock(specs[i]) {
                                w[k] = (w[k] * 6.0).max(0.05);
                            }
                            total += w[k];
                        }
                    }
                }
                // Cinder: little loose rock in the open, heaps at the foot of walls and round young
                // craters. Plants stand in odd patches with long empty stretches between, the
                // umbrellas among them rare.
                if let Some(c) = &self.cinder {
                    let heap = if mine.iter().any(|&i| is_rock(specs[i])) { 0.04 + 1.6 * c.zones(dir).rubble } else { 0.0 };
                    let patch = smoothstep(0.12, 0.34, crate::rivers::vnoise(dir * (self.radius / 700.0)));
                    total = 0.0;
                    for (k, &i) in mine.iter().enumerate() {
                        if is_rock(specs[i]) {
                            w[k] *= heap as f32;
                        } else {
                            w[k] *= (patch * if specs[i].mesh == "tree_a" { 0.15 } else { 1.0 }) as f32;
                        }
                        total += w[k];
                    }
                }
                // With the `regions` piece loose rock lies in clumps, and most under cliffs.
                let mut below = 0.0;
                if self.recipe.pieces.regions && mine.iter().any(|&i| is_rock(specs[i])) {
                    let face = face_of(dir);
                    let (a, b) = sphere_to_face_ab(face, dir);
                    below = self.slope_ab(face, a, b).1;
                    let clump = 0.12 + 2.4 * smoothstep(-0.05, 0.35, crate::rivers::vnoise(dir * (self.radius / 42.0)));
                    total = 0.0;
                    for (k, &i) in mine.iter().enumerate() {
                        if is_rock(specs[i]) {
                            w[k] *= (clump * (1.0 + 4.0 * below)) as f32;
                        }
                        total += w[k];
                    }
                }
                if total <= 0.0 {
                    continue;
                }
                let u = h(2) * total.max(1.0);
                if u >= total {
                    continue;
                }
                let (mut acc, mut k) = (0.0, 0);
                while k + 1 < mine.len() && acc + w[k] <= u {
                    acc += w[k];
                    k += 1;
                }
                let i = mine[k];
                let (e, spec) = (&self.scatter.entries[i], specs[i]);
                // The regions' landing spots stay clear of trees and bushes.
                if self.scatter.storeys[storey].0 != "ground" && self.recipe.pieces.regions && self.regions.on_landing_spot(self.regions.locate(dir)) {
                    continue;
                }
                let g = self.ground(face, a, b, step);
                if !self.passes(e, spec, &g, &sites) {
                    continue;
                }
                let mut spots = vec![(g, 0u32)];
                if let Some(cl) = e.cluster.map(|c| &self.scatter.clusters[c])
                    && !cl.shapes.is_empty()
                    && h(3) < cl.chance
                {
                    let tw: f32 = cl.shapes.iter().map(|s| s.weight).sum();
                    let mut u = h(4) * tw;
                    let shape = cl.shapes.iter().find(|s| {
                        u -= s.weight;
                        u < 0.0
                    }).unwrap_or(&cl.shapes[0]);
                    let count = shape.count[0] + ((shape.count[1] - shape.count[0] + 1) as f32 * h(5)) as u32;
                    let count = count.min(shape.count[1]);
                    let (mut ca, mut cb) = (a, b);
                    for m in 0..count {
                        // A random walk from the first instance: clumps, not rings.
                        let hm = |salt: u32| hash01(key, 1 + m, ci, cj, salt);
                        let ang = hm(0) as f64 * std::f64::consts::TAU;
                        let d = shape.spacing_m[0] + (shape.spacing_m[1] - shape.spacing_m[0]) * hm(1) as f64;
                        ca += ang.cos() * d * step;
                        cb += ang.sin() * d * step;
                        let gm = self.ground(face, ca, cb, step);
                        if self.passes(e, spec, &gm, &sites) {
                            spots.push((gm, 1 + m));
                        }
                    }
                }
                let tints = self.recipe.biomes.iter().find(|b| b.id == spots[0].0.biome);
                for (g, m) in spots {
                    let hm = |salt: u32| hash01(key, 100 + m, ci, cj, salt);
                    // (Boulders lie as the slope turns them.)
                    let align = if is_rock(spec) && self.recipe.pieces.regions { spec.align.max(0.9) } else { spec.align };
                    let up = (g.dir * (1.0 - align) + g.nrm * align).normalized();
                    let (tg, bt) = crate::look::tangent_frame(up);
                    let yaw = hm(0) as f64 * std::f64::consts::TAU;
                    let x = tg * yaw.cos() + bt * yaw.sin();
                    let z = x.cross(up);
                    let rare = spec.rare.as_ref().filter(|r| hm(1) < r.chance);
                    let mut sc = spec.scale[0] + (spec.scale[1] - spec.scale[0]) * hm(2);
                    if let Some(rr) = rare {
                        sc *= rr.scale;
                    }
                    // With the `regions` piece trees have heights in metres: most of them one
                    // range, giants in dense damp forest, dwarfs under the tree line, none in
                    // the snow.
                    if let Some(sizes) = self.recipe.piece_data.regions.as_ref().filter(|_| self.recipe.pieces.regions).map(|s| &s.trees)
                        && let Some(&model) = sizes.model_m.get(&spec.mesh)
                    {
                        let row = self.recipe.biomes.iter().find(|b| b.id == g.biome).map_or("", |b| b.name.as_str());
                        let place = self.regions.place_at(g.dir, g.h);
                        // With `borders` trees grow full up to the tree line and stand as
                        // dwarfs for 80 m over it.
                        let line = match (place, here.as_ref().filter(|_| self.recipe.pieces.borders)) {
                            (_, Some(at)) => at.line + 80.0,
                            (Some(p), _) if p.kind == crate::regions::Kind::Mountains && p.weight > 0.5 => p.base + 380.0,
                            _ => self.sea + (self.recipe.material.cap_height_m + self.recipe.material.cap_fade_m) as f64 * self.look_scale(),
                        };
                        let snowed = row == "snow" && !self.recipe.pieces.borders && place.is_none_or(|p| p.kind != crate::regions::Kind::Mountains);
                        if snowed || g.h > line {
                            continue;
                        }
                        let damp = row == "forest" || place.is_some_and(|p| p.kind == crate::regions::Kind::Needles);
                        // Dwarfed more and more over the last 180 m under the line.
                        let dwarfed = if self.recipe.pieces.borders { smoothstep(line - 100.0, line - 70.0, g.h) } else { smoothstep(line - 180.0, line - 20.0, g.h) };
                        let grown = if damp && (hm(6) as f64) < sizes.giant_share { sizes.giant_m } else { sizes.normal_m };
                        let range = [0, 1].map(|k| grown[k] + (sizes.dwarf_m[k] - grown[k]) * dwarfed);
                        sc = ((range[0] + (range[1] - range[0]) * hm(2) as f64) / model) as f32;
                    }
                    // Grass at the water stands as reeds.
                    if self.recipe.pieces.regions && spec.mesh == "grass" && g.h - g.water < 2.2 && self.water_level_ab(face, a.clamp(-1.0, 1.0), b.clamp(-1.0, 1.0)).is_some() {
                        sc *= 2.4;
                    }
                    // Boulders from 0.5 to 12 m, most of them small, bigger under cliffs, and
                    // sunk by a part of their size.
                    let mut bury = 0.0;
                    if is_rock(spec) && self.recipe.pieces.regions {
                        let size = 0.5 * 24.0f64.powf((hm(2) as f64).powf(3.2 - 1.6 * below));
                        sc = (size / if spec.mesh == "slab" { 1.7 } else { 2.4 }) as f32;
                        bury = 0.14 * size;
                    }
                    let mut base = tints.map(|b| b.tints.get(&spec.tint).copied().unwrap_or(b.color)).unwrap_or([1.0; 3]);
                    // In the badlands rock has its layer's colour, mixed with the talus it
                    // lies on, and under the cliffs one in forty is a fallen block.
                    if is_rock(spec) && !self.badlands.is_empty() {
                        let place = self.badlands.place(g.dir);
                        if let (Some(b), true) = (&self.recipe.piece_data.badlands, place.weight > 0.5) {
                            let layer = self.badlands.layer_at(g.h + 25.0).map_or(b.talus_color, |l| l.color);
                            base = crate::look::lerp3(b.talus_color, layer, 0.6);
                            if place.from_floor > -20.0 && place.from_floor < 60.0 && hm(4) < 0.05 {
                                sc *= 4.0 + 5.0 * hm(5);
                            }
                        }
                    }
                    // In a region loose rock is the region's rock.
                    let foliage = spec.tint == "foliage";
                    if (is_rock(spec) || foliage)
                        && let Some(spec) = &self.recipe.piece_data.regions
                        && let Some(p) = self.regions.place_at(g.dir, g.h)
                    {
                        let rock = spec.rock(p.kind);
                        if let Some(own) = if foliage { rock.foliage } else { Some(rock.color) } {
                            base = crate::look::lerp3(base, own, p.weight as f32);
                        }
                    }
                    let tint = rare.and_then(|rr| rr.tint).unwrap_or(base);
                    let v = 0.88 + 0.24 * hm(3);
                    let o = g.dir * (r + g.h - if bury > 0.0 { bury } else { spec.sink_m * sc as f64 }) - centre;
                    let f = |v: V3| [v.x as f32, v.y as f32, v.z as f32];
                    out.instances.push(Instance {
                        entry: i as u16,
                        rare: rare.is_some(),
                        pos: f(o),
                        basis: [f(x), f(up), f(z)],
                        scale: sc,
                        tint: [tint[0] * v, tint[1] * v, tint[2] * v],
                    });
                }
            }
        }
        out
    }
}

fn is_rock(spec: &ScatterEntry) -> bool {
    ["boulder", "slab"].contains(&spec.mesh.as_str())
}

/// Damp patches on the badlands' floors: some 60 m across, a third of the ground.
fn damp(dir: V3, radius: f64) -> bool {
    crate::rivers::vnoise(dir * (radius / 60.0)) > 0.25
}
