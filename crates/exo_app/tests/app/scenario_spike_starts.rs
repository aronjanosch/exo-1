//! Spike 15: the normal game, without a scenario, on the planet with and without the terrain pieces
//! and at the spike's starts: after ten seconds the player and the ship stand on the ground,
//! and the ship takes off from there.
use avian3d::prelude::{Position, Rotation};
use bevy::input::keyboard::KeyCode;
use bevy::math::DVec3;
use exo_app::controls::Controls;
use walker_core::Frame;
use exo_app::{build_app, env::PlanetRes, ship::Ship, walker::{ship_frame, Player, WalkStats}, Options};

fn stands(start: Option<&str>, pieces: &str) {
    stands_with(start, pieces, &[]);
}

/// `stands` with more of the game's own options.
fn stands_with(start: Option<&str>, pieces: &str, more: &[&str]) {
    let name = format!("spike-{}-{}", start.unwrap_or("default"), if pieces.is_empty() { "off" } else if pieces.ends_with("cinder") { "cinder" } else if pieces.ends_with("badlands") { "badlands" } else if pieces.ends_with("regions") { "regions" } else if pieces.ends_with("islands") { "islands" } else { "on" });
    let dir = crate::common::out_dir(&name);
    let mut args = vec!["--headless".to_string(), "--radius=30000".into(), "--atmosphere=10000".into(), format!("--terrain-pieces={pieces}"), format!("--out={}", dir.display()), format!("--profile={}", dir.display())];
    args.extend(start.map(|s| format!("--start={s}")));
    args.extend(more.iter().map(|s| s.to_string()));
    let o: Options = Options::from_args(args.into_iter());
    let mut app = build_app(&o);
    app.finish();
    app.cleanup();
    for _ in 0..600 {
        app.update();
        std::thread::sleep(std::time::Duration::from_micros(500));
    }
    let w = app.world_mut();
    let (centre, pieces_on) = (w.resource::<PlanetRes>().centre, !pieces.is_empty());
    let (on_foot, at, grounded) = w.query::<&Player>().iter(w).map(|p| (p.ship.is_none(), p.w.pos, p.w.grounded)).next().unwrap();
    let ship = w.query_filtered::<&Position, bevy::prelude::With<Ship>>().iter(w).next().unwrap().0;
    let planet = w.resource::<PlanetRes>();
    let over = |p: bevy::math::DVec3| (p - centre).length() - planet.surface((p - centre).normalize());
    let rescues = w.resource::<WalkStats>().rescues;
    let sun = w.resource::<exo_app::daynight::Sun>().elevation_deg;
    if start.is_some() || pieces.ends_with("cinder") {
        assert!(sun > 10.0, "{name}: the sun stands at {sun:.0} deg");
    }
    println!("{name} (pieces {pieces_on}): player on foot {on_foot} grounded {grounded} {:.2} m over the ground, ship {:.2} m, {:.0} m apart, rescues {rescues}, sun {sun:.0} deg", if on_foot { over(at) } else { 0.0 }, over(ship), if on_foot { (at - ship).length() } else { 0.0 });
    assert_eq!(rescues, 0, "{name}");
    assert!(grounded, "{name}: the player does not stand");
    assert!(over(ship) > -0.5 && over(ship) < 4.0, "{name}: ship {} m over the ground", over(ship));
    if on_foot {
        assert!(over(at) > -0.3 && over(at) < 0.5, "{name}: player {} m over the ground", over(at));
    }
    if pieces.ends_with("cinder") {
        let w = app.world_mut();
        let (at, rot) = w.query_filtered::<(&Position, &Rotation), bevy::prelude::With<Ship>>().iter(w).next().map(|(p, r)| (p.0, r.0.as_dquat())).unwrap();
        let planet = w.resource::<PlanetRes>();
        let c = planet.pgen.cinder.as_ref().expect("cinder");
        let up = (at - planet.centre).normalize();
        let v = |d: DVec3| planet_core::v3(d.x, d.y, d.z);
        let ground = |d| planet.pgen.height_at(d);
        let (nose, at_v) = (v(rot * DVec3::NEG_Z), v(up));
        let nose = (nose - at_v * at_v.dot(nose)).normalized();
        let brink = c.break_ahead(ground, at_v, nose, 600.0).expect("the rift ahead");
        let wall = c.far_wall_deg(ground, at_v, nose, 5.5);
        println!("{name}: break {brink:.0} m ahead, {wall:.1} deg of the far wall from the seat");
        assert!(brink >= 240.0, "{name}: only {brink:.0} m to the break");
        assert!(wall > 0.5, "{name}: the far wall is not in view");
    }
    takes_off(&mut app, &name);
}

