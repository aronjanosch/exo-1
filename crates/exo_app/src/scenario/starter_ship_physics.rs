//! Starter-ship physics (#367): the trial hull's real colliders probed for floors, holes and walls;
//! a walker standing in the cabin while the ship rolls and yaws hard; runs into the side wall in
//! flight; repeated take-offs and landings that end resting on the feet; a landing with the walker
//! standing; stepping off the ramp onto the ground. Every check polls state, no fixed waits on physics.
use crate::precision::Wide;
use super::starter_ship::{anchor, anchor_or, feet_local, go_to};
use super::*;
use crate::starter_ship::geometry::Kind;
use crate::starter_ship::{hull, StarterShip};
use crate::Layer;
use bevy::ecs::system::SystemState;

pub(super) fn tilt_deg(w: &mut World) -> f64 {
    let f = ship_frame_of(w);
    (f.rot * DVec3::Y).angle_between(planet(w).up(f.origin)).to_degrees()
}

pub(super) fn support_agl(w: &mut World) -> f64 {
    let o = ship_frame_of(w).origin;
    planet(w).above_ground(o)
}

/// Test shortcut, reported: the walker stands at a ship-frame spot in the cabin.
pub(super) fn put_in_cabin(w: &mut World, at: DVec3) {
    let e = ship_e(w);
    let f = ship_frame_of(w);
    let v = ship_vel(w);
    with_player(w, |p| {
        if p.ship.is_none() {
            p.w.change_frame(&Frame::IDENTITY, &f, -v);
            p.ship = Some(e);
        }
        p.seated = false;
        p.w.pos = at + DVec3::Y * 0.05;
        p.w.forward = DVec3::NEG_Z;
        p.w.halt();
    });
}

/// The hull's colliders as the physics world has them: the `hull::survey` grid with Avian rays.
fn collider_truth() -> Step {
    Box::new(|w, c| {
        begin(w, c, "collider truth");
        let geo = w.resource::<StarterShip>().geo.clone();
        let e = ship_e(w);
        let f = ship_frame_of(w);
        // Kinds by collider entity (`hull:<box name>`); anything else of the ship (ramp, leaves) has none.
        let mut kinds = HashMap::new();
        let mut layers_ok = 0;
        let mut layers_bad = Vec::new();
        let mut q = w.query::<(Entity, &ChildOf, &Name, &CollisionLayers)>();
        for (ce, of, name, l) in q.iter(w) {
            if of.parent() != e {
                continue;
            }
            let n = name.as_str().trim_start_matches("hull:");
            if let Some(b) = geo.boxes.iter().find(|b| b.name == n) {
                kinds.insert(ce, b.kind);
                // Hull boxes: Ship layer; hit by the ground, other ships and crates; crew (the walker's
                // move-and-slide mask has Ship) collides through its own filter.
                if l.memberships.has_all(Layer::Ship) && l.filters.has_all([Layer::World, Layer::Crate]) && !l.filters.has_all(Layer::Remote) {
                    layers_ok += 1;
                } else {
                    layers_bad.push(n.to_string());
                }
            }
        }
        let mut st: SystemState<SpatialQuery> = SystemState::new(w);
        let sq = st.get(w).expect("spatial query");
        let filter = SpatialQueryFilter::from_mask(Layer::Ship);
        let cast = |o: DVec3, d: DVec3, max: f64| {
            let dir = Dir3::new((f.rot * d).as_vec3()).ok()?;
            sq.cast_ray(f.to_world(o), dir, max as f32, true, &filter).map(|h| (h.distance.wide(), kinds.get(&h.entity).copied()))
        };
        let s = hull::survey(&geo, cast);
        let n = kinds.len();
        end(w, c, format!("{} boxes in the manifest, {n} hull colliders found; {} points, {} floor, {} headroom, {} blocked, {} walled off, {} hole probes, {} faults", geo.boxes.len(), s.points, s.floor, s.headroom, s.blocked, s.walled_off, s.hole_probes, s.faults.len()));
        for f in s.faults.iter().take(12) {
            println!("  fault: {f}");
        }
        check(c, n == geo.boxes.len() && layers_bad.is_empty(), format!("collider truth: every manifest box is a hull collider on the Ship layer ({layers_ok} ok, bad: {layers_bad:?})"));
        check(c, s.faults.is_empty() && s.headroom as f64 > 0.6 * s.points as f64, format!("collider truth: floors under every deck point, no holes, no invisible floor, walls on the sides ({} faults, standing room {} of {})", s.faults.len(), s.headroom, s.points));
        let com = w.get::<CenterOfMass>(e).map(|m| m.0).unwrap_or_default();
        let mass = w.get::<Mass>(e).map(|m| m.0).unwrap_or_default();
        check(c, com.is_finite() && com.y > 0.5 && com.y < geo.main_deck as f32 + 3.0, format!("centre of mass {com:?} (hull structure), mass {mass:.0} kg (ship type)"));
        true
    })
}

