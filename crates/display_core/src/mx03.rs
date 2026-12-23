//! The MX-03's two screens aboard the flying ship, look "Werft": the main screen in the console
//! (1280 x 720) and the supply strip over it (1280 x 140). They draw what the host reads off its
//! reactor (`ReactorReadings`) and nothing else; every process draws them from the same numbers.
//!
//! The pointer of a gauge is the actual value and the outer ring its bands. The reactor runs itself:
//! AUTO is lit, MANUAL is drawn and locked until its mechanics are decided. CONTROL and HISTORY are
//! this player's own tab. Dark: a cold ship before its three switches.
use crate::canvas::{Ink, Shape, TextFace};
use crate::reactor_main::{heat_degrees, Tab, TAB_CONTROL, TAB_HISTORY};
use crate::{canvas, column, row, Item, Panel};
use item_core::machine_wire::{ReactorReadings, ReactorState};
use item_core::wire::{ControlGauge, Lamp, StartStage, GRAPH_POINTS};

pub const W: f64 = 1280.0;
pub const H: f64 = 720.0;
pub const SUPPLY_H: f64 = 140.0;

const BG: Ink = Ink::Rgb([0x10, 0x19, 0x1a]);
const PANEL: Ink = Ink::Rgb([0x16, 0x25, 0x26]);
const DARK: Ink = Ink::Rgb([0x06, 0x0a, 0x0c]);
const ACCENT: Ink = Ink::Rgb([0xff, 0xc2, 0x67]);
const WHITE: Ink = Ink::Rgb([0xec, 0xf5, 0xee]);
const DIM: Ink = Ink::Rgb([0xa0, 0xb6, 0xb6]);
const LINE: Ink = Ink::Rgb([0x34, 0x49, 0x4f]);
const MUTED: Ink = Ink::Rgb([0x60, 0x78, 0x7a]);
const GOOD: Ink = Ink::Rgb([0x5c, 0xe2, 0xb6]);
const BAD: Ink = Ink::Rgb([0xff, 0x63, 0x64]);
const WARN: Ink = Ink::Rgb([0xff, 0xbf, 0x56]);
const BLACK: Ink = Ink::Rgb([0x07, 0x11, 0x14]);

const HEADER: f64 = 90.0;
/// The output counts as short of the demand by more than this (kW).
const SLACK_KW: f64 = 10.0;
const LOW: f64 = 40.0;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Face {
    Dark,
    /// Stopped with the chamber still warm.
    Stopped,
    Boot,
    Prime,
    /// The output climbs; the grid is not on it yet.
    RunUp,
    Running,
}

pub fn face(s: &ReactorState, r: &ReactorReadings) -> Face {
    match s.stage {
        // A STOP leaves the start at Boot. The first switch asks for the list again.
        StartStage::Cold | StartStage::Boot if r.lamps[Lamp::Scram.index()] && !s.switches.contains(&true) => Face::Stopped,
        StartStage::Cold => Face::Dark,
        StartStage::Boot => Face::Boot,
        StartStage::Prime => Face::Prime,
        StartStage::RunUp if short(r) > SLACK_KW => Face::RunUp,
        StartStage::RunUp | StartStage::Running | StartStage::ShutDown => Face::Running,
    }
}

/// NaN and infinity read as 0, so one bad number never reaches a shape.
fn fin(v: f64) -> f64 {
    if v.is_finite() { v } else { 0.0 }
}

fn pct(v: f64) -> f64 {
    fin(v).clamp(0.0, 100.0)
}

fn short(r: &ReactorReadings) -> f64 {
    fin(r.demand_kw.into()) - fin(r.output_kw.into())
}

