//! The height of a scripted flight over the ground, planned before the leg starts: it climbs ahead
//! of a rise and never needs more vertical acceleration than a flown ship. Planning ahead also
//! keeps the ground queries out of the measured frames.

/// s: spacing of the planned heights, one fixed tick.
pub(super) const STEP: f64 = 1.0 / 60.0;
/// m/s²: the most the path may push up or down, about what a pilot on the keys pulls (1 g moves the
/// chase camera by 0.5 m).
const MAX_ACCEL: f64 = 10.0;
/// s: how far ahead the path looks for ground it has to climb over. Long enough to end a dive of
/// 100 m/s and still climb over a mountain.
const AHEAD: f64 = 30.0;
/// Ticks averaged per pass, before and after each: turns the switch between push and pull into a
/// swing of about a second. Three passes.
const EASE: usize = 10;
/// Ticks averaged per pass for the lie of the land, the same way (three passes, 3 s each side).
const LAND: usize = 60;

#[derive(Default)]
pub(super) struct HeightPath {
    /// Height at `i * STEP`.
    h: Vec<f64>,
}

impl HeightPath {
    /// The lowest path within `MAX_ACCEL` that keeps to the lie of the land and never sinks more
    /// than `dip` m below `ground(t)`: the caller flies at least that much higher. The dip lets it
    /// cross a needle or a rim closer instead of flying the whole leg at the height of its peaks.
    /// With no `dip` it keeps to the ground itself, down into every hollow it can reach.
    /// Before the start and after the end the ground counts as level: the leg starts settled and
    /// climbs over nothing it does not fly over.
    pub fn plan(secs: f64, dip: f64, ground: impl Fn(f64) -> f64) -> HeightPath {
        // Two ticks past the end: the last pose still asks for the height a tick later.
        let n = (secs / STEP).ceil() as usize + 3;
        let ahead = (AHEAD / STEP) as usize;
        let ease = 3 * EASE;
        let pad = ahead + ease + 3 * LAND;
        let leg: Vec<f64> = (0..n).map(|i| ground(i as f64 * STEP)).collect();
        let ground: Vec<f64> = (0..n + 2 * pad).map(|i| leg[i.saturating_sub(pad).min(n - 1)]).collect();
        let floor: Vec<f64> = eased(ground.clone(), LAND).iter().zip(&ground[3 * LAND..]).map(|(land, g)| if dip > 0.0 { land.max(g - dip) } else { *g }).collect();
        // The easing averages heights up to `ease` ticks away. Each of them clears the highest floor
        // within `ease` ticks, so the average clears the floor here.
        let wide: Vec<f64> = floor.windows(2 * ease + 1).map(|w| w.iter().copied().fold(f64::MIN, f64::max)).collect();
        let mut h = eased(lowest(&wide, ahead), EASE);
        h.drain(..ahead - ease);
        h.truncate(n);
        HeightPath { h }
    }

    /// m/s²: the most this path asks for.
    pub fn peak_accel(&self) -> f64 {
        peak_accel(&self.h)
    }

    pub fn at(&self, t: f64) -> f64 {
        let x = (t / STEP).clamp(0.0, (self.h.len() - 1) as f64);
        let i = (x as usize).min(self.h.len() - 2);
        self.h[i] + (self.h[i + 1] - self.h[i]) * (x - i as f64)
    }
}

/// Three running means over `half` ticks before and after; `3 * half` shorter at each end.
fn eased(mut h: Vec<f64>, half: usize) -> Vec<f64> {
    for _ in 0..3 {
        h = h.windows(2 * half + 1).map(|w| w.iter().sum::<f64>() / w.len() as f64).collect();
    }
    h
}

/// Every tick pushes down as hard as it may, as long as a full pull-up from there still clears all
/// the floor ahead.
fn lowest(floor: &[f64], ahead: usize) -> Vec<f64> {
    let climb = |k: usize| 0.5 * MAX_ACCEL * STEP * STEP * (k * (k + 1)) as f64;
    let mut h = floor.iter().take(ahead).enumerate().map(|(k, f)| f - climb(k)).fold(f64::MIN, f64::max);
    let mut v = 0.0;
    let mut out = Vec::with_capacity(floor.len());
    for i in 0..floor.len() {
        out.push(h);
        let a = floor[i + 1..].iter().take(ahead).enumerate().map(|(k, f)| {
            let ticks = (k + 1) as f64;
            (f - h - ticks * STEP * v - climb(k)) / (ticks * STEP * STEP)
        }).fold(-MAX_ACCEL, f64::max);
        v += a * STEP;
        h += v * STEP;
    }
    out
}

fn peak_accel(h: &[f64]) -> f64 {
    h.windows(3).map(|w| ((w[2] - 2.0 * w[1] + w[0]) / (STEP * STEP)).abs()).fold(0.0, f64::max)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Cliffs, a needle one sample wide and a ditch: what jerked the ship in the flights.
    fn rough(t: f64) -> f64 {
        let cliff = if (8.0..14.0).contains(&t) { 60.0 } else { 0.0 };
        let needle = if (18.0..18.02).contains(&t) { 45.0 } else { 0.0 };
        let ditch = if (4.0..4.5).contains(&t) { -40.0 } else { 0.0 };
        6400.0 + cliff + needle + ditch + 2.0 * (t * 7.0).sin()
    }

    #[test]
    fn the_path_clears_the_ground_within_the_acceleration_limit() {
        let p = HeightPath::plan(20.0, 15.0, rough);
        for i in 0..=1200 {
            let t = i as f64 * STEP;
            assert!(p.at(t) >= rough(t) - 15.0 - 1e-6, "too low at {t:.2} s");
        }
        let a = p.peak_accel();
        assert!(a <= MAX_ACCEL + 1e-3, "{a:.1} m/s²");
    }
}
