use super::fft::{hann, power_spectrum};
use super::image::{Image, Rgb};
use sound_core::SAMPLE_RATE;

const LO_HZ: f64 = 20.0;
const HI_HZ: f64 = 20_000.0;
const FLOOR_DB: f64 = -90.0;
const LEFT: usize = 44;
const TOP: usize = 24;
const BOTTOM: usize = 24;
const RIGHT: usize = 56;

fn colour(db: f64) -> Rgb {
    const STOPS: [[f64; 3]; 6] = [[0.0, 0.0, 4.0], [40.0, 11.0, 84.0], [120.0, 28.0, 109.0], [203.0, 62.0, 74.0], [251.0, 154.0, 6.0], [252.0, 255.0, 164.0]];
    let t = ((db - FLOOR_DB) / -FLOOR_DB).clamp(0.0, 1.0) * 5.0;
    let i = (t as usize).min(4);
    std::array::from_fn(|c| (STOPS[i][c] + (STOPS[i + 1][c] - STOPS[i][c]) * (t - i as f64)) as u8)
}

/// `width` x `height` is the plot; axes and title come on top of it.
pub fn spectrogram(title: &str, x: &[f32], width: usize, height: usize) -> Image {
    // 2048 points: 46 ms, enough to see two clicks a tenth of a second apart.
    const N: usize = 2048;
    let window = hann(N);
    let mut img = Image::new(LEFT + width + RIGHT, TOP + height + BOTTOM);
    let seconds = x.len() as f64 / SAMPLE_RATE as f64;
    let bin_hz = SAMPLE_RATE as f64 / N as f64;
    let freq = |row: f64| HI_HZ * (LO_HZ / HI_HZ).powf(row / height as f64);
    for col in 0..width {
        let centre = (col * x.len() / width) as isize;
        let p = power_spectrum(x, centre - N as isize / 2, &window);
        for row in 0..height {
            let (top, bottom) = (freq(row as f64) / bin_hz, freq(row as f64 + 1.0) / bin_hz);
            let v = if top - bottom < 1.0 {
                let mid = (top + bottom) / 2.0;
                let (i, t) = (mid as usize, mid.fract());
                p[i.min(p.len() - 1)] * (1.0 - t) + p[(i + 1).min(p.len() - 1)] * t
            } else {
                p[bottom as usize..(top as usize + 1).min(p.len())].iter().copied().fold(0.0, f64::max)
            };
            img.set(LEFT + col, TOP + row, colour(10.0 * v.max(1e-12).log10()));
        }
    }
    let grey = [140, 140, 140];
    img.text(LEFT, 6, 1, title);
    for (f, label) in [(20.0, "20"), (50.0, "50"), (100.0, "100"), (200.0, "200"), (500.0, "500"), (1000.0, "1K"), (2000.0, "2K"), (5000.0, "5K"), (10000.0, "10K"), (20000.0, "20K")] {
        let y = TOP + ((HI_HZ / f).ln() / (HI_HZ / LO_HZ).ln() * height as f64) as usize;
        for d in 0..4 {
            img.set(LEFT - 1 - d, y.min(TOP + height - 1), grey);
        }
        img.text(LEFT - 8 - label.len() * 6, y.saturating_sub(3), 1, label);
    }
    img.text(4, 6, 1, "HZ");
    let step = if seconds > 20.0 { 5.0 } else if seconds > 5.0 { 1.0 } else if seconds > 2.0 { 0.5 } else { 0.2 };
    for i in 0..=(seconds / step) as usize {
        let t = i as f64 * step;
        let x = LEFT + (t / seconds * width as f64) as usize;
        for d in 0..4 {
            img.set(x, TOP + height + d, grey);
        }
        img.text(x.saturating_sub(6), TOP + height + 6, 1, &format!("{t:.1}"));
    }
    img.text(LEFT + width + 20, TOP + height + 6, 1, "S");
    for row in 0..height {
        for d in 0..10 {
            img.set(LEFT + width + 8 + d, TOP + row, colour(FLOOR_DB * row as f64 / height as f64));
        }
    }
    for i in 0..=3 {
        let y = TOP + i * (height - 7) / 3;
        img.text(LEFT + width + 22, y, 1, &format!("{}", -(i as i32) * 30));
    }
    img.text(LEFT + width + 8, 6, 1, "DB");
    img
}