/// Signed roll of the ship against the planet's up, degrees (starboard side up is positive).
fn roll_deg(w: &mut World) -> f64 {
    let f = ship_frame_of(w);
    let up = planet(w).up(f.origin);
    (f.rot * DVec3::X).dot(up).clamp(-1.0, 1.0).asin().to_degrees()
}

/// Test shortcut, reported: the ship level again on its current heading, not turning (the
/// unpiloted ship has no levelling of its own; the scenario's point is the walker, not the autopilot).
fn level_ship() -> Step {
    Box::new(|w, c| {
        let e = ship_e(w);
        let f = ship_frame_of(w);
        let up = planet(w).up(f.origin);
        let nose = f.rot * DVec3::NEG_Z;
        let mut flat = nose - up * nose.dot(up);
        if flat.length_squared() < 1e-6 {
            flat = (f.rot * DVec3::Y) - up * (f.rot * DVec3::Y).dot(up);
        }
        let flat = flat.normalize();
        let rot = DQuat::from_mat3(&bevy::math::DMat3::from_cols(flat.cross(up), up, -flat));
        w.get_mut::<Rotation>(e).unwrap().0 = rot.as_quat();
        w.get_mut::<AngularVelocity>(e).unwrap().0 = Vec3::ZERO;
        with_ship(w, |s| s.test_input = FlightInput::default());
        check(c, true, "level the ship (test shortcut)".into());
        true
    })
}

/// Track the walker every tick for `secs` while the ship does what earlier steps set: still in the
/// cabin, never below its deck, finite. `keys_held` are walking keys (into a wall).
/// With `roll` Some((input, tilt, flip)) the unpiloted test input rolls the ship at `input` until
/// it is `tilt` degrees over (with `flip`: over on the other side than at the start), then lets go
/// and the ship holds that attitude, while `yaw` turns it.
fn hold_aboard(name: &'static str, secs: f64, keys_held: &'static [KeyCode], yaw: f64, roll: Option<(f64, f64, bool)>) -> Step {
    Box::new(move |w, c| {
        if let Some((input, tilt, flip)) = roll {
            let r = roll_deg(w);
            if c.t == 0.0 {
                c.v.insert("roll0", r);
                c.v.insert("rolled", 0.0);
            }
            let side_ok = !flip || r.signum() != c.v["roll0"].signum();
            if side_ok && tilt_deg(w) >= tilt {
                c.v.insert("rolled", 1.0);
            }
            let cmd = if c.v["rolled"] > 0.0 { 0.0 } else { input };
            with_ship(w, |s| s.test_input.roll = cmd);
        }
        if c.t == 0.0 {
            // Facing the bow, A strafes to port and D to starboard, straight at the side walls.
            with_player(w, |p| p.w.forward = DVec3::NEG_Z);
            begin(w, c, name);
            c.v.insert("exits", 0.0);
            c.v.insert("min_y", f64::MAX);
            c.v.insert("max_x", 0.0);
            c.v.insert("max_tilt", 0.0);
            c.v.insert("min_agl", f64::MAX);
            c.v.insert("bad", 0.0);
            c.v.insert("out_of_volumes", 0.0);
            keys(w, keys_held, true);
            with_ship(w, |s| s.test_input.turn = DVec2::new(0.0, yaw));
        }
        let e = ship_e(w);
        let (inside, p, v) = with_player(w, |p| (p.ship == Some(e), p.w.pos, p.w.vel));
        if !inside {
            *c.v.get_mut("exits").unwrap() += 1.0;
        }
        if !(p.is_finite() && v.is_finite()) {
            *c.v.get_mut("bad").unwrap() += 1.0;
        }
        // The walls hold: the feet never get past a volume's side (the frame keeps them 0.3 m longer).
        if inside && !w.get::<crate::ship::CabinShape>(e).is_some_and(|sh| sh.contains(p, 0.05)) {
            *c.v.get_mut("out_of_volumes").unwrap() += 1.0;
        }
        if inside {
            let my = c.v["min_y"].min(p.y);
            c.v.insert("min_y", my);
            let mx = c.v["max_x"].max(p.x.abs());
            c.v.insert("max_x", mx);
        }
        let t = tilt_deg(w);
        let mt = c.v["max_tilt"].max(t);
        c.v.insert("max_tilt", mt);
        let agl = support_agl(w);
        let ma = c.v["min_agl"].min(agl);
        c.v.insert("min_agl", ma);
        if c.t >= secs {
            keys(w, keys_held, false);
            with_ship(w, |s| {
                s.test_input.turn = DVec2::ZERO;
                s.test_input.roll = 0.0;
            });
            let deck = anchor(w, "seat_stand").y;
            let (exits, min_y, max_x, bad) = (c.v["exits"], c.v["min_y"], c.v["max_x"], c.v["bad"]);
            end(w, c, format!("{:.1} s, max tilt {mt:.1} deg, lowest support {ma:.1} m above ground, feet lowest y {min_y:.2} (deck {deck:.2}), widest |x| {max_x:.2}, ticks out of the cabin {exits:.0}", c.t));
            let out = c.v["out_of_volumes"];
            check(c, exits == 0.0 && bad == 0.0 && out == 0.0 && min_y > deck - 0.1, format!("{name}: walker stays in the cabin on its deck (exits {exits:.0}, feet outside every volume {out:.0} ticks, lowest feet {min_y:.2}, widest {max_x:.2} m, non-finite {bad:.0})"));
            if roll.is_some() {
                check(c, mt >= 30.0 && ma > 5.0, format!("{name}: the ship rolled hard ({mt:.1} deg) and stayed clear of the ground ({ma:.1} m)"));
            }
            return true;
        }
        false
    })
}

