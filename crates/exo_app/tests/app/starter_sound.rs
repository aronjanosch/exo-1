//! #396: the quiet way to try a case's sounds on the parked starter ship, through the real path.
use crate::starter_crew::{anchor, app, player, trial_ship};
use bevy::math::DVec3;
use bevy::prelude::*;
use exo_app::cargo::Crate;
use exo_app::controls::Controls;
use exo_app::dev::DevMenu;
use exo_app::grab::Grab;
use exo_app::restraint::ShipRails;
use exo_app::cargo_motion::CaseCaught;
use exo_app::starter_ship::machines::{ShipMachines, Want};
use exo_app::starter_ship::sound::CueLog;
use exo_app::walker::EYE_HEIGHT;
use item_core::FrameRef;

fn steps(app: &mut App, n: u32) {
    for _ in 0..n {
        app.update();
    }
}

/// The light case (15 kg), standing loose in the hold beside the player, who faces it from port.
fn case_in_the_hold(app: &mut App) -> Entity {
    case_of(app, 15.0)
}

fn case_of(app: &mut App, kg: f64) -> Entity {
    let ship = trial_ship(app);
    let bay = anchor(app, "cargo_bay");
    let at = DVec3::new(bay.x, bay.y, bay.z + 3.0);
    player(app, |p| {
        p.ship = Some(ship);
        p.w.pos = at + DVec3::Y * 0.02;
        p.w.halt();
        p.w.forward = DVec3::X;
        p.cabin_up = DVec3::Y;
        p.pitch = -0.5;
    });
    let w = app.world_mut();
    let (e, mut c) = w.query::<(Entity, &mut Crate)>().iter_mut(w).find(|(_, c)| !c.item && c.body.mass == kg).expect("a case of that mass");
    let y = bay.y + c.body.half.y + 0.01;
    c.ship = Some(ship);
    c.planet = None;
    c.body.pos = DVec3::new(at.x + 1.1, y, at.z);
    c.body.vel = DVec3::ZERO;
    c.body.asleep = false;
    e
}

fn cues(app: &App) -> Vec<String> {
    app.world().resource::<CueLog>().lines.iter().cloned().collect()
}

#[test]
fn a_shoved_case_on_the_parked_ship_knocks_once_and_slams() {
    let mut app = app();
    case_in_the_hold(&mut app);
    steps(&mut app, 120);
    let before = cues(&app);
    assert!(before.iter().all(|l| !l.contains("slide") && !l.contains("engines")), "quiet before the shove: {before:?}");

    app.world_mut().resource_mut::<DevMenu>().shove = true;
    steps(&mut app, 240);
    let log = app.world().resource::<CueLog>();
    let all = cues(&app);
    assert_eq!((log.count("knock"), log.count("engines")), (1, 0), "{all:#?}");
    // Hard enough for the whole story of a slam (`sound.json`: slam_mps).
    let hardest = all.iter().filter_map(|l| l.split(" impact case ").nth(1)?.split_whitespace().nth(1)?.parse::<f64>().ok()).skip(before.iter().filter(|l| l.contains("impact")).count()).fold(0.0, f64::max);
    println!("shove: hardest impact {hardest} m/s: {all:#?}");
    assert!(hardest >= 5.0, "{all:#?}");
}

#[test]
fn the_coffee_button_brews_once() {
    let mut app = app();
    let ship = trial_ship(&app);
    app.world_mut().resource_mut::<Controls>().scripted = true;
    let mess = anchor(&app, "mess");
    // The first ticks set the player's facing.
    steps(&mut app, 30);
    // In the mess, facing aft at the button (the machine's face, ship space).
    let feet = DVec3::new(-4.9, mess.y + 0.02, -4.4);
    let to = DVec3::new(-5.29, 5.30, -3.25) - (feet + DVec3::Y * EYE_HEIGHT);
    player(&mut app, |p| {
        p.ship = Some(ship);
        p.w.pos = feet;
        p.w.halt();
        p.w.forward = DVec3::new(to.x, 0.0, to.z).normalize();
        p.cabin_up = DVec3::Y;
        p.pitch = to.y.atan2(to.x.hypot(to.z));
    });
    steps(&mut app, 60);
    let prompt = app.world().resource::<exo_app::interact::Interaction>().prompt.clone();
    for _ in 0..2 {
        app.world_mut().resource_mut::<Controls>().taps.push(KeyCode::KeyF);
        steps(&mut app, 30);
    }
    assert_eq!(app.world().resource::<CueLog>().count("coffee brews"), 1, "{prompt}: {:#?}", cues(&app));
    println!("prompt '{prompt}': {:#?}", cues(&app));
}

