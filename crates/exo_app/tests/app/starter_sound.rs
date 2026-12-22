//! #396: the quiet way to try a case's sounds on the parked starter ship, through the real path.
use crate::starter_crew::{anchor, app, player, trial_ship};
use bevy::math::DVec3;
use bevy::prelude::*;
use exo_app::cargo::Crate;
use exo_app::controls::Controls;
use exo_app::dev::DevMenu;
use exo_app::starter_ship::sound::CueLog;
use exo_app::walker::EYE_HEIGHT;

fn steps(app: &mut App, n: u32) {
    for _ in 0..n {
        app.update();
    }
}

/// The first case, standing loose in the hold beside the player, who faces it from port.
fn case_in_the_hold(app: &mut App) -> Entity {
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
    let (e, mut c) = w.query::<(Entity, &mut Crate)>().iter_mut(w).find(|(_, c)| !c.item).expect("a case");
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
    // Hard enough for the whole story of a slam (`sound_core`: 2.8 m/s).
    let hardest = all.iter().filter_map(|l| l.split(" impact case ").nth(1)?.split_whitespace().nth(1)?.parse::<f64>().ok()).skip(before.iter().filter(|l| l.contains("impact")).count()).fold(0.0, f64::max);
    println!("shove: hardest impact {hardest} m/s: {all:#?}");
    assert!(hardest >= 2.8, "{all:#?}");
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
