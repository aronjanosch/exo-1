//! The starter ship's helm (#369) driven through `Controls`: walk up to the chair, sit, fly, roll
//! and yaw, stand up while the ship moves, walk, come back and sit again; a blocked exit is
//! refused; a reseat after a large translation and render-origin shifts. Headless runs also run
//! the camera, so the seated eye and the sit/stand transitions are measured.
use crate::precision::Wide;
use super::starter_ship::{anchor, anchor_or, feet_local, go_to};
use super::*;
use crate::origin::{BodyInterp, WorldPose};
use crate::starter_ship::helm::{capsule_hits_box, HelmExit, HelmView};
use crate::starter_ship::StarterShip;
use crate::view::MainCamera;

/// The camera's largest single-tick move (m, ship space) and turn (deg) that still counts as a blend,
/// not a snap: the 0.4 s sit/stand blend moves about 8 cm and turns a few degrees per tick.
const SNAP_M: f64 = 0.2;
const SNAP_DEG: f64 = 12.0;

/// Headless runs: the main camera and `update_camera`, so the seated eye is measured.
pub(super) fn headless_camera(app: &mut App) {
    app.init_resource::<ViewState>().init_resource::<ClearColor>().init_resource::<bevy::light::GlobalAmbientLight>();
    app.add_systems(Startup, |mut commands: Commands| {
        commands.spawn((MainCamera, WorldPose::default(), Transform::default(), bevy::pbr::DistanceFog::default(), Projection::Perspective(default())));
    });
    app.add_systems(
        FixedLast,
        (
            |mut commands: Commands, ships: Query<(Entity, &Position, &Rotation), (With<Ship>, Without<BodyInterp>)>| {
                for (e, p, r) in &ships {
                    commands.entity(e).insert(BodyInterp { prev: (p.0, r.0.wide()), curr: (p.0, r.0.wide()) });
                }
            },
            crate::view::record_player_view,
        )
            .chain(),
    );
    app.add_systems(Update, crate::view::update_camera.in_set(crate::phases::Frame::Camera));
    // #378: the exterior view key and its free-look (the window registers it with the view plugin).
    app.add_systems(FixedUpdate, crate::view::exterior_input.after(crate::controls::resolve_actions).in_set(crate::phases::Fx::Input));
}

/// Camera pose in ship space, against the ship pose the camera was built from (headless: the
/// interpolation's start, one tick behind).
fn cam_local(w: &mut World) -> Option<(DVec3, DQuat)> {
    let e = ship_e(w);
    let (sp, sr) = w.get::<BodyInterp>(e)?.prev;
    let mut q = w.query_filtered::<&WorldPose, With<MainCamera>>();
    let pose = q.single(w).ok()?;
    let inv = sr.inverse();
    Some((inv * (pose.pos - sp), inv * pose.rot))
}

/// Largest per-tick camera move and turn in ship space since `cam_reset`, in `c.v["cam_step"]`, `["cam_turn"]`.
fn cam_track(w: &mut World, c: &mut Ctx) {
    // A tick without a frame between (the fixed loop caught up) leaves the camera where it was
    // while the ship moved on: not a camera move, so it is not sampled.
    let world = {
        let mut q = w.query_filtered::<&WorldPose, With<MainCamera>>();
        q.single(w).map(|p| p.pos).ok()
    };
    if world.is_some() && world == c.p.get("cam_world").copied() {
        return;
    }
    if let Some(wp) = world {
        c.p.insert("cam_world", wp);
    }
    let Some((p, r)) = cam_local(w) else { return };
    let fwd = r * DVec3::NEG_Z;
    if let (Some(&p0), Some(&f0)) = (c.p.get("cam_p"), c.p.get("cam_f")) {
        let step = p.distance(p0);
        let turn = fwd.angle_between(f0).to_degrees();
        let m = |c: &mut Ctx, k: &'static str, x: f64| {
            let v = c.v.get(k).copied().unwrap_or(0.0).max(x);
            c.v.insert(k, v);
        };
        if step > c.v.get("cam_step").copied().unwrap_or(0.0) {
            c.v.insert("cam_step_t", c.t);
        }
        m(c, "cam_step", step);
        m(c, "cam_turn", turn);
    }
    c.p.insert("cam_p", p);
    c.p.insert("cam_f", fwd);
}

