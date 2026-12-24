//! Rock formations of the `regions` piece: the overhangs and arches a heightfield cannot
//! make, as props placed by rules in the bake (models: `art/props/formations.py`).

use crate::math::*;
use crate::look::walk;
use crate::planet::Planet;
use crate::regions::Kind;
use crate::site::Piece;

/// One kind of formation and the ground it takes.
struct Form {
    prop: &'static str,
    /// Half the side of the square its base needs (m, at scale 1).
    foot_m: f64,
    scale: [f64; 2],
    /// Instances per region at most.
    cap: usize,
}

const OVERHANG: Form = Form { prop: "rock_overhang", foot_m: 6.0, scale: [0.8, 1.5], cap: 40 };
const ARCH: Form = Form { prop: "arch_giant", foot_m: 26.0, scale: [0.9, 1.7], cap: 9 };
const STACK: Form = Form { prop: "rock_stack", foot_m: 8.0, scale: [0.8, 1.6], cap: 16 };
const LEANING: Form = Form { prop: "rock_leaning", foot_m: 8.0, scale: [0.7, 1.5], cap: 14 };
const BALANCED: Form = Form { prop: "rock_balanced", foot_m: 6.0, scale: [0.7, 1.4], cap: 14 };
const SLABS: Form = Form { prop: "rock_slabs", foot_m: 11.0, scale: [0.6, 1.3], cap: 16 };

/// Candidate spacing (m).
const GRID_M: f64 = 170.0;
/// A brink: this far out the ground is at least `BRINK_DROP_M` lower, and behind it level.
const BRINK_OUT_M: f64 = 14.0;
const BRINK_DROP_M: f64 = 22.0;

struct Area {
    centre: V3,
    radius_m: f64,
    /// Which forms stand on open ground here.
    open: &'static [&'static Form],
    /// sRGB; `None` takes the badlands' layer at the base.
    rock: Option<[f32; 3]>,
}

impl Planet {
    /// Lays out the formations; empty without the `regions` piece.
    pub(crate) fn lay_formations(&self) -> Vec<Piece> {
        let Some(spec) = self.recipe.piece_data.regions.as_ref().filter(|_| self.recipe.pieces.regions) else { return Vec::new() };
        let mut areas: Vec<Area> = Vec::new();
        for r in &self.regions.list {
            let (open, rock): (&[&Form], _) = match r.kind {
                Kind::Needles => (&[&ARCH, &STACK, &LEANING, &BALANCED], spec.needles.rock.color),
                Kind::Mountains => (&[&LEANING, &BALANCED, &SLABS], spec.mountains.rock.color),
                Kind::Basalt => (&[&STACK, &SLABS], spec.basalt.rock.color),
            };
            areas.push(Area { centre: r.centre, radius_m: r.radius_m, open, rock: Some(rock) });
        }
        if !self.badlands.is_empty() {
            areas.push(Area { centre: self.badlands.centre, radius_m: self.badlands.radius_m, open: &[&ARCH, &BALANCED, &STACK, &SLABS], rock: None });
        }
        let mut out = Vec::new();
        for (n, area) in areas.iter().enumerate() {
            self.lay_in(area, n as u32, &mut out);
        }
        out
    }

    fn lay_in(&self, area: &Area, salt: u32, out: &mut Vec<Piece>) {
        let key = self.recipe.seed as u32 ^ 0x666f_726d ^ (salt << 8);
        let e = if area.centre.y.abs() < 0.9 { v3(0.0, 1.0, 0.0) } else { v3(1.0, 0.0, 0.0) }.cross(area.centre).normalized();
        let north = area.centre.cross(e);
        let reach = 0.75 * area.radius_m;
        let cells = (reach / GRID_M) as i32;
        let mut spots: Vec<(u32, i32, i32)> = (-cells..=cells).flat_map(|i| (-cells..=cells).map(move |j| (i, j))).map(|(i, j)| (hash(key, 0, i as u32, j as u32, 0), i, j)).collect();
        // In an order of their own, so the caps do not fill from one side.
        spots.sort_unstable();
        // What could stand on each spot (in parallel), then the caps in the spots' order.
        let found = crate::planet::par_map(spots.len(), |n| -> Option<(&Form, Piece)> {
            let (_, i, j) = spots[n];
            let h = |k: u32| hash01(key, k, i as u32, j as u32, 0) as f64;
            let at = [(i as f64 + h(1) - 0.5) * GRID_M, (j as f64 + h(2) - 0.5) * GRID_M];
            let d = at[0].hypot(at[1]);
            if d > reach || d < 1.0 {
                return None;
            }
            let dir = walk(area.centre, e * (at[0] / d) + north * (at[1] / d), d, self.radius);
            let ground = self.height_at(dir);
            let (te, tn) = tangent_frame(dir);
            let around = |p: V3, metres: f64| (0..8).map(move |k| {
                let a = k as f64 * std::f64::consts::FRAC_PI_4;
                let t = te * a.cos() + tn * a.sin();
                (t, walk(p, t, metres, self.radius))
            });
            // The steepest way down, and what lies behind.
            let (mut drop, mut out_way) = (0.0, te);
            for (t, p) in around(dir, BRINK_OUT_M) {
                let fall = ground - self.height_at(p);
                if fall > drop {
                    (drop, out_way) = (fall, t);
                }
            }
            let brink = drop > BRINK_DROP_M && (self.height_at(walk(dir, out_way * -1.0, BRINK_OUT_M, self.radius)) - ground).abs() < 7.0;
            let form = if brink { &OVERHANG } else { area.open[(h(3) * area.open.len() as f64) as usize % area.open.len()] };
            let scale = form.scale[0] + (form.scale[1] - form.scale[0]) * h(4);
            let foot = form.foot_m * scale;
            let base = if brink {
                // The root reaches back into the ground; the shelf hangs out on purpose.
                ground - 1.0
            } else {
                let (lo, hi) = around(dir, foot).map(|(_, p)| self.height_at(p)).fold((ground, ground), |(lo, hi), x| (lo.min(x), hi.max(x)));
                if hi - lo > 0.45 * foot || self.water_within(dir, foot) {
                    return None;
                }
                lo - 0.5
            };
            let yaw = h(5) * std::f64::consts::TAU;
            let x = if brink { out_way } else { te * yaw.cos() + tn * yaw.sin() };
            let z = x.cross(dir);
            let tint = area.rock.unwrap_or_else(|| self.badlands.layer_at(ground + 4.0).map_or([0.7, 0.45, 0.3], |l| l.color));
            Some((form, Piece { prop: form.prop.to_string(), pos: dir * (self.radius + base), basis: [x, dir, z], scale, tint, ground_m: ground, sink_m: ground - base }))
        });
        let mut placed = std::collections::HashMap::<&str, usize>::new();
        for (form, piece) in found.into_iter().flatten() {
            let count = placed.entry(form.prop).or_default();
            if *count < form.cap {
                *count += 1;
                out.push(piece);
            }
        }
    }
}

fn tangent_frame(c: V3) -> (V3, V3) {
    let up = if c.y.abs() < 0.9 { v3(0.0, 1.0, 0.0) } else { v3(1.0, 0.0, 0.0) };
    let e = up.cross(c).normalized();
    (e, c.cross(e))
}
