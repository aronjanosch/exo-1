use crate::drainage::Mouth;
use crate::math::*;
use crate::planet::River;
use crate::grid::{key, CellMap};

/// Reach of a river's valley, in half widths: the cross-section's parabola is cut that far, and the
/// fine relief of the ground comes back between one and this many half widths.
pub const REACH_HALF_WIDTHS: f64 = 6.0;
/// The water is defined this far (m) beyond the half width, so a chunk's quads see the bank.
pub const SHORE_M: f64 = 3.0;
pub const CURVE_STEPS: usize = 4;
/// The most curve pieces whose banks count at one point.
const BANKS: usize = 32;
/// Bins along a cube face's edge for the pieces' middles.
const BINS: usize = 64;

fn bin(a: f64) -> usize {
    (((a + 1.0) * 0.5 * BINS as f64).max(0.0) as usize).min(BINS - 1)
}
/// How far a river vertex moves across the flow, at most, in grid spacings (the river stays in
/// the valley the drainage cut along the grid). TODO(initiator): value.
pub const MEANDER: f64 = 0.3;
/// Wavelength of the meander's noise, in grid spacings.
const MEANDER_WAVE: f64 = 4.0;
/// Swing and wavelength of shaped rivers' long bends on flats, in grid spacings.
const LONG_MEANDER: f64 = 2.4;
const LONG_WAVE: f64 = 11.0;

#[derive(Default)]
pub struct RiverIndex {
    sea: f64,
    /// Per river node, its `values` moved to the sea's water where it is tidal. (The rest is read
    /// from the rivers asked with: the canyons' list has deeper beds than the one indexed.)
    tidal: Vec<Option<[f64; 5]>>,
    cell: f64,
    fill: f64,
    /// The carve builds a river's banks where the ground lies lower, and water stands only
    /// between them (spike 15, with any terrain piece). Without it a river crossing a slope
    /// hangs in the air; the planet without pieces stays as it was.
    pub banks: bool,
    /// The `coasts` piece: banks without the 8 m jag, which a mesh turns into saw teeth, and
    /// mouths that widen.
    coasts: bool,
    /// Rivers from source to sea (the `regions` piece): meanders, uneven banks and widths,
    /// gravel bars and falls.
    shaped: bool,
    /// Per river vertex with `shaped`: the meander's swing (m), how much it braids (0..1) and
    /// whether its bed drops in a fall.
    course: Vec<(f64, f64, bool)>,
    /// The stretch of `list` holding the pieces near each cell.
    map: CellMap<(u32, u32)>,
    list: Vec<Near>,
    /// Each river vertex's point on the curve (metres from the centre), smoothed and meandered.
    pts: Vec<V3>,
    /// The ends of each curve piece, by the same code as in `map`: computed once.
    ends: Vec<[V3; 2]>,
    /// The main river flowing into each vertex (the largest catchment), if any.
    up: Vec<Option<u32>>,
    /// The curve pieces by the cube face and face coordinates of their middle, `BINS` x `BINS`
    /// per face: what a chunk's water ribbon is built from.
    bins: Vec<Vec<(u32, f64, f64)>>,
}

/// A curve piece near a cell, with a ball no point outside of which it changes: most pieces of
/// a cell are passed over without being built.
#[derive(Copy, Clone)]
struct Near {
    mid: V3,
    reach2: f64,
    /// River index * CURVE_STEPS + piece.
    code: u32,
}

#[derive(Copy, Clone, Debug)]
pub struct Carved {
    /// The ground after the rivers' cross-sections (m above the base radius).
    pub ground: f64,
    /// How much of the fine relief stays here: 0 in the channel, 1 beyond the valley.
    pub relief: f64,
    /// Water surface where the point lies in a channel or on its shore.
    pub level: Option<f64>,
    /// How much the point lies on a bed without its water (0..1).
    pub gravel: f64,
}