fn status(f: Face, r: &ReactorReadings) -> (&'static str, Ink) {
    let lamp = |l: Lamp| r.lamps[l.index()];
    match f {
        Face::Dark => ("", MUTED),
        Face::Stopped => ("SCRAMMED", WARN),
        Face::Boot => ("BOOT", ACCENT),
        Face::Prime => ("PRIME", ACCENT),
        Face::RunUp => ("RUN-UP", ACCENT),
        Face::Running if lamp(Lamp::CritHeat) || lamp(Lamp::Hot) => ("OVERHEAT", BAD),
        Face::Running if short(r) > SLACK_KW => ("LOAD STEP", WARN),
        Face::Running => ("RUNNING", ACCENT),
    }
}

// ---------- the pieces ----------

fn rect(x: f64, y: f64, w: f64, h: f64, ink: Ink) -> Shape {
    Shape::Rect { x, y, w, h, fill: Some(ink), outline: None }
}

#[derive(Clone, Copy)]
enum Align {
    Left,
    Centre,
    Right,
}
use Align::{Centre, Left, Right};

/// A word whose baseline is at `base`, in a box `w` wide that starts, is centred or ends at `x`.
#[allow(clippy::too_many_arguments)]
fn word(x: f64, base: f64, w: f64, s: &str, size: f64, face: TextFace, ink: Ink, align: Align) -> Shape {
    let (y, h, text) = (base - 0.98 * size, 1.3 * size, s.to_string());
    match align {
        Left => Shape::Text { x, y, w, h, text, size, face, ink, centred: false },
        Centre => Shape::Text { x: x - w * 0.5, y, w, h, text, size, face, ink, centred: true },
        Right => Shape::TextRight { x: x - w, y, w, h, text, size, face, ink },
    }
}

fn label(x: f64, base: f64, w: f64, s: &str, size: f64, ink: Ink, align: Align) -> Shape {
    word(x, base, w, s, size, TextFace::Display, ink, align)
}

fn value(x: f64, base: f64, w: f64, s: &str, size: f64, ink: Ink, align: Align) -> Shape {
    word(x, base, w, s, size, TextFace::Mono, ink, align)
}

/// Degrees on screen of a gauge's 0..100: 270 of them, from the bottom left.
fn angle(v: f64) -> f64 {
    135.0 + 2.7 * pct(v)
}

fn arc(c: [f64; 2], r: f64, from: f64, to: f64, ink: Ink, stroke: f64) -> Shape {
    Shape::Arc { cx: c[0], cy: c[1], r, from: angle(from), to: angle(to), stroke, ink, dash: None }
}

/// A stroke along the radius at `v`, from `r0` out to `r1`.
fn ray(c: [f64; 2], v: f64, r0: f64, r1: f64, ink: Ink, width: f64) -> Shape {
    let (sin, cos) = angle(v).to_radians().sin_cos();
    Shape::Line { a: [c[0] + r0 * cos, c[1] + r0 * sin], b: [c[0] + r1 * cos, c[1] + r1 * sin], width, ink, dash: None }
}

/// The gauge of one control with its big reading in the middle.
fn gauge(c: [f64; 2], g: &ControlGauge, number: f64, unit: &str, ink: Ink) -> Vec<Shape> {
    const R: f64 = 150.0;
    let actual = pct(g.actual);
    let mut s = vec![arc(c, R, 0.0, 100.0, LINE, 15.0), arc(c, R + 17.0, 0.0, 100.0, BAD, 5.0)];
    if actual > 0.5 {
        s.push(arc(c, R, 0.0, actual, ACCENT, 9.0));
    }
    for (band, ink) in [(g.allowed, WARN), (g.optimal, GOOD)] {
        let (lo, hi) = (pct(band[0]), pct(band[1]));
        if hi > lo {
            s.push(arc(c, R + 17.0, lo, hi, ink, 6.0));
        }
    }
    for k in 0..=50 {
        let long = k % 5 == 0;
        s.push(ray(c, k as f64 * 2.0, R - if long { 33.0 } else { 23.0 }, R - 14.0, if long { WHITE } else { MUTED }, if long { 4.0 } else { 2.0 }));
    }
    // The pointer: a wedge, wide at the ring, its tip inward.
    for (k, half) in [9.0, 7.0, 5.0, 3.0, 1.5].into_iter().enumerate() {
        let r = R - 5.0 - 4.6 * k as f64;
        s.push(ray(c, actual, r - 4.8, r, WHITE, 2.0 * half));
    }
    s.push(value(c[0], c[1] + 15.0, 250.0, &format!("{number:.0}"), 92.0, ink, Centre));
    s.push(value(c[0], c[1] + 54.0, 120.0, unit, 31.0, DIM, Centre));
    s
}

