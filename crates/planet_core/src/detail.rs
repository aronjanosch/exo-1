//! Rock detail between 1 and 60 m (the `regions` piece): gullies and spurs running downhill, and
//! each rock type's own way of breaking. A function of the place, the coarse ground's slope and
//! the rock there, so chunks, collision and scatter agree. Features too fine for a mesh fade out
//! by its vertex spacing; `height_at` asks with spacing 0 and gets them all.
//!
//! The gullies follow the idea of a directional erosion filter: stripes across the slope in
//! small overlapping cells, each octave steering by the slope the ones before it made, so they
//! branch. Written from that idea, not from anyone's code.

use crate::math::{smoothstep, v3, V3};
use crate::surface::rock;

/// Gully octaves: (cell and stripe spacing m, depth m).
const GULLIES: [(f64, f64); 4] = [(150.0, 30.0), (62.0, 13.0), (27.0, 5.5), (12.0, 2.0)];
/// Coarse slopes (rise per metre) where detail starts and is full: plains stay plain.
const SLOPE: [f64; 2] = [0.16, 0.6];

/// The ground a point of detail lies on.
pub struct Ground<'a> {
    /// The point in metres from the planet's centre, at the base radius.
    pub p: V3,
    pub up: V3,
    /// The coarse ground's uphill slope (rise per metre), tangent.
    pub slope: V3,
    /// Height above the base radius without the detail.
    pub h: f64,
    pub rock: &'a [f32; rock::COUNT],
}

fn hash(x: i64, y: i64, z: i64, salt: u32) -> u32 {
    let mut h = (x as u32).wrapping_mul(0x8DA6_B343) ^ (y as u32).wrapping_mul(0xD816_3841) ^ (z as u32).wrapping_mul(0xCB1A_B31F) ^ salt.wrapping_mul(0x9E37_79B9);
    h = (h ^ (h >> 16)).wrapping_mul(0x7FEB_352D);
    h = (h ^ (h >> 15)).wrapping_mul(0x846C_A68B);
    h ^ (h >> 16)
}

fn unit(h: u32) -> f64 {
    h as f64 / u32::MAX as f64
}

/// 0 where a mesh with this vertex spacing cannot show a feature `wave` metres long, 1 where it
/// can.
fn shows(wave: f64, spacing: f64) -> f64 {
    1.0 - smoothstep(wave * 0.22, wave * 0.45, spacing)
}

/// Value noise, -1..1.
fn noise(p: V3, salt: u32) -> f64 {
    let (x, y, z) = (p.x.floor(), p.y.floor(), p.z.floor());
    let fade = |t: f64| t * t * (3.0 - 2.0 * t);
    let (u, v, w) = (fade(p.x - x), fade(p.y - y), fade(p.z - z));
    let (x, y, z) = (x as i64, y as i64, z as i64);
    let at = |i: i64, j: i64, k: i64| unit(hash(x + i, y + j, z + k, salt)) * 2.0 - 1.0;
    let l = |a: f64, b: f64, t: f64| a + (b - a) * t;
    l(l(l(at(0, 0, 0), at(1, 0, 0), u), l(at(0, 1, 0), at(1, 1, 0), u), v), l(l(at(0, 0, 1), at(1, 0, 1), u), l(at(0, 1, 1), at(1, 1, 1), u), v), w)
}

/// One octave of stripes across `side`: (value -1..1, its derivative along `side` per radian).
fn stripes(p: V3, side: V3, cell: f64, salt: u32) -> (f64, f64) {
    let q = p * (1.0 / cell);
    let (bx, by, bz) = ((q.x - 0.5).floor() as i64, (q.y - 0.5).floor() as i64, (q.z - 0.5).floor() as i64);
    let (mut sum, mut slope, mut total) = (0.0, 0.0, 0.0);
    for c in 0..8i64 {
        let (x, y, z) = (bx + (c & 1), by + ((c >> 1) & 1), bz + ((c >> 2) & 1));
        let h = hash(x, y, z, salt);
        let jit = |n: u32| 0.25 + 0.5 * ((h >> n) & 0x3ff) as f64 / 1023.0;
        let pivot = v3(x as f64 + jit(0), y as f64 + jit(10), z as f64 + jit(20));
        let off = q - pivot;
        let near = 1.0 - off.dot(off) / 1.44;
        if near <= 0.0 {
            continue;
        }
        let w = near * near * near;
        // A cosine and its slope from two cubics: `sin_cos` was most of the detail's cost.
        let turns = off.dot(side) + (h & 7) as f64 * 0.04;
        let t = turns - turns.floor();
        let (up, sign) = if t < 0.5 { (2.0 * t, 1.0) } else { (2.0 - 2.0 * t, -1.0) };
        sum += w * (1.0 - 2.0 * up * up * (3.0 - 2.0 * up));
        slope -= w * sign * (12.0 / std::f64::consts::PI) * up * (1.0 - up);
        total += w;
    }
    if total <= 1e-9 {
        return (0.0, 0.0);
    }
    (sum / total, slope / total)
}

