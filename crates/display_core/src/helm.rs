//! The helm's two light panes: speed to port, height to starboard. One big number each, one bar, and a
//! word only when there is something to say. A dark header keeps the mode readable against bright terrain.
use crate::canvas::{Ink, Shape, TextFace};
use crate::{canvas, Panel};

pub const W: f64 = 480.0;
pub const H: f64 = 264.0;

const LINE: Ink = Ink::Rgb([0x4a, 0x78, 0x7c]);
const WHITE: Ink = Ink::Rgb([0xf2, 0xff, 0xfb]);
const LIGHT: Ink = Ink::Rgb([0xa6, 0xe6, 0xe0]);
const ACCENT: Ink = Ink::Rgb([0xff, 0xc2, 0x67]);
/// Danger only.
const BAD: Ink = Ink::Rgb([0xff, 0x63, 0x64]);

/// Below this height a stowed gear is a warning (m).
const GEAR_WARN_M: f64 = 60.0;
/// Above this the ground is no news: the pane only gives the number.
const NEAR_M: f64 = 200.0;
/// Sink rate at the end of the bar (m/s).
const SINK_FULL: f64 = 6.0;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Gear {
    Down,
    Moving,
    Up,
    /// Asked down with the belly on the ground: it finishes once there is room.
    Waiting,
}

#[derive(Clone, Debug, PartialEq)]
pub struct FlightModes {
    pub nav: bool,
    pub coupled: bool,
    pub limiter: f64,
}

