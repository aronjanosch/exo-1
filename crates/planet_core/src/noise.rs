//! 3D OpenSimplex2S with fBm and ridged fractals, bit for bit what `fastnoise-lite` 1.1.1 gives.
//! Ported from it (https://github.com/Auburn/FastNoiseLite); its licence stands below.
//!
//! Two shapes of one kernel: `single` takes early outs for one point, `lanes` works out every
//! candidate lattice point of several points without branches so the compiler vectorises it. Both
//! add the contributions in the same order, so their results have the same bits.

// The original's licence, for the ported parts of this file:
//
// MIT License
//
// Copyright(c) 2023 Jordan Peck (jordan.me2@gmail.com)
// Copyright(c) 2023 Contributors
//
// Permission is hereby granted, free of charge, to any person obtaining a copy
// of this software and associated documentation files(the "Software"), to deal
// in the Software without restriction, including without limitation the rights
// to use, copy, modify, merge, publish, distribute, sublicense, and / or sell
// copies of the Software, and to permit persons to whom the Software is
// furnished to do so, subject to the following conditions :
//
// The above copyright notice and this permission notice shall be included in all
// copies or substantial portions of the Software.
//
// THE SOFTWARE IS PROVIDED "AS IS", WITHOUT WARRANTY OF ANY KIND, EXPRESS OR
// IMPLIED, INCLUDING BUT NOT LIMITED TO THE WARRANTIES OF MERCHANTABILITY,
// FITNESS FOR A PARTICULAR PURPOSE AND NONINFRINGEMENT.IN NO EVENT SHALL THE
// AUTHORS OR COPYRIGHT HOLDERS BE LIABLE FOR ANY CLAIM, DAMAGES OR OTHER
// LIABILITY, WHETHER IN AN ACTION OF CONTRACT, TORT OR OTHERWISE, ARISING FROM,
// OUT OF OR IN CONNECTION WITH THE SOFTWARE OR THE USE OR OTHER DEALINGS IN THE
// SOFTWARE.

use crate::recipe::Fractal;

const PRIME: [i32; 3] = [501125321, 1136930381, 1720413743];
const HASH_MUL: i32 = 0x27d4eb2d;
const SEED2: i32 = 1293373;
const SCALE: f32 = 9.046026;

const GRADIENTS: [[f32; 3]; 64] = [
    [0., 1., 1.], [0., -1., 1.], [0., 1., -1.], [0., -1., -1.],
    [1., 0., 1.], [-1., 0., 1.], [1., 0., -1.], [-1., 0., -1.],
    [1., 1., 0.], [-1., 1., 0.], [1., -1., 0.], [-1., -1., 0.],
    [0., 1., 1.], [0., -1., 1.], [0., 1., -1.], [0., -1., -1.],
    [1., 0., 1.], [-1., 0., 1.], [1., 0., -1.], [-1., 0., -1.],
    [1., 1., 0.], [-1., 1., 0.], [1., -1., 0.], [-1., -1., 0.],
    [0., 1., 1.], [0., -1., 1.], [0., 1., -1.], [0., -1., -1.],
    [1., 0., 1.], [-1., 0., 1.], [1., 0., -1.], [-1., 0., -1.],
    [1., 1., 0.], [-1., 1., 0.], [1., -1., 0.], [-1., -1., 0.],
    [0., 1., 1.], [0., -1., 1.], [0., 1., -1.], [0., -1., -1.],
    [1., 0., 1.], [-1., 0., 1.], [1., 0., -1.], [-1., 0., -1.],
    [1., 1., 0.], [-1., 1., 0.], [1., -1., 0.], [-1., -1., 0.],
    [0., 1., 1.], [0., -1., 1.], [0., 1., -1.], [0., -1., -1.],
    [1., 0., 1.], [-1., 0., 1.], [1., 0., -1.], [-1., 0., -1.],
    [1., 1., 0.], [-1., 1., 0.], [1., -1., 0.], [-1., -1., 0.],
    [1., 1., 0.], [0., -1., 1.], [-1., 1., 0.], [0., -1., -1.],
];

