//! The starter-ship trial (#365) driven through `Controls`: walk from the apron up the ramp,
//! through the cargo bay and up the stair to the bridge, sit, stand, walk back out. Waypoints are
//! the manifest's anchors (ship frame), so the route follows the geometry when it changes.
use super::*;
use crate::starter_ship::StarterShip;

/// The walker's feet in ship space, wherever it is.
pub(crate) fn feet_local(w: &mut World) -> DVec3 {
    let f = ship_frame_of(w);
    with_player(w, |p| if p.ship.is_some() { p.w.pos } else { f.to_local(p.w.pos) })
}

pub(crate) fn anchor(w: &World, name: &str) -> DVec3 {
    w.resource::<StarterShip>().geo.anchor(name).at
}

/// An anchor the manifest may not have (route waypoints added with the Blender hull); `fallback` else.
pub(crate) fn anchor_or(w: &World, name: &str, fallback: &str) -> DVec3 {
    let g = &w.resource::<StarterShip>().geo;
    g.anchors.get(name).map_or_else(|| g.anchor(fallback).at, |a| a.at)
}

/// Where to head for `to` on the main deck: the railing round the reactor shaft stands in the
/// straight way between the gallery and the bridge, so a leg through it goes by its corners.
pub(crate) fn round_the_shaft(w: &mut World, to: DVec3) -> DVec3 {
    let p = feet_local(w);
    let deck = w.resource::<StarterShip>().geo.main_deck;
    if (p.y - deck).abs() > 0.5 || (to.y - deck).abs() > 0.5 {
        return to;
    }
    // The rail's outer faces and half a walker, ship x/z.
    let (lo, hi) = (DVec2::new(-1.8, -1.6), DVec2::new(1.8, 2.0));
    let hits = |a: DVec2, b: DVec2| {
        let (mut t0, mut t1) = (0.0f64, 1.0f64);
        for i in 0..2 {
            let d = b[i] - a[i];
            if d.abs() < 1e-9 {
                if a[i] <= lo[i] || a[i] >= hi[i] {
                    return false;
                }
                continue;
            }
            let (u, v) = ((lo[i] - a[i]) / d, (hi[i] - a[i]) / d);
            (t0, t1) = (t0.max(u.min(v)), t1.min(u.max(v)));
        }
        t0 < t1
    };
    let (a, b) = (DVec2::new(p.x, p.z), DVec2::new(to.x, to.z));
    if !hits(a, b) {
        return to;
    }
    let corners = [(-1.95, -1.75), (1.95, -1.75), (-1.95, 2.15), (1.95, 2.15)].map(|(x, z)| DVec2::new(x, z));
    // The rest of the way goes round too: measured straight through the shaft, a walker past a
    // corner is sent back to it.
    let rest = |c: DVec2| {
        if !hits(c, b) {
            return c.distance(b);
        }
        corners.into_iter().filter(|d| !hits(c, *d) && !hits(*d, b)).map(|d| c.distance(d) + d.distance(b)).fold(f64::MAX, f64::min)
    };
    let way = |c: &DVec2| a.distance(*c) + rest(*c);
    corners.into_iter().filter(|c| a.distance(*c) > 0.05 && !hits(a, *c)).min_by(|c, d| way(c).total_cmp(&way(d))).map_or(to, |c| DVec3::new(c.x, to.y, c.y))
}

fn in_ship(w: &mut World) -> bool {
    let e = ship_e(w);
    with_player(w, |p| p.ship == Some(e))
}

