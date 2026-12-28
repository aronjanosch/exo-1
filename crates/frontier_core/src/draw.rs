//! Labelled overhead maps as SVG. The ground is a small indexed PNG inside, so a map is one file.
use crate::ground::{CELL, Ground, HALF, N};
use crate::layout::*;
use crate::layout::built::Built;
use crate::measure::Measures;
use glam::DVec2;
use std::fmt::Write;

pub fn colour(r: Role) -> &'static str {
    match r {
        Role::Dock => "#e4572e",
        Role::Canteen => "#f2a541",
        Role::Store => "#76b041",
        Role::Workshop => "#17bebb",
        Role::Condenser => "#5b8def",
        Role::Shed => "#d64fd6",
        Role::Home => "#f4ead5",
    }
}
pub fn label(r: Role) -> &'static str {
    match r {
        Role::Dock => "fizz dock",
        Role::Canteen => "canteen",
        Role::Store => "store",
        Role::Workshop => "workshop",
        Role::Condenser => "fog catcher",
        Role::Shed => "shed (discovery)",
        Role::Home => "",
    }
}

/// Pixels per metre in the SVG.
const S: f64 = 2.6;
const VIEW: f64 = 150.0;

pub fn xy(q: DVec2) -> (f64, f64) {
    ((q.x + VIEW) * S, (VIEW - q.y) * S)
}

fn points(p: &[DVec2]) -> String {
    p.iter().map(|&q| { let (x, y) = xy(q); format!("{x:.1},{y:.1}") }).collect::<Vec<_>>().join(" ")
}

