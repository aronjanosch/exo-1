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

fn sediment(u: f32, v: f32, sand: bool) -> (f32, f32, f32) {
    let noise = |n, seed| facets(u, v, n, n, seed);
    let grit = noise(224, 51) + 0.55 * noise(493, 52);
    let bed = noise(11, 53) + 0.48 * noise(32, 54);
    if sand {
        let phase = std::f32::consts::TAU * (13.0 * v + 2.0 * u + 0.54 * noise(4, 55) + 0.12 * bed);
        let crest = (0.5 + 0.5 * phase.sin()).powi(3) * (0.65 + noise(5, 56));
        return (
            2.4 * crest + 1.4 * bed + 0.44 * grit,
            0.84 + grit * 0.16 - crest * 0.12,
            0.46 + grit * 0.43 + bed * 0.16 + crest * 0.15,
        );
    }
    let mut stone = 0.0f32;
    for n in [18, 47, 97] {
        let (x, y) = (u * n as f32, v * n as f32);
        for j in -1..=1 {
            for i in -1..=1 {
                let (a, b) = (x.floor() as i32 + i, y.floor() as i32 + j);
                let h = |s| hash(a.rem_euclid(n), b.rem_euclid(n), s + n as u32);
                let dx = x - a as f32 - 0.5 - h(201);
                let dy = y - b as f32 - 0.5 - h(202);
                let r = 0.21 + h(203) * 0.31;
                let d = (dx * dx + (dy + dx * h(204)).powi(2) * 1.6) / (r * r);
                stone = stone.max((1.0 - d).max(0.0).sqrt() * (0.76 + h(205) * 0.45));
            }
        }
    }
    let clod = noise(66, 57) + 0.6 * noise(122, 58);
    (
        2.7 * bed + clod + stone * 2.6 + grit * 0.68,
        0.86 - 0.35 * stone + 0.14 * grit,
        0.43 + 0.29 * bed + 0.26 * clod + 0.4 * grit + 0.35 * stone,
    )
}

// Pass "sand" or "earth" to pack roughness instead of cavity for sediment.
fn main() -> io::Result<()> {
    let mode = std::env::args().nth(1);
    let sand = mode.as_deref() == Some("sand");
    let samples: Vec<_> = (0..N * N)
        .map(|i| {
            let (u, v) = ((i % N) as f32 / N as f32, (i / N) as f32 / N as f32);
            match mode.as_deref() {
                None => (relief(u, v), 0.0, 0.0),
                Some("sand" | "earth") => sediment(u, v, sand),
                _ => panic!("expected sand or earth"),
            }
        })
        .collect();
    let mut image = Vec::with_capacity(N * N * 4);
    for i in 0..N * N {
        let (x, y) = ((i % N) as i32, (i / N) as i32);
        let at = |dx: i32, dy: i32| {
            samples[(y + dy).rem_euclid(N as i32) as usize * N
                + (x + dx).rem_euclid(N as i32) as usize]
                .0
        };
        let (gx, gy) = (at(1, 0) - at(-1, 0), at(0, 1) - at(0, -1));
        if mode.is_some() {
            image.extend([
                byte(0.5 + 0.14 * gx),
                byte(0.5 + 0.14 * gy),
                byte(samples[i].1),
                byte(samples[i].2),
            ]);
            continue;
        }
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