/// A straight piece of a river's curve: its ends (metres from the centre) and the values at both.
struct Seg {
    a: V3,
    b: V3,
    /// bed, level, depth, half width, water's share at each end
    va: [f64; 5],
    vb: [f64; 5],
}

/// With the `coasts` piece a river widens over this last stretch to the sea (m).
const MOUTH_M: f64 = 700.0;
/// With `coasts`, a river that stands less than this high over the sea near its mouth has the
/// sea's water (m); up to the second height it runs on to its own level.
const TIDAL_M: (f64, f64) = (2.0, 4.0);
/// How far up from the sea that reaches along the river (m).
const TIDAL_REACH_M: f64 = 3000.0;
/// The least water in that stretch (m): a bed that was shallow must not fall dry.
const TIDAL_DEEP_M: f64 = 0.8;
/// Ground this high over the sea takes a channel's rim and banks whole, ground under the sea
/// none of them (m): raised there, they closed the mouth off with a ring of land.
const BANKS_FROM_M: f64 = 1.5;
/// A channel with less water than this (m) is dry.
const DRY_M: f64 = 0.05;

fn values(r: &River) -> [f64; 5] {
    [r.bed_m, r.level_m, r.depth_m, r.half_width_m, r.wet]
}

/// The way from river node `i` down to the sea (m); at least `most` where it is farther or
/// ends elsewhere.
fn to_sea_m(rivers: &[River], pts: &[V3], radius: f64, i: usize, most: f64) -> f64 {
    let (mut at, mut way) = (i, 0.0);
    while way < most {
        match rivers[at].next {
            Mouth::River(j) => {
                way += (pts[j as usize] - pts[at]).length();
                at = j as usize;
            }
            Mouth::Sea => return way + (rivers[at].to * radius - pts[at]).length(),
            _ => return most,
        }
    }
    way
}

/// Smooth value noise in 3D, -1..1 (deterministic, no seed: the river layout is the seed's).
pub(crate) fn vnoise(p: V3) -> f64 {
    let h = |x: i64, y: i64, z: i64| {
        let mut n = (x as u64).wrapping_mul(0x9E37_79B9_7F4A_7C15) ^ (y as u64).wrapping_mul(0xC2B2_AE3D_27D4_EB4F) ^ (z as u64).wrapping_mul(0x1656_67B1_9E37_79F9);
        n ^= n >> 29;
        n = n.wrapping_mul(0xBF58_476D_1CE4_E5B9);
        n ^= n >> 32;
        (n >> 11) as f64 / (1u64 << 53) as f64 * 2.0 - 1.0
    };
    let (fx, fy, fz) = (p.x.floor(), p.y.floor(), p.z.floor());
    let (ix, iy, iz) = (fx as i64, fy as i64, fz as i64);
    let s = |t: f64| t * t * (3.0 - 2.0 * t);
    let (u, v, w) = (s(p.x - fx), s(p.y - fy), s(p.z - fz));
    let l = |a: f64, b: f64, t: f64| a + (b - a) * t;
    let x00 = l(h(ix, iy, iz), h(ix + 1, iy, iz), u);
    let x10 = l(h(ix, iy + 1, iz), h(ix + 1, iy + 1, iz), u);
    let x01 = l(h(ix, iy, iz + 1), h(ix + 1, iy, iz + 1), u);
    let x11 = l(h(ix, iy + 1, iz + 1), h(ix + 1, iy + 1, iz + 1), u);
    l(l(x00, x10, v), l(x01, x11, v), w)
}

fn catmull(p0: V3, p1: V3, p2: V3, p3: V3, t: f64) -> V3 {
    let (t2, t3) = (t * t, t * t * t);
    (p1 * 2.0 + (p2 - p0) * t + (p0 * 2.0 - p1 * 5.0 + p2 * 4.0 - p3) * t2 + (p1 * 3.0 - p0 - p2 * 3.0 + p3) * t3) * 0.5
}

