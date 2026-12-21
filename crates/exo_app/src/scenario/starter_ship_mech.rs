//! The starter ship's ramp and service door (#368) driven through `Controls`: F on the physical
//! controls, spam, reversal, obstruction by the walker and a crate, the lift-off interlock, the
//! door from both sides. Also the ramp legs the route scenario (`starter_ship`) uses.
use super::starter_ship::{anchor, feet_local, go_to};
use super::*;
use crate::interact::Usable;
use crate::starter_ship::mechanisms::{Mechanism, Mechanisms, Which, DOOR_TRAVEL_S, HOLD_NOTICE_KEY, RAMP_TRAVEL_S};
use crate::cargo::crate_world;
use crate::starter_ship::StarterShip;
use device_core::leaf::Motion;

fn mechs(w: &World) -> Mechanisms {
    *w.resource::<Mechanisms>()
}

fn mech(w: &World, which: Which) -> Mechanism {
    let m = mechs(w);
    let e = match which {
        Which::Ramp => m.ramp,
        Which::Door => m.door,
    };
    w.get::<Mechanism>(e.expect("mechanism spawned")).unwrap().clone()
}

fn with_mech<R>(w: &mut World, which: Which, f: impl FnOnce(&mut Mechanism) -> R) -> R {
    let m = mechs(w);
    let e = match which {
        Which::Ramp => m.ramp,
        Which::Door => m.door,
    };
    f(&mut w.get_mut::<Mechanism>(e.unwrap()).unwrap())
}

type Pick = fn(&Mechanisms) -> Option<Entity>;

/// Turn the view (heading and pitch) onto a control.
fn aim_at_control(w: &mut World, pick: Pick) -> Option<Usable> {
    let e = pick(&mechs(w))?;
    let u = w.get::<Usable>(e)?.clone();
    let f = ship_frame_of(w);
    let target = f.to_world(u.at);
    face_towards(w, target);
    with_player(w, |p| {
        let eye = p.world_pos(f) + p.world_up(f) * crate::walker::EYE_HEIGHT;
        let d = (target - eye).normalize();
        p.pitch = d.dot(p.world_up(f)).clamp(-1.0, 1.0).asin();
    });
    Some(u)
}

/// Aim at a control and press F once.
pub(crate) fn press(name: &'static str, pick: Pick) -> Step {
    Box::new(move |w, c| {
        let u = aim_at_control(w, pick);
        check(c, u.as_ref().is_some_and(|u| u.blocked.is_none()), format!("{name}: control free ({:?})", u.map(|u| (u.verb, u.blocked))));
        tap(w, KeyCode::KeyF);
        true
    })
}

/// Poll until the leaf is in `want` (or the limit passes).
pub(crate) fn wait_leaf(name: &'static str, which: Which, want: Motion, limit: f64) -> Step {
    Box::new(move |w, c| {
        let m = mech(w, which);
        let ok = m.leaf.motion() == want;
        if ok || c.t >= limit {
            check(c, ok, format!("{name}: {:?} after {:.1} s (want {want:?}), position {:.2}", m.leaf.motion(), c.t, m.leaf.pos()));
            return true;
        }
        false
    })
}

/// On the ground in front of the stern panel (#376: on the hull, face aft), 0.8 m back.
fn post_stand(w: &World) -> DVec3 {
    let a = anchor(w, "ramp_control_outside");
    DVec3::new(a.x - 0.15, 0.0, a.z + 0.8)
}

fn panel_stand(w: &World) -> DVec3 {
    anchor(w, "ramp_control_inside") + DVec3::new(-0.2, -1.2, -0.95)
}

/// From the apron: walk to the outside panel on the stern, lower the ramp, wait for it.
pub(crate) fn lower_from_outside(s: &mut Vec<Step>, tag: &'static str) {
    s.push(go_to(tag, post_stand, 0.4));
    s.push(press("stern panel (outside): lower", |m| m.ramp_outside));
    s.push(wait_leaf("ramp lowered from outside", Which::Ramp, Motion::Open, RAMP_TRAVEL_S + 2.0));
}