#[derive(Clone, Copy, Debug)]
pub struct Noise {
    seed: i32,
    frequency: f32,
    fractal: Fractal,
    /// 1 without a fractal.
    octaves: i32,
    /// The first octave's amplitude (gain 0.5, so that all octaves add up to 1).
    bounding: f32,
}

impl Noise {
    /// Lacunarity 2 and gain 0.5; `octaves` counts only with a fractal.
    pub fn new(seed: i32, frequency: f32, fractal: Fractal, octaves: i32) -> Noise {
        let octaves = if matches!(fractal, Fractal::None) { 1 } else { octaves };
        let (mut amp, mut total) = (0.5f32, 1.0f32);
        for _ in 1..octaves {
            total += amp;
            amp *= 0.5;
        }
        let bounding = if matches!(fractal, Fractal::None) { 1.0 } else { 1.0 / total };
        Noise { seed, frequency, fractal, octaves, bounding }
    }

    /// The frequency applied, then the lattice's rotation.
    #[inline(always)]
    fn rotate(&self, x: f32, y: f32, z: f32) -> [f32; 3] {
        let (x, y, z) = (x * self.frequency, y * self.frequency, z * self.frequency);
        let r = (x + y + z) * (2.0f32 / 3.0);
        [r - x, r - y, r - z]
    }

    /// One octave's share, added to `sum`.
    #[inline(always)]
    fn add(&self, sum: f32, v: f32, amp: f32) -> f32 {
        match self.fractal {
            Fractal::None => v,
            Fractal::Fbm => sum + v * amp,
            Fractal::Ridged => sum + (v.abs() * -2.0 + 1.0) * amp,
        }
    }

    /// Each octave's value, first to last. Three or four go through the four-lane kernel at once;
    /// fewer are cheaper singly.
    #[inline(always)]
    fn each_octave(&self, x: f32, y: f32, z: f32, mut take: impl FnMut(i32, f32)) {
        let [mut x, mut y, mut z] = self.rotate(x, y, z);
        let mut o = 0;
        while self.octaves - o >= 3 {
            let seeds = std::array::from_fn(|l| self.seed.wrapping_add(o + l as i32));
            let v = lanes::<4>(seeds, [x, x * 2.0, x * 4.0, x * 8.0], [y, y * 2.0, y * 4.0, y * 8.0], [z, z * 2.0, z * 4.0, z * 8.0]);
            for (l, &v) in v[..(self.octaves - o).min(4) as usize].iter().enumerate() {
                take(o + l as i32, v);
            }
            (x, y, z) = (x * 16.0, y * 16.0, z * 16.0);
            o += 4;
        }
        for o in o..self.octaves {
            take(o, single(self.seed.wrapping_add(o), x, y, z));
            (x, y, z) = (x * 2.0, y * 2.0, z * 2.0);
        }
    }

    #[inline]
    pub fn get_noise_3d(&self, x: f32, y: f32, z: f32) -> f32 {
        let (mut sum, mut amp) = (0.0, self.bounding);
        self.each_octave(x, y, z, |_, v| {
            sum = self.add(sum, v, amp);
            amp *= 0.5;
        });
        sum
    }

    /// `(self, fewer).get_noise_3d` at one point for the price of the first: `fewer` is this noise
    /// with no more than its octaves.
    #[inline]
    pub fn with_fewer(&self, fewer: &Noise, x: f32, y: f32, z: f32) -> (f32, f32) {
        debug_assert!((self.seed, self.frequency.to_bits()) == (fewer.seed, fewer.frequency.to_bits()) && fewer.octaves <= self.octaves);
        let (mut sum, mut amp) = (0.0, self.bounding);
        let (mut low, mut low_amp) = (0.0, fewer.bounding);
        self.each_octave(x, y, z, |o, v| {
            sum = self.add(sum, v, amp);
            amp *= 0.5;
            if o < fewer.octaves {
                low = fewer.add(low, v, low_amp);
                low_amp *= 0.5;
            }
        });
        (sum, low)
    }

