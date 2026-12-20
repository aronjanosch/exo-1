//! The relay site (#350): tests of content/place/ridge_relay.json on the real Hearth, and the
//! survey that found it (`#[ignore]`, prints a scored table with rejection reasons; run by hand with
//! `cargo test -p planet_core --test relay_site --release -- --ignored --nocapture`).
use planet_core::look::{tangent_frame, walk};
use planet_core::*;

const HEARTH: &str = include_str!("../../../content/planet/hearth.json");

pub fn load_places(skip: &[&str]) -> Vec<Place> {
    let dir = concat!(env!("CARGO_MANIFEST_DIR"), "/../../content/place");
    let mut v: Vec<Place> = std::fs::read_dir(dir)
        .unwrap()
        .map(|e| e.unwrap().path())
        .filter(|p| p.extension().is_some_and(|x| x == "json"))
        .map(|p| {
            // The game strips `_comment` keys before parsing (content_core).
            let mut v: serde_json::Value = serde_json::from_str(&std::fs::read_to_string(&p).unwrap()).unwrap();
            v.as_object_mut().unwrap().remove("_comment");
            serde_json::from_value::<Place>(v).unwrap_or_else(|e| panic!("{p:?}: {e}"))
        })
        .filter(|p| p.planet == "hearth" && !skip.contains(&p.id.as_str()))
        .collect();
    v.sort_by(|a, b| a.id.cmp(&b.id));
    v
}

fn dist(r: f64, a: V3, b: V3) -> f64 {
    r * a.dot(b).clamp(-1.0, 1.0).acos()
}

/// Clearance (m) of a glide slope of `deg` leaving the site towards `from`, over `len_m` of path:
/// the least height of the ray over the ground. Straight line in space, so the planet's curve helps.
fn glide_clearance(p: &Planet, site: V3, from: V3, deg: f64, len_m: f64) -> f64 {
    let r = p.radius;
    let start = site * (r + p.height_at(site));
    let t = (from - site * from.dot(site)).normalized();
    let dirv = t * deg.to_radians().cos() + site * deg.to_radians().sin();
    let mut least = f64::MAX;
    let mut s = 60.0; // the first metres are the site itself
    while s <= len_m {
        let q = start + dirv * s;
        let qd = q.normalized();
        least = least.min(q.length() - (r + p.height_at(qd)));
        s += 20.0;
    }
    least
}

/// Layout of the relay place in its own frame: x along the plateau, receiver at the origin.
pub const RECT_HALF: [f64; 2] = [95.0, 26.0];
pub const RECT_ROLL: f64 = 30.0;

/// Worst cut or fill (m) of levelling the plateau rectangle, turned `turn_deg` from east, to the
/// ground at its centre `c`; sampled every 10 m inside the rectangle.
pub fn plateau_cost(p: &Planet, c: V3, turn_deg: f64) -> f64 {
    let (e0, n0) = tangent_frame(c);
    let t = turn_deg.to_radians();
    let ex = e0 * t.cos() + n0 * t.sin();
    let ey = c.cross(ex);
    let h0 = p.base_height_at(c);
    let mut worst = 0.0f64;
    let mut x = -RECT_HALF[0];
    while x <= RECT_HALF[0] {
        let mut y = -RECT_HALF[1];
        while y <= RECT_HALF[1] {
            let m = x.hypot(y);
            let d = if m > 0.0 { walk(c, (ex * x + ey * y) * (1.0 / m), m, p.radius) } else { c };
            worst = worst.max((p.base_height_at(d) - h0).abs());
            y += 13.0;
        }
        x += 10.0;
    }
    worst
}

struct Cand {
    bearing: f64,
    dist_m: f64,
    h: f64,
    prominence: f64,
    fill: f64,
    turn: f64,
    glide: f64,
    reject: Vec<String>,
    score: f64,
}

struct Ctx<'a> {
    p: &'a Planet,
    d0: V3,
    places: Vec<(String, V3, f64)>,
    stamps: Vec<PlacedStamp>,
}