/// From the cargo bay: walk to the stern panel, raise the ramp, wait until it is closed.
pub(crate) fn close_from_inside(s: &mut Vec<Step>, tag: &'static str) {
    s.push(go_to(tag, panel_stand, 0.4));
    s.push(press("stern panel: raise", |m| m.ramp_inside));
    s.push(wait_leaf("ramp closed from inside", Which::Ramp, Motion::Closed, RAMP_TRAVEL_S + 2.0));
}

/// From the cargo bay after landing: lower the ramp from the stern panel.
pub(crate) fn lower_from_inside(s: &mut Vec<Step>, tag: &'static str) {
    s.push(go_to(tag, panel_stand, 0.4));
    s.push(press("stern panel: lower", |m| m.ramp_inside));
    s.push(wait_leaf("ramp lowered from inside", Which::Ramp, Motion::Open, RAMP_TRAVEL_S + 2.0));
}

fn ramp_point(w: &World, out: f64) -> DVec3 {
    let h = w.resource::<StarterShip>().geo.anchor("ramp_hinge");
    let drop = w.resource::<StarterShip>().geo.anchor("ramp_lowered_deg").at.x.to_radians();
    h.at + h.forward * (out * drop.cos()) - DVec3::Y * (out * drop.sin())
}

fn crate_count(w: &mut World) -> usize {
    w.query::<&crate::cargo::Crate>().iter(w).filter(|c| !c.item).count()
}

/// Walk forward (W) for `secs` without turning.
fn push_on(name: &'static str, secs: f64) -> Step {
    Box::new(move |w, c| {
        if c.t == 0.0 {
            begin(w, c, name);
        }
        keys(w, &[KeyCode::KeyW], true);
        if c.t >= secs {
            keys(w, &[KeyCode::KeyW], false);
            let p = feet_local(w);
            end(w, c, format!("feet {:.2} {:.2} {:.2} (ship)", p.x, p.y, p.z));
            return true;
        }
        false
    })
}

fn notice_shown(w: &World, key: &str) -> bool {
    w.resource::<crate::gameplay::Gameplay>().shown.iter().any(|l| l.key == key)
}

fn case_e(c: &Ctx) -> Entity {
    Entity::from_bits(c.v["crate_e"] as u64)
}

/// Ship-space centre of the test case.
fn case_local(w: &mut World, c: &Ctx) -> DVec3 {
    let f = ship_frame_of(w);
    let cr = w.get::<crate::cargo::Crate>(case_e(c)).unwrap();
    let (p, _) = crate_world(cr, &f);
    f.to_local(p)
}

/// Walk to the case, pick it up (F), walk it to `to` (ship space, via the ramp), set it down.
fn carry(s: &mut Vec<Step>, name: &'static str, to: fn(&World) -> DVec3, aboard: bool) {
    s.push(Box::new(move |w, c| {
        // Stand 1.3 m from the case on the side towards the ramp's middle line.
        let at = case_local(w, c);
        let dir = DVec3::new(-at.x, 0.0, 0.0).normalize_or(DVec3::Z) * 0.3 + DVec3::new(0.0, 0.0, if aboard { 1.0 } else { -1.0 });
        c.p.insert("case_stand", at + dir.normalize() * 1.3);
        true
    }));
    s.push(Box::new(move |w, c| {
        // go_to reads its target from the world: park it in a resource-free way via the ctx copy.
        let t = c.p["case_stand"];
        w.insert_resource(CaseStand(t));
        true
    }));
    s.push(go_to(name, |w| w.resource::<CaseStand>().0, 0.3));
    s.push(Box::new(|w, c| {
        let f = ship_frame_of(w);
        let at = case_local(w, c);
        let target = f.to_world(at);
        face_towards(w, target);
        with_player(w, |p| {
            let eye = p.world_pos(f) + p.world_up(f) * crate::walker::EYE_HEIGHT;
            p.pitch = (target - eye).normalize().dot(p.world_up(f)).clamp(-1.0, 1.0).asin();
        });
        tap(w, KeyCode::KeyF);
        true
    }));
    s.push(wait(0.5));
    s.push(Box::new(move |w, c| {
        let held = w.resource::<crate::grab::Grab>().held.map(|h| h.crate_e);
        check(c, held == Some(case_e(c)), format!("{name}: case in the hands ({held:?})"));
        true
    }));
    s.push(go_to(name, move |w| if aboard { ramp_point(w, 4.4) - DVec3::Y * ramp_point(w, 4.4).y } else { anchor(w, "ramp_hinge") - DVec3::Z * 1.5 }, 0.5));
    if aboard {
        s.push(go_to(name, |w| anchor(w, "ramp_hinge") - DVec3::Z * 1.5, 0.5));
    }
    s.push(go_to(name, to, 0.5));
    s.push(Box::new(|w, _| {
        tap(w, KeyCode::KeyF);
        true
    }));
    s.push(wait(1.5));
    s.push(Box::new(move |w, c| {
        let held = w.resource::<crate::grab::Grab>().held.is_some();
        let p = case_local(w, c);
        let in_ship = w.get::<crate::cargo::Crate>(case_e(c)).unwrap().ship.is_some();
        let n = crate_count(w);
        check(c, !held && in_ship == aboard && p.is_finite() && n as f64 == c.v["crates"], format!("{name}: set down at {:.2} {:.2} {:.2} (ship), aboard {in_ship}, {n} crates", p.x, p.y, p.z));
        true
    }));
}