/// Level steps `step` metres high with short risers, as an offset from `h`.
fn terrace(h: f64, step: f64, riser: f64) -> f64 {
    let v = h / step;
    step * (v.floor() + smoothstep(1.0 - riser, 1.0, v - v.floor())) - h
}

/// The distance to the border of the cell `p` lies in (cells units), and the cell's number 0..1.
fn cell(p: V3, salt: u32) -> (f64, f64) {
    let (bx, by, bz) = ((p.x - 0.5).floor() as i64, (p.y - 0.5).floor() as i64, (p.z - 0.5).floor() as i64);
    let (mut best, mut next, mut id) = (f64::MAX, f64::MAX, 0);
    for c in 0..8i64 {
        let (x, y, z) = (bx + (c & 1), by + ((c >> 1) & 1), bz + ((c >> 2) & 1));
        let h = hash(x, y, z, salt);
        let jit = |n: u32| 0.2 + 0.6 * ((h >> n) & 0x3ff) as f64 / 1023.0;
        let off = p - v3(x as f64 + jit(0), y as f64 + jit(10), z as f64 + jit(20));
        let d = off.dot(off);
        if d < best {
            (next, best, id) = (best, d, h);
        } else if d < next {
            next = d;
        }
    }
    (next.sqrt() - best.sqrt(), unit(id))
}