struct Channel<'a> {
    title: &'a str,
    index: &'a str,
    caption: &'a str,
    gauge: ControlGauge,
    number: f64,
    unit: &'a str,
    sub: String,
    ink: Ink,
    set: &'a str,
}

/// One control's panel at `x`; the set point follows by itself, so its slider has no handle to grab.
fn channel(x: f64, c: &Channel) -> Vec<Shape> {
    let (top, mid) = (HEADER, x + 308.0);
    let y = |v: f64| v - top;
    let mut s = vec![
        rect(x, y(108.0), 616.0, 586.0, PANEL),
        label(x + 26.0, y(157.0), 420.0, c.title, 31.0, WHITE, Left),
        value(x + 588.0, y(156.0), 60.0, c.index, 24.0, MUTED, Right),
        rect(x + 25.0, y(177.0), 566.0, 2.0, LINE),
        label(mid, y(220.0), 400.0, c.caption, 23.0, DIM, Centre),
    ];
    s.extend(gauge([mid, y(411.0)], &c.gauge, c.number, c.unit, c.ink));
    s.push(value(mid, y(547.0), 420.0, &c.sub, 27.0, if c.ink == WHITE { ACCENT } else { c.ink }, Centre));
    let set = pct(c.gauge.setting);
    let at = x + 36.0 + 5.44 * set;
    s.extend([
        rect(x + 26.0, y(562.0), 564.0, 2.0, LINE),
        label(x + 28.0, y(607.0), 380.0, c.set, 24.0, DIM, Left),
        value(x + 584.0, y(610.0), 160.0, &format!("{set:.0}%"), 37.0, WHITE, Right),
        rect(x + 36.0, y(657.0), 544.0, 7.0, LINE),
        rect(x + 36.0, y(657.0), 5.44 * set, 7.0, MUTED),
        rect(at - 12.0, y(640.0), 24.0, 41.0, DIM),
        rect(at - 1.0, y(649.0), 2.0, 23.0, BLACK),
    ]);
    s
}

fn control_tab(f: Face, r: &ReactorReadings) -> Vec<Shape> {
    let lamp = |l: Lamp| r.lamps[l.index()];
    let hot = lamp(Lamp::CritHeat) || lamp(Lamp::Hot);
    let heat_word = match f {
        Face::RunUp => "WARMING UP",
        _ if hot => "OVERHEAT",
        _ if lamp(Lamp::Cold) || lamp(Lamp::LowHeat) => "LOW HEAT",
        _ => "NOMINAL",
    };
    let mut s = channel(16.0, &Channel {
        title: "INJECTION",
        index: "01",
        caption: "CHAMBER HEAT",
        gauge: r.injection,
        number: heat_degrees(fin(r.heat.into())),
        unit: "\u{b0}C",
        sub: heat_word.into(),
        ink: if hot && f == Face::Running { BAD } else { WHITE },
        set: "INJECTION SET",
    });
    s.extend(channel(648.0, &Channel {
        title: "FIELD CONVERTER",
        index: "02",
        caption: "OUTPUT",
        gauge: r.converter,
        number: fin(r.output_kw.into()),
        unit: "kW",
        sub: format!("DEMAND  {:.0} kW", fin(r.demand_kw.into())),
        ink: if short(r) > SLACK_KW { WARN } else { WHITE },
        set: "CONVERTER SET",
    }));
    s
}