fn cam_reset(c: &mut Ctx) {
    c.p.remove("cam_world");
    c.v.remove("cam_step_t");
    c.p.remove("cam_p");
    c.p.remove("cam_f");
    c.v.insert("cam_step", 0.0);
    c.v.insert("cam_turn", 0.0);
}

fn check_no_snap(w: &mut World, c: &mut Ctx, what: &str) {
    if cam_local(w).is_none() {
        return;
    }
    let (s, t) = (c.v.get("cam_step").copied().unwrap_or(0.0), c.v.get("cam_turn").copied().unwrap_or(0.0));
    let at = c.v.get("cam_step_t").copied().unwrap_or(0.0);
    check(c, s < SNAP_M && t < SNAP_DEG, format!("{what}: camera without a snap (largest tick: {:.1} cm at {at:.2} s, {t:.2} deg, ship space)", s * 100.0));
}

fn helm_view(w: &mut World) -> HelmView {
    let e = ship_e(w);
    *w.get::<HelmView>(e).expect("trial ship has a HelmView")
}

/// Forward speed along the nose (m/s, ship space).
fn nose_speed(w: &mut World) -> f64 {
    let f = ship_frame_of(w);
    (f.rot.inverse() * ship_vel(w)).dot(DVec3::NEG_Z)
}

fn roll_deg(w: &mut World) -> f64 {
    let f = ship_frame_of(w);
    let up = planet(w).up(f.origin);
    let back = f.rot * DVec3::Z;
    let ship_up = f.rot * DVec3::Y;
    let up_proj = (up - back * up.dot(back)).normalize_or_zero();
    ship_up.cross(up_proj).dot(back).atan2(ship_up.dot(up_proj)).to_degrees()
}

/// Shortcut into the parked ship's cabin at a manifest anchor (test setup, not a game path).
fn put_in_cabin(name: &'static str) -> Step {
    Box::new(move |w, _| {
        let e = ship_e(w);
        let f = ship_frame_of(w);
        let v = ship_vel(w);
        let at = anchor(w, name) + DVec3::Y * 0.05;
        with_player(w, |p| {
            if p.ship.is_none() {
                p.w.change_frame(&Frame::IDENTITY, &f, -v);
                p.ship = Some(e);
            }
            p.w.pos = at;
            p.w.halt();
        });
        true
    })
}

fn face_anchor(name: &'static str, lift: f64) -> Step {
    Box::new(move |w, _| {
        let f = ship_frame_of(w);
        let t = f.to_world(anchor(w, name) + DVec3::Y * lift);
        face_towards(w, t);
        true
    })
}

/// Tap F and follow the camera for `secs`: the seat state must flip to `want_seated`, with no snap.
fn f_and_blend(name: &'static str, want_seated: bool, secs: f64, windowed: bool) -> Step {
    Box::new(move |w, c| {
        if c.t == 0.0 {
            begin(w, c, name);
            cam_reset(c);
            cam_track(w, c);
            tap(w, KeyCode::KeyF);
            c.v.insert("speed_at_f", ship_vel(w).length());
            return false;
        }
        cam_track(w, c);
        if c.t < secs {
            return false;
        }
        let seated = with_player(w, |p| p.seated);
        let piloted = with_ship(w, |s| s.piloted);
        let note = format!("seated {seated}, piloted {piloted}, ship {:.1} m/s at F", c.v["speed_at_f"]);
        end(w, c, note);
        check(c, seated == want_seated && piloted == want_seated, format!("{name}: seated {seated}, piloted {piloted}"));
        if !windowed {
            check_no_snap(w, c, name);
        }
        true
    })
}

fn expect_seated_eye(name: &'static str, windowed: bool) -> Step {
    Box::new(move |w, c| {
        // Window runs interpolate between ticks: the measure is for headless runs.
        if windowed {
            return true;
        }
        let Some((p, r)) = cam_local(w) else { return true };
        let hv = helm_view(w);
        let d = p.distance(hv.eye);
        let look = r * DVec3::NEG_Z;
        let pitch = look.y.asin().to_degrees();
        // Shake and look-ahead move it a little; no lag in the cockpit.
        check(c, d < 0.05, format!("{name}: camera at the seated eye ({:.1} cm off, eye {:.2} m above the deck, view pitch {pitch:+.1} deg)", d * 100.0, hv.eye.y - anchor(w, "seat").y));
        true
    })
}