/// Walk (W held, view turned at the target every tick) until the feet are within `radius`
/// (horizontal, ship space) of the target. On a time-out the step fails and puts the walker
/// there (a test shortcut, reported), so the later legs still run.
pub(crate) fn go_to(name: &'static str, target: impl Fn(&World) -> DVec3 + Send + Sync + 'static, radius: f64) -> Step {
    Box::new(move |w, c| {
        let t = target(w);
        let f = ship_frame_of(w);
        if c.t == 0.0 {
            begin(w, c, name);
            let d = feet_local(w);
            c.v.insert("limit", 4.0 + DVec2::new(d.x - t.x, d.z - t.z).length() / 2.5);
        }
        let head = round_the_shaft(w, t);
        face_towards(w, f.to_world(head + DVec3::Y * 1.0));
        keys(w, &[KeyCode::KeyW], true);
        let p = feet_local(w);
        let d = DVec2::new(p.x - t.x, p.z - t.z).length();
        let ok = d < radius;
        if ok || c.t >= c.v["limit"] {
            keys(w, &[KeyCode::KeyW], false);
            let inside = in_ship(w);
            end(w, c, format!("{:.1} s, feet {:.2} {:.2} {:.2} (ship), {d:.2} m from target, in cabin {inside}", c.t, p.x, p.y, p.z));
            check(c, ok, format!("{name}: reached on foot"));
            if !ok {
                let e = ship_e(w);
                let v = ship_vel(w);
                let inside_target = w.get::<crate::ship::CabinShape>(e).is_some_and(|s| s.contains(t + DVec3::Y * 0.05, 0.0));
                with_player(w, |p| {
                    match (p.ship.is_some(), inside_target) {
                        (true, true) => p.w.pos = t + DVec3::Y * 0.05,
                        (false, false) => p.w.pos = f.to_world(t + DVec3::Y * 0.3),
                        (false, true) => {
                            p.w.change_frame(&Frame::IDENTITY, &f, -v);
                            p.ship = Some(e);
                            p.w.pos = t + DVec3::Y * 0.05;
                        }
                        (true, false) => {
                            p.w.change_frame(&f, &Frame::IDENTITY, v);
                            p.ship = None;
                            p.w.pos = f.to_world(t + DVec3::Y * 0.3);
                        }
                    }
                    p.w.halt();
                });
            }
            return true;
        }
        false
    })
}

fn expect_deck(name: &'static str, deck: &'static str) -> Step {
    Box::new(move |w, c| {
        let p = feet_local(w);
        let geo = w.resource::<StarterShip>().geo.clone();
        let y = if deck == "main" { geo.main_deck } else { geo.lower_deck };
        let inside = in_ship(w);
        check(c, inside && (p.y - y).abs() < 0.15, format!("{name}: on the {deck} deck in the cabin (feet y {:.2}, deck {y:.2}, in cabin {inside})", p.y));
        true
    })
}

fn expect_outside(name: &'static str) -> Step {
    Box::new(move |w, c| {
        let inside = in_ship(w);
        let agl = planet(w).above_ground(player_world(w));
        let grounded = with_player(w, |p| p.w.grounded);
        check(c, !inside && agl < 0.3 && grounded, format!("{name}: outside on the ground (in cabin {inside}, {agl:.2} m above ground, grounded {grounded})"));
        true
    })
}

