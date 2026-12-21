//! The local map in the starter-ship trial (#383): what lies how far from the plot, what the map
//! shows when it opens, how long pins and terrain take, whether a frame stalls, whether stale
//! work stops after rapid zoom and close, who gets the wheel, the route to the relay with its
//! landing options, the pole and a render-origin shift. Prints `map-measure:` lines for the report.
//! Scripted: the destination is set through `MapRoute` as #384 will; the walker is put near the
//! relay and across the pole by direct placement (a map check, not a flight).
use super::jobs_helpers::gp;
use super::*;
use crate::home_run::anchors::PlaceFrame;
use crate::map::{LandingOption, MapRoute, MapView, RouteTarget, DRAW_PX, MAP_PX};
use display_core::map::{layout, Landing, MarkKind, POLE_SNAP_M};
use std::sync::atomic::Ordering;
use std::time::Instant;

/// Distance along the surface between two world points (m).
fn arc_m(pl: &PlanetRes, a: DVec3, b: DVec3) -> f64 {
    let (ua, ub) = ((a - pl.centre).normalize(), (b - pl.centre).normalize());
    pl.radius * ua.dot(ub).clamp(-1.0, 1.0).acos()
}

/// Process CPU time (s) on Linux, from /proc/self/stat (utime + stime, 100 ticks a second); None
/// elsewhere.
fn cpu_s() -> Option<f64> {
    let s = std::fs::read_to_string("/proc/self/stat").ok()?;
    let rest = &s[s.rfind(')')? + 2..];
    let f: Vec<&str> = rest.split_whitespace().collect();
    Some((f.get(11)?.parse::<f64>().ok()? + f.get(12)?.parse::<f64>().ok()?) / 100.0)
}

/// Wall clock (s), to carry a moment from one step to the next in `Ctx::v`.
fn wall_s() -> f64 {
    std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0.0, |d| d.as_secs_f64())
}

fn map(w: &World) -> &MapView {
    w.resource::<MapView>()
}

fn busy(w: &World) -> u32 {
    map(w).stats.busy.load(Ordering::Relaxed)
}

/// Labels of the marks the map draws now, with their kinds.
fn drawn(w: &World) -> Vec<(MarkKind, String)> {
    let m = map(w);
    layout(&m.marks, m.view, DRAW_PX).iter().map(|p| (m.marks[p.mark].kind, m.marks[p.mark].label.clone())).collect()
}

fn own_m(w: &World) -> Option<DVec2> {
    map(w).marks.iter().find(|m| m.kind == MarkKind::Own).map(|m| m.at)
}

fn relay(w: &World) -> PlaceFrame {
    PlaceFrame::of(w.resource::<PlanetRes>(), "ridge_relay").expect("the relay place is on Hearth")
}

/// The relay as #384 would register it: the receiver mast at the place's origin, the two pads
/// of `content/place/ridge_relay.json`, the ramp side of the near pad towards the mast.
fn relay_route(w: &World) -> RouteTarget {
    let pl = w.resource::<PlanetRes>();
    let f = relay(w);
    let at = |x: f64| f.world_point(pl, DVec3::new(x, 0.0, 0.0));
    RouteTarget {
        name: "Ridge Relay".into(),
        at: at(0.0),
        landings: vec![
            LandingOption { kind: Landing::Pad, label: "clearing pad".into(), at: at(-20.0) },
            LandingOption { kind: Landing::Pad, label: "broad pad".into(), at: at(75.0) },
            LandingOption { kind: Landing::Receiver, label: "receiver".into(), at: at(0.0) },
            LandingOption { kind: Landing::RampApproach, label: "ramp side".into(), at: at(-11.0) },
        ],
    }
}

fn measure_places(w: &mut World) {
    let pl = planet(w);
    let ship = ship_frame_of(w).origin;
    let pole = pl.centre + DVec3::Y * pl.radius;
    println!("map-measure: planet radius {:.0} m, plot (ship) {:.1} m from the pole", pl.radius, arc_m(&pl, ship, pole));
    let mut rows: Vec<(f64, String)> = gp(w).pads.iter().map(|p| (arc_m(&pl, ship, p.centre), p.location.to_string())).collect();
    for (id, at) in [("relay mast (place)", "ridge_relay"), ("drip_rock (place)", "drip_rock"), ("start_plot (place)", "start_plot")] {
        if let Some(f) = PlaceFrame::of(&pl, at) {
            rows.push((arc_m(&pl, ship, f.world_point(&pl, DVec3::ZERO)), id.to_string()));
        }
    }
    rows.sort_by(|a, b| a.0.total_cmp(&b.0));
    for (d, n) in rows {
        println!("map-measure: {n:>22} {d:>7.0} m from the plot");
    }
}