/// The history's scale: whole steps of 200 kW over the highest sample.
fn scale_kw(r: &ReactorReadings) -> f64 {
    let n = (r.graph_points as usize).min(GRAPH_POINTS);
    let top = r.graph_output[..n].iter().chain(&r.graph_load[..n]).copied().max().unwrap_or(0) as f64;
    (top / 800.0).ceil().max(1.0) * 800.0
}

fn history_tab(r: &ReactorReadings) -> Vec<Shape> {
    let y = |v: f64| v - HEADER;
    let (x0, x1, y0, y1) = (122.0, 1214.0, 293.0, 601.0);
    let mut s = vec![
        rect(16.0, y(108.0), 1248.0, 589.0, PANEL),
        label(55.0, y(171.0), 380.0, "OUTPUT HISTORY", 32.0, WHITE, Left),
        value(55.0, y(242.0), 400.0, &format!("{:.0} kW", fin(r.output_kw.into())), 54.0, ACCENT, Left),
        value(1218.0, y(240.0), 420.0, &format!("DEMAND    {:.0} kW", fin(r.demand_kw.into())), 32.0, WHITE, Right),
        rect(450.0, y(158.0), 60.0, 5.0, ACCENT),
        label(525.0, y(168.0), 160.0, "OUTPUT", 22.0, ACCENT, Left),
        Shape::Line { a: [750.0, y(160.0)], b: [810.0, y(160.0)], width: 5.0, ink: WHITE, dash: Some((12.0, 7.0)) },
        label(827.0, y(168.0), 160.0, "DEMAND", 22.0, WHITE, Left),
    ];
    let scale = scale_kw(r);
    for i in 0..5 {
        let at = y0 + (y1 - y0) * i as f64 / 4.0;
        s.push(rect(x0, y(at) - 1.0, x1 - x0, 2.0, LINE));
        s.push(value(97.0, y(at + 8.0), 80.0, &format!("{:.0}", scale * (1.0 - i as f64 / 4.0)), 22.0, DIM, Right));
    }
    for i in 0..=6 {
        let t = if i == 6 { "NOW".into() } else { format!("-{} s", 60 - i * 10) };
        s.push(value((x0 + i as f64 * 182.0).min(1210.0), y(646.0), 100.0, &t, 21.0, DIM, Centre));
    }
    let n = (r.graph_points as usize).min(GRAPH_POINTS);
    let step = (x1 - x0) / (GRAPH_POINTS - 1) as f64;
    let at = |row: &[u16; GRAPH_POINTS], i: usize| [x1 - step * i as f64, y(y1 - row[i] as f64 / scale * (y1 - y0))];
    for (row, ink, dash) in [(&r.graph_output, ACCENT, None), (&r.graph_load, WHITE, Some((13.0, 8.0)))] {
        for i in 1..n {
            s.push(Shape::Line { a: at(row, i), b: at(row, i - 1), width: 5.0, ink, dash });
        }
    }
    s
}

fn boot_rows(st: &ReactorState, r: &ReactorReadings) -> Vec<Shape> {
    let y = |v: f64| v - HEADER;
    let on = |b: bool| (if b { "ON" } else { "OFF" }.to_string(), b);
    let seated = r.cells.iter().flatten().count();
    let battery = 100.0 * fin(r.battery.into());
    let lever = ["OFF", "PRIME", "RUN"][usize::from(st.lever.min(2))];
    let rows = [
        ("BATTERY BUS", on(st.switches[0])),
        ("TRAP", on(st.switches[1])),
        ("INJECTOR", on(st.switches[2])),
        ("CANISTERS", (format!("{seated} / {}", r.cells.len()), seated > 0)),
        ("BATTERY", (format!("{battery:.0} %"), battery >= 100.0 * fin(r.prime_need.into()))),
        ("START LEVER", (lever.to_string(), true)),
    ];
    let mut s = vec![label(154.0, y(193.0), 700.0, "START CONDITIONS", 36.0, ACCENT, Left)];
    for (k, (name, (state, met))) in rows.into_iter().enumerate() {
        let at = y(266.0 + k as f64 * 69.0);
        s.push(rect(154.0, at + 19.0, 972.0, 2.0, LINE));
        s.push(label(161.0, at, 600.0, name, 30.0, WHITE, Left));
        s.push(value(1110.0, at, 300.0, &state, 32.0, if met { GOOD } else { BAD }, Right));
    }
    s
}