#[derive(Resource)]
struct CaseStand(DVec3);

/// Turn the view onto a ship-space point (window runs: then a screenshot).
fn look(at: fn(&World) -> DVec3) -> Step {
    Box::new(move |w, _| {
        let f = ship_frame_of(w);
        let t = f.to_world(at(w));
        face_towards(w, t);
        with_player(w, |p| {
            let eye = p.world_pos(f) + p.world_up(f) * crate::walker::EYE_HEIGHT;
            p.pitch = (t - eye).normalize().dot(p.world_up(f)).clamp(-1.0, 1.0).asin();
        });
        true
    })
}

fn ramp_mid(w: &World) -> DVec3 {
    ramp_point(w, 1.2) + DVec3::Y * 0.8
}

/// `shots_only`: stop after the door's pictures (window review runs must fit 25 min on the NAS).
pub(super) fn steps(s: &mut Vec<Step>, shot: &dyn Fn(&'static str) -> Step, shots_only: bool) {
    let look_shot = |s: &mut Vec<Step>, at: fn(&World) -> DVec3, tag: &'static str| {
        s.push(look(at));
        s.push(wait(0.15));
        s.push(shot(tag));
        // Hold the view: a software-rendered frame lags several ticks behind the script.
        s.push(look(at));
        s.push(wait(0.6));
    };
    s.push(Box::new(|w, c| {
        let (r, d) = (mech(w, Which::Ramp), mech(w, Which::Door));
        let n = crate_count(w);
        c.v.insert("crates", n as f64);
        check(c, r.leaf.is_closed() && d.leaf.is_closed(), format!("spawn: ramp {:?}, door {:?}, {n} crates", r.leaf.motion(), d.leaf.motion()));
        true
    }));
    look_shot(s, ramp_mid, "ramp-closed-apron");
    // Spam F at the post: five presses on five ticks end in a valid state, no jump.
    s.push(go_to("apron to the outside stern panel", post_stand, 0.4));
    s.push(Box::new(|w, c| {
        aim_at_control(w, |m| m.ramp_outside);
        tap(w, KeyCode::KeyF);
        let k = c.v.entry("spam").or_insert(0.0);
        *k += 1.0;
        if *k >= 5.0 {
            c.v.remove("spam");
            return true;
        }
        false
    }));
    s.push(wait(0.5));
    s.push(Box::new(|w, c| {
        let r = mech(w, Which::Ramp);
        let p = r.leaf.pos();
        check(c, p.is_finite() && (0.0..=0.2).contains(&p) && r.leaf.motion() == Motion::Opening, format!("spam F x5: {:?} at {p:.3}", r.leaf.motion()));
        true
    }));
    // Reverse mid-motion, then retry.
    s.push(Box::new(|w, c| mech(w, Which::Ramp).leaf.pos() > 0.45 || c.t > 5.0));
    look_shot(s, ramp_mid, "ramp-half");
    s.push(Box::new(|w, c| {
        c.v.insert("pre_reverse", mech(w, Which::Ramp).leaf.pos());
        true
    }));
    s.push(press("reverse mid-motion", |m| m.ramp_outside));
    s.push(wait(0.6));
    s.push(Box::new(|w, c| {
        let r = mech(w, Which::Ramp);
        check(c, r.leaf.motion() == Motion::Closing && r.leaf.pos() < c.v["pre_reverse"] - 0.1, format!("reversed: {:?} at {:.2}", r.leaf.motion(), r.leaf.pos()));
        true
    }));
    s.push(press("retry mid-motion", |m| m.ramp_outside));
    s.push(wait_leaf("lowered after retry", Which::Ramp, Motion::Open, RAMP_TRAVEL_S + 1.0));
    look_shot(s, ramp_mid, "ramp-lowered");
    // Up the ramp on foot to its middle; a crewmate at the post raises it: it must reopen.
    // From the foot: the leaf's sides stand up to 1.2 m above the apron.
    s.push(go_to("to the ramp foot", |w| ramp_point(w, 4.3) - DVec3::Y * ramp_point(w, 4.3).y, 0.5));
    s.push(go_to("onto the ramp", |w| ramp_point(w, 1.6), 0.5));
    s.push(wait(0.5));
    s.push(Box::new(|w, c| {
        let p = feet_local(w);
        c.p.insert("on_ramp", p);
        let grounded = with_player(w, |p| p.w.grounded);
        check(c, p.y > 0.3 && p.y < 1.0 && grounded, format!("standing on the lowered ramp: feet y {:.2}, grounded {grounded}", p.y));
        with_mech(w, Which::Ramp, |m| m.leaf.toggle(true)).ok();
        true
    }));
    s.push(wait(1.5));
    s.push(Box::new(|w, c| {
        let r = mech(w, Which::Ramp);
        let p = feet_local(w);
        let moved = p.distance(c.p["on_ramp"]);
        let inside = r.geom.distance(r.leaf.pos(), p + DVec3::Y * 0.36);
        check(c, r.leaf.pos() > 0.97 && matches!(r.last, Some(device_core::leaf::Event::Opened | device_core::leaf::Event::Reversed)), format!("raise with the walker on it: {:?} at {:.3}, last {:?}", r.leaf.motion(), r.leaf.pos(), r.last));
        check(c, moved < 0.1 && inside > 0.0, format!("walker not pushed or crushed: moved {moved:.3} m, leaf distance {inside:.2} m"));
        true
    }));
    s.push(go_to("down the ramp on foot", |w| ramp_point(w, 5.0) - DVec3::Y * ramp_point(w, 5.0).y, 0.5));
    s.push(go_to("back onto the apron", |w| ramp_point(w, 9.0) - DVec3::Y * ramp_point(w, 9.0).y + DVec3::X * 2.5, 0.6));
    look_shot(s, ramp_mid, "ramp-lowered-apron");
    // A crate on the leaf: raising reopens, the crate stays one and in place.
    s.push(Box::new(|w, c| {
        let f = ship_frame_of(w);
        let at = f.to_world(ramp_point(w, 2.2) + DVec3::new(-0.6, 0.5, 0.0));
        let medium = w.resource::<crate::cargo::Crates>().0.sizes.iter().position(|z| z.name == "medium");
        let mut q = w.query::<(Entity, &mut crate::cargo::Crate)>();
        let Some((e, mut cr)) = q.iter_mut(w).find(|(_, c)| !c.item && c.ship.is_none() && Some(c.size) == medium) else {
            check(c, false, "a crate to put on the ramp".into());
            return true;
        };
        cr.body.pos = at;
        cr.body.vel = DVec3::ZERO;
        c.v.insert("crate_e", e.to_bits() as f64);
        true
    }));
    s.push(wait(2.0));
    s.push(Box::new(|w, c| {
        let e = Entity::from_bits(c.v["crate_e"] as u64);
        let f = ship_frame_of(w);
        let p = f.to_local(w.get::<crate::cargo::Crate>(e).unwrap().body.pos);
        c.p.insert("crate_at", p);
        with_mech(w, Which::Ramp, |m| m.leaf.toggle(true)).ok();
        true
    }));
    s.push(wait(1.5));
    s.push(Box::new(|w, c| {
        let e = Entity::from_bits(c.v["crate_e"] as u64);
        let f = ship_frame_of(w);
        let p = f.to_local(w.get::<crate::cargo::Crate>(e).unwrap().body.pos);
        let r = mech(w, Which::Ramp);
        let n = crate_count(w);
        check(c, r.leaf.pos() > 0.97, format!("raise with a crate on it: {:?} at {:.3}", r.leaf.motion(), r.leaf.pos()));
        check(c, p.is_finite() && p.distance(c.p["crate_at"]) < 0.3 && n as f64 == c.v["crates"], format!("crate kept: moved {:.2} m, {n} crates", p.distance(c.p["crate_at"])));
        // Back to the apron, out of the way.
        let at = f.to_world(anchor(w, "case_medium") + DVec3::new(-2.0, 0.6, 0.0));
        let mut cr = w.get_mut::<crate::cargo::Crate>(e).unwrap();
        cr.body.pos = at;
        cr.body.vel = DVec3::ZERO;
        true
    }));
    s.push(wait(1.5));
    // The 1 m case carried up the ramp into the bay.
    carry(s, "case: up the ramp", |w| anchor(w, "cargo_bay") + DVec3::new(-1.8, 0.0, 1.0), true);
    // And straight back down: a loose case in a flying cabin is the cargo lane's (#371), so the
    // carry legs stay on the ground.
    carry(s, "case: down the ramp", |w| ramp_point(w, 7.0) - DVec3::Y * ramp_point(w, 7.0).y + DVec3::X * 2.5, false);
    // Aboard with the ramp down; the pilot may not lift off.
    s.push(go_to("to the ramp foot (2)", |w| ramp_point(w, 4.3) - DVec3::Y * ramp_point(w, 4.3).y, 0.5));
    s.push(go_to("up the ramp into the bay", |w| anchor(w, "cargo_bay") + DVec3::Z * 3.0, 0.6));
    s.push(go_to("bay to stair foot", |w| anchor(w, "stair_foot"), 0.5));
    s.push(go_to("up the stair", |w| anchor(w, "stair_top"), 0.5));
    s.push(go_to("to the helm", |w| anchor(w, "seat_stand"), 0.4));
    s.extend(sit());
    // 4.5 s: the pilot's notice repeats after 4 s of pushing, so the picture shows it.
    s.push(hold_until("lift off with the ramp down (Space)", &[KeyCode::Space], 4.5, |_| false));
    s.push(shot("takeoff-refused"));
    s.push(wait(0.6));
    s.push(Box::new(|w, c| {
        let agl = planet(w).above_ground(ship_frame_of(w).origin);
        let shown = notice_shown(w, HOLD_NOTICE_KEY);
        check(c, agl < 0.5 && shown, format!("take-off refused while the ramp is down: support {agl:.2} m above ground, notice shown {shown}"));
        tap(w, KeyCode::KeyF);
        true
    }));
    s.push(wait(0.3));
    s.push(go_to("helm to the gallery", |w| anchor(w, "stair_top") - DVec3::Z * 1.0, 0.5));
    s.push(go_to("down the stair", |w| anchor(w, "stair_foot") + DVec3::Z * 0.6, 0.5));
    close_from_inside(s, "to the stern panel");
    look_shot(s, |w| anchor(w, "ramp_hinge") + DVec3::Y * 1.5, "ramp-closed-inside");
    // Service door: from the bay side.
    s.push(go_to("bay, clear of the stair", |w| anchor(w, "cargo_bay"), 0.6));
    s.push(go_to("to the service door (aft side)", |w| anchor(w, "door_service") + DVec3::new(0.5, 0.0, 1.2), 0.3));
    s.push(push_on("walk into the closed door", 1.5));
    s.push(Box::new(|w, c| {
        let z = feet_local(w).z;
        let door = anchor(w, "door_service").z;
        check(c, z > door + 0.3, format!("closed door holds: feet z {z:.2}, door z {door:.2}"));
        true
    }));
    s.push(go_to("back from the door", |w| anchor(w, "door_service") + DVec3::new(0.5, 0.0, 1.2), 0.3));
    s.push(press("door panel (aft): open", |m| m.door_aft));
    s.push(wait_leaf("door open", Which::Door, Motion::Open, DOOR_TRAVEL_S + 1.0));
    look_shot(s, |w| anchor(w, "door_service") + DVec3::Y * 1.2, "door-open");
    s.push(go_to("through the door forward", |w| anchor(w, "reactor_service"), 0.4));
    s.push(Box::new(|w, c| {
        let z = feet_local(w).z;
        check(c, z < anchor(w, "door_service").z - 1.0, format!("through the doorway forward: feet z {z:.2}"));
        true
    }));
    s.push(go_to("to the door panel (fwd side)", |w| anchor(w, "door_service") + DVec3::new(0.4, 0.0, -1.1), 0.3));
    s.push(press("door panel (fwd): close", |m| m.door_fwd));
    s.push(wait_leaf("door closed from the forward side", Which::Door, Motion::Closed, DOOR_TRAVEL_S + 1.0));
    look_shot(s, |w| anchor(w, "door_service") + DVec3::Y * 1.2, "door-closed");
    if shots_only {
        // The last picture is written a few slow frames later.
        s.push(wait(3.0));
        return;
    }
    s.push(press("door panel (fwd): open", |m| m.door_fwd));
    s.push(wait_leaf("door open from the forward side", Which::Door, Motion::Open, DOOR_TRAVEL_S + 1.0));
    s.push(go_to("into the doorway", |w| anchor(w, "door_service") + DVec3::Y * 0.0, 0.15));
    s.push(Box::new(|w, c| {
        c.p.insert("in_door", feet_local(w));
        with_mech(w, Which::Door, |m| m.leaf.toggle(true)).ok();
        true
    }));
    s.push(wait(1.5));
    s.push(Box::new(|w, c| {
        let d = mech(w, Which::Door);
        let moved = feet_local(w).distance(c.p["in_door"]);
        check(c, d.leaf.pos() > 0.97 && moved < 0.1, format!("door closing on the walker reopens: {:?} at {:.2}, last {:?}, walker moved {moved:.3} m", d.leaf.motion(), d.leaf.pos(), d.last));
        true
    }));
    s.push(go_to("back through the door aft", |w| anchor(w, "door_service") + DVec3::new(0.0, 0.0, 1.5), 0.4));
    s.push(Box::new(|w, c| {
        let z = feet_local(w).z;
        check(c, z > anchor(w, "door_service").z + 1.0, format!("through the doorway aft: feet z {z:.2}"));
        true
    }));
    s.push(press("door panel (aft): close", |m| m.door_aft));
    s.push(wait_leaf("door closed (unblocked)", Which::Door, Motion::Closed, DOOR_TRAVEL_S + 1.0));
    // Powerless fixture: the panels go dead, the manual release still opens and shuts the door.
    s.push(Box::new(|w, c| {
        with_mech(w, Which::Door, |m| m.powered = false);
        c.t >= 0.1
    }));
    s.push(Box::new(|w, c| {
        let e = mechs(w).door_aft.unwrap();
        let blocked = w.get::<Usable>(e).unwrap().blocked.clone();
        check(c, blocked.is_some(), format!("powerless: door panel blocked ({blocked:?})"));
        true
    }));
    s.push(press("manual release: open", |m| m.door_release));
    s.push(wait_leaf("door open by hand", Which::Door, Motion::Open, DOOR_TRAVEL_S + 1.0));
    s.push(press("manual release: shut", |m| m.door_release));
    s.push(wait_leaf("door shut by hand", Which::Door, Motion::Closed, DOOR_TRAVEL_S + 1.0));
    s.push(Box::new(|w, _| {
        with_mech(w, Which::Door, |m| m.powered = true);
        true
    }));
    // Lift off with the ramp closed: the interlock is off, the panel refuses lowering in flight.
    s.push(go_to("bay to stair foot (2)", |w| anchor(w, "stair_foot"), 0.5));
    s.push(go_to("up the stair (2)", |w| anchor(w, "stair_top"), 0.5));
    s.push(go_to("to the helm (2)", |w| anchor(w, "seat_stand"), 0.4));
    s.extend(sit());
    s.push(hold_until("lift off, ramp closed (Space)", &[KeyCode::Space], 8.0, |w| planet(w).above_ground(ship_frame_of(w).origin) > 6.0));
    s.push(Box::new(|w, c| {
        let agl = planet(w).above_ground(ship_frame_of(w).origin);
        let e = mechs(w).ramp_inside.unwrap();
        let blocked = w.get::<Usable>(e).unwrap().blocked.clone();
        let refused = with_mech(w, Which::Ramp, |m| m.leaf.toggle(false).is_err());
        let closed = mech(w, Which::Ramp).leaf.is_closed();
        check(c, agl > 4.0 && closed && blocked.is_some() && refused, format!("airborne {agl:.1} m: stern closed {closed}, ramp panel blocked {blocked:?}, lowering refused {refused}"));
        true
    }));
    s.push(hold_until("descend (Ctrl)", &[KeyCode::ControlLeft], 30.0, |w| {
        let s = w.query::<&Ship>().iter(w).next().map(|s| s.grounded).unwrap_or(false);
        s || planet(w).above_ground(ship_frame_of(w).origin) < 0.3
    }));
    s.push(wait(3.0));
    s.extend(super::starter_ship::tap_f("stand after landing", false));
    s.push(go_to("helm to the gallery (landed)", |w| anchor(w, "stair_top") - DVec3::Z * 1.0, 0.5));
    s.push(go_to("down the stair (landed)", |w| anchor(w, "stair_foot") + DVec3::Z * 0.6, 0.5));
    lower_from_inside(s, "to the stern panel (landed)");
    s.push(go_to("to the ramp head (landed)", |w| anchor(w, "ramp_hinge") - DVec3::Z * 0.8, 0.5));
    s.push(go_to("down the ramp to the apron", |w| ramp_point(w, 8.0) - DVec3::Y * ramp_point(w, 8.0).y, 0.6));
    s.push(wait(0.5));
    s.push(Box::new(|w, c| {
        let n = crate_count(w);
        let inside = with_player(w, |p| p.ship.is_some());
        check(c, !inside && n as f64 == c.v["crates"], format!("out on the apron after landing: in cabin {inside}, {n} crates"));
        true
    }));
}

