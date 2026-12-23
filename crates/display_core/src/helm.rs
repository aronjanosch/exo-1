//! The helm's two screens, look "Werft": DRIVE to port, LAND to starboard. They draw the scale, the
//! numbers and the words; the pointers in front of the glass are parts of the model, moved every frame.
use crate::canvas::{Ink, Shape, TextFace};
use crate::{canvas, Panel};

pub const W: f64 = 640.0;
pub const H: f64 = 440.0;
/// Centre of the round scale (panel pixels) and its radius. DRIVE has it left of its bar, LAND right.
pub const GAUGE_Y: f64 = 240.0;
pub const GAUGE_R: f64 = 160.0;
const DRIVE_X: f64 = 252.0;
const LAND_X: f64 = 388.0;

const BG: Ink = Ink::Rgb([0x0c, 0x23, 0x28]);
const LINE: Ink = Ink::Rgb([0x2f, 0x4d, 0x52]);
const WHITE: Ink = Ink::Rgb([0xec, 0xf5, 0xee]);
const DIM: Ink = Ink::Rgb([0x8f, 0xb0, 0xb0]);
const ACCENT: Ink = Ink::Rgb([0xff, 0xc2, 0x67]);
const MINT: Ink = Ink::Rgb([0x5c, 0xe2, 0xb6]);
/// Danger only.
const BAD: Ink = Ink::Rgb([0xff, 0x63, 0x64]);

/// Marks on the round scales.
const SPEEDS: [f64; 7] = [0.0, 5.0, 20.0, 50.0, 150.0, 400.0, 800.0];
const HEIGHTS: [f64; 8] = [0.0, 2.0, 5.0, 10.0, 20.0, 50.0, 100.0, 200.0];
/// Below this height a stowed gear is a warning (m).
const GEAR_WARN_M: f64 = 60.0;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Gear {
    Down,
    Moving,
    Up,
}

#[derive(Clone, Debug, PartialEq)]
pub struct DriveIn {
    pub speed: f64,
    /// Where full stick takes the ship; None aboard somebody else's ship.
    pub cap: Option<f64>,
    /// Share of the full thrust, 0..1.
    pub thrust: f64,
    pub boost: bool,
    pub mains: bool,
    pub released: bool,
    /// The START key's name.
    pub key: String,
}

#[derive(Clone, Debug, PartialEq)]
pub struct LandIn {
    /// Lowest foot over the ground (m); infinite far away.
    pub height: f64,
    /// Sink rate, down positive (m/s).
    pub descent: f64,
    pub landed: bool,
    pub gear: Gear,
    /// The GEAR key's name.
    pub key: String,
}

fn fin(v: f64) -> f64 {
    if v.is_finite() { v } else { 0.0 }
}

fn rect(x: f64, y: f64, w: f64, h: f64, ink: Ink) -> Shape {
    Shape::Rect { x, y, w, h, fill: Some(ink), outline: None }
}

/// A word centred on `(x, y)`.
fn word(x: f64, y: f64, w: f64, text: &str, size: f64, face: TextFace, ink: Ink) -> Shape {
    let h = 1.3 * size;
    Shape::Text { x: x - w * 0.5, y: y - h * 0.5, w, h, text: text.into(), size, face, ink, centred: true }
}

/// The round scale; `deg` turns a value into degrees clockwise from 12 o'clock.
fn gauge(x: f64, marks: &[f64], deg: impl Fn(f64) -> f64) -> Vec<Shape> {
    let arc = |r: f64, ink: Ink, stroke: f64| Shape::Arc { cx: x, cy: GAUGE_Y, r, from: 140.0, to: 400.0, stroke, ink, dash: None };
    let mut s = vec![arc(GAUGE_R, LINE, 6.0)];
    for (i, m) in marks.iter().enumerate() {
        let (sin, cos) = (deg(*m) - 90.0).to_radians().sin_cos();
        let at = |r: f64| [x + r * cos, GAUGE_Y + r * sin];
        s.push(Shape::Line { a: at(GAUGE_R - 24.0), b: at(GAUGE_R - 4.0), width: 4.0, ink: WHITE, dash: None });
        if let Some(next) = marks.get(i + 1) {
            for k in 1..4 {
                let (sin, cos) = (deg(m + (next - m) * k as f64 / 4.0) - 90.0).to_radians().sin_cos();
                let at = |r: f64| [x + r * cos, GAUGE_Y + r * sin];
                s.push(Shape::Line { a: at(GAUGE_R - 14.0), b: at(GAUGE_R - 4.0), width: 2.0, ink: DIM, dash: None });
            }
        }
        let p = at(GAUGE_R - 44.0);
        s.push(word(p[0], p[1], 70.0, &format!("{m:.0}"), 23.0, TextFace::Mono, DIM));
    }
    s
}

fn frame(title: &str, state: &str, ink: Ink, bar_x: f64, bar_name: &str) -> Vec<Shape> {
    let line = if bar_x > W * 0.5 { bar_x - 58.0 } else { bar_x + 56.0 };
    vec![
        rect(0.0, 0.0, W, H, BG),
        Shape::Text { x: 26.0, y: 12.0, w: 230.0, h: 36.0, text: title.into(), size: 27.0, face: TextFace::DisplayBold, ink: WHITE, centred: false },
        Shape::TextRight { x: 230.0, y: 12.0, w: 384.0, h: 36.0, text: state.into(), size: 27.0, face: TextFace::DisplayBold, ink },
        rect(26.0, 54.0, W - 52.0, 3.0, LINE),
        rect(line, 76.0, 2.0, 340.0, LINE),
        word(bar_x, 404.0, 90.0, bar_name, 24.0, TextFace::Display, DIM),
    ]
}