impl RiverIndex {
    pub fn build(rivers: &[River], radius: f64, spacing_m: f64, fill: f64, shaped: bool, coasts: bool, sea: f64) -> RiverIndex {
        let n = rivers.len();
        let mut up: Vec<Option<u32>> = vec![None; n];
        for (j, r) in rivers.iter().enumerate() {
            if let Mouth::River(i) = r.next {
                let i = i as usize;
                if up[i].is_none_or(|u| rivers[u as usize].catchment_km2 < r.catchment_km2) {
                    up[i] = Some(j as u32);
                }
            }
        }
        let next = |i: usize| match rivers[i].next {
            Mouth::River(j) => Some(j as usize),
            _ => None,
        };
        // Sources and mouths stay where the drainage put them; every other vertex moves towards
        // its neighbours along the river, twice, then across the flow by the meander noise.
        let mut pts: Vec<V3> = rivers.iter().map(|r| r.dir * radius).collect();
        // (Shaped rivers lose the grid's zigzag altogether.)
        for _ in 0..if shaped { 8 } else { 2 } {
            let prev = pts.clone();
            for i in 0..n {
                if let (Some(u), Some(j)) = (up[i], next(i)) {
                    pts[i] = (prev[u as usize] * 0.25 + prev[i] * 0.5 + prev[j] * 0.25).normalized() * radius;
                }
            }
        }
        let smooth = pts.clone();
        for i in 0..n {
            if let (Some(u), Some(j)) = (up[i], next(i)) {
                let along = smooth[j] - smooth[u as usize];
                let across = smooth[i].cross(along).normalized();
                let shift = MEANDER * spacing_m * vnoise(smooth[i] * (1.0 / (MEANDER_WAVE * spacing_m)));
                // Over flats the drainage runs straight along its grid for kilometres: a long
                // swing bends those reaches.
                let long = if shaped {
                    let grade = (rivers[u as usize].bed_m - rivers[j].bed_m).max(0.0) / along.length().max(1.0);
                    LONG_MEANDER * spacing_m * (1.0 - smoothstep(0.004, 0.02, grade)) * vnoise(smooth[i] * (1.0 / (LONG_WAVE * spacing_m)) + v3(17.0, 5.0, 29.0))
                } else {
                    0.0
                };
                pts[i] = (smooth[i] + across * (shift + long)).normalized() * radius;
            }
        }
        let mut course: Vec<(f64, f64, bool)> = if shaped {
            rivers
                .iter()
                .enumerate()
                .map(|(i, r)| {
                    let (drop, run) = next(i).map_or((0.0, spacing_m), |j| (r.bed_m - rivers[j].bed_m, (pts[j] - pts[i]).length().max(1.0)));
                    let grade = (drop / run).max(0.0);
                    // Flat country: the river swings. Steeper water below the heights braids.
                    let flat = 1.0 - smoothstep(0.004, 0.02, grade);
                    let inner = up[i].is_some() && next(i).is_some();
                    let swing = if inner { (10.0 + 6.0 * r.half_width_m).min(95.0) * flat } else { 0.0 };
                    let braid = smoothstep(0.006, 0.012, grade) * (1.0 - smoothstep(0.03, 0.05, grade)) * smoothstep(12.0, 30.0, r.catchment_km2);
                    (swing, braid, grade > 0.09)
                })
                .collect()
        } else {
            Vec::new()
        };
        if coasts && shaped {
            // The last stretch to the sea spreads like a braid: it widens, and on a large river
            // bars and flats stand in it.
            for i in 0..n {
                let way = to_sea_m(rivers, &pts, radius, i, MOUTH_M);
                let near = 1.0 - smoothstep(0.0, MOUTH_M, way);
                let large = smoothstep(3.0, 20.0, rivers[i].catchment_km2);
                course[i].1 = course[i].1.max(near * (0.3 + 0.7 * large));
            }
        }
        let mut tidal = vec![None; n];
        if coasts && shaped && fill > 0.0 {
            for i in 0..n {
                let r = &rivers[i];
                let over = r.bed_m + r.depth_m * fill - sea;
                if r.wet >= 1.0 && over < TIDAL_M.1 && to_sea_m(rivers, &pts, radius, i, TIDAL_REACH_M) < TIDAL_REACH_M {
                    let level = sea + over * smoothstep(TIDAL_M.0, TIDAL_M.1, over);
                    let water = (r.depth_m * fill).max(TIDAL_DEEP_M);
                    tidal[i] = Some([level - water, level, water / fill, r.half_width_m, r.wet]);
                }
            }
        }
        let mut idx = RiverIndex { sea, tidal, shaped, course, banks: false, coasts, cell: 0.0, fill, map: CellMap::default(), list: Vec::new(), ends: Vec::new(), pts, up, bins: Vec::new() };
        idx.ends = crate::planet::par_map(n * CURVE_STEPS, |code| {
            let (i, k) = (code / CURVE_STEPS, code % CURVE_STEPS);
            [k, k + 1].map(|k| idx.curve_point(rivers, radius, i, k as f64 / CURVE_STEPS as f64))
        });
        idx.bins = vec![Vec::new(); 6 * BINS * BINS];
        for (code, [a, b]) in idx.ends.iter().enumerate() {
            let d = ((*a + *b) * 0.5).normalized();
            let face = face_of(d);
            let (a, b) = sphere_to_face_ab(face, d);
            idx.bins[(face * BINS + bin(b)) * BINS + bin(a)].push((code as u32, a, b));
        }
        let hw_max = rivers.iter().map(|r| r.half_width_m).fold(0.0, f64::max);
        let cell = (2.0 * spacing_m).max(REACH_HALF_WIDTHS * hw_max).max(1.0);
        idx.cell = cell;
        let mut map: CellMap<Vec<u32>> = CellMap::default();
        // Which cells each curve piece reaches: found in parallel, filled in order.
        let spans = crate::planet::par_map(n * CURVE_STEPS, |code| {
            let s = idx.seg(rivers, code / CURVE_STEPS, code % CURVE_STEPS);
            let reach = REACH_HALF_WIDTHS * s.va[3].max(s.vb[3]) + SHORE_M;
            let lo = |f: fn(V3) -> f64| ((f(s.a).min(f(s.b)) - reach) / cell).floor() as i64;
            let hi = |f: fn(V3) -> f64| ((f(s.a).max(f(s.b)) + reach) / cell).floor() as i64;
            [[lo(|v| v.x), lo(|v| v.y), lo(|v| v.z)], [hi(|v| v.x), hi(|v| v.y), hi(|v| v.z)]]
        });
        for (code, [from, to]) in spans.into_iter().enumerate() {
            for x in from[0]..=to[0] {
                for y in from[1]..=to[1] {
                    for z in from[2]..=to[2] {
                        let e = map.entry(key([x, y, z])).or_default();
                        if e.last() != Some(&(code as u32)) {
                            e.push(code as u32);
                        }
                    }
                }
            }
        }
        // (In cell order: the list is the same on every build.)
        let mut cells: Vec<(u64, Vec<u32>)> = map.into_iter().collect();
        cells.sort_unstable_by_key(|c| c.0);
        let balls: Vec<Near> = (0..n * CURVE_STEPS)
            .map(|code| {
                let i = code / CURVE_STEPS;
                let next = match rivers[i].next {
                    Mouth::River(j) => &rivers[j as usize],
                    _ => &rivers[i],
                };
                let [a, b] = idx.ends[code];
                // The widest the piece gets: `width_at` at its most.
                let widen = if shaped {
                    let braid = match rivers[i].next {
                        Mouth::River(j) if idx.coasts => idx.course[i].1.max(idx.course[j as usize].1),
                        _ => idx.course[i].1,
                    };
                    1.35 * (1.0 + 1.6 * braid)
                } else {
                    1.0
                };
                let reach = (b - a).length() * 0.5 + REACH_HALF_WIDTHS * rivers[i].half_width_m.max(next.half_width_m).max(1e-3) * widen + 0.01;
                Near { mid: (a + b) * 0.5, reach2: reach * reach, code: code as u32 }
            })
            .collect();
        for (cell, codes) in cells {
            let from = idx.list.len() as u32;
            idx.list.extend(codes.iter().map(|&c| balls[c as usize]));
            idx.map.insert(cell, (from, idx.list.len() as u32));
        }
        idx
    }