/// Opens the map and waits for the full picture; reports request-to-marks, request-to-coarse,
/// request-to-full and the longest frame meanwhile.
fn open_and_measure(s: &mut Vec<Step>, tag: &'static str) {
    let mut t0: Option<Instant> = None;
    let mut last: Option<Instant> = None;
    let mut worst_ms = 0.0f64;
    let mut frames = 0u32;
    let mut marks_ms: Option<f64> = None;
    s.push(Box::new(move |w, c| {
        let now = Instant::now();
        if t0.is_none() {
            begin(w, c, tag);
            if !map(w).open {
                tap(w, KeyCode::KeyM);
            }
            t0 = Some(now);
            last = Some(now);
            return false;
        }
        worst_ms = worst_ms.max((now - last.unwrap()).as_secs_f64() * 1e3);
        last = Some(now);
        frames += 1;
        if marks_ms.is_none() && own_m(w).is_some() {
            marks_ms = Some((now - t0.unwrap()).as_secs_f64() * 1e3);
        }
        let done = map(w).picture_px == MAP_PX && map(w).picture == Some(map(w).view);
        if done || c.t > 30.0 {
            let st = &map(w).stats;
            println!(
                "map-measure: {tag}: marks after {:.0} ms, coarse picture {:?} ms, full {:?} ms after the request ({:.0} ms on its thread), {frames} frames, longest frame meanwhile {worst_ms:.1} ms (NAS, not representative)",
                marks_ms.unwrap_or(f64::NAN),
                st.first_ms.map(|v| v.round()),
                st.full_ms.map(|v| v.round()),
                map(w).made_ms
            );
            check(c, done && marks_ms.is_some(), format!("{tag}: marks and the full picture came"));
            t0 = None;
            frames = 0;
            worst_ms = 0.0;
            marks_ms = None;
            return true;
        }
        false
    }));
}