pub(super) fn walk_steps(s: &mut Vec<Step>) {
    s.push(Box::new(|w, c| {
        let e = ship_e(w);
        let f = ship_frame_of(w);
        let pl = planet(w);
        let tilt = (f.rot * DVec3::Y).angle_between(pl.up(f.origin)).to_degrees();
        let parked = w.get::<Ship>(e).unwrap().parked;
        let support = pl.above_ground(f.origin);
        let outside = !in_ship(w);
        check(c, parked && outside && tilt < 3.0 && support.abs() < 0.5, format!("spawn: ship parked {parked}, tilt {tilt:.1} deg, support plane {support:.2} m above ground, player outside {outside}"));
        true
    }));
    // The ramp starts closed: lower it at the post beside it (#368).
    super::starter_ship_mech::lower_from_outside(s, "apron to the ramp post");
    // Aboard: ramp foot, ramp head, cargo bay, stair, gallery, mess, bridge.
    s.push(go_to("apron to ramp foot", |w| {
        let h = w.resource::<StarterShip>().geo.anchor("ramp_hinge");
        h.at + h.forward * (h.size.y + 0.8) - DVec3::Y * h.at.y
    }, 0.6));
    s.push(go_to("up the ramp into the bay", |w| anchor(w, "cargo_bay") + DVec3::Z * 3.0, 0.6));
    s.push(expect_deck("boarded", "lower"));
    s.push(go_to("bay to stair foot", |w| anchor(w, "stair_foot"), 0.5));
    s.push(go_to("up the stair", |w| anchor(w, "stair_top"), 0.5));
    s.push(expect_deck("stair top", "main"));
    s.push(go_to("gallery to the mess", |w| anchor(w, "mess"), 0.7));
    s.push(go_to("mess to the helm", |w| anchor(w, "seat_stand"), 0.4));
    s.push(expect_deck("bridge", "main"));
    s.extend(sit());
    s.push(Box::new(|w, c| {
        let seated = with_player(w, |p| p.seated);
        let piloted = with_ship(w, |s| s.piloted);
        check(c, seated && piloted, format!("seat: seated {seated}, ship piloted {piloted}"));
        tap(w, KeyCode::KeyF);
        true
    }));
    s.push(wait(0.3));
    s.push(Box::new(|w, c| {
        let seated = with_player(w, |p| p.seated);
        let p = feet_local(w);
        let stand = anchor(w, "seat_stand");
        check(c, !seated && p.distance(stand) < 0.5, format!("stand up: seated {seated}, {:.2} m from the stand spot", p.distance(stand)));
        true
    }));
    s.push(wait(0.5));
    s.push(expect_deck("stood up", "main"));
    // And back out the same way.
    s.push(go_to("helm to the gallery", |w| anchor(w, "stair_top") - DVec3::Z * 1.0, 0.5));
    s.push(go_to("down the stair", |w| anchor(w, "stair_foot") + DVec3::Z * 0.6, 0.5));
    s.push(expect_deck("stair foot", "lower"));
    s.push(go_to("bay to the ramp head", |w| {
        let h = w.resource::<StarterShip>().geo.anchor("ramp_hinge");
        h.at - h.forward * 1.0
    }, 0.5));
    s.push(go_to("down the ramp to the apron", |w| {
        let h = w.resource::<StarterShip>().geo.anchor("ramp_hinge");
        h.at + h.forward * (h.size.y + 4.0) - DVec3::Y * h.at.y
    }, 0.6));
    s.push(wait(0.5));
    s.push(expect_outside("back on the apron"));
}

fn ship_state(w: &mut World) -> (f64, f64, bool, f64) {
    let agl = {
        let o = ship_frame_of(w).origin;
        planet(w).above_ground(o)
    };
    let v = ship_vel(w).length();
    let f = ship_frame_of(w);
    let tilt = (f.rot * DVec3::Y).angle_between(planet(w).up(f.origin)).to_degrees();
    let grounded = with_ship(w, |s| s.grounded);
    (agl, v, grounded, tilt)
}

pub(super) fn tap_f(name: &'static str, want_seated: bool) -> Vec<Step> {
    vec![
        Box::new(|w, _| {
            tap(w, KeyCode::KeyF);
            true
        }),
        wait(0.3),
        Box::new(move |w, c| {
            let seated = with_player(w, |p| p.seated);
            let piloted = with_ship(w, |s| s.piloted);
            check(c, seated == want_seated && piloted == want_seated, format!("{name}: seated {seated}, piloted {piloted}"));
            true
        }),
    ]
}