#[test]
fn the_take_keys_switch_and_shove_also_with_no_case_left() {
    let mut app = app();
    app.world_mut().resource_mut::<Controls>().scripted = true;
    steps(&mut app, 30);
    let press = |app: &mut App, keys: &[KeyCode]| {
        for &k in keys {
            app.world_mut().resource_mut::<Controls>().taps.push(k);
            steps(app, 5);
        }
    };
    press(&mut app, &[KeyCode::F4, KeyCode::F5, KeyCode::F6, KeyCode::F7, KeyCode::Semicolon]);
    // Shift+F4 with every case gone.
    let w = app.world_mut();
    let cases: Vec<Entity> = w.query_filtered::<Entity, With<Crate>>().iter(w).collect();
    cases.into_iter().for_each(|e| {
        app.world_mut().despawn(e);
    });
    app.world_mut().resource_mut::<Controls>().held.insert(KeyCode::ShiftLeft);
    steps(&mut app, 5);
    press(&mut app, &[KeyCode::F4]);
    steps(&mut app, 30);
    let log = app.world().resource::<CueLog>();
    let all = cues(&app);
    assert_eq!((log.count("SLAM B \"ringing gong\""), log.count("LATCH B \"spring bell\""), log.count("ENGINES A (no take B yet)"), log.count("shoving the nearest loose case")), (1, 1, 1, 1), "{all:#?}");
}

/// Feet at `feet`, looking at `at`, both in the ship's frame.
fn stand_and_look(app: &mut App, feet: DVec3, at: DVec3) {
    let ship = trial_ship(app);
    let to = at - (feet + DVec3::Y * EYE_HEIGHT);
    player(app, |p| {
        p.ship = Some(ship);
        p.w.pos = feet + DVec3::Y * 0.02;
        p.w.halt();
        p.w.forward = DVec3::new(to.x, 0.0, to.z).normalize();
        p.cabin_up = DVec3::Y;
        p.pitch = to.y.atan2(to.x.hypot(to.z));
    });
}

fn press_f(app: &mut App) {
    app.world_mut().resource_mut::<Controls>().taps.push(KeyCode::KeyF);
    steps(app, 90);
}

fn pick_up(app: &mut App, case: Entity) {
    press_f(app);
    assert!(app.world().resource::<Grab>().held.is_some_and(|h| h.crate_e == case), "not picked up: {:#?}", cues(app));
}

/// F to put the held case down: one set-down cue, and nothing that says accident. Returns the ticks
/// from the press to the cue.
fn put_down(app: &mut App) -> u32 {
    let count = |app: &App, what: &str| app.world().resource::<CueLog>().count(what);
    let loud = [" impact case ", "knock", "slide start"];
    let before = loud.map(|what| count(app, what));
    app.world_mut().resource_mut::<Controls>().taps.push(KeyCode::KeyF);
    let mut ticks = 0;
    for t in 1..=90 {
        steps(app, 1);
        if ticks == 0 && count(app, "set down case") > 0 {
            ticks = t;
        }
    }
    assert!(app.world().resource::<Grab>().held.is_none(), "not put down: {:#?}", cues(app));
    assert_eq!((count(app, "set down case"), loud.map(|what| count(app, what))), (1, before), "{:#?}", cues(app));
    println!("set-down after {ticks} ticks: {:#?}", cues(app));
    ticks
}

#[test]
fn an_f_set_down_on_the_deck_is_only_a_set_down() {
    let mut app = app();
    app.world_mut().resource_mut::<Controls>().scripted = true;
    steps(&mut app, 30);
    let case = case_in_the_hold(&mut app);
    steps(&mut app, 90);
    pick_up(&mut app, case);
    put_down(&mut app);
}

#[test]
fn an_f_set_down_onto_a_rail_spot_is_only_a_set_down() {
    onto_the_fore_spot(15.0);
}

/// Held this low the big case is as good as on the floor: nothing touches, and it must still sound.
#[test]
fn a_big_case_put_down_without_a_touch_still_sounds_once() {
    // It rests from the F press on: heard within 0.15 s of that, plus the ticks the press takes.
    let ticks = onto_the_fore_spot(60.0);
    assert!(ticks <= 12, "{ticks} ticks from F to the sound");
}