pub fn map(title: &str, l: &Layout, m: &Measures, b: &Built) -> String {
    let side = 2.0 * VIEW * S;
    let mut s = String::new();
    let height = side + 74.0;
    let _ = write!(s, r##"<svg xmlns="http://www.w3.org/2000/svg" width="{side:.0}" height="{height:.0}" viewBox="0 0 {side:.0} {height:.0}" font-family="DejaVu Sans,Arial,sans-serif"><rect width="100%" height="100%" fill="#fff"/><svg width="{side:.0}" height="{side:.0}">"##);
    let ((x0, y0), w) = (xy(DVec2::new(-HALF - CELL / 2.0, HALF + CELL / 2.0)), N as f64 * CELL * S);
    let _ = write!(s, r##"<image x="{x0:.1}" y="{y0:.1}" width="{w:.1}" height="{w:.1}" preserveAspectRatio="none" href="data:image/png;base64,{}"/>"##, base64(&ground_png(&b.ground)));
    contours(&mut s, &b.ground);
    let circle = |s: &mut String, d: &Disc, fill: &str, stroke: &str| {
        let (x, y) = xy(d.at);
        let _ = write!(s, r##"<circle cx="{x:.1}" cy="{y:.1}" r="{:.1}" fill="{fill}" stroke="{stroke}" stroke-width="1.5"/>"##, d.r * S);
    };
    for p in &l.paths {
        let (c, dash) = match p.way {
            Way::Street => ("#c9b28f", ""),
            Way::Lane => ("#c9b28f", ""),
            Way::Trail => ("#a08a66", r##" stroke-dasharray="5 4""##),
        };
        let w = 2.0 * p.way.half_width() * S;
        if p.way != Way::Trail {
            let _ = write!(s, r##"<polyline points="{}" fill="none" stroke="#6b5a3e" stroke-width="{:.1}" stroke-linejoin="round" stroke-linecap="round"/>"##, points(&p.pts), w + 2.0);
        }
        let _ = write!(s, r##"<polyline points="{}" fill="none" stroke="{c}" stroke-width="{w:.1}" stroke-linejoin="round" stroke-linecap="round"{dash}/>"##, points(&p.pts));
        // Stairs in dark rungs, too steep to walk easily in red.
        for i in 1..p.pts.len() {
            let d = p.pts[i].distance(p.pts[i - 1]).max(0.5);
            let deg = ((p.z[i] - p.z[i - 1]).abs() / d).atan().to_degrees();
            if deg > 14.0 {
                let n = (p.pts[i] - p.pts[i - 1]).normalize_or(DVec2::X).perp() * p.way.half_width();
                let ((x1, y1), (x2, y2)) = (xy(p.pts[i] + n), xy(p.pts[i] - n));
                let c = if deg > 24.0 { "#d00000" } else { "#3b2f1e" };
                let _ = write!(s, r##"<line x1="{x1:.1}" y1="{y1:.1}" x2="{x2:.1}" y2="{y2:.1}" stroke="{c}" stroke-width="1.6"/>"##);
            }
        }
    }
    circle(&mut s, &l.pad, "#8d99ae", "#2b2d42");
    let (x, y) = xy(l.pad.at);
    let _ = write!(s, r##"<circle cx="{x:.1}" cy="{y:.1}" r="{:.1}" fill="none" stroke="#ffd60a" stroke-width="2"/>"##, (l.pad.r - 3.0) * S);
    if l.plaza.r > 0.0 { circle(&mut s, &l.plaza, "#e0cda9", "#6b5a3e"); }
    if l.lookout.r > 0.0 { circle(&mut s, &l.lookout, "#ffffff", "#2b2d42"); }
    if l.pipe.len() > 1 {
        let _ = write!(s, r##"<polyline points="{}" fill="none" stroke="#1d3fbb" stroke-width="2.4" stroke-dasharray="9 3"/>"##, points(&l.pipe));
    }
    for h in &l.buildings {
        let _ = write!(s, r##"<polygon points="{}" fill="{}" stroke="#222" stroke-width="1.2"/>"##, points(&h.corners()), colour(h.role));
        let ((x1, y1), (x2, y2)) = (xy(h.at + h.axes().1 * h.half.y), xy(h.door()));
        let _ = write!(s, r##"<line x1="{x1:.1}" y1="{y1:.1}" x2="{x2:.1}" y2="{y2:.1}" stroke="#222" stroke-width="2.4"/>"##);
        let (lo, hi) = h.ground_span(&b.ground);
        if h.floor - lo > 4.0 || hi - h.floor > 3.5 {
            let _ = write!(s, r##"<polygon points="{}" fill="none" stroke="#d00000" stroke-width="3"/>"##, points(&h.corners()));
        }
    }
    let mut text = |q: DVec2, t: &str, size: f64| {
        let (x, y) = xy(q);
        let _ = write!(s, r##"<text x="{x:.1}" y="{y:.1}" font-size="{size}" text-anchor="middle" stroke="#fff" stroke-width="3.2" paint-order="stroke" fill="#111">{t}</text>"##);
    };
    text(l.pad.at, "PAD", 13.0);
    if l.plaza.r > 0.0 { text(l.plaza.at, "plaza", 11.0); }
    if l.lookout.r > 0.0 { text(l.lookout.at - DVec2::Y * 8.0, "lookout", 11.0); }
    for h in l.buildings.iter().filter(|h| h.role != Role::Home) {
        text(h.at + DVec2::Y * (h.half.length() + 1.5), label(h.role), 12.0);
    }
    let _ = write!(s, "</svg>");
    let _ = write!(s, r##"<g stroke="#111" stroke-width="2"><line x1="14" y1="{0:.0}" x2="{1:.0}" y2="{0:.0}"/></g><text x="14" y="{2:.0}" font-size="11">50 m, contours 2 m</text>"##, side - 12.0, 14.0 + 50.0 * S, side - 18.0);
    let broken = m.broken();
    let _ = write!(s, r##"<text x="8" y="{:.0}" font-size="15" font-weight="bold">{title}</text>"##, side + 18.0);
    let _ = write!(s, r##"<text x="8" y="{:.0}" font-size="11.5">doors reached {}/{} (easily {}), dock {:.0} s from pad{}, ways up to {:.0}°, stairs {:.0} %, plinth {:.1} m, buried {:.1} m, earth {:.0} m³</text>"##, side + 37.0, m.reached, m.buildings, m.reached_easily, m.to_dock_s, if m.dock_seen { ", in sight" } else { ", hidden" }, m.way_max_deg, m.stairs_share * 100.0, m.plinth_max_m, m.buried_max_m, m.earth_m3);
    let (c, t) = if broken.is_empty() { ("#2a7d2e", "no fault found".to_string()) } else { ("#d00000", format!("BROKEN: {}", broken.join(", "))) };
    let _ = write!(s, r##"<text x="8" y="{:.0}" font-size="12.5" fill="{c}">{t}</text></svg>"##, side + 57.0);
    s
}

/// Contour lines every 2 m (marching squares), every fifth one stronger.
fn contours(s: &mut String, g: &Ground) {
    let (lo, hi) = g.z.iter().fold((f64::MAX, f64::MIN), |(a, b), &z| (a.min(z), b.max(z)));
    let mut level = (lo / 2.0).ceil() * 2.0;
    while level < hi {
        let mut d = String::new();
        for j in 0..N - 1 {
            for i in 0..N - 1 {
                let k = j * N + i;
                let c = [(k, k + 1), (k + 1, k + N + 1), (k + N + 1, k + N), (k + N, k)];
                let cut: Vec<DVec2> = c.iter().filter(|(a, b)| (g.z[*a] < level) != (g.z[*b] < level)).map(|&(a, b)| Ground::at(a).lerp(Ground::at(b), (level - g.z[a]) / (g.z[b] - g.z[a]))).collect();
                for w in cut.chunks_exact(2) {
                    let ((x1, y1), (x2, y2)) = (xy(w[0]), xy(w[1]));
                    let _ = write!(d, "M{x1:.0} {y1:.0}L{x2:.0} {y2:.0}");
                }
            }
        }
        let strong = (level / 10.0).fract().abs() < 1e-6;
        let _ = write!(s, r##"<path d="{d}" fill="none" stroke="#2f3e2f" stroke-opacity="{}" stroke-width="{}"/>"##, if strong { 0.55 } else { 0.25 }, if strong { 1.3 } else { 0.8 });
        level += 2.0;
    }
}

/// Hill shading in 32 steps, three hues: walkable, steep (over 24°), over the walker's limit;
/// water apart.
fn ground_png(g: &Ground) -> Vec<u8> {
    let mut palette = Vec::with_capacity(256 * 3);
    for base in [[176.0, 199.0, 150.0], [214.0, 178.0, 118.0], [196.0, 110.0, 96.0], [96.0, 150.0, 200.0]] {
        for i in 0..64 {
            let k = 0.55 + 0.6 * i as f64 / 63.0;
            palette.extend(base.map(|c: f64| (c * k).min(255.0) as u8));
        }
    }
    let mut raw = Vec::with_capacity(N * (N + 1));
    for j in (0..N).rev() {
        raw.push(0);
        for i in 0..N {
            let k = j * N + i;
            let d = g.gradient(Ground::at(k), CELL);
            // Light from the north-west.
            let light = ((0.5 + 0.7 * (d.x - d.y) / (1.0 + d.length_squared()).sqrt()).clamp(0.0, 1.0) * 63.0) as u8;
            let deg = d.length().atan().to_degrees();
            let hue = if g.water[k] > 0.0 { 3 } else if deg > 50.0 { 2 } else if deg > 24.0 { 1 } else { 0 };
            raw.push(hue * 64 + light);
        }
    }
    png(N as u32, N as u32, &palette, &raw)
}

/// An indexed PNG without compression: no crate for it here, and the maps are small.
fn png(w: u32, h: u32, palette: &[u8], raw: &[u8]) -> Vec<u8> {
    let crc = |d: &[u8]| !d.iter().fold(!0u32, |c, &b| (0..8).fold(c ^ b as u32, |c, _| if c & 1 == 1 { 0xEDB8_8320 ^ (c >> 1) } else { c >> 1 }));
    let mut out = b"\x89PNG\r\n\x1a\n".to_vec();
    let mut chunk = |kind: &[u8; 4], d: &[u8]| {
        out.extend((d.len() as u32).to_be_bytes());
        let body = [&kind[..], d].concat();
        out.extend(&body);
        out.extend(crc(&body).to_be_bytes());
    };
    let mut head = [w.to_be_bytes(), h.to_be_bytes()].concat();
    head.extend([8, 3, 0, 0, 0]);
    chunk(b"IHDR", &head);
    chunk(b"PLTE", palette);
    let mut z = vec![0x78, 0x01];
    let blocks = raw.chunks(65_535).count();
    for (i, b) in raw.chunks(65_535).enumerate() {
        z.push((i + 1 == blocks) as u8);
        z.extend((b.len() as u16).to_le_bytes());
        z.extend((!(b.len() as u16)).to_le_bytes());
        z.extend(b);
    }
    let (a, b) = raw.iter().fold((1u32, 0u32), |(a, b), &x| { let a = (a + x as u32) % 65_521; (a, (b + a) % 65_521) });
    z.extend((b << 16 | a).to_be_bytes());
    chunk(b"IDAT", &z);
    chunk(b"IEND", &[]);
    out
}

fn base64(d: &[u8]) -> String {
    const A: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut s = String::with_capacity(d.len() * 4 / 3 + 4);
    for c in d.chunks(3) {
        let v = (c[0] as u32) << 16 | (*c.get(1).unwrap_or(&0) as u32) << 8 | *c.get(2).unwrap_or(&0) as u32;
        for i in 0..4 {
            s.push(if i <= c.len() { A[(v >> (18 - 6 * i) & 63) as usize] as char } else { '=' });
        }
    }
    s
}