/// From the apron (after `walk_steps`): board, fly up, walk the moving ship, land, leave.
pub(super) fn flight_steps(s: &mut Vec<Step>) {
    s.push(go_to("apron to ramp foot (2)", |w| {
        let h = w.resource::<StarterShip>().geo.anchor("ramp_hinge");
        h.at + h.forward * (h.size.y + 0.8) - DVec3::Y * h.at.y
    }, 0.6));
    s.push(go_to("into the bay (2)", |w| anchor(w, "cargo_bay") + DVec3::Z * 3.0, 0.6));
    // No lift-off with the ramp down: close it from the stern panel (#368).
    super::starter_ship_mech::close_from_inside(s, "to the stern panel (2)");
    s.push(go_to("to the stair (2)", |w| anchor(w, "stair_foot"), 0.5));
    s.push(go_to("up the stair (2)", |w| anchor(w, "stair_top"), 0.5));
    s.push(go_to("to the helm (2)", |w| anchor(w, "seat_stand"), 0.4));
    s.extend(tap_f("sit for take-off", true));
    s.push(hold_until("lift off (Space)", &[KeyCode::Space], 6.0, |w| ship_state(w).0 > 25.0));
    s.push(wait(4.0));
    s.push(Box::new(|w, c| {
        let (agl, v, _, tilt) = ship_state(w);
        check(c, agl > 12.0 && tilt < 10.0, format!("airborne: {agl:.1} m above ground, {v:.2} m/s, tilt {tilt:.1} deg"));
        c.p.insert("hover_at", ship_frame_of(w).origin);
        true
    }));
    s.extend(tap_f("leave the helm in flight", false));
    s.push(go_to("helm to the bridge portal (flying)", |w| anchor_or(w, "bridge_portal", "seat_stand"), 0.6));
    s.push(go_to("portal to the mess window (flying)", |w| anchor(w, "mess"), 0.7));
    s.push(expect_deck("mess in flight", "main"));
    s.push(Box::new(|w, c| {
        let drift = ship_frame_of(w).origin.distance(c.p["hover_at"]);
        let (agl, v, ..) = ship_state(w);
        check(c, agl > 8.0, format!("unpiloted ship holds: drift {drift:.2} m, {agl:.1} m above ground, {v:.2} m/s"));
        true
    }));
    s.push(go_to("down to the cargo bay (flying)", |w| anchor(w, "stair_foot") + DVec3::Z * 0.6, 0.5));
    s.push(expect_deck("cargo bay in flight", "lower"));
    s.push(go_to("back up (flying)", |w| anchor(w, "stair_top"), 0.5));
    s.push(go_to("back to the helm (flying)", |w| anchor(w, "seat_stand"), 0.4));
    s.extend(tap_f("reseat in flight", true));
    s.push(hold_until("descend (Ctrl)", &[KeyCode::ControlLeft], 30.0, |w| {
        let (agl, _, grounded, _) = ship_state(w);
        grounded || agl < 0.3
    }));
    s.push(wait(3.0));
    s.push(Box::new(|w, c| {
        let (agl, v, grounded, tilt) = ship_state(w);
        check(c, agl < 0.5 && v < 0.5 && tilt < 5.0, format!("landed: support {agl:.2} m above ground, {v:.2} m/s, tilt {tilt:.1} deg, grounded {grounded}"));
        true
    }));
    s.extend(tap_f("stand after landing", false));
    s.push(go_to("helm to the gallery (landed)", |w| anchor(w, "stair_top") - DVec3::Z * 1.0, 0.5));
    s.push(go_to("down the stair (landed)", |w| anchor(w, "stair_foot") + DVec3::Z * 0.6, 0.5));
    super::starter_ship_mech::lower_from_inside(s, "to the stern panel (landed)");
    s.push(go_to("out over the ramp (landed)", |w| {
        let h = w.resource::<StarterShip>().geo.anchor("ramp_hinge");
        h.at + h.forward * (h.size.y + 4.0) - DVec3::Y * h.at.y
    }, 0.6));
    s.push(wait(0.5));
    s.push(expect_outside("on the apron after the flight"));
}