pub(super) fn tap_f_until(name: &'static str, want_seated: bool) -> Vec<Step> {
    vec![
        Box::new(|w, _| {
            tap(w, KeyCode::KeyF);
            true
        }),
        Box::new(move |w, c| {
            let seated = with_player(w, |p| p.seated);
            if seated == want_seated || c.t > 1.0 {
                check(c, seated == want_seated, format!("{name}: seated {seated}"));
                if want_seated {
                    with_ship(w, |s| s.sc.modes.grav_comp = true);
                }
                return true;
            }
            false
        }),
    ]
}

/// Space until `agl` m above the ground.
fn lift(name: &'static str, agl: f64) -> Step {
    hold_until(name, &[KeyCode::Space], 8.0, move |w| support_agl(w) > agl)
}

/// Lower the ship until it rests: Ctrl held by the pilot, or (nobody seated) the unpiloted test
/// input pushing down. Done when the hull reports contact and the ship is still, then checked:
/// resting on the feet, grounded, level, touchdown speed finite and small.
fn touch_down(name: &'static str, piloted: bool) -> Step {
    Box::new(move |w, c| {
        if c.t == 0.0 {
            begin(w, c, name);
            c.v.insert("touch_v", f64::NAN);
            c.v.remove("touch_t");
            c.v.remove("contact_t");
            c.p.remove("still_from");
            if piloted {
                keys(w, &[KeyCode::ControlLeft], true);
            } else {
                with_ship(w, |s| s.test_input.thrust = DVec3::new(0.0, -1.0, 0.0));
            }
        }
        let contact = with_ship(w, |s| s.grounded);
        if contact {
            c.v.insert("contact_t", c.t);
        }
        // In contact within the last half second (a resting hold may drop the contact for a tick).
        let grounded = c.v.get("contact_t").is_some_and(|t| c.t - t < 0.5);
        let v = ship_vel(w).length();
        if contact && c.v["touch_v"].is_nan() {
            c.v.insert("touch_v", v);
            // Down thrust off at contact: the ground rules settle the ship (a held key is the same, it
            // only adds the settle push).
            if !piloted {
                with_ship(w, |s| s.test_input.thrust = DVec3::ZERO);
            }
        }
        if contact && !c.v.contains_key("touch_t") {
            c.v.insert("touch_t", c.t);
        }
        // Settled: 3 s after the first touch (the ground rules' settle takes 0.3 s). Still is how far
        // it moves over the last half second: a single tick's velocity carries contact noise, up to
        // 0.13 m/s on a ship that stands still (#397).
        let since = c.v.get("touch_t").map_or(0.0, |t| c.t - t);
        let here = ship_frame_of(w).origin;
        if since > 2.5 && !c.p.contains_key("still_from") {
            c.p.insert("still_from", here);
        }
        let settled = since > 3.0;
        if settled || c.t > 40.0 {
            keys(w, &[KeyCode::ControlLeft], false);
            with_ship(w, |s| s.test_input.thrust = DVec3::ZERO);
            let moved = c.p.get("still_from").map_or(f64::NAN, |p| p.distance(here));
            let (agl, tilt, tv) = (support_agl(w), tilt_deg(w), c.v["touch_v"]);
            end(w, c, format!("{:.1} s, now {v:.3} m/s, touchdown at {tv:.2} m/s, support {agl:.3} m above ground, tilt {tilt:.2} deg, grounded {grounded}", c.t));
            check(c, grounded && moved < 0.02 && agl.abs() < 0.08 && tilt < 2.0 && tv.is_finite() && tv < 6.0, format!("{name}: rests on its feet (grounded {grounded}, moved {:.1} mm in 0.5 s, support {agl:.3} m, tilt {tilt:.2} deg, touchdown {tv:.2} m/s)", moved * 1e3));
            return true;
        }
        false
    })
}