/// Everything but the levelling cost: (rejections, prominence m, glide clearance m, water_m).
fn assess(cx: &Ctx, c: V3) -> (Vec<String>, f64, f64) {
    let (p, r) = (cx.p, cx.p.radius);
    let mut reject = Vec::new();
    let s = p.sample(c);
    if s.water_depth > 0.0 || s.height_above_sea < 8.0 {
        reject.push(format!("wet/low ({:.0} m asl)", s.height_above_sea));
    } else if p.water_within(c, 300.0) {
        reject.push("water within 300 m".to_string());
    }
    let h = p.height_at(c);
    let (e, n) = tangent_frame(c);
    let mut ring = Vec::new();
    for rad in [400.0, 800.0] {
        for k in 0..16 {
            let a = k as f64 / 16.0 * std::f64::consts::TAU;
            ring.push(p.height_at(walk(c, e * a.cos() + n * a.sin(), rad, r)));
        }
    }
    let prominence = h - ring.iter().sum::<f64>() / ring.len() as f64;
    if prominence < 12.0 {
        reject.push(format!("no ridge ({prominence:.0} m)"));
    }
    let glide = glide_clearance(p, c, cx.d0, 10.0, 1500.0);
    if glide < 5.0 {
        reject.push(format!("glide blocked ({glide:.0} m)"));
    }
    for (id, d, reach) in &cx.places {
        if dist(r, c, *d) < reach + 150.0 + RECT_HALF[0].hypot(RECT_HALF[1]) + RECT_ROLL {
            reject.push(format!("overlaps {id}"));
        }
    }
    for st in &cx.stamps {
        if dist(r, c, st.centre) < st.reach_m + 150.0 {
            reject.push(format!("inside landform {}", st.kind));
            break;
        }
    }
    (reject, prominence, glide)
}

#[test]
#[ignore = "survey, prints a table"]
fn survey_ridge_relay_candidates() {
    let mut p = Planet::new(Recipe::for_planet(HEARTH, 1337, 5000.0).unwrap());
    p.set_places(load_places(&["ridge_relay"])).unwrap();
    p.bake_checked(0).unwrap();
    let r = p.radius;
    let d0 = p.places.iter().find(|x| x.id == "drip_rock").unwrap().dir();
    let (e0, n0) = tangent_frame(d0);
    let places = p.sites.iter().filter(|s| s.category == recipe::SiteCategory::Place).map(|s| (s.id.clone(), s.dir, s.reach_m)).collect();
    let stamps = p.stamps();
    let cx = Ctx { p: &p, d0, places, stamps };
    let bearing_of = |c: V3| {
        let off = c - d0 * c.dot(d0);
        off.dot(n0).atan2(off.dot(e0)).to_degrees().rem_euclid(360.0)
    };
    let mut coarse = Vec::new();
    let mut why: std::collections::BTreeMap<String, usize> = Default::default();
    let mut total = 0;
    for di in 0..=16 {
        let dist_m = 2000.0 + 250.0 * di as f64;
        for bi in 0..36 {
            let b = (bi as f64 * 10.0).to_radians();
            let c = walk(d0, e0 * b.cos() + n0 * b.sin(), dist_m, r);
            let (rej, prom, _) = assess(&cx, c);
            total += 1;
            if !rej.iter().any(|w| w.starts_with("wet") || w.starts_with("water") || w.starts_with("overlaps") || w.starts_with("inside")) {
                coarse.push((prom, c));
            }
        }
    }
    coarse.sort_by(|a, b| b.0.total_cmp(&a.0));
    println!("grid points {total}, dry and clear of places/landforms {}", coarse.len());
    // Local search: 30 m grid within 180 m of the best crests, plateau turns every 15 deg.
    let mut out: Vec<Cand> = Vec::new();
    for &(_, c0) in coarse.iter().take(60) {
        let (e, n) = tangent_frame(c0);
        for ix in -6..=6 {
            for iy in -6..=6 {
                let (dx, dy) = (ix as f64 * 30.0, iy as f64 * 30.0);
                let c = if dx == 0.0 && dy == 0.0 { c0 } else { walk(c0, (e * dx + n * dy) * (1.0 / dx.hypot(dy)), dx.hypot(dy), r) };
                let (reject, prominence, glide) = assess(&cx, c);
                let mut best = (f64::MAX, 0.0);
                for k in 0..12 {
                    let turn = k as f64 * 15.0;
                    let cost = plateau_cost(&p, c, turn);
                    if cost < best.0 {
                        best = (cost, turn);
                    }
                }
                let mut reject = reject;
                if best.0 > 8.0 {
                    reject.push(format!("cut/fill {:.1} m", best.0));
                }
                let dist_m = dist(r, c, d0);
                let score = prominence.min(80.0) + glide.min(100.0) * 0.3 - best.0 * 6.0 - (dist_m - 4000.0).abs() * 0.01;
                out.push(Cand { bearing: bearing_of(c), dist_m, h: p.height_at(c), prominence, fill: best.0, turn: best.1, glide, reject, score });
            }
        }
    }
    for c in &out {
        for w in &c.reject {
            *why.entry(w.split(|ch: char| ch.is_ascii_digit() || ch == '(').next().unwrap().trim().to_string()).or_default() += 1;
        }
    }
    let n_ok = out.iter().filter(|c| c.reject.is_empty()).count();
    println!("refined {} accepted {n_ok}", out.len());
    println!("rejections by reason (refined): {why:?}");
    out.sort_by(|a, b| b.score.total_cmp(&a.score));
    println!("bearing(deg from east, ccw) dist_m h_m prominence worst_cut_fill turn_deg glide score | rejects");
    for c in out.iter().filter(|c| c.reject.is_empty()).take(20) {
        println!("ACCEPT {:5.0} {:6.0} {:6.1} {:5.1} {:4.1} {:4.0} {:6.1} {:6.1}", c.bearing, c.dist_m, c.h, c.prominence, c.fill, c.turn, c.glide, c.score);
    }
    for c in out.iter().filter(|c| !c.reject.is_empty()).take(8) {
        println!("reject {:5.0} {:6.0} {:6.1} {:5.1} {:4.1} {:4.0} {:6.1} | {}", c.bearing, c.dist_m, c.h, c.prominence, c.fill, c.turn, c.glide, c.reject.join("; "));
    }
}