    /// `get_noise_3d` at `N` points, given as one array per axis. Cheapest where `N` is a multiple
    /// of four.
    #[inline]
    pub fn many<const N: usize>(&self, x: &[f32; N], y: &[f32; N], z: &[f32; N]) -> [f32; N] {
        let mut out = [0.0; N];
        let mut start = 0;
        // A last one or two points go singly.
        while N - start >= 3 {
            let (mut px, mut py, mut pz) = ([0.0; 4], [0.0; 4], [0.0; 4]);
            let len = (N - start).min(4);
            for l in 0..len {
                [px[l], py[l], pz[l]] = self.rotate(x[start + l], y[start + l], z[start + l]);
            }
            let (mut sum, mut amp, mut seed) = ([0.0; 4], self.bounding, self.seed);
            for _ in 0..self.octaves {
                let v = lanes([seed; 4], px, py, pz);
                for l in 0..4 {
                    sum[l] = self.add(sum[l], v[l], amp);
                }
                seed = seed.wrapping_add(1);
                amp *= 0.5;
                (px, py, pz) = (px.map(|v| v * 2.0), py.map(|v| v * 2.0), pz.map(|v| v * 2.0));
            }
            out[start..start + len].copy_from_slice(&sum[..len]);
            start += len;
        }
        for i in start..N {
            out[i] = self.get_noise_3d(x[i], y[i], z[i]);
        }
        out
    }

    /// `noises[k].get_noise_3d` at `at[k]` for every k, with all their octaves sharing the lanes.
    #[inline]
    pub fn each<const K: usize>(noises: [&Noise; K], at: [[f32; 3]; K]) -> [f32; K] {
        const MAX: usize = 32;
        let total: i32 = noises.iter().map(|n| n.octaves).sum();
        if total > MAX as i32 {
            return std::array::from_fn(|k| noises[k].get_noise_3d(at[k][0], at[k][1], at[k][2]));
        }
        let (mut seed, mut x, mut y, mut z) = ([0i32; MAX], [0.0f32; MAX], [0.0f32; MAX], [0.0f32; MAX]);
        let mut len = 0;
        for (n, p) in noises.iter().zip(at) {
            let [mut px, mut py, mut pz] = n.rotate(p[0], p[1], p[2]);
            for o in 0..n.octaves {
                (seed[len], x[len], y[len], z[len]) = (n.seed.wrapping_add(o), px, py, pz);
                (px, py, pz) = (px * 2.0, py * 2.0, pz * 2.0);
                len += 1;
            }
        }
        let mut v = [0.0f32; MAX];
        let mut i = 0;
        while i + 3 <= len {
            let four = |a: &[f32; MAX]| -> [f32; 4] { std::array::from_fn(|l| a[i + l]) };
            let got = lanes(std::array::from_fn(|l| seed[i + l]), four(&x), four(&y), four(&z));
            v[i..i + 4].copy_from_slice(&got);
            i += 4;
        }
        for i in i..len {
            v[i] = single(seed[i], x[i], y[i], z[i]);
        }
        let mut next = v.iter();
        noises.map(|n| {
            let (mut sum, mut amp) = (0.0, n.bounding);
            for &v in next.by_ref().take(n.octaves as usize) {
                sum = n.add(sum, v, amp);
                amp *= 0.5;
            }
            sum
        })
    }
}

#[inline(always)]
fn floor(f: f32) -> i32 {
    if f >= 0.0 {
        f as i32
    } else {
        (f as i32).wrapping_sub(1)
    }
}