/// Into the seat, then straight up.
fn takes_off(app: &mut bevy::app::App, name: &str) {
    let run = |app: &mut bevy::app::App, ticks: usize| (0..ticks).for_each(|_| app.update());
    let w = app.world_mut();
    let (ship, pos, rot) = w.query_filtered::<(bevy::prelude::Entity, &Position, &Rotation), bevy::prelude::With<Ship>>().iter(w).next().unwrap();
    let frame = ship_frame(pos, rot);
    // The starter ship says where its seat is taken from.
    let seat = w.get_resource::<exo_app::starter_ship::StarterShip>().map_or(DVec3::new(0.0, 0.32, -2.5), |s| s.geo.anchor("seat_stand").at + DVec3::Y * 0.05);
    for mut p in w.query::<&mut Player>().iter_mut(w) {
        if p.ship.is_none() {
            p.w.change_frame(&Frame::IDENTITY, &frame, DVec3::ZERO);
            p.ship = Some(ship);
        }
        p.w.pos = seat;
        p.w.halt();
    }
    w.resource_mut::<Controls>().scripted = true;
    run(app, 20);
    app.world_mut().resource_mut::<Controls>().taps.push(KeyCode::KeyF);
    run(app, 40);
    let w = app.world_mut();
    assert!(w.query::<&Player>().iter(w).all(|p| p.seated), "{name}: the player does not get the seat");
    // The ship stays on its feet under a seated pilot: its ramp is not locked.
    if name.ends_with("cinder") {
        run(app, 300);
        assert!(app.world().resource::<exo_app::starter_ship::support::ShipSupport>().landed(), "{name}: the ship does not count as landed");
    }
    let w = app.world_mut();
    w.query::<&mut Ship>().iter_mut(w).for_each(|mut s| s.sc.modes.grav_comp = true);
    w.resource_mut::<Controls>().held.insert(KeyCode::Space);
    run(app, 600);
    let w = app.world_mut();
    let at = w.query_filtered::<&Position, bevy::prelude::With<Ship>>().iter(w).next().unwrap().0;
    let planet = w.resource::<PlanetRes>();
    let height = (at - planet.centre).length() - planet.surface((at - planet.centre).normalize());
    println!("{name}: take-off, {height:.0} m over the ground after the climb");
    assert!(height > 30.0, "{name}: only {height:.1} m up");
}

const PIECES: &str = "relief,plates,rain,valleys,alpine,canyons,farmap";

#[test]
fn the_normal_start_stands_with_the_pieces_off_and_on() {
    stands(None, "");
    stands(None, PIECES);
}

#[test]
fn the_spike_s_starts_stand_on_their_ground() {
    for start in ["canyon", "canyon_rim", "chain"] {
        stands(Some(start), PIECES);
    }
    // With the `badlands` piece `--start=canyon` is its rim.
    stands(Some("canyon"), &format!("{PIECES},badlands"));
    // Beside a landing spot of each region.
    for start in ["needles", "massif", "basalt"] {
        stands(Some(start), &format!("{PIECES},badlands,regions"));
    }
}

/// What `scripts/play` starts with the islands on.
#[test]
fn the_play_start_with_the_islands_stands_under_heavy_handling() {
    stands_with(None, &format!("{PIECES},badlands,regions,coasts,dunes,borders,islands"), &["--trial=starter_ship", "--delivery", "--handling=heavy"]);
}

/// What `scripts/play cinder` starts: the ship at the rim of Cinder's rift, without the delivery.
#[test]
fn the_cinder_start_stands_at_the_rim_and_takes_off() {
    stands_with(None, "cinder", &["--trial=starter_ship", "--handling=heavy", "--planet=cinder"]);
}

#[test]
#[should_panic(expected = "drop --delivery")]
fn cinder_refuses_the_delivery() {
    Options::from_args(["--planet=cinder", "--trial=starter_ship", "--delivery"].map(String::from).into_iter());
}