// ---- tests of the authored place -------------------------------------------------------------

fn hearth_with(places: Vec<Place>) -> Result<Planet, String> {
    let mut p = Planet::new(Recipe::for_planet(HEARTH, 1337, 5000.0).unwrap());
    p.set_places(places)?;
    p.bake_checked(0)?;
    Ok(p)
}

fn relay_place() -> Place {
    load_places(&[]).into_iter().find(|p| p.id == "ridge_relay").expect("content/place/ridge_relay.json")
}

#[test]
fn the_relay_sits_the_same_metres_from_drip_rock_at_any_radius() {
    // Only the position is resolved (no bake): a bigger planet may miss its biome quotas.
    let want = {
        let n = relay_place().near.unwrap();
        (n.east_m, n.north_m)
    };
    for radius in [3000.0, 5000.0, 6500.0, 20000.0] {
        let mut a = Planet::new(Recipe::for_planet(HEARTH, 1337, radius).unwrap());
        a.set_places(load_places(&[])).unwrap();
        let mut b = Planet::new(Recipe::for_planet(HEARTH, 1337, radius).unwrap());
        b.set_places(load_places(&[])).unwrap();
        let (da, db) = (a.places.iter().find(|p| p.id == "ridge_relay").unwrap().dir(), b.places.iter().find(|p| p.id == "ridge_relay").unwrap().dir());
        assert_eq!(da, db, "radius {radius}: same twice");
        let d0 = a.places.iter().find(|p| p.id == "drip_rock").unwrap().dir();
        let (e, n) = tangent_frame(d0);
        // The initial bearing at Drip Rock is the authored one; the chord's projection is not (it is
        // R sin(arc), which differs at a small radius), so the direction is compared, not the metres.
        let off = da - d0;
        let got = off.dot(n).atan2(off.dot(e));
        assert!((got - want.1.atan2(want.0)).abs() < 1e-6, "radius {radius}: bearing {got:.5}");
        assert!(da.x.is_finite() && da.y.is_finite() && da.z.is_finite());
        assert!((radius * da.dot(d0).clamp(-1.0, 1.0).acos() - want.0.hypot(want.1)).abs() < 0.5, "radius {radius}: arc distance");
    }
}