fn prime(st: &ReactorState) -> Vec<Shape> {
    let y = |v: f64| v - HEADER;
    let p = pct(100.0 * f64::from(st.trap));
    let mut s = vec![
        label(640.0, y(275.0), 900.0, if p >= 100.0 { "TRAP CHARGED" } else { "TRAP CHARGING" }, 46.0, ACCENT, Centre),
        value(640.0, y(420.0), 600.0, &format!("{:.0}%", p.floor()), 122.0, WHITE, Centre),
    ];
    s.extend((0..40).map(|k| rect(160.0 + 24.0 * k as f64, y(492.0), 20.0, 35.0, if k as f64 * 2.5 < p { ACCENT } else { LINE })));
    s
}

fn stopped(tone: Ink) -> Vec<Shape> {
    let y = |v: f64| v - HEADER;
    vec![
        rect(0.0, y(94.0), W, 8.0, tone),
        label(640.0, y(344.0), 1100.0, "SCRAMMED", 89.0, tone, Centre),
        value(640.0, y(471.0), 1100.0, "BATTERY SUPPLY", 41.0, WHITE, Centre),
    ]
}

// ---------- the header ----------

/// A button of the header, 135 or so wide. Without an action it is only drawn.
fn key(w: f64, text: &str, lit: bool, locked: bool, action: Option<&str>) -> Item {
    let (fill, ink) = if lit { (ACCENT, BLACK) } else { (BG, if locked { MUTED } else { WHITE }) };
    let mut s = vec![rect(0.0, 0.0, w, HEADER, PANEL), Shape::Rect { x: 0.0, y: 14.0, w, h: 61.0, fill: Some(fill), outline: (!lit).then_some((LINE, 2.0)) }];
    if locked {
        // A padlock: the shackle and the body.
        s.push(Shape::Arc { cx: 27.0, cy: 40.0, r: 7.0, from: 180.0, to: 360.0, stroke: 3.0, ink, dash: None });
        s.push(rect(17.0, 41.0, 20.0, 15.0, ink));
    }
    let shift = if locked { 14.0 } else { 0.0 };
    s.push(label(w * 0.5 + shift, 52.0, w - 2.0 * shift, text, 22.0, ink, Centre));
    canvas(w, HEADER, s, action).fixed(w)
}

fn header(f: Face, r: &ReactorReadings, tab: Tab) -> Item {
    let (state, tone) = status(f, r);
    let left = |w: f64| canvas(w, HEADER, vec![rect(0.0, 0.0, w, HEADER, PANEL), rect(0.0, 0.0, 9.0, HEADER, tone), label(32.0, 58.0, 150.0, "MX\u{2013}03", 33.0, WHITE, Left), value(187.0, 56.0, 185.0, state, 28.0, tone, Left)], None).fixed(w);
    let gap = |w: f64| canvas(w, HEADER, vec![rect(0.0, 0.0, w, HEADER, PANEL)], None).fixed(w);
    if !matches!(f, Face::RunUp | Face::Running) {
        return row(0.0, vec![left(377.0), gap(W - 377.0)]).fixed(HEADER);
    }
    let lack = short(r);
    let (grid, ink) = if f == Face::RunUp {
        ("GRID PENDING".to_string(), WARN)
    } else if lack > SLACK_KW {
        (format!("SHORT  {lack:.0} kW"), WARN)
    } else {
        (format!("GRID  {:+.0} kW", -lack), GOOD)
    };
    let middle = canvas(286.0, HEADER, vec![rect(0.0, 0.0, 286.0, HEADER, PANEL), value(143.0, 55.0, 280.0, &grid, 24.0, ink, Centre)], None).fixed(286.0);
    row(0.0, vec![
        left(377.0),
        key(135.0, "CONTROL", tab == Tab::Control, false, Some(TAB_CONTROL)),
        gap(4.0),
        key(123.0, "HISTORY", tab == Tab::History, false, Some(TAB_HISTORY)),
        middle,
        key(140.0, "AUTO", true, false, None),
        gap(4.0),
        key(185.0, "MANUAL", false, true, None),
        gap(26.0),
    ])
    .fixed(HEADER)
}