const STEPS: usize = 17;

/// A bar of steps, the lowest first; `ink` gives each step's colour.
fn steps(x: f64, ink: impl Fn(usize) -> Ink) -> Vec<Shape> {
    (0..STEPS).map(|k| rect(x - 26.0, 366.0 - 17.0 * k as f64, 52.0, 10.0, ink(k))).collect()
}

fn number(v: f64) -> String {
    if v < 9.95 { format!("{v:.1}") } else { format!("{v:.0}") }
}

pub fn gauge_x(land: bool) -> f64 {
    if land { LAND_X } else { DRIVE_X }
}

pub fn drive_panel(d: &DriveIn, deg: impl Fn(f64) -> f64) -> Panel {
    let (state, ink) = match (d.mains, d.released) {
        (false, true) => ("ON BATTERY".to_string(), ACCENT),
        (false, false) => ("REACTOR OFF".to_string(), ACCENT),
        (true, false) => (format!("PRESS START [{}]", d.key), ACCENT),
        (true, true) if d.boost => ("BOOST".to_string(), ACCENT),
        (true, true) => ("DRIVE ON".to_string(), MINT),
    };
    let bar = 556.0;
    let mut s = frame("DRIVE", &state, ink, bar, "THR");
    s.extend(gauge(DRIVE_X, &SPEEDS, deg));
    s.push(word(DRIVE_X, GAUGE_Y - 6.0, 190.0, &number(fin(d.speed).max(0.0)), 78.0, TextFace::Mono, WHITE));
    s.push(word(DRIVE_X, GAUGE_Y + 48.0, 120.0, "m/s", 25.0, TextFace::Display, DIM));
    if let Some(cap) = d.cap.filter(|_| d.released) {
        s.push(word(DRIVE_X, 398.0, 220.0, &format!("MAX {:.0}", fin(cap)), 27.0, TextFace::Display, ACCENT));
    }
    let lit = (fin(d.thrust).clamp(0.0, 1.0) * STEPS as f64).round() as usize;
    s.extend(steps(bar, |k| if k < lit { ACCENT } else { LINE }));
    panel(s)
}

pub fn land_panel(l: &LandIn, deg: impl Fn(f64) -> f64) -> Panel {
    // Red only on the way down: a climb with the gear up is how it should be.
    let low = l.height < GEAR_WARN_M && fin(l.descent) > 0.3;
    let (state, ink) = match l.gear {
        _ if l.landed => ("LANDED".to_string(), MINT),
        Gear::Down => ("GEAR DOWN".to_string(), MINT),
        Gear::Moving => ("GEAR MOVING".to_string(), ACCENT),
        Gear::Up if low => (format!("GEAR UP [{}]", l.key), BAD),
        Gear::Up => ("GEAR UP".to_string(), DIM),
    };
    let bar = 84.0;
    let mut s = frame("LAND", &state, ink, bar, "V/S");
    s.extend(gauge(LAND_X, &HEIGHTS, deg));
    let height = if l.height.is_finite() && l.height < 9999.5 { number(l.height.max(0.0)) } else { "--".into() };
    s.push(word(LAND_X, GAUGE_Y - 6.0, 190.0, &height, 78.0, TextFace::Mono, WHITE));
    s.push(word(LAND_X, GAUGE_Y + 48.0, 120.0, "m", 25.0, TextFace::Display, DIM));
    let sink = fin(l.descent);
    if sink.abs() >= 0.05 {
        s.push(word(LAND_X, 398.0, 260.0, &format!("{} {:.1} m/s", if sink > 0.0 { "DOWN" } else { "UP" }, sink.abs()), 27.0, TextFace::Display, if sink > 0.0 { ACCENT } else { MINT }));
    }
    // Zero sits in the middle, a step is half a metre per second.
    let mid = STEPS / 2;
    let n = ((sink.abs() * 2.0).round() as usize).min(mid);
    s.extend(steps(bar, |k| match k {
        _ if k == mid => WHITE,
        _ if sink > 0.0 && k < mid && mid - k <= n => ACCENT,
        _ if sink < 0.0 && k > mid && k - mid <= n => MINT,
        _ => LINE,
    }));
    panel(s)
}

fn panel(s: Vec<Shape>) -> Panel {
    Panel::new(W, H, canvas(W, H, s, None).flex(1.0)).with_padding(0.0)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::Widget;

    fn shapes(p: &Panel) -> &[Shape] {
        match &p.root.widget {
            Widget::Canvas { shapes, .. } => shapes,
            other => panic!("{other:?}"),
        }
    }

    fn deg(v: f64) -> f64 {
        -130.0 + v.min(800.0) * 0.325
    }

    #[test]
    fn broken_numbers_never_reach_a_shape() {
        for v in [f64::NAN, f64::INFINITY, f64::NEG_INFINITY, -3.0, 1e12] {
            let d = drive_panel(&DriveIn { speed: v, cap: Some(v), thrust: v, boost: false, mains: true, released: true, key: "R".into() }, deg);
            let l = land_panel(&LandIn { height: v, descent: v, landed: false, gear: Gear::Up, key: "G".into() }, deg);
            for p in [&d, &l] {
                for s in shapes(p) {
                    let (a, b, c, e) = s.extent();
                    assert!([a, b, c, e].iter().all(|x| x.is_finite()) && s.inside(W, H), "{v}: {s:?}");
                    if let Shape::Text { text, .. } | Shape::TextRight { text, .. } = s {
                        assert!(!text.contains("NaN") && !text.contains("inf"), "{v}: {text}");
                    }
                }
            }
        }
    }
}
