//! Bake the repeating cliff surface for terrain.wesl. From the repo root:
//! rustc -O scripts/bake_basalt.rs -o /tmp/bake_basalt
//! /tmp/bake_basalt > content/planet/basalt.rgba
//! Linear RGBA8: two height derivatives, exposed sky in cracks, mineral tone.
//! The full mip chain follows the finest level, largest to smallest.
use std::io::{self, Write};

const N: usize = 512;

fn hash(x: i32, y: i32, seed: u32) -> f32 {
    let mut h = (x as u32).wrapping_mul(0xab534637) ^ (y as u32).wrapping_mul(0x53a9cc17) ^ seed;
    h = (h ^ (h >> 16)).wrapping_mul(0xa9b42765);
    h = (h ^ (h >> 13)).wrapping_mul(0x92567fa9);
    (h ^ (h >> 16)) as f32 / u32::MAX as f32 - 0.5
}

// Linear facets with a randomly chosen diagonal per cell. Integer translations of
// u or v cover a whole tile, including when one axis is sheared across the other.
fn facets(u: f32, v: f32, nx: i32, ny: i32, seed: u32) -> f32 {
    let x = u * nx as f32;
    let y = v * ny as f32;
    let (i, j) = (x.floor() as i32, y.floor() as i32);
    let at = |a: i32, b: i32| hash((i + a).rem_euclid(nx), (j + b).rem_euclid(ny), seed);
    let (x, y) = (x - x.floor(), y - y.floor());
    let flip = hash(i.rem_euclid(nx), j.rem_euclid(ny), seed + 91) > 0.0;
    let k = i32::from(flip);
    let x = if flip { 1.0 - x } else { x };
    let mid = if x > y { at(1 - k, 0) } else { at(k, 1) };
    (1.0 - x.max(y)) * at(k, 0) + (x - y).abs() * mid + x.min(y) * at(1 - k, 1)
}

fn relief(u: f32, v: f32) -> f32 {
    // Displaced strata cut by oblique cooling joints and chips. Slip along a
    // break changes the height of the whole facet, not just a line at the seam.
    let x = u + 0.043 * facets(u, v, 6, 5, 11) + 0.009 * facets(u, v, 31, 21, 12);
    let y = v + 0.053 * facets(u, v, 5, 5, 13) + 0.012 * facets(u, v, 17, 27, 14);
    let mut h = 0.0;
    for (i, n) in [4, 9, 19, 43, 93, 191, 391].iter().copied().enumerate() {
        let seed = 123 + 23 * i as u32;
        let a = facets(x, y, n * 2, n, seed);
        let b = facets(x + y, x, n, n + 2, seed + 1);
        let c = facets(x, y - x, n, n * 2, seed + 2);
        let fault = a + 0.35 * b;
        let lip = (fault * 11.0).clamp(-1.0, 1.0);
        let chips = (b * 0.74 + c * 0.46).abs();
        h += (a * 0.50 + b * 0.47 - chips * 0.63 + lip * (0.12 + c * 0.19)) / (n as f32).powf(1.18);
    }
    h * N as f32
}

fn byte(x: f32) -> u8 {
    (x.clamp(0.0, 1.0) * 255.0).round() as u8
}

fn main() -> io::Result<()> {
    let heights: Vec<_> = (0..N * N)
        .map(|i| relief((i % N) as f32 / N as f32, (i / N) as f32 / N as f32))
        .collect();
    let mut image = Vec::with_capacity(N * N * 4);
    for i in 0..N * N {
        let (x, y) = ((i % N) as i32, (i / N) as i32);
        let at = |dx: i32, dy: i32| {
            heights[(y + dy).rem_euclid(N as i32) as usize * N
                + (x + dx).rem_euclid(N as i32) as usize]
        };
        let (gx, gy) = (at(1, 0) - at(-1, 0), at(0, 1) - at(0, -1));
        let mut pocket = 0.0;
        for r in [1, 3, 8, 22] {
            let mean = (at(r, 0) + at(-r, 0) + at(0, r) + at(0, -r)) * 0.25;
            pocket += ((mean - at(0, 0)) / r as f32).max(0.0);
        }
        let flake = facets(x as f32 / N as f32, y as f32 / N as f32, 31, 17, 981);
        image.extend([
            byte(0.5 + 0.12 * gx),
            byte(0.5 + 0.12 * gy),
            byte((-pocket * 1.9).exp()),
            byte(0.5 + at(0, 0) * 0.014 + flake * 0.41),
        ]);
    }
    let mut file = io::stdout().lock();
    let mut n = N;
    loop {
        file.write_all(&image)?;
        if n == 1 {
            break;
        }
        let mut mip = Vec::with_capacity(n * n);
        for j in (0..n).step_by(2) {
            for i in (0..n).step_by(2) {
                for ch in 0..4 {
                    let p = (j * n + i) * 4 + ch;
                    let sum: u16 = [0, 4, 4 * n, 4 * n + 4]
                        .iter()
                        .map(|k| image[p + k] as u16)
                        .sum();
                    mip.push(((sum + 2) / 4) as u8);
                }
            }
        }
        image = mip;
        n /= 2;
    }
    Ok(())
}