/// After a landing: the ship stays put with nobody at the controls (grounded, no creep).
fn stays_landed(name: &'static str) -> Step {
    Box::new(move |w, c| {
        if c.t == 0.0 {
            c.p.insert("rest", ship_frame_of(w).origin);
        }
        if c.t < 2.0 {
            return false;
        }
        let d = ship_frame_of(w).origin.distance(c.p["rest"]);
        let grounded = with_ship(w, |s| s.grounded);
        check(c, d < 0.02, format!("{name}: {:.1} mm moved in 2 s, grounded {grounded}", d * 1000.0));
        true
    })
}

/// Walk out of the ramp onto the ground and catch the frame change: the walker's world velocity
/// right after leaving the cabin must be finite and a walking speed (no fling).
fn step_off(name: &'static str) -> Step {
    Box::new(move |w, c| {
        let f = ship_frame_of(w);
        let h = w.resource::<StarterShip>().geo.anchor("ramp_hinge");
        let target = h.at + h.forward * (h.size.y + 4.0) - DVec3::Y * h.at.y;
        if c.t == 0.0 {
            begin(w, c, name);
            c.v.insert("exit_v", f64::NAN);
            c.v.insert("was_in", 1.0);
        }
        face_towards(w, f.to_world(target + DVec3::Y));
        keys(w, &[KeyCode::KeyW], true);
        let (inside, vel) = with_player(w, |p| (p.ship.is_some(), p.w.vel));
        if c.v["was_in"] > 0.0 && !inside && c.v["exit_v"].is_nan() {
            c.v.insert("exit_v", vel.length());
        }
        c.v.insert("was_in", inside as u8 as f64);
        let p = feet_local(w);
        let d = DVec2::new(p.x - target.x, p.z - target.z).length();
        if d < 0.6 || c.t > 15.0 {
            keys(w, &[KeyCode::KeyW], false);
            let ev = c.v["exit_v"];
            let agl = planet(w).above_ground(player_world(w));
            end(w, c, format!("{:.1} s, left the cabin at {ev:.2} m/s (world), {agl:.2} m above ground, {d:.2} m from target", c.t));
            check(c, !inside && ev.is_finite() && ev < 8.0 && agl < 0.5, format!("{name}: stepped off at {ev:.2} m/s, out of the cabin, on the ground ({agl:.2} m)"));
            return true;
        }
        false
    })
}