/// Window review: the refused lift-off as the seated pilot sees it (short, fits a window run).
pub(super) fn refusal_steps(s: &mut Vec<Step>, shot: &dyn Fn(&'static str) -> Step) {
    s.push(Box::new(|w, _| {
        with_mech(w, Which::Ramp, |m| m.leaf.toggle(true)).ok();
        true
    }));
    s.push(wait_leaf("ramp lowered (crewmate)", Which::Ramp, Motion::Open, RAMP_TRAVEL_S + 2.0));
    s.push(Box::new(|w, _| {
        let e = ship_e(w);
        let f = ship_frame_of(w);
        let v = ship_vel(w);
        let stand = anchor(w, "seat_stand") + DVec3::Y * 0.02;
        with_player(w, |p| {
            if p.ship.is_none() {
                p.w.change_frame(&Frame::IDENTITY, &f, -v);
                p.ship = Some(e);
            }
            p.w.pos = stand;
            p.w.halt();
        });
        true
    }));
    s.push(wait(0.5));
    s.extend(sit());
    s.push(hold_until("lift off with the ramp down (Space)", &[KeyCode::Space], 4.5, |_| false));
    s.push(shot("takeoff-refused"));
    s.push(wait(1.0));
    s.push(Box::new(|w, c| {
        let agl = planet(w).above_ground(ship_frame_of(w).origin);
        let shown = notice_shown(w, HOLD_NOTICE_KEY);
        check(c, agl < 0.5 && shown, format!("take-off refused while the ramp is down: support {agl:.2} m above ground, notice shown {shown}"));
        true
    }));
}