    /// The point of river `i`'s curve at `t` (0 at its vertex, 1 where it runs to), metres from
    /// the centre, on the sphere.
    pub fn curve_point(&self, rivers: &[River], radius: f64, i: usize, t: f64) -> V3 {
        let r = &rivers[i];
        let p1 = self.pts[i];
        let (p2, p3) = match r.next {
            Mouth::River(j) => {
                let j = j as usize;
                let p2 = self.pts[j];
                let p3 = match rivers[j].next {
                    Mouth::River(k) => self.pts[k as usize],
                    _ => rivers[j].to * radius,
                };
                (p2, p3)
            }
            _ => {
                let p2 = r.to * radius;
                (p2, p2 * 2.0 - p1)
            }
        };
        let p0 = self.up[i].map_or(p1 * 2.0 - p2, |u| self.pts[u as usize]);
        let p = catmull(p0, p1, p2, p3, t).normalized() * radius;
        if !self.shaped {
            return p;
        }
        let other = match r.next {
            Mouth::River(j) => self.course[j as usize].0,
            _ => 0.0,
        };
        let swing = self.course[i].0 + (other - self.course[i].0) * t;
        if swing <= 0.0 {
            return p;
        }
        // Two wavelengths of bends; only across the sphere, so it stays on it.
        let wave = |q: V3| v3(vnoise(q), vnoise(q + v3(17.3, 5.1, 9.7)), vnoise(q + v3(3.9, 23.7, 41.1)));
        let off = wave(p * (1.0 / 240.0)) * 1.4 + wave(p * (1.0 / 95.0)) * 0.5;
        let up = p.normalized();
        (p + (off - up * off.dot(up)) * swing).normalized() * radius
    }