pub(super) fn physics_steps(s: &mut Vec<Step>) {
    s.push(collider_truth());
    // Aboard by test shortcut (the route scenario walks it): the helm.
    s.push(Box::new(|w, c| {
        let at = anchor(w, "seat_stand");
        put_in_cabin(w, at);
        check(c, true, "board: walker put at the helm (test shortcut)".into());
        true
    }));
    s.push(wait(0.3));
    s.extend(tap_f_until("sit", true));
    s.push(lift("lift off", 30.0));
    s.push(wait(1.0));
    s.extend(tap_f_until("stand in flight", false));
    s.push(go_to("helm to the bridge portal (flying)", |w| anchor_or(w, "bridge_portal", "seat_stand"), 0.6));
    s.push(go_to("helm to the mess (flying)", |w| anchor(w, "mess"), 0.7));
    // Hard roll and yaw with the walker standing, then running into the port wall at the window.
    s.push(hold_aboard("rolling to 45 deg and yawing, standing", 4.0, &[], 0.8, Some((0.3, 45.0, false))));
    s.push(hold_aboard("rolled the other way, running into the port wall", 4.0, &[KeyCode::KeyA, KeyCode::ShiftLeft], -0.6, Some((-0.3, 50.0, true))));
    s.push(level_ship());
    s.push(hold_aboard("level, running into the starboard wall", 3.0, &[KeyCode::KeyD, KeyCode::ShiftLeft], 0.0, None));
    // The deck link while the ship turns.
    s.push(Box::new(|w, _| {
        with_ship(w, |s| s.test_input.turn = DVec2::new(0.0, 0.4));
        true
    }));
    s.push(go_to("mess to the main deck (turning)", |w| anchor_or(w, "bridge_portal", "mess") + DVec3::Z * 3.0, 0.6));
    s.push(go_to("mess to stair top (turning)", |w| anchor(w, "stair_top"), 0.5));
    s.push(go_to("down the stair (turning)", |w| anchor(w, "stair_foot") + DVec3::Z * 0.6, 0.5));
    s.push(go_to("up the stair (turning)", |w| anchor(w, "stair_top"), 0.5));
    s.push(Box::new(|w, _| {
        with_ship(w, |s| s.test_input.turn = DVec2::ZERO);
        true
    }));
    s.push(level_ship());
    s.push(go_to("to the bridge portal", |w| anchor_or(w, "bridge_portal", "seat_stand"), 0.6));
    s.push(go_to("to the helm", |w| anchor(w, "seat_stand"), 0.4));
    s.extend(tap_f_until("reseat", true));
    s.push(touch_down("landing 1", true));
    s.push(stays_landed("landed 1"));
    for (lift_name, land_name, rest_name) in [("lift 2", "landing 2", "landed 2"), ("lift 3", "landing 3", "landed 3")] {
        s.push(lift(lift_name, 15.0));
        s.push(wait(1.0));
        s.push(touch_down(land_name, true));
        s.push(stays_landed(rest_name));
    }
    // A landing with the walker standing in the cabin (nobody seated).
    s.push(lift("lift 4", 12.0));
    s.push(wait(1.0));
    s.extend(tap_f_until("stand for the standing landing", false));
    s.push(go_to("helm to the bridge portal", |w| anchor_or(w, "bridge_portal", "seat_stand"), 0.6));
    s.push(go_to("helm to the mess", |w| anchor(w, "mess"), 0.7));
    s.push(Box::new(|w, c| {
        c.p.insert("feet0", feet_local(w));
        true
    }));
    s.push(touch_down("landing 4 (walker standing)", false));
    s.push(Box::new(|w, c| {
        let p = feet_local(w);
        let deck = anchor(w, "mess").y;
        let inside = with_player(w, |p| p.ship.is_some());
        check(c, inside && (p.y - deck).abs() < 0.1, format!("standing landing: walker on the deck (feet y {:.2}, deck {deck:.2}, in cabin {inside})", p.y));
        true
    }));
    s.push(stays_landed("landed 4"));
    // Out the way a player goes: stair, bay, ramp, ground.
    s.push(go_to("mess to the main deck", |w| anchor_or(w, "bridge_portal", "mess") + DVec3::Z * 3.0, 0.6));
    s.push(go_to("mess to stair top", |w| anchor(w, "stair_top") - DVec3::Z * 1.0, 0.5));
    s.push(go_to("down the stair", |w| anchor(w, "stair_foot") + DVec3::Z * 0.6, 0.5));
    // The ramp is closed (#368): lower it from the stern panel.
    super::starter_ship_mech::lower_from_inside(s, "to the stern panel (landed)");
    s.push(go_to("bay to the ramp head", |w| {
        let h = w.resource::<StarterShip>().geo.anchor("ramp_hinge");
        h.at - h.forward * 1.0
    }, 0.5));
    s.push(step_off("down the ramp onto the ground"));
    s.push(Box::new(|w, c| {
        let k = w.resource::<StarterShip>().geo.boxes.iter().filter(|b| b.kind == Kind::Foot).count();
        check(c, k >= 3, format!("the hull stands on {k} feet"));
        true
    }));
}