fn dark(h: f64) -> Panel {
    Panel::new(W, h, canvas(W, h, vec![rect(0.0, 0.0, W, h, DARK)], None).flex(1.0)).with_padding(0.0)
}

pub fn main_panel(st: &ReactorState, r: &ReactorReadings, tab: Tab) -> Panel {
    let f = face(st, r);
    let body = match f {
        Face::Dark => return dark(H),
        Face::Stopped => stopped(status(f, r).1),
        Face::Boot => boot_rows(st, r),
        Face::Prime => prime(st),
        Face::RunUp | Face::Running if tab == Tab::History => history_tab(r),
        Face::RunUp | Face::Running => control_tab(f, r),
    };
    let h = H - HEADER;
    let mut shapes = vec![rect(0.0, 0.0, W, h, BG)];
    shapes.extend(body);
    Panel::new(W, H, column(0.0, vec![header(f, r, tab), canvas(W, h, shapes, None).fixed(h)])).with_padding(0.0)
}

/// The supply strip: both cells, the battery, the coolant.
pub fn supply_panel(st: &ReactorState, r: &ReactorReadings) -> Panel {
    let f = face(st, r);
    if f == Face::Dark {
        return dark(SUPPLY_H);
    }
    let alone = matches!(f, Face::Stopped | Face::Boot | Face::Prime);
    let low = |v: f64, word: &'static str| if v < LOW { ("LOW", WARN) } else { (word, ACCENT) };
    let cell = |c: Option<f32>| c.map_or((None, ("EMPTY", BAD)), |v| (Some(pct(v.into())), low(pct(v.into()), "ONLINE")));
    let battery = pct(100.0 * f64::from(r.battery));
    let supply = if alone {
        ("SUPPLY", WARN)
    } else if r.battery_kw > 0.5 {
        ("ASSIST", WARN)
    } else if battery >= 99.5 {
        ("FULL", ACCENT)
    } else {
        ("CHARGE", ACCENT)
    };
    let coolant = pct(r.coolant.into());
    let cells = [
        ("CELL 01", cell(r.cells[0])),
        ("CELL 02", cell(r.cells[1])),
        ("BATTERY", (Some(battery), supply)),
        ("COOLANT", (Some(coolant), if !alone && r.flow < 0.01 { ("NO FLOW", BAD) } else { low(coolant, if alone { "READY" } else { "FLOW" }) })),
    ];
    let mut s = vec![rect(0.0, 0.0, W, SUPPLY_H, BG)];
    for (j, (name, (level, (state, ink)))) in cells.into_iter().enumerate() {
        let x = j as f64 * 320.0;
        s.push(rect(x + 2.0, 1.0, 316.0, 138.0, PANEL));
        s.push(label(x + 19.0, 36.0, 150.0, name, 24.0, DIM, Left));
        s.push(value(x + 299.0, 35.0, 130.0, state, 21.0, ink, Right));
        s.push(value(x + 18.0, 95.0, 200.0, &level.map_or("--".into(), |v| format!("{v:.0}%")), 56.0, WHITE, Left));
        let lit = level.unwrap_or(0.0) * 0.24;
        s.extend((0..24).map(|k| rect(x + 20.0 + k as f64 * 11.7, 111.0, 9.0, 10.0, if (k as f64) < lit { ink } else { LINE })));
    }
    Panel::new(W, SUPPLY_H, canvas(W, SUPPLY_H, s, None).flex(1.0)).with_padding(0.0)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::Widget;

    fn state(stage: StartStage) -> ReactorState {
        ReactorState { stage, switches: [true; 3], lever: 2, cover: false, trap: 0.4, thrust: 1.0, glow: 1.0, stops: 0 }
    }

    fn readings() -> ReactorReadings {
        let gauge = ControlGauge { setting: 52.0, actual: 50.0, optimal: [43.0, 61.0], allowed: [23.0, 77.0] };
        ReactorReadings { heat: 46.0, injection: gauge, converter: gauge, output_kw: 460.0, demand_kw: 449.0, battery: 0.9, coolant: 100.0, flow: 1.0, cells: [Some(82.0), Some(96.0)], graph_points: 25, graph_output: [460; GRAPH_POINTS], graph_load: [449; GRAPH_POINTS], ..Default::default() }
    }

    fn sound(p: &Panel) -> bool {
        p.overflowing().is_empty()
            && p.layout().iter().all(|w| match w.widget {
                Widget::Canvas { shapes, .. } => shapes.iter().all(|s| {
                    let (a, b, c, d) = s.extent();
                    [a, b, c, d].iter().all(|v| v.is_finite())
                }),
                _ => true,
            })
    }

    #[test]
    fn every_stage_draws_inside_its_glass_even_with_broken_numbers() {
        use StartStage::*;
        let nan = f32::NAN;
        let g = ControlGauge { setting: f64::NAN, actual: f64::INFINITY, optimal: [f64::NAN; 2], allowed: [f64::NEG_INFINITY, f64::INFINITY] };
        let broken = ReactorReadings { heat: nan, injection: g, converter: g, output_kw: f32::INFINITY, demand_kw: nan, battery: nan, battery_kw: nan, coolant: nan, flow: nan, cells: [Some(nan), None], prime_need: nan, graph_output: [u16::MAX; GRAPH_POINTS], graph_points: 255, ..readings() };
        for stage in [Cold, Boot, Prime, RunUp, Running, ShutDown] {
            for r in [readings(), broken, Default::default()] {
                for tab in [Tab::Control, Tab::History] {
                    let p = main_panel(&state(stage), &r, tab);
                    assert!(sound(&p), "{stage:?} {tab:?}: {:?}", p.overflowing());
                }
                assert!(sound(&supply_panel(&state(stage), &r)), "supply {stage:?}");
            }
        }
    }

    /// MANUAL has no mechanics yet: nothing on the screen may ask for it.
    #[test]
    fn only_the_tabs_can_be_pressed() {
        let p = main_panel(&state(StartStage::Running), &readings(), Tab::Control);
        let actions: Vec<_> = p.layout().iter().filter_map(|w| w.widget.action()).map(str::to_string).collect();
        assert_eq!(actions, [TAB_CONTROL, TAB_HISTORY]);
    }

    #[test]
    fn a_cold_ship_is_dark_and_a_stopped_one_says_so() {
        let mut r = readings();
        assert_eq!(face(&state(StartStage::Cold), &r), Face::Dark);
        r.lamps[Lamp::Scram.index()] = true;
        let off = |stage| ReactorState { switches: [false; 3], ..state(stage) };
        assert_eq!(face(&off(StartStage::Cold), &r), Face::Stopped);
        let mut boot = off(StartStage::Boot);
        assert_eq!(face(&boot, &r), Face::Stopped, "just stopped");
        boot.switches[0] = true;
        assert_eq!(face(&boot, &r), Face::Boot, "the restart has begun");
    }
}