/// The dot of the offset `d` with the gradient of the lattice point `p` (primed coordinates).
#[inline(always)]
fn grad(seed: i32, p: [i32; 3], d: [f32; 3]) -> f32 {
    let h = (seed ^ p[0] ^ p[1] ^ p[2]).wrapping_mul(HASH_MUL);
    let g = &GRADIENTS[(((h ^ (h >> 15)) >> 2) & 63) as usize];
    d[0] * g[0] + d[1] * g[1] + d[2] * g[2]
}

/// One lattice point's share with falloff `a`.
#[inline(always)]
fn share(a: f32, seed: i32, p: [i32; 3], d: [f32; 3]) -> f32 {
    (a * a) * (a * a) * grad(seed, p, d)
}

/// One octave at rotated coordinates: two offset cube grids, at most four points of each.
#[inline(always)]
#[allow(clippy::needless_range_loop)] // The axis number picks the flips.
fn single(seed: i32, x: f32, y: f32, z: f32) -> f32 {
    let at = [x, y, z];
    let base = at.map(floor);
    let t: [f32; 3] = std::array::from_fn(|k| at[k] - base[k] as f32);
    let base: [i32; 3] = std::array::from_fn(|k| base[k].wrapping_mul(PRIME[k]));
    let seed2 = seed.wrapping_add(SEED2);
    // -1 in the upper half of the cell, 0 in the lower.
    let n: [i32; 3] = t.map(|t| (-0.5 - t) as i32);
    let p0: [f32; 3] = std::array::from_fn(|k| t[k] + n[k] as f32);
    let p1: [f32; 3] = t.map(|t| t - 0.5);
    let sign: [f32; 3] = std::array::from_fn(|k| (n[k] | 1) as f32);
    let a0 = 0.75 - p0[0] * p0[0] - p0[1] * p0[1] - p0[2] * p0[2];
    let a1 = 0.75 - p1[0] * p1[0] - p1[1] * p1[1] - p1[2] * p1[2];
    // What a flip along one axis adds to a0 or a1.
    let f0: [f32; 3] = std::array::from_fn(|k| ((n[k] | 1) << 1) as f32 * p1[k]);
    let f1: [f32; 3] = std::array::from_fn(|k| (-2 - (n[k] << 2)) as f32 * p1[k] - 1.0);

    // The first grid's lattice point and its neighbour flipped along the axes in `flip`.
    let near = |flip: [bool; 3], a: f32| {
        let p = std::array::from_fn(|k| base[k].wrapping_add(if flip[k] { !n[k] } else { n[k] } & PRIME[k]));
        let d = std::array::from_fn(|k| if flip[k] { p0[k] - sign[k] } else { p0[k] });
        share(a, seed, p, d)
    };
    // The second grid's, likewise.
    let far = |flip: [bool; 3], a: f32| {
        let p = std::array::from_fn(|k| base[k].wrapping_add(if flip[k] { n[k] & PRIME[k].wrapping_mul(2) } else { PRIME[k] }));
        let d = std::array::from_fn(|k| if flip[k] { sign[k] + p1[k] } else { p1[k] });
        share(a, seed2, p, d)
    };

    let mut value = near([false; 3], a0);
    value += far([false; 3], a1);
    let mut skip = [false; 3];
    for k in 0..3 {
        let (i, j) = ((k + 1) % 3, (k + 2) % 3);
        let one: [bool; 3] = std::array::from_fn(|c| c == k);
        let two = one.map(|c| !c);
        let a = f0[k] + a0;
        if a > 0.0 {
            value += near(one, a);
        } else {
            // (The crate adds the two flips in the axes' own order.)
            let a = f0[i.min(j)] + f0[i.max(j)] + a0;
            if a > 0.0 {
                value += near(two, a);
            }
            let a = f1[k] + a1;
            if a > 0.0 {
                value += far(one, a);
                skip[k] = true;
            }
        }
    }
    for k in 0..3 {
        let (i, j) = ((k + 1) % 3, (k + 2) % 3);
        if !skip[k] {
            let a = f1[i.min(j)] + f1[i.max(j)] + a1;
            if a > 0.0 {
                value += far(std::array::from_fn(|c| c != k), a);
            }
        }
    }
    value * SCALE
}