    fn seg(&self, rivers: &[River], i: usize, k: usize) -> Seg {
        let r = &rivers[i];
        let at = |i: usize| self.tidal.get(i).copied().flatten().unwrap_or_else(|| values(&rivers[i]));
        let va = at(i);
        let vb = match r.next {
            Mouth::River(j) => at(j as usize),
            _ => va,
        };
        let (t0, t1) = (k as f64 / CURVE_STEPS as f64, (k + 1) as f64 / CURVE_STEPS as f64);
        // A fall keeps the bed high and drops it at once.
        let fall = self.shaped && self.course[i].2;
        let lerp = |t: f64| {
            std::array::from_fn(|c| {
                let t = if fall && c < 2 { smoothstep(0.5, 0.75, t) } else { t };
                va[c] + (vb[c] - va[c]) * t
            })
        };
        let [a, b] = self.ends[i * CURVE_STEPS + k];
        Seg { a, b, va: lerp(t0), vb: lerp(t1) }
    }

    /// The curve pieces whose middle lies in the chunk `[a0, a0 + size) x [b0, b0 + size)` of
    /// `face` (its far edge included on the face's edge): each piece belongs to one chunk of a
    /// level.
    pub fn pieces_in(&self, face: usize, a0: f64, b0: f64, size: f64) -> impl Iterator<Item = usize> + '_ {
        let inside = move |v: f64, from: f64| v >= from && (v < from + size || from + size >= 1.0 - 1e-9);
        let rows = if self.bins.is_empty() { 1..=0 } else { bin(b0)..=bin(b0 + size) };
        rows.flat_map(move |j| (bin(a0)..=bin(a0 + size)).flat_map(move |i| self.bins[(face * BINS + j) * BINS + i].iter()))
            .filter(move |&&(_, a, b)| inside(a, a0) && inside(b, b0))
            .map(|&(code, _, _)| code as usize)
    }

    /// The ends of curve piece `code` (metres from the centre), the curve's direction at each
    /// and the drawn half width there (m): 0 where the channel is dry.
    pub fn piece(&self, rivers: &[River], radius: f64, code: usize) -> [(V3, V3, f64); 2] {
        let (i, k) = (code / CURVE_STEPS, code % CURVE_STEPS);
        let s = self.seg(rivers, i, k);
        let next = match rivers[i].next {
            Mouth::River(j) => Some(j as usize),
            _ => None,
        };
        [(k, s.a, s.va), (k + 1, s.b, s.vb)].map(|(k, p, v)| {
            let t = k as f64 / CURVE_STEPS as f64;
            let mut along = self.curve_point(rivers, radius, i, t + 0.02) - self.curve_point(rivers, radius, i, t - 0.02);
            if self.shaped {
                // From the joint before to the joint after, so two pieces that meet cut their
                // water at one angle and neither gapes nor overlaps the other.
                let before = if k > 0 { Some(self.ends[i * CURVE_STEPS + k - 1][0]) } else { self.up[i].map(|u| self.ends[u as usize * CURVE_STEPS + CURVE_STEPS - 1][0]) };
                let after = if k < CURVE_STEPS { Some(self.ends[i * CURVE_STEPS + k][1]) } else { next.map(|j| self.ends[j * CURVE_STEPS][1]) };
                along = after.unwrap_or(p) - before.unwrap_or(p);
            }
            // The water meets the bed at sqrt(fill) of the half width; a little further, into
            // the bank.
            let wet = self.fill * v[4];
            let mut half = if wet * v[2] > DRY_M { v[3] * (wet.sqrt() * 1.12).min(1.0) } else { 0.0 };
            if self.shaped && half > 0.0 {
                // As wide as the carve cuts it, and into the banks, which hide the rest. (The
                // braid's share runs over to the next river's, or the width steps at the joint.)
                let braid = self.course[i].1 + (next.map_or(self.course[i].1, |j| self.course[j].1) - self.course[i].1) * t;
                half = v[3] * Self::spread(braid, p) * 1.3;
            }
            (p, along.normalized(), half)
        })
    }

    /// The bed at both ends of curve piece `code` (m above the base radius).
    pub fn piece_beds(&self, rivers: &[River], code: usize) -> [f64; 2] {
        let s = self.seg(rivers, code / CURVE_STEPS, code % CURVE_STEPS);
        [s.va[0], s.vb[0]]
    }

    /// The factor on a shaped river's half width near `p`: it varies along the way, and braids
    /// spread out.
    fn spread(braid: f64, p: V3) -> f64 {
        Self::widened(Self::width_noise(p), braid)
    }

    fn width_noise(p: V3) -> f64 {
        vnoise(p * (1.0 / 150.0))
    }

    fn widened(noise: f64, braid: f64) -> f64 {
        (1.0 + 0.35 * noise) * (1.0 + 1.6 * braid)
    }

    pub fn is_empty(&self) -> bool {
        self.map.is_empty()
    }

    /// Whether any river's cross-section could reach `p`.
    pub fn near(&self, p: V3) -> bool {
        self.bucket(p).is_some()
    }

    fn bucket(&self, p: V3) -> Option<&[Near]> {
        let cell = [(p.x / self.cell).floor() as i64, (p.y / self.cell).floor() as i64, (p.z / self.cell).floor() as i64];
        self.map.get(&key(cell)).map(|&(from, to)| &self.list[from as usize..to as usize])
    }

    /// The rivers' cross-sections applied to the ground `g` at the point `p` (on the sphere of the
    /// planet, metres from the centre).
    pub fn carve(&self, rivers: &[River], p: V3, g: f64) -> Carved {
        let mut out = Carved { ground: g, relief: 1.0, level: None, gravel: 0.0 };
        let Some(list) = self.bucket(p) else { return out };
        let mut best = f64::MAX;
        let mut hit = false;
        // With banks: the lowest cross-section; the lowest channel whose water covers the point
        // (bed here, surface), the lowest dry rim of a channel with water and the lowest bed of
        // one without; and the banks in reach (rim height, distance, half width).
        let (mut cut, mut covered, mut rim_of, mut empty) = (g, (f64::MAX, 0.0), (f64::MAX, f64::MAX), f64::MAX);
        let mut banks = [(0.0f64, 0.0f64, 0.0f64); BANKS];
        let mut count = 0;
        // Noise at `p`, the same for every piece: worked out for the first that needs it.
        let (mut wide, mut ragged, mut gravel_bars) = (None, None, None);
        for near in list {
            let off = p - near.mid;
            if off.dot(off) > near.reach2 {
                continue;
            }
            let code = near.code;
            let s = self.seg(rivers, code as usize / CURVE_STEPS, code as usize % CURVE_STEPS);
            let ab = s.b - s.a;
            let len2 = ab.dot(ab);
            let t = if len2 > 0.0 { ((p - s.a).dot(ab) / len2).clamp(0.0, 1.0) } else { 0.0 };
            let mut d = (p - (s.a + ab * t)).length();
            let lerp = |k: usize| s.va[k] + (s.vb[k] - s.va[k]) * t;
            let (bed, depth, mut hw) = (lerp(0), lerp(2), lerp(3).max(1e-3));
            let mut bars = 0.0;
            if self.shaped {
                let i = code as usize / CURVE_STEPS;
                let mut braid = self.course[i].1;
                if let (true, Mouth::River(j)) = (self.coasts, rivers[i].next) {
                    // (A mouth's widening grows along the way, not in steps.)
                    braid += (self.course[j as usize].1 - braid) * ((code as usize % CURVE_STEPS) as f64 + t) / CURVE_STEPS as f64;
                }
                hw *= Self::widened(*wide.get_or_insert_with(|| Self::width_noise(p)), braid);
                if d > REACH_HALF_WIDTHS * hw {
                    continue;
                }
                // Ragged banks: coves and spits of some metres.
                d *= *ragged.get_or_insert_with(|| 1.0 + 0.32 * vnoise(p * (1.0 / 27.0)) + if self.coasts { 0.0 } else { 0.16 * vnoise(p * (1.0 / 8.0)) });
                // Gravel bars between the braids, out of the water: none in one thread that winds
                // from side to side, or they dam the river into ponds.
                if braid > 0.0 && d < hw {
                    let at = s.a + ab * t;
                    let across = (p - at).dot(at.cross(ab).normalized()) / hw;
                    let thread = smoothstep(0.16, 0.34, (across - 0.55 * vnoise(at * (1.0 / 90.0))).abs());
                    bars = depth * 1.3 * braid * smoothstep(0.05, 0.35, *gravel_bars.get_or_insert_with(|| vnoise(p * (1.0 / 24.0)))) * (1.0 - d / hw) * thread;
                }
            }
            if d > REACH_HALF_WIDTHS * hw {
                continue;
            }
            let f = bed + depth * (d / hw).powi(2) + bars;
            out.relief = out.relief.min(smoothstep(hw, REACH_HALF_WIDTHS * hw, d));
            if self.banks {
                cut = cut.min(f);
                if count < BANKS && d > hw {
                    banks[count] = (bed + depth, d, hw);
                    count += 1;
                }
                // A bed a canyon's floor is painted with: at least a few metres wide, to be seen.
                out.gravel = out.gravel.max((1.0 - lerp(4)) * (1.0 - smoothstep(0.8, 1.4, d / hw.max(6.0))));
                if d <= hw {
                    let water = depth * self.fill * lerp(4);
                    if water <= DRY_M {
                        empty = empty.min(f);
                    } else if f < bed + water {
                        if f < covered.0 {
                            covered = (f, bed + water);
                        }
                    } else {
                        rim_of = (rim_of.0.min(f), rim_of.1.min(bed + water));
                        // Beside a lower channel this rim is that channel's bank.
                        if count < BANKS {
                            banks[count] = (f, hw, hw);
                            count += 1;
                        }
                    }
                }
                continue;
            }
            // Each river's cross-section from the ground without rivers; the lowest wins, so a
            // river's channel is never filled up to another's bank at a confluence.
            let gi = if g >= f { f } else { f + (g - f) * smoothstep(hw, 2.0 * hw, d) };
            out.ground = if hit { out.ground.min(gi) } else { gi };
            hit = true;
            if d <= hw + SHORE_M && d < best {
                best = d;
                out.level = Some(bed + depth * self.fill);
            }
        }
        if self.banks {
            // Under water the ground is that channel's bed: no other valley cuts under it, and no
            // other rim stands in it. Elsewhere a bank reaches up to the rim and slopes down to
            // the ground over at least a half width, further the higher it stands. A bed without
            // water stays as it is.
            let mut lie_noise = None;
            let mut bank = |from: f64| {
                banks[..count].iter().fold(from, |ground, &(rim, d, hw)| {
                    let height = (rim - from).max(0.0);
                    // Steep cut banks here, long slip-off slopes there.
                    let lie = if self.shaped { *lie_noise.get_or_insert_with(|| 3.0 + 2.2 * vnoise(p * (1.0 / 70.0))) } else { 2.0 };
                    let run = (lie * height).clamp(hw, (REACH_HALF_WIDTHS - 1.0) * hw);
                    ground.max(from + height * (1.0 - smoothstep(hw, hw + run, d)))
                })
            };
            (out.ground, out.level) = if covered.0 < f64::MAX {
                (covered.0, Some(covered.1))
            } else if rim_of.0 < f64::MAX {
                (bank(rim_of.0), Some(rim_of.1))
            } else if empty < f64::MAX {
                (empty, None)
            } else {
                (bank(cut), None)
            };
            if self.coasts && out.ground > g {
                out.ground = g + (out.ground - g) * smoothstep(self.sea, self.sea + BANKS_FROM_M, g);
            }
        }
        out
    }

    /// Whether a river lies within `radius_m` of `p` (its half width counted in).
    pub fn within(&self, rivers: &[River], p: V3, radius_m: f64) -> bool {
        let c = self.cell;
        let (x0, x1) = (((p.x - radius_m) / c).floor() as i64, ((p.x + radius_m) / c).floor() as i64);
        let (y0, y1) = (((p.y - radius_m) / c).floor() as i64, ((p.y + radius_m) / c).floor() as i64);
        let (z0, z1) = (((p.z - radius_m) / c).floor() as i64, ((p.z + radius_m) / c).floor() as i64);
        for x in x0..=x1 {
            for y in y0..=y1 {
                for z in z0..=z1 {
                    let Some(&(from, to)) = self.map.get(&key([x, y, z])) else { continue };
                    for near in &self.list[from as usize..to as usize] {
                        let code = near.code;
                        let s = self.seg(rivers, code as usize / CURVE_STEPS, code as usize % CURVE_STEPS);
                        let ab = s.b - s.a;
                        let len2 = ab.dot(ab);
                        let t = if len2 > 0.0 { ((p - s.a).dot(ab) / len2).clamp(0.0, 1.0) } else { 0.0 };
                        let d = (p - (s.a + ab * t)).length();
                        if d <= radius_m + s.va[3].max(s.vb[3]) + SHORE_M {
                            return true;
                        }
                    }
                }
            }
        }
        false
    }
}