pub(super) fn steps(s: &mut Vec<Step>, out_dir: &std::path::Path, windowed: bool) {
    let shot_at = |tag: &'static str| -> Step {
        let dir = out_dir.to_path_buf();
        Box::new(move |w, c| {
            shot(w, c, &dir, windowed, tag);
            true
        })
    };
    s.push(settle());
    s.push(Box::new(|w, c| {
        begin(w, c, "map: separations in the trial");
        measure_places(w);
        end(w, c, String::new());
        true
    }));

    // 1. Open on the plot without a destination.
    open_and_measure(s, "map: open on the plot");
    s.push(Box::new(|w, c| {
        let m = map(w);
        let anchor_on_pole = m.frame.is_some_and(|f| f.anchor == DVec3::Y);
        let d = drawn(w);
        println!("map-measure: drawn on open: {d:?}, view ±{:.0} m", map(w).view.half_m);
        check(c, anchor_on_pole, format!("map: opened within {POLE_SNAP_M} m of the pole, the map is anchored on the pole"));
        let landmarks: Vec<&String> = d.iter().filter(|(k, _)| *k == MarkKind::Landmark).map(|(_, l)| l).collect();
        check(c, !d.iter().any(|(_, l)| l.contains("School")), format!("map: no flight school in the trial ({landmarks:?})"));
        // The home plot gives way where the player's arrow covers it (the player stands on it).
        let home = map(w).marks.iter().any(|m| m.kind == MarkKind::Home);
        check(c, d.iter().any(|(k, _)| *k == MarkKind::Own) && home, "map: the player is drawn and the home plot marked".into());
        check(c, map(w).readout.is_empty(), "map: no destination without a job".into());
        true
    }));
    s.push(wait(0.3));
    s.push(shot_at("map-default"));
    s.push(wait(0.5));

    // 2. The wheel: the open map takes it, a shut map leaves it.
    s.push(Box::new(|w, c| {
        begin(w, c, "map: the wheel");
        c.v.insert("half0", map(w).view.half_m);
        w.resource_mut::<Controls>().wheel = 1.0;
        true
    }));
    s.push(wait(0.2));
    s.push(Box::new(|w, c| {
        let (h0, h1) = (c.v["half0"], map(w).view.half_m);
        check(c, h1 < h0 && crate::map::owns_wheel(map(w)), format!("map: one notch up zooms in (±{h0:.0} -> ±{h1:.0} m); the open map owns the wheel"));
        true
    }));

    // 3. Rapid zoom: every request but the last goes stale, the workers stop.
    let mut n = 0u32;
    s.push(Box::new(move |w, c| {
        if n == 0 {
            begin(w, c, "map: rapid zoom");
            c.v.insert("req0", map(w).stats.requests as f64);
            c.v.insert("cancel0", map(w).stats.cancelled.load(Ordering::Relaxed) as f64);
        }
        if n < 16 {
            tap(w, if n % 2 == 0 { KeyCode::Minus } else { KeyCode::Equal });
            n += 1;
            return false;
        }
        n = 0;
        c.v.insert("t_last", wall_s());
        true
    }));
    s.push(Box::new(move |w, c| {
        let quiet = busy(w) == 0 && map(w).picture == Some(map(w).view) && map(w).picture_px == MAP_PX;
        if quiet || c.t > 30.0 {
            let st = &map(w).stats;
            let reqs = st.requests as f64 - c.v["req0"];
            let cancelled = st.cancelled.load(Ordering::Relaxed) as f64 - c.v["cancel0"];
            let wall = (wall_s() - c.v["t_last"]) * 1e3;
            println!("map-measure: rapid zoom: {reqs:.0} requests, {cancelled:.0} worker passes stopped early, {} stale pictures dropped in all; quiet and showing the last view {wall:.0} ms after the last tap", st.stale);
            check(c, quiet, format!("map: after rapid zoom the last view's picture shows and no worker runs ({} busy)", busy(w)));
            check(c, cancelled >= 1.0, format!("map: stale zoom work stopped early ({cancelled:.0} passes)"));
            return true;
        }
        false
    }));

    // 4. Rapid open and close: a closed map's work stops.
    let mut toggles = 0u32;
    let mut was_open = true;
    s.push(Box::new(move |w, c| {
        if toggles == 0 && c.t == 0.0 {
            begin(w, c, "map: rapid open and close");
            was_open = map(w).open;
        }
        let open = map(w).open;
        if open != was_open || toggles == 0 {
            if toggles == 11 {
                toggles = 0;
                return true;
            }
            was_open = open;
            toggles += 1;
            tap(w, KeyCode::KeyM);
        }
        false
    }));
    let mut cpu0: Option<(Option<f64>, Instant)> = None;
    s.push(Box::new(move |w, c| {
        if cpu0.is_none() {
            cpu0 = Some((cpu_s(), Instant::now()));
            return false;
        }
        let (c0, i0) = cpu0.unwrap();
        let wall = i0.elapsed().as_secs_f64();
        if wall < 3.0 {
            return false;
        }
        let used = cpu_s().zip(c0).map(|(a, b)| a - b);
        println!("map-measure: 3 s after the last close: map open {}, {} workers running, {used:?} CPU s in {wall:.1} s wall (whole process; NAS)", map(w).open, busy(w));
        check(c, !map(w).open && busy(w) == 0 && !crate::map::owns_wheel(map(w)), format!("map: closed, no worker left ({} busy), the wheel free", busy(w)));
        cpu0 = None;
        end(w, c, String::new());
        true
    }));

    // 5. A destination (as #384 registers it): the map opens on the whole route.
    s.push(Box::new(|w, c| {
        begin(w, c, "map: route to the relay");
        let r = relay_route(w);
        w.resource_mut::<MapRoute>().destination = Some(r);
        true
    }));
    open_and_measure(s, "map: open with a destination");
    s.push(Box::new(|w, c| {
        let m = map(w);
        let d = drawn(w);
        println!("map-measure: route view ±{:.0} m, readout '{}', drawn {d:?}", m.view.half_m, m.readout);
        let dest_in = d.iter().any(|(k, _)| *k == MarkKind::Destination);
        let own_in = d.iter().any(|(k, _)| *k == MarkKind::Own);
        check(c, m.fit == crate::map::Fit::Route && dest_in && own_in, format!("map: opens on the whole route, player and relay on it (±{:.0} m)", m.view.half_m));
        check(c, m.readout.contains("km"), format!("map: range shown ('{}')", m.readout));
        check(c, !d.iter().any(|(k, _)| matches!(k, MarkKind::Landing(_))), "map: landing options only close in".into());
        true
    }));
    s.push(wait(0.3));
    s.push(shot_at("map-route"));
    s.push(wait(0.5));
    s.push(Box::new(|w, _| {
        tap(w, KeyCode::KeyM);
        true
    }));
    s.push(wait(0.3));

    // 6. Near the relay: nearby detail tells pad, receiver and ramp side apart.
    s.push(Box::new(|w, c| {
        begin(w, c, "map: near the relay");
        let pl = planet(w);
        let f = relay(w);
        let at = f.world_point(&pl, DVec3::new(-60.0, 25.0, 0.0));
        place_walker(w, at);
        face_towards(w, f.world_point(&pl, DVec3::ZERO));
        true
    }));
    s.push(wait(0.5));
    open_and_measure(s, "map: open near the relay");
    s.push(Box::new(|w, _| {
        tap(w, KeyCode::KeyZ);
        true
    }));
    s.push(Box::new(|w, c| {
        let quiet = map(w).picture == Some(map(w).view) && map(w).picture_px == MAP_PX;
        if !quiet && c.t < 30.0 {
            return false;
        }
        let m = map(w);
        let placed = layout(&m.marks, m.view, DRAW_PX);
        let kinds: Vec<MarkKind> = placed.iter().map(|p| m.marks[p.mark].kind).collect();
        let has = |k: MarkKind| kinds.contains(&k);
        println!("map-measure: nearby ±{:.0} m: {:?}", m.view.half_m, placed.iter().map(|p| (m.marks[p.mark].label.clone(), p.px.x.round(), p.px.y.round(), p.label)).collect::<Vec<_>>());
        check(
            c,
            m.fit == crate::map::Fit::Follow && has(MarkKind::Landing(Landing::Pad)) && has(MarkKind::Landing(Landing::Receiver)) && has(MarkKind::Landing(Landing::RampApproach)),
            format!("map: nearby (±{:.0} m) shows pad, receiver and ramp side ({kinds:?})", m.view.half_m),
        );
        true
    }));
    s.push(wait(0.3));
    s.push(shot_at("map-relay-nearby"));
    s.push(wait(0.5));
    s.push(Box::new(|w, c| {
        if let Some(mut sun) = w.get_resource_mut::<crate::daynight::Sun>() {
            sun.fixed = Some(-DVec3::Y);
        }
        end(w, c, String::new());
        true
    }));
    s.push(wait(1.0));
    s.push(shot_at("map-relay-night"));
    s.push(wait(0.5));
    s.push(Box::new(|w, _| {
        if let Some(mut sun) = w.get_resource_mut::<crate::daynight::Sun>() {
            sun.fixed = None;
        }
        w.resource_mut::<MapRoute>().destination = None;
        tap(w, KeyCode::KeyM);
        true
    }));
    s.push(wait(0.3));

    // 7. Across the pole with the map open: the player's mark moves without a jump, nothing NaN;
    // a render-origin shift leaves the marks where they were.
    s.push(Box::new(|w, c| {
        begin(w, c, "map: across the pole");
        let pl = planet(w);
        let start = pl.centre + (DVec3::Y * pl.radius + DVec3::X * 110.0 + DVec3::Z * 45.0).normalize() * pl.radius;
        place_walker(w, start);
        tap(w, KeyCode::KeyM);
        true
    }));
    s.push(wait(0.5));
    let mut i = 0i32;
    let mut prev: Option<DVec2> = None;
    let mut worst = 0.0f64;
    s.push(Box::new(move |w, c| {
        let p = own_m(w);
        if i > 0 && p == prev && c.t < 20.0 {
            return false; // the map has not seen the new spot yet
        }
        let Some(p) = p else { return c.t > 5.0 };
        if !p.is_finite() {
            check(c, false, format!("map: own mark NaN at step {i}"));
            return true;
        }
        if let Some(q) = prev.filter(|_| i > 1) {
            worst = worst.max(p.distance(q));
        }
        prev = Some(p);
        if i > 20 || c.t >= 20.0 {
            println!("map-measure: across the pole: the largest move of the player's mark between 10 m steps {worst:.2} m");
            check(c, i > 20 && worst < 12.0, format!("map: the mark moves on smoothly past the pole (largest step {worst:.2} m for 10 m)"));
            return true;
        }
        // 10 m steps along a line 45 m beside the pole (the ship stands on it), +100 m to -100 m.
        let pl = planet(w);
        let x = 100.0 - 10.0 * i as f64;
        let d = (DVec3::Y * pl.radius + DVec3::X * x + DVec3::Z * 45.0).normalize();
        place_walker(w, pl.centre + d * pl.radius);
        i += 1;
        false
    }));
    s.push(wait(0.3));
    s.push(Box::new(|w, c| {
        let before = own_m(w).unwrap_or(DVec2::NAN);
        c.p.insert("own_before", before.extend(0.0));
        let mut o = w.resource_mut::<crate::origin::RenderOrigin>();
        let shifts = o.shifts;
        c.v.insert("shifts", shifts as f64);
        // Force a shift: the view is far from the origin.
        o.origin += DVec3::new(5000.0, 0.0, 0.0);
        true
    }));
    s.push(wait(0.5));
    s.push(Box::new(|w, c| {
        let after = own_m(w).unwrap_or(DVec2::NAN);
        let before = c.p["own_before"].truncate();
        let shifts = w.resource::<crate::origin::RenderOrigin>().shifts as f64 - c.v["shifts"];
        println!("map-measure: render origin moved by hand, {shifts:.0} shifts after; own mark {before:?} -> {after:?}");
        check(c, after.is_finite() && after.distance(before) < 0.5, format!("map: a render-origin change leaves the player's mark in place ({:.3} m)", after.distance(before)));
        tap(w, KeyCode::KeyM);
        end(w, c, String::new());
        true
    }));
}