/// The walker stands on the main deck inside the cabin, its capsule clear of every crate.
fn expect_clear_stand(name: &'static str) -> Step {
    Box::new(move |w, c| {
        let p = feet_local(w);
        let deck = w.resource::<StarterShip>().geo.main_deck;
        let e = ship_e(w);
        let inside = with_player(w, |pl| pl.ship == Some(e));
        let f = ship_frame_of(w);
        let mut q = w.query::<&crate::cargo::Crate>();
        let hits = q
            .iter(w)
            .filter(|cr| {
                let (centre, rot) = crate::cargo::crate_world(cr, &f);
                capsule_hits_box(p + DVec3::Y * 0.06, 0.35, 1.74, f.to_local(centre), f.rot.inverse() * rot, cr.body.half)
            })
            .count();
        let stick = with_ship(w, |s| s.stick.offset.length());
        check(c, inside && (p.y - deck).abs() < 0.15 && hits == 0 && stick < 1e-9, format!("{name}: feet {:.2} {:.2} {:.2} (ship), in cabin {inside}, crates in the way {hits}, stick {stick:.3}", p.x, p.y, p.z));
        true
    })
}

fn hold_track(name: &'static str, ks: &'static [KeyCode], secs: f64, mouse_x: f32, windowed: bool) -> Step {
    Box::new(move |w, c| {
        if c.t == 0.0 {
            begin(w, c, name);
            keys(w, ks, true);
            cam_reset(c);
        }
        if mouse_x != 0.0 {
            w.resource_mut::<Controls>().mouse.x += mouse_x;
        }
        cam_track(w, c);
        if c.t >= secs {
            keys(w, ks, false);
            let note = format!("{:.1} s, {:.1} m/s, roll {:+.1} deg, ground {:.1} m", c.t, ship_vel(w).length(), roll_deg(w), above_ground(w));
            end(w, c, note);
            if !windowed {
                check_no_snap(w, c, name);
            }
            return true;
        }
        false
    })
}

fn shot_step(dir: std::path::PathBuf, windowed: bool, tag: &'static str) -> Step {
    Box::new(move |w, c| {
        shot(w, c, &dir, windowed, tag);
        true
    })
}

/// Walk with `track_look` on, for the view-steady check of the walking legs.
fn walk_steady(name: &'static str, target: impl Fn(&World) -> DVec3 + Send + Sync + 'static, radius: f64) -> Vec<Step> {
    let mut leg = go_to(name, target, radius);
    vec![Box::new(move |w, c| {
        if c.t > 0.0 {
            track_look(w, c);
        }
        let done = leg(w, c);
        if done {
            check_steady_within(c, name, 8.0);
        }
        done
    })]
}

fn ship_moves_on(name: &'static str) -> Step {
    Box::new(move |w, c| {
        let e = ship_e(w);
        let dynamic = w.get::<RigidBody>(e).is_some_and(|b| *b == RigidBody::Dynamic);
        let (parked, piloted, grav, coupled) = with_ship(w, |s| (s.parked, s.piloted, s.sc.modes.grav_comp, s.sc.modes.coupled));
        let thrust = with_ship(w, |s| s.thrust_signal());
        let v = ship_vel(w);
        let agl = above_ground(w);
        check(c, dynamic && !parked && !piloted, format!("{name}: ship simulated (dynamic {dynamic}, parked {parked}), unpiloted, grav comp {grav}, coupled {coupled}, {:.2} m/s, thrust share {:.2} {:.2} {:.2}, {agl:.1} m above ground", v.length(), thrust.x, thrust.y, thrust.z));
        true
    })
}

