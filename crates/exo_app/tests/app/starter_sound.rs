//! #396: the quiet way to try a case's sounds on the parked starter ship, through the real path.
use crate::starter_crew::{anchor, app, player, trial_ship};
use bevy::math::DVec3;
use bevy::prelude::*;
use exo_app::cargo::Crate;
use exo_app::dev::DevMenu;
use exo_app::starter_ship::sound::CueLog;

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
fn a_shoved_case_on_the_parked_ship_knocks_once_and_nothing_else_sounds() {
    let mut app = app();
    case_in_the_hold(&mut app);
    steps(&mut app, 120);
    let before = cues(&app);
    assert!(before.iter().all(|l| !l.contains("slide") && !l.contains("engines")), "quiet before the shove: {before:?}");

    app.world_mut().resource_mut::<DevMenu>().shove = true;
    steps(&mut app, 240);
    let log = app.world().resource::<CueLog>();
    let all = cues(&app);
    assert_eq!((log.count("knock"), log.count("slide start"), log.count("slide end"), log.count("engines")), (1, 1, 1, 0), "{all:#?}");
}