/// Metres to add to the ground for meshes of the two vertex spacings in `spacing`.
pub fn detail(g: &Ground, spacing: [f64; 2]) -> [f64; 2] {
    let mut out = [0.0; 2];
    let steep = g.slope.length();
    let mask = smoothstep(SLOPE[0], SLOPE[1], steep);
    if mask <= 0.0 {
        return out;
    }
    let mut add = |metres: f64, wave: f64| {
        for (o, s) in out.iter_mut().zip(spacing) {
            *o += metres * shows(wave, s);
        }
    };
    let finest = spacing[0].min(spacing[1]);
    let [sediment, granite, basalt, slate] = g.rock.map(f64::from);

    // Gullies and spurs. Hard layered rock cuts deepest.
    let deep = 0.75 + 0.55 * slate + 0.15 * sediment - 0.3 * basalt;
    let mut slope = g.slope;
    for (i, (wave, depth)) in GULLIES.into_iter().enumerate() {
        if shows(wave, finest) <= 0.0 {
            break;
        }
        let side = g.up.cross(slope);
        if side.length() < 1e-6 {
            break;
        }
        let side = side.normalized();
        let (value, turn) = stripes(g.p, side, wave, 0x6775 + i as u32);
        let amp = depth * mask * deep;
        // Sharp crests between round-floored gullies.
        let shaped = 0.62 - (0.5 - 0.5 * value + 0.015).sqrt();
        add(shaped * amp, wave);
        slope = slope + side * (turn * std::f64::consts::TAU / wave * amp * 0.35);
    }

    // Each rock's own breaking, on the steeper ground.
    let face = smoothstep(0.3, 0.85, steep);
    if face <= 0.0 {
        return out;
    }
    let across = g.up.cross(g.slope).normalized();
    // Each part is left out only where its own length no longer shows: a gate by another part's
    // length drops it from a parent's mesh while the child's parent shape still has it.
    let band_wave = 44.0 / steep.max(0.6);
    if slate > 0.15 && shows(band_wave.max(19.0), finest) > 0.0 {
        // Tilted slabs that rise slowly and break off, and sharp ribs down the face.
        let near = shows(19.0, finest) > 0.0;
        let patch = smoothstep(-0.35, 0.2, noise(g.p * (1.0 / 90.0), 12));
        if near && patch > 0.0 {
            let tilt = v3(0.62, 0.55, -0.56);
            let t = (g.p.dot(tilt) + g.h * 0.8) / 19.0 + noise(g.p * (1.0 / 55.0), 11) * 0.9;
            let saw = t - t.floor();
            let slab = if saw < 0.82 { saw / 0.82 } else { (1.0 - saw) / 0.18 };
            add((slab - 0.5) * 8.0 * face * slate * patch, 19.0);
        }
        // Broken cliff bands: walls with ledges over them, in stretches.
        // Tilted and bent, so no two stand level or equally far apart.
        let band = smoothstep(0.05, 0.4, noise(g.p * (1.0 / 110.0), 14));
        if band > 0.0 {
            let lie = g.h + g.p.dot(v3(0.21, -0.17, 0.26)) + noise(g.p * (1.0 / 130.0), 15) * 34.0 + noise(g.p * (1.0 / 31.0), 16) * 9.0;
            add(terrace(lie, 44.0, 0.3) * 0.65 * face * slate * band, band_wave);
        }
        if near {
            let rib = 1.0 - noise(v3(g.p.dot(across) / 9.0, g.p.dot(g.up.cross(across)) / 70.0, 0.5), 13).abs() * 2.2;
            add(rib.max(0.0).powi(2) * 4.0 * face * slate * (1.0 - patch * 0.6), 9.0);
        }
    }
    if granite > 0.15 && shows(15.0, finest) > 0.0 {
        // Upright joints (grooves in plan, so they stand on a face) and block steps.
        let warp = v3(noise(g.p * (1.0 / 40.0), 21), noise(g.p * (1.0 / 40.0), 22), noise(g.p * (1.0 / 40.0), 23)) * 0.35;
        let (edge, id) = cell(g.p * (1.0 / 17.0) + warp, 24);
        add((-2.6 * (1.0 - smoothstep(0.02, 0.2, edge)) + (id - 0.5) * 2.2) * face * granite, 15.0);
        let blocks = smoothstep(-0.2, 0.3, noise(g.p * (1.0 / 120.0), 25));
        if blocks > 0.0 {
            add(terrace(g.h + noise(g.p * (1.0 / 33.0), 26) * 2.5, 7.5, 0.3) * 0.6 * face * granite * blocks, 7.5 / steep.max(0.5));
        }
    }
    // Blocks at a walker's scale on the hard rock: angular, some proud and some gone.
    let hard = granite + slate;
    if hard > 0.15 && shows(8.0, finest) > 0.0 {
        let loose = smoothstep(-0.25, 0.25, noise(g.p * (1.0 / 48.0), 27));
        if loose > 0.0 {
            let (edge, id) = cell(g.p * (1.0 / 7.5) + v3(noise(g.p * (1.0 / 11.0), 28), 0.0, noise(g.p * (1.0 / 11.0), 29)) * 0.3, 33);
            add(((id - 0.5) * 3.0 - 1.1 * (1.0 - smoothstep(0.02, 0.16, edge))) * face * hard * loose, 8.0);
        }
    }
    if basalt > 0.15 && shows(7.0, finest) > 0.0 {
        // Columns, each its own height, and rubble.
        let (edge, id) = cell(g.p * (1.0 / 5.5), 31);
        add(((id - 0.5) * 2.8 - 0.9 * (1.0 - smoothstep(0.02, 0.18, edge))) * face * basalt, 7.0);
        add(noise(g.p * (1.0 / 4.0), 32) * 0.55 * face * basalt, 7.0);
    }
    if sediment > 0.15 {
        // Ledges that follow the beds.
        let wander = noise(g.p * (1.0 / 140.0), 41) * 4.0 + noise(g.p * (1.0 / 37.0), 42);
        add(terrace(g.h + wander, 11.0, 0.35) * 0.55 * face * sediment, 11.0 / steep.max(0.5));
    }
    // Grain: what is left between the features.
    if shows(7.0, finest) > 0.0 {
        add(noise(g.p * (1.0 / 4.6), 51) * 0.45 * face * (1.0 - sediment), 7.0);
    }
    out
}