#[derive(Clone, Debug, PartialEq)]
pub struct DriveIn {
    pub speed: f64,
    /// Selected modes. Remote snapshots have no flight computer settings.
    pub modes: Option<FlightModes>,
    /// Where full stick takes the ship; None aboard somebody else's ship.
    pub cap: Option<f64>,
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
    /// Selection only. Flight assistance may be outside its height envelope.
    pub landing_selected: bool,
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

fn left(x: f64, y: f64, w: f64, text: &str, size: f64, face: TextFace, ink: Ink) -> Shape {
    Shape::Text { x, y, w, h: 1.3 * size, text: text.into(), size, face, ink, centred: false }
}

fn right(to: f64, y: f64, w: f64, text: &str, size: f64, face: TextFace, ink: Ink) -> Shape {
    Shape::TextRight { x: to - w, y, w, h: 1.3 * size, text: text.into(), size, face, ink }
}

fn number(v: f64) -> String {
    if v < 9.95 { format!("{v:.1}") } else { format!("{v:.0}") }
}

/// Both panes: name and unit in the corners, the number between them, a word below.
fn pane(name: &str, value: &str, unit: &str, word: Option<(String, Ink)>) -> Vec<Shape> {
    let mut s = vec![
        rect(0.0, 0.0, W, H, Ink::Rgb([0x06, 0x10, 0x16])),
        rect(0.0, 0.0, W, 53.0, Ink::Rgb([0x10, 0x35, 0x42])),
        rect(0.0, 0.0, 7.0, 53.0, LIGHT),
        left(22.0, 5.0, 200.0, name, 36.0, TextFace::DisplayBold, WHITE),
        left(18.0, 42.0, 360.0, value, 116.0, TextFace::Mono, WHITE),
        right(W - 22.0, 122.0, 110.0, unit, 36.0, TextFace::Display, LIGHT),
    ];
    if let Some((t, ink)) = word {
        s.push(left(22.0, 212.0, W - 44.0, &t, 34.0, TextFace::DisplayBold, ink));
    }
    s
}

const BAR_Y: f64 = 194.0;
const BAR_W: f64 = W - 44.0;

/// Where a speed lies on the bar, 0..1: wide at walking pace, 800 m/s at the end.
fn along(v: f64) -> f64 {
    (1.0 + fin(v).clamp(0.0, 800.0) / 5.0).ln() / 161f64.ln()
}

pub fn drive_panel(d: &DriveIn) -> Panel {
    let word = match (d.mains, d.released) {
        (false, true) => Some(("ON BATTERY".to_string(), ACCENT)),
        (false, false) => Some(("REACTOR OFF".to_string(), ACCENT)),
        (true, false) => Some((format!("PRESS START [{}]", d.key), ACCENT)),
        (true, true) if d.boost => Some(("BOOST".to_string(), ACCENT)),
        // The drive runs as it should: only its limit is left to say.
        (true, true) => d.cap.map(|c| (format!("MAX {:.0}", fin(c).clamp(0.0, 99_999.0)), LIGHT)),
    };
    let mut s = pane("SPEED", &number(fin(d.speed).clamp(0.0, 99_999.0)), "m/s", word);
    if let Some(m) = &d.modes {
        // Keep the whole footer free for a power or start instruction.
        if d.mains && d.released && m.limiter.is_finite() {
            let setting = format!("LIM {:.0}%", m.limiter.clamp(0.0, 1.0) * 100.0);
            s.push(right(W - 22.0, 212.0, 198.0, &setting, 34.0, TextFace::DisplayBold, LIGHT));
        }
        let master = if m.nav { "NAV" } else { "SCM" };
        let coupling = if m.coupled { "CPL" } else { "DCPL" };
        s.push(right(W - 17.0, 5.0, 246.0, &format!("{master}  {coupling}"), 36.0, TextFace::DisplayBold, LIGHT));
    }
    s.push(rect(22.0, BAR_Y, BAR_W, 6.0, LINE));
    s.push(rect(22.0, BAR_Y - 2.0, (BAR_W * along(d.speed)).max(1.0), 10.0, WHITE));
    if let Some(c) = d.cap.filter(|_| d.released) {
        s.push(rect(22.0 + (BAR_W - 6.0) * along(c), BAR_Y - 10.0, 6.0, 26.0, ACCENT));
    }
    panel(s)
}

pub fn land_panel(l: &LandIn) -> Panel {
    let sink = fin(l.descent);
    // Red only on the way down: a climb with the gear up is how it should be.
    let low = l.height < GEAR_WARN_M && sink > 0.3;
    let word = match l.gear {
        _ if l.landed => Some(("LANDED".to_string(), LIGHT)),
        Gear::Moving => Some(("GEAR MOVING".to_string(), ACCENT)),
        Gear::Waiting => Some(("LIFT FOR GEAR".to_string(), ACCENT)),
        Gear::Up if low => Some((format!("GEAR UP [{}]", l.key), BAD)),
        Gear::Down if l.height < NEAR_M => Some(("GEAR DOWN".to_string(), LIGHT)),
        _ => None,
    };
    let height = if l.height.is_finite() && l.height < 9999.5 { number(l.height.max(0.0)) } else { "--".into() };
    let mut s = pane("AGL", &height, "m", word);
    if l.landing_selected && (l.landed || matches!(l.gear, Gear::Down) || (l.gear == Gear::Up && !low)) {
        s.push(right(W - 22.0, 212.0, 194.0, "LAND MODE", 32.0, TextFace::DisplayBold, LIGHT));
    }
    if l.height < NEAR_M && !l.landed {
        // The sink rate from the middle: to the left falling, to the right climbing.
        let mid = 22.0 + BAR_W * 0.5;
        let len = (sink.abs() / SINK_FULL).min(1.0) * BAR_W * 0.5;
        s.push(rect(22.0, BAR_Y, BAR_W, 6.0, LINE));
        if len > 1.0 {
            s.push(rect(if sink > 0.0 { mid - len } else { mid }, BAR_Y - 2.0, len, 10.0, if sink > 0.0 { ACCENT } else { LIGHT }));
        }
        s.push(rect(mid - 2.0, BAR_Y - 10.0, 4.0, 26.0, WHITE));
        if sink.abs() >= 0.05 {
            s.push(right(W - 22.0, 5.0, 337.0, &format!("{} {:.1} m/s", if sink > 0.0 { "DOWN" } else { "UP" }, sink.abs().min(999.0)), 36.0, TextFace::DisplayBold, if sink > 0.0 { ACCENT } else { LIGHT }));
        }
    }
    panel(s)
}

fn panel(s: Vec<Shape>) -> Panel {
    Panel::new(W, H, canvas(W, H, s, None).flex(1.0)).with_padding(0.0).on_glass()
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

    #[test]
    fn broken_numbers_never_reach_a_shape() {
        for v in [f64::NAN, f64::INFINITY, f64::NEG_INFINITY, -3.0, 1e12] {
            let d = drive_panel(&DriveIn { modes: Some(FlightModes { nav: false, coupled: false, limiter: v }), speed: v, cap: Some(v), boost: false, mains: true, released: true, key: "R".into() });
            let l = land_panel(&LandIn { height: v, descent: v, landing_selected: true, landed: false, gear: Gear::Up, key: "G".into() });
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
