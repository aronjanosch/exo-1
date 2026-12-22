//! Numbers for a rendered file: levels, loudness, where the energy sits.
use super::fft::{power_spectrum, hann};
use sound_core::SAMPLE_RATE;

pub fn db(x: f64) -> f64 {
    20.0 * x.max(1e-9).log10()
}

fn rms(x: &[f32]) -> f64 {
    (x.iter().map(|&s| (s as f64).powi(2)).sum::<f64>() / x.len().max(1) as f64).sqrt()
}

pub struct Stats {
    pub seconds: f64,
    pub peak_db: f64,
    pub rms_db: f64,
    /// Loudest 400 ms: the level without the silence around the voice.
    pub loud_db: f64,
    pub lufs: f64,
    pub clipped: usize,
    pub max_step: f32,
    pub bands: [f64; 4],
    pub centroid_hz: f64,
}

fn biquad(x: &[f64], b: [f64; 3], a: [f64; 2]) -> Vec<f64> {
    let (mut x1, mut x2, mut y1, mut y2) = (0.0, 0.0, 0.0, 0.0);
    x.iter()
        .map(|&v| {
            let y = b[0] * v + b[1] * x1 + b[2] * x2 - a[0] * y1 - a[1] * y2;
            (x2, x1, y2, y1) = (x1, v, y1, y);
            y
        })
        .collect()
}

/// ITU-R BS.1770: K-weighting, 400 ms blocks with 75 % overlap, gates at -70 and -10 LU.
fn lufs(samples: &[f32]) -> f64 {
    let fs = SAMPLE_RATE as f64;
    let x: Vec<f64> = samples.iter().map(|&s| s as f64).collect();
    // High shelf, then high-pass; analogue parameters mapped to this sample rate.
    let k = (std::f64::consts::PI * 1681.974450955533 / fs).tan();
    let (q, vh) = (0.7071752369554196, 10f64.powf(3.999843853973347 / 20.0));
    let vb = vh.powf(0.4996667741545416);
    let a0 = 1.0 + k / q + k * k;
    let shelf = biquad(&x, [(vh + vb * k / q + k * k) / a0, 2.0 * (k * k - vh) / a0, (vh - vb * k / q + k * k) / a0], [2.0 * (k * k - 1.0) / a0, (1.0 - k / q + k * k) / a0]);
    let k = (std::f64::consts::PI * 38.13547087602444 / fs).tan();
    let q = 0.5003270373238773;
    let a0 = 1.0 + k / q + k * k;
    let y = biquad(&shelf, [1.0, -2.0, 1.0], [2.0 * (k * k - 1.0) / a0, (1.0 - k / q + k * k) / a0]);

    let block = (0.4 * fs) as usize;
    let power = |s: &[f64]| s.iter().map(|v| v * v).sum::<f64>() / s.len().max(1) as f64;
    let loud = |p: f64| -0.691 + 10.0 * p.max(1e-12).log10();
    let blocks: Vec<f64> = (0..y.len().saturating_sub(block - 1)).step_by(block / 4).map(|i| power(&y[i..i + block])).collect();
    let mean = |v: &[f64]| v.iter().sum::<f64>() / v.len().max(1) as f64;
    let heard: Vec<f64> = blocks.into_iter().filter(|&p| loud(p) > -70.0).collect();
    let gate = loud(mean(&heard)) - 10.0;
    let kept: Vec<f64> = heard.into_iter().filter(|&p| loud(p) > gate).collect();
    loud(mean(&kept))
}

/// Loudest 46 ms within a frequency band, in dBFS.
pub fn band_db(x: &[f32], lo_hz: f64, hi_hz: f64) -> f64 {
    const N: usize = 2048;
    let window = hann(N);
    let bin = |f: f64| (f * N as f64 / SAMPLE_RATE as f64) as usize;
    let most = (0..x.len()).step_by(N / 8).map(|i| power_spectrum(x, i as isize - N as isize / 2, &window)[bin(lo_hz)..bin(hi_hz)].iter().sum::<f64>()).fold(0.0, f64::max);
    // The Hann window spreads a tone over 1.5 bins; half the amplitude squared is the mean square.
    db((most / 3.0).sqrt())
}

pub fn measure(x: &[f32]) -> Stats {
    const N: usize = 4096;
    let window = hann(N);
    let mut spectrum = vec![0.0; N / 2];
    for start in (0..x.len()).step_by(N / 2) {
        for (sum, p) in spectrum.iter_mut().zip(power_spectrum(x, start as isize - N as isize / 4, &window)) {
            *sum += p;
        }
    }
    let total: f64 = spectrum.iter().skip(1).sum::<f64>().max(1e-30);
    let mut bands = [0.0; 4];
    let mut centroid = 0.0;
    for (i, p) in spectrum.iter().enumerate().skip(1) {
        let f = i as f64 * SAMPLE_RATE as f64 / N as f64;
        let b = if f < 150.0 { 0 } else if f < 600.0 { 1 } else if f < 2500.0 { 2 } else { 3 };
        bands[b] += p / total;
        centroid += f * p / total;
    }
    let block = (SAMPLE_RATE as usize * 2 / 5).min(x.len());
    Stats {
        seconds: x.len() as f64 / SAMPLE_RATE as f64,
        peak_db: db(x.iter().fold(0.0f32, |m, s| m.max(s.abs())) as f64),
        rms_db: db(rms(x)),
        loud_db: db((0..=x.len() - block).step_by(block / 8).map(|i| rms(&x[i..i + block])).fold(0.0, f64::max)),
        lufs: lufs(x),
        clipped: x.iter().filter(|s| s.abs() >= 0.99).count(),
        max_step: x.windows(2).map(|w| (w[1] - w[0]).abs()).fold(0.0, f32::max),
        bands,
        centroid_hz: centroid,
    }
}