/// Ticks from the F press to the set-down cue.
fn onto_the_fore_spot(kg: f64) -> u32 {
    let mut app = app();
    app.world_mut().resource_mut::<Controls>().scripted = true;
    steps(&mut app, 30);
    let case = case_of(&mut app, kg);
    let ship = trial_ship(&app);
    let (floor, half) = {
        let s = app.world().get::<ShipRails>(ship).expect("rails").bay.spots.iter().find(|s| s.id == "fore").expect("the fore spot");
        (s.floor(), s.half)
    };
    // Off the spot (F on a case standing on it would latch it): beside it, on the inboard side.
    // Just inside the spot's inboard edge: a set-down case lands about 0.4 m ahead of the feet.
    let feet = floor + DVec3::X * (half[0] - 0.1);
    let mut c = app.world_mut().get_mut::<Crate>(case).unwrap();
    let rest = feet + DVec3::new(1.1, c.body.half.y + 0.01, 0.0);
    c.body.pos = rest;
    c.body.vel = DVec3::ZERO;
    c.body.wake();
    stand_and_look(&mut app, feet, rest);
    steps(&mut app, 90);
    pick_up(&mut app, case);
    // Turn round to the spot with the case in the hands, no faster than it follows.
    for k in 1..=60 {
        let a = std::f64::consts::PI * f64::from(k) / 60.0;
        player(&mut app, |p| p.w.forward = DVec3::new(a.cos(), 0.0, a.sin()));
        steps(&mut app, 1);
    }
    stand_and_look(&mut app, feet, floor + DVec3::Y * 0.35);
    steps(&mut app, 90);
    let ticks = put_down(&mut app);
    let at = app.world().get::<Crate>(case).unwrap().body.pos;
    assert!(app.world().get::<ShipRails>(ship).unwrap().bay.spots.iter().any(|s| s.id == "fore" && s.contains(at)), "{at}");
    ticks
}

#[test]
fn a_caught_case_is_heard_once() {
    let mut app = app();
    steps(&mut app, 30);
    let case = case_in_the_hold(&mut app);
    steps(&mut app, 90);
    let at = app.world().get::<Crate>(case).unwrap().body.pos;
    app.world_mut().write_message(CaseCaught { case, id: None, by: 1, speed: 2.0, vel: DVec3::X * 2.0, mass: 15.0, frame: FrameRef::Ship(1), pos: at });
    steps(&mut app, 30);
    assert_eq!(app.world().resource::<CueLog>().count("caught case"), 1, "{:#?}", cues(&app));
    println!("catch: {:#?}", cues(&app));
}

fn ask(app: &mut App, want: Want) {
    app.world_mut().resource_mut::<ShipMachines>().direct(want).unwrap();
}

fn stops(app: &App) -> usize {
    app.world().resource::<CueLog>().count("reactor STOP")
}

#[test]
fn a_stop_is_heard_once_each_time() {
    let mut app = app();
    steps(&mut app, 60);
    let restart = |app: &App| ["start lamp", "reactor catches"].map(|what| app.world().resource::<CueLog>().count(what));
    assert_eq!(restart(&app), [0, 0], "a running start: {:#?}", cues(&app));
    for n in 1..=2 {
        ask(&mut app, Want::LiftCover);
        ask(&mut app, Want::Stop);
        steps(&mut app, 120);
        assert_eq!(stops(&app), n, "{:#?}", cues(&app));
        // Back on by hand: switches, PRIME, the trap's five seconds, RUN.
        for i in 0..3 {
            ask(&mut app, Want::Switch(i, true));
        }
        steps(&mut app, 30);
        ask(&mut app, Want::Lever(1));
        steps(&mut app, 420);
        ask(&mut app, Want::Lever(2));
        steps(&mut app, 180);
        assert_eq!(stops(&app), n, "the restart is no STOP: {:#?}", cues(&app));
        assert_eq!(restart(&app), [5 * n, n], "{:#?}", cues(&app));
        for k in 1..=5 {
            assert_eq!(app.world().resource::<CueLog>().count(&format!("start lamp {k}")), n, "{:#?}", cues(&app));
        }
    }
}

#[test]
fn a_cold_start_is_no_stop() {
    let mut app = app();
    app.world_mut().resource_mut::<ShipMachines>().renew(true);
    steps(&mut app, 180);
    assert_eq!(stops(&app), 0, "{:#?}", cues(&app));
}