pub(super) fn steps(s: &mut Vec<Step>, out_dir: &std::path::Path, windowed: bool) {
    let dir = out_dir.to_path_buf();
    let shot = |tag: &'static str| shot_step(dir.clone(), windowed, tag);

    // Approach: from the mess to the chair on foot.
    s.push(put_in_cabin("mess"));
    s.push(wait(0.5));
    s.extend(walk_steady("mess to the bridge portal", |w| anchor_or(w, "bridge_portal", "mess"), 0.6));
    s.push(face_anchor("seat", 1.0));
    s.push(wait(0.3));
    s.push(shot("cockpit-approach-portal"));
    s.push(wait(1.0));
    s.extend(walk_steady("portal to behind the helm", |w| {
        let a = anchor(w, "seat_stand");
        a + DVec3::Z * 1.6
    }, 0.4));
    s.push(face_anchor("window_bridge", 0.0));
    s.push(wait(0.2));
    s.push(shot("cockpit-approach-near"));
    s.push(wait(1.0));
    s.extend(walk_steady("to the stand spot", |w| anchor(w, "seat_stand"), 0.4));

    // Sit (parked).
    s.push(f_and_blend("sit (parked)", true, 0.8, windowed));
    s.push(expect_seated_eye("seated eye (parked)", windowed));
    s.push(Box::new(|w, _| {
        with_ship(w, |s| s.sc.modes.grav_comp = true);
        true
    }));
    s.push(wait(0.5));
    s.push(shot("seated-forward-parked"));
    s.push(wait(1.0));

    // Lift off, then let the render origin follow at 25 m, so the flight below crosses shifts.
    s.push(hold_until("lift off (Space)", &[KeyCode::Space], 8.0, |w| above_ground(w) > 22.0));
    s.push(Box::new(|w, c| {
        let mut o = w.resource_mut::<crate::origin::RenderOrigin>();
        o.threshold = 25.0;
        c.v.insert("shifts0", o.shifts as f64);
        true
    }));
    s.push(hold_track("forward and roll left (W, Q)", &[KeyCode::KeyW, KeyCode::KeyQ], 0.2, 0.0, windowed));
    s.push(hold_track("forward (W)", &[KeyCode::KeyW], 0.8, 0.0, windowed));
    s.push(shot("seated-forward-flying"));
    s.push(hold_track("forward (W, shot)", &[KeyCode::KeyW], 0.5, 0.0, windowed));
    s.push(hold_track("forward and yaw (W, mouse)", &[KeyCode::KeyW], 1.0, 4.0, windowed));
    s.push(expect_seated_eye("seated eye (flying, rolled)", windowed));
    s.push(Box::new(|w, c| {
        let (roll, v) = (roll_deg(w), ship_vel(w).length());
        c.v.insert("roll_at_stand", roll);
        check(c, roll.abs() > 5.0 && v > 3.0, format!("flying rolled: roll {roll:+.1} deg, {v:.1} m/s"));
        true
    }));

    // Stand up while the ship moves, W still held: the walker gets it, the ship does not.
    s.push(Box::new(|w, c| {
        keys(w, &[KeyCode::KeyW], true);
        c.v.insert("nose_at_stand", nose_speed(w));
        true
    }));
    s.push(f_and_blend("stand up in flight (W held)", false, 0.8, windowed));
    s.push(expect_clear_stand("stood up in flight"));
    s.push(Box::new(|w, c| {
        keys(w, &[KeyCode::KeyW], false);
        // W stays held for the walker: the unpiloted ship must not speed up on it (the coupled
        // assist brakes on its own, which is its thrust share).
        let dv = nose_speed(w) - c.v["nose_at_stand"];
        let t = with_ship(w, |s| s.thrust_signal());
        check(c, dv < 0.5, format!("no stuck thrust after leaving the helm with W held: nose speed {dv:+.1} m/s in 0.8 s (assist thrust share {:.2} {:.2} {:.2})", t.x, t.y, t.z));
        true
    }));
    s.push(ship_moves_on("ship after leaving the helm"));
    s.extend(walk_steady("helm to the bridge portal (flying)", |w| anchor_or(w, "bridge_portal", "mess"), 0.6));
    s.extend(walk_steady("walk to the mess (flying)", |w| anchor(w, "mess"), 0.7));
    s.push(face_anchor("window_mess", 0.0));
    s.push(wait(0.3));
    s.push(shot("mess-side-window-flying"));
    s.push(wait(1.0));
    s.push(ship_moves_on("ship while walking"));
    s.extend(walk_steady("mess back to the portal (flying)", |w| anchor_or(w, "bridge_portal", "mess"), 0.6));
    s.extend(walk_steady("back to the helm (flying)", |w| anchor(w, "seat_stand"), 0.4));
    s.push(face_anchor("seat", 0.5));
    s.push(wait(0.3));
    s.push(shot("return-to-helm"));
    s.push(wait(1.0));
    s.push(f_and_blend("reseat (moving ship)", true, 0.8, windowed));
    s.push(expect_seated_eye("seated eye after the reseat", windowed));
    s.push(Box::new(|w, c| {
        c.v.insert("nose0", nose_speed(w));
        true
    }));
    s.push(hold_track("flight authority after the reseat (W)", &[KeyCode::KeyW], 1.5, 0.0, windowed));
    s.push(Box::new(|w, c| {
        let dv = nose_speed(w) - c.v["nose0"];
        check(c, dv > 1.0, format!("the ship answers the pilot after the reseat: nose speed {dv:+.1} m/s in 1.5 s"));
        let shifts = w.resource::<crate::origin::RenderOrigin>().shifts as f64 - c.v["shifts0"];
        check(c, shifts >= 1.0, format!("render-origin shifts during the flight legs: {shifts:.0}"));
        true
    }));
    s.push(shot("seated-forward-after-reseat"));
    s.push(wait(1.0));

    // A blocked exit: small crates on every stand spot. F refuses with a reason and stays seated.
    s.push(Box::new(|w, c| {
        let e = ship_e(w);
        let helm = *w.get::<crate::ship::Helm>(e).unwrap();
        let spots = crate::starter_ship::helm::exit_candidates(helm.seat, helm.stand, helm.forward);
        let table = w.resource::<crate::cargo::Crates>().0.clone();
        // A case on the stand spot (re-pinned every tick: the cargo step's cabin clamp still
        // knows only the old Kackfass-1 box), fixed boxes on the other spots.
        let b = w.spawn(crate::cargo::crate_bundle(&table, "medium", Some(e), spots[0] + DVec3::Y * 0.52, helm.forward)).id();
        w.entity_mut(b).insert(HelmBlocker);
        for p in &spots[1..] {
            let col = w
                .spawn((Transform::from_translation((*p + DVec3::Y * 0.6).as_vec3()), Collider::cuboid(0.4, 1.2, 0.4), CollisionLayers::new(crate::Layer::Ship, [crate::Layer::World, crate::Layer::Ship, crate::Layer::Crate]), HelmBlocker))
                .id();
            w.entity_mut(e).add_child(col);
        }
        c.v.insert("blockers", spots.len() as f64);
        c.p.insert("case_at", spots[0] + DVec3::Y * 0.52);
        true
    }));
    s.push(pin_case(0.4));
    s.push(Box::new(|w, c| {
        pin(w, c);
        let e = ship_e(w);
        let exit = w.get::<HelmExit>(e).cloned().unwrap_or_default();
        let inter = w.resource::<crate::interact::Interaction>();
        let blocked = inter.kind == display_core::hud::PromptKind::Blocked;
        let note = inter.view.note.clone();
        check(c, matches!(exit.spot, Some(Err(_))) && blocked && !note.is_empty(), format!("blocked exit shown: {:?}, prompt '{}' note '{note}'", exit.spot, inter.prompt));
        tap(w, KeyCode::KeyF);
        true
    }));
    s.push(pin_case(0.3));
    s.push(Box::new(|w, c| {
        let seated = with_player(w, |p| p.seated);
        let piloted = with_ship(w, |s| s.piloted);
        check(c, seated && piloted, format!("blocked exit refused: still seated {seated}, piloted {piloted}"));
        let mut q = w.query_filtered::<Entity, With<HelmBlocker>>();
        let ids: Vec<Entity> = q.iter(w).collect();
        for b in ids {
            w.despawn(b);
        }
        true
    }));
    s.push(wait(0.3));
    s.push(f_and_blend("stand up after the crates are gone", false, 0.8, windowed));
    s.push(expect_clear_stand("stood up after the blocked exit"));

    // A large translation (test shortcut: 6 km straight up), which also moves the render origin.
    s.push(Box::new(|w, c| {
        let e = ship_e(w);
        let up = planet(w).up(ship_frame_of(w).origin);
        w.get_mut::<Position>(e).unwrap().0 += up * 6000.0;
        let mut o = w.resource_mut::<crate::origin::RenderOrigin>();
        o.threshold = 4000.0;
        c.v.insert("shifts1", o.shifts as f64);
        true
    }));
    s.push(wait(1.5));
    s.push(Box::new(|w, c| {
        let shifts = w.resource::<crate::origin::RenderOrigin>().shifts as f64 - c.v["shifts1"];
        let p = feet_local(w);
        let deck = w.resource::<StarterShip>().geo.main_deck;
        check(c, shifts >= 1.0 && (p.y - deck).abs() < 0.15, format!("after a 6 km move: {shifts:.0} origin shift(s), feet y {:.2} on the main deck, {:.0} m above ground", p.y, above_ground(w)));
        true
    }));
    s.push(ship_moves_on("ship after the large move"));
    s.extend(walk_steady("away from the helm (high)", |w| anchor(w, "seat_stand") + DVec3::Z * 2.5, 0.4));
    s.extend(walk_steady("back to the helm (high)", |w| anchor(w, "seat_stand"), 0.4));
    s.push(f_and_blend("reseat after the large move", true, 0.8, windowed));
    s.push(expect_seated_eye("seated eye after the large move", windowed));
    s.push(Box::new(|w, c| {
        c.v.insert("nose0", nose_speed(w));
        true
    }));
    s.push(hold_track("flight authority after the large move (W)", &[KeyCode::KeyW], 1.5, 0.0, windowed));
    s.push(Box::new(|w, c| {
        let dv = nose_speed(w) - c.v["nose0"];
        check(c, dv > 1.0, format!("the ship answers the pilot after the large move: nose speed {dv:+.1} m/s in 1.5 s"));
        true
    }));

    // What the ship does without its pilot in decoupled flight (measured, no pass/fail):
    // coupled (above) brakes to a hover; decoupled keeps its momentum.
    s.push(Box::new(|w, _| {
        tap(w, KeyCode::KeyC);
        true
    }));
    s.push(wait(0.3));
    s.push(hold_track("decoupled: forward (W)", &[KeyCode::KeyW], 1.0, 0.0, windowed));
    s.push(Box::new(|w, c| {
        c.p.insert("v_leave", ship_vel(w));
        c.v.insert("alt_leave", altitude(w));
        let coupled = with_ship(w, |s| s.sc.modes.coupled);
        c.v.insert("coupled_leave", coupled as u8 as f64);
        true
    }));
    s.push(f_and_blend("stand up in decoupled flight", false, 0.5, windowed));
    s.push(wait(2.0));
    s.push(Box::new(|w, c| {
        let (v0, v) = (c.p["v_leave"], ship_vel(w));
        let up = planet(w).up(ship_frame_of(w).origin);
        let flat = |x: DVec3| (x - up * x.dot(up)).length();
        let dalt = altitude(w) - c.v["alt_leave"];
        let (coupled, grav) = with_ship(w, |s| (s.sc.modes.coupled, s.sc.modes.grav_comp));
        begin(w, c, "unpiloted decoupled coast");
        end(w, c, format!("coupled at leave {}, now {coupled}, grav comp {grav}: horizontal speed {:.1} -> {:.1} m/s in 2.5 s, altitude {dalt:+.1} m", c.v["coupled_leave"] > 0.5, flat(v0), flat(v)));
        true
    }));
}

/// Keep the test case on the stand spot (ship space, at rest).
fn pin(w: &mut World, c: &mut Ctx) {
    let at = c.p["case_at"];
    let e = ship_e(w);
    let mut q = w.query_filtered::<&mut crate::cargo::Crate, With<HelmBlocker>>();
    for mut cr in q.iter_mut(w) {
        cr.ship = Some(e);
        cr.planet = None;
        cr.body.pos = at;
        cr.body.vel = DVec3::ZERO;
    }
}

fn pin_case(secs: f64) -> Step {
    Box::new(move |w, c| {
        pin(w, c);
        c.t >= secs
    })
}

/// Test blockers put on the stand spots.
#[derive(Component)]
struct HelmBlocker;
