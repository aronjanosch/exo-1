use std::f64::consts::TAU;

pub fn hann(n: usize) -> Vec<f64> {
    (0..n).map(|i| 0.5 - 0.5 * (TAU * i as f64 / n as f64).cos()).collect()
}

fn fft(re: &mut [f64], im: &mut [f64]) {
    let n = re.len();
    let mut j = 0;
    for i in 1..n {
        let mut bit = n >> 1;
        while j & bit != 0 {
            j ^= bit;
            bit >>= 1;
        }
        j |= bit;
        if i < j {
            re.swap(i, j);
            im.swap(i, j);
        }
    }
    let mut len = 2;
    while len <= n {
        let a = -TAU / len as f64;
        for start in (0..n).step_by(len) {
            for k in 0..len / 2 {
                let (s, c) = (a * k as f64).sin_cos();
                let (i, j) = (start + k, start + k + len / 2);
                let (vr, vi) = (re[j] * c - im[j] * s, re[j] * s + im[j] * c);
                (re[j], im[j]) = (re[i] - vr, im[i] - vi);
                re[i] += vr;
                im[i] += vi;
            }
        }
        len *= 2;
    }
}

/// Power per bin of the window starting at `start` (may lie outside the signal), scaled so a full
/// scale sine reads 1.
pub fn power_spectrum(x: &[f32], start: isize, window: &[f64]) -> Vec<f64> {
    let n = window.len();
    let mut re: Vec<f64> = (0..n).map(|i| usize::try_from(start + i as isize).ok().and_then(|j| x.get(j)).map_or(0.0, |&s| s as f64 * window[i])).collect();
    let mut im = vec![0.0; n];
    fft(&mut re, &mut im);
    let scale = 2.0 / window.iter().sum::<f64>();
    (0..n / 2).map(|i| (re[i] * re[i] + im[i] * im[i]) * scale * scale).collect()
}