#[test]
fn the_relay_pads_are_level_dry_and_have_finite_frames() {
    let p = hearth_with(load_places(&[])).unwrap();
    let place = p.places.iter().find(|x| x.id == "ridge_relay").unwrap().clone();
    for spec in &place.pads {
        let pad = p.pad("ridge_relay", &spec.id).unwrap();
        assert!(pad.centre.x.is_finite() && pad.centre.y.is_finite() && pad.centre.z.is_finite() && pad.up.length() > 0.999);
        let (e, n) = tangent_frame(pad.up);
        assert!(e.dot(n).abs() < 1e-9 && e.dot(pad.up).abs() < 1e-9, "frame of {}", spec.id);
        let (mut lo, mut hi) = (f64::MAX, f64::MIN);
        for rr in [0.0, spec.radius_m * 0.5, spec.radius_m] {
            for k in 0..16 {
                let a = k as f64 / 16.0 * std::f64::consts::TAU;
                let h = p.height_at(walk(pad.up, e * a.cos() + n * a.sin(), rr, p.radius));
                lo = lo.min(h);
                hi = hi.max(h);
            }
        }
        assert!(hi - lo < 0.05, "pad {} not level: {:.3} m", spec.id, hi - lo);
        let s = p.sample(pad.up);
        assert!(s.water_depth == 0.0 && !p.water_within(pad.up, spec.radius_m + 20.0), "pad {} near water", spec.id);
    }
    // The two pads share the plateau level.
    let (a, b) = (p.pad("ridge_relay", "broad").unwrap(), p.pad("ridge_relay", "clearing").unwrap());
    assert!((a.centre.length() - b.centre.length()).abs() < 0.05, "pads at different heights");
    // The receiver (the place centre) is 75 m and 20 m from the pad centres, as authored.
    let c = place.dir();
    let d = |x: V3| p.radius * x.dot(c).clamp(-1.0, 1.0).acos();
    assert!((d(a.up) - 75.0).abs() < 0.1 && (d(b.up) - 20.0).abs() < 0.1);
}

#[test]
fn the_relay_footprint_overlaps_no_other_place() {
    let p = hearth_with(load_places(&[])).unwrap();
    let me = p.sites.iter().find(|s| s.id == "ridge_relay").unwrap();
    for o in p.sites.iter().filter(|s| s.category == recipe::SiteCategory::Place && s.id != "ridge_relay") {
        let gap = dist(p.radius, me.dir, o.dir) - me.reach_m - o.reach_m;
        assert!(gap > 0.0, "ridge_relay overlaps {} by {:.0} m", o.id, -gap);
    }
    for o in p.sites.iter().filter(|s| s.kind.is_some()) {
        assert!(dist(p.radius, o.dir, me.dir) >= me.reach_m, "generated site {} inside the relay", o.id);
    }
}

#[test]
fn a_relay_in_water_is_reported_by_the_bake_check() {
    let open = hearth_with(load_places(&["ridge_relay"])).unwrap();
    let (lat, lon) = (0..180)
        .flat_map(|i| (0..360).step_by(5).map(move |j| (i as f64 - 89.5, j as f64)))
        .find(|&(lat, lon)| {
            let (la, lo) = (lat.to_radians(), lon.to_radians());
            let s = open.sample(v3(la.cos() * lo.cos(), la.sin(), la.cos() * lo.sin()));
            s.height_above_sea < -10.0 && s.water_depth > 10.0
        })
        .expect("Hearth has open sea");
    let mut wet = relay_place();
    wet.near = None;
    wet.lat_deg = Some(lat);
    wet.lon_deg = Some(lon);
    let mut places = load_places(&["ridge_relay"]);
    places.push(wet);
    let e = hearth_with(places).err().unwrap();
    assert!(e.contains("place ridge_relay") && e.contains("water"), "{e}");
}

#[test]
fn the_relay_costs_the_bake_no_more_than_a_place_should() {
    // One more place is a footprint of 130 m among a 5 km planet: the bake time with and without it
    // stays within noise. Generous bound (2x plus a second) so a loaded machine does not flake.
    let t = std::time::Instant::now();
    hearth_with(load_places(&["ridge_relay"])).unwrap();
    let without = t.elapsed().as_secs_f64();
    let t = std::time::Instant::now();
    hearth_with(load_places(&[])).unwrap();
    let with = t.elapsed().as_secs_f64();
    eprintln!("bake without the relay {without:.2} s, with {with:.2} s");
    assert!(with < without * 2.0 + 1.0, "bake {without:.2} s -> {with:.2} s");
}