/// Per lane values; an `I` also holds comparisons as all ones or all zeros.
type F<const N: usize> = [f32; N];
type I<const N: usize> = [i32; N];

#[inline(always)]
fn map<T: Copy, U, const N: usize>(a: [T; N], f: impl Fn(T) -> U) -> [U; N] {
    std::array::from_fn(|l| f(a[l]))
}

#[inline(always)]
fn zip<T: Copy, U: Copy, V, const N: usize>(a: [T; N], b: [U; N], f: impl Fn(T, U) -> V) -> [V; N] {
    std::array::from_fn(|l| f(a[l], b[l]))
}

#[inline(always)]
fn and<const N: usize>(a: I<N>, b: I<N>) -> I<N> {
    zip(a, b, |a, b| a & b)
}

#[inline(always)]
fn xor<const N: usize>(a: I<N>, b: I<N>) -> I<N> {
    zip(a, b, |a, b| a ^ b)
}

#[inline(always)]
fn pick<const N: usize>(m: I<N>, a: I<N>, b: I<N>) -> I<N> {
    std::array::from_fn(|l| b[l] ^ ((a[l] ^ b[l]) & m[l]))
}

#[inline(always)]
fn select<const N: usize>(m: I<N>, a: F<N>, b: F<N>) -> F<N> {
    std::array::from_fn(|l| f32::from_bits(b[l].to_bits() ^ ((a[l].to_bits() ^ b[l].to_bits()) & m[l] as u32)))
}

#[inline(always)]
fn positive<const N: usize>(a: F<N>) -> I<N> {
    map(a, |a| -((a > 0.0) as i32))
}

#[inline(always)]
fn add<const N: usize>(a: F<N>, b: F<N>) -> F<N> {
    zip(a, b, |a, b| a + b)
}

#[inline(always)]
fn sub<const N: usize>(a: F<N>, b: F<N>) -> F<N> {
    zip(a, b, |a, b| a - b)
}

/// `value` plus the lattice point's share where `m` holds.
#[inline(always)]
fn add_where<const N: usize>(value: F<N>, m: I<N>, share: F<N>) -> F<N> {
    select(m, add(value, share), value)
}

/// The shares of one lattice point per lane: falloff `a`, the hash of its coordinates and the
/// offset to it.
#[inline(always)]
fn shares<const N: usize>(a: F<N>, h: I<N>, d: [F<N>; 3]) -> F<N> {
    let h = map(h, |h| {
        let h = h.wrapping_mul(HASH_MUL);
        (((h ^ (h >> 15)) >> 2) & 63) as usize
    });
    // The table is read lane by lane: no gather without intrinsics.
    let g = map(h, |h| GRADIENTS[h]);
    let dot: F<N> = std::array::from_fn(|l| d[0][l] * g[l][0] + d[1][l] * g[l][1] + d[2][l] * g[l][2]);
    zip(a, dot, |a, dot| (a * a) * (a * a) * dot)
}