#[test]
#[ignore = "prints the facts of the authored site for the hand-off"]
fn relay_site_facts() {
    let p = hearth_with(load_places(&[])).unwrap();
    let place = p.places.iter().find(|x| x.id == "ridge_relay").unwrap().clone();
    let s = p.sites.iter().find(|s| s.id == "ridge_relay").unwrap();
    let d0 = p.places.iter().find(|x| x.id == "drip_rock").unwrap().dir();
    println!("relay lat {:.5} lon {:.5}; dist from Drip Rock {:.1} m; reach {:.1} m", place.lat_deg.unwrap(), place.lon_deg.unwrap(), dist(p.radius, s.dir, d0), s.reach_m);
    println!("plateau level {:.2} m, noise ground at centre {:.2} m, drip_rock ground {:.2} m", p.height_at(s.dir), p.base_height_at(s.dir), p.height_at(d0));
    let (e0, n0) = tangent_frame(s.dir);
    let t = place.turn_deg.to_radians();
    let ex = e0 * t.cos() + n0 * t.sin();
    let ey = s.dir.cross(ex);
    println!("sample: relay place +x in world {:?}  +y {:?}  up {:?}", (ex.x, ex.y, ex.z), (ey.x, ey.y, ey.z), (s.dir.x, s.dir.y, s.dir.z));
    println!("   x(m) |  edited height at y=-60,-30,0,30,60 | noise height same");
    for x in [-160.0, -125.0, -95.0, -60.0, -20.0, 0.0, 20.0, 60.0, 75.0, 95.0, 125.0, 160.0, 220.0] {
        let row = |f: &dyn Fn(V3) -> f64| -> Vec<String> {
            [-60.0f64, -30.0, 0.0, 30.0, 60.0].iter().map(|y| {
                let m = f64::hypot(x, *y);
                let d = if m > 0.0 { walk(s.dir, (ex * x + ey * *y) * (1.0 / m), m, p.radius) } else { s.dir };
                format!("{:6.1}", f(d))
            }).collect()
        };
        println!("{x:7.0} | {} | {}", row(&|d| p.height_at(d)).join(" "), row(&|d| p.base_height_at(d)).join(" "));
    }
    // Ground fall-off around the crest in 8 directions (noise ground, m below the plateau), for scatter and rocks.
    let (e, n) = tangent_frame(s.dir);
    for k in 0..8 {
        let a = k as f64 * std::f64::consts::FRAC_PI_4;
        let hs: Vec<String> = [150.0, 300.0, 600.0, 1000.0].iter().map(|r| format!("{:.0}", p.height_at(walk(s.dir, e * a.cos() + n * a.sin(), *r, p.radius)) - p.height_at(s.dir))).collect();
        println!("dir {:3.0} deg east-north: relief at 150/300/600/1000 m: {}", a.to_degrees(), hs.join(" / "));
    }
    // Approach from Drip Rock: clearance of the 10 deg glide, and the bearing the ship flies in on.
    println!("glide clearance 10 deg over 1500 m: {:.1} m", glide_clearance(&p, s.dir, d0, 10.0, 1500.0));
    let toward = (d0 - s.dir * d0.dot(s.dir)).normalized();
    println!("bearing from the relay to Drip Rock in the place frame: {:.1} deg ccw from +x", toward.dot(ey).atan2(toward.dot(ex)).to_degrees());
    for (name, v) in [("Drip Rock main", (0.0, 0.0)), ("inspect", (-30.0, -14.0)), ("north", (0.0, 32.0))] {
        let dr = p.places.iter().find(|x| x.id == "drip_rock").unwrap();
        let pad = p.pad(&dr.id, if name.starts_with("Drip") { "main" } else { name }).unwrap();
        println!("{name} {:?} ground {:.2} m", v, pad.centre.length() - p.radius);
    }
    // City ground and the pads: height range over the 90 m around the Drip Rock main pad.
    let (de, dn) = tangent_frame(d0);
    let (mut lo, mut hi) = (f64::MAX, f64::MIN);
    for x in (-90..=0).step_by(10) {
        for y in (-100..=120).step_by(10) {
            let (x, y) = (x as f64, y as f64);
            let m = f64::hypot(x, y);
            let d = if m > 0.0 { walk(d0, (de * x + dn * y) * (1.0 / m), m, p.radius) } else { d0 };
            lo = lo.min(p.height_at(d));
            hi = hi.max(p.height_at(d));
        }
    }
    println!("Drip Rock: ground range over x -90..0, y -100..120 m: {lo:.2} .. {hi:.2}");
}