/// `single` of several points (or octaves) at once.
#[inline(never)]
fn lanes<const N: usize>(seed: I<N>, x: F<N>, y: F<N>, z: F<N>) -> F<N> {
    let at = [x, y, z];
    let base: [I<N>; 3] = at.map(|a| zip(map(a, |f| f as i32), map(a, |f| (f >= 0.0) as i32 - 1), |i, m| i.wrapping_add(m)));
    let t: [F<N>; 3] = std::array::from_fn(|k| zip(at[k], base[k], |a, b| a - b as f32));
    let base: [I<N>; 3] = std::array::from_fn(|k| map(base[k], |b| b.wrapping_mul(PRIME[k])));
    let n: [I<N>; 3] = t.map(|t| map(t, |t| (-0.5 - t) as i32));
    let p0: [F<N>; 3] = std::array::from_fn(|k| zip(t[k], n[k], |t, n| t + n as f32));
    let p1: [F<N>; 3] = t.map(|t| map(t, |t| t - 0.5));
    let sign: [F<N>; 3] = n.map(|n| map(n, |n| (n | 1) as f32));
    let falloff = |p: &[F<N>; 3]| -> F<N> { std::array::from_fn(|l| 0.75 - p[0][l] * p[0][l] - p[1][l] * p[1][l] - p[2][l] * p[2][l]) };
    let (a0, a1) = (falloff(&p0), falloff(&p1));
    let f0: [F<N>; 3] = std::array::from_fn(|k| zip(n[k], p1[k], |n, p| ((n | 1) << 1) as f32 * p));
    let f1: [F<N>; 3] = std::array::from_fn(|k| zip(n[k], p1[k], |n, p| (-2 - (n << 2)) as f32 * p - 1.0));

    // The hashes of both grids' nearest points, and what a flip along each axis changes in them.
    let near: [I<N>; 3] = std::array::from_fn(|k| zip(base[k], n[k], |b, n| b.wrapping_add(n & PRIME[k])));
    let turn0: [I<N>; 3] = std::array::from_fn(|k| xor(near[k], zip(base[k], n[k], |b, n| b.wrapping_add(!n & PRIME[k]))));
    let far: [I<N>; 3] = std::array::from_fn(|k| map(base[k], |b| b.wrapping_add(PRIME[k])));
    let turn1: [I<N>; 3] = std::array::from_fn(|k| xor(far[k], zip(base[k], n[k], |b, n| b.wrapping_add(n & PRIME[k].wrapping_mul(2)))));
    let h0 = xor(seed, xor(near[0], xor(near[1], near[2])));
    let h1 = xor(map(seed, |s| s.wrapping_add(SEED2)), xor(far[0], xor(far[1], far[2])));
    let flip0: [F<N>; 3] = std::array::from_fn(|k| sub(p0[k], sign[k]));
    let flip1: [F<N>; 3] = std::array::from_fn(|k| add(sign[k], p1[k]));

    let mut value = add(shares(a0, h0, p0), shares(a1, h1, p1));

    // Per axis k the crate adds either the point flipped along k, or the one flipped along the two
    // other axes and then the second grid's flipped along k; where it has neither of the latter,
    // the second grid's flipped along the two others comes at the end. So two slots per axis do.
    let mut late = [([0.0f32; N], [0i32; N]); 3];
    macro_rules! axis {
        ($k:literal, $i:literal, $j:literal) => {{
            let a_one = add(f0[$k], a0);
            let one = positive(a_one);
            let a = select(one, a_one, add(add(f0[$i], f0[$j]), a0));
            // Flipped along k where `one`, else along the two others.
            let h = xor(h0, pick(one, turn0[$k], xor(turn0[$i], turn0[$j])));
            let d: [F<N>; 3] = std::array::from_fn(|c| if c == $k { select(one, flip0[c], p0[c]) } else { select(one, p0[c], flip0[c]) });
            value = add_where(value, positive(a), shares(a, h, d));

            let a_far = add(f1[$k], a1);
            let here: I<N> = and(map(one, |m| !m), positive(a_far));
            let a_end = add(add(f1[$i], f1[$j]), a1);
            let a = select(here, a_far, a_end);
            let h = xor(h1, pick(here, turn1[$k], xor(turn1[$i], turn1[$j])));
            let d: [F<N>; 3] = std::array::from_fn(|c| if c == $k { select(here, flip1[c], p1[c]) } else { select(here, p1[c], flip1[c]) });
            let s = shares(a, h, d);
            value = add_where(value, here, s);
            late[$k] = (s, and(map(here, |m| !m), positive(a_end)));
        }};
    }
    axis!(0, 1, 2);
    axis!(1, 0, 2);
    axis!(2, 0, 1);
    for (s, m) in late {
        value = add_where(value, m, s);
    }
    map(value, |v| v * SCALE)
}
