//! The fire in the hold of the starter ship (#395) over the network: the same on both sides, it
//! burns who stands in it and the box, the spray puts it out, and a late guest sees it.
use crate::starter_crew::*;
use bevy::math::DVec3;
use bevy::prelude::*;
use exo_app::crew_trial::TrialPower;
use exo_app::health::HealthState;
use exo_app::starter_ship::hold_fire::HoldBlaze;
use exo_app::starter_ship::hold_spray::HoldSpray;
use exo_app::starter_ship::junction_box::{BoxChanged, BoxEventKind, BoxPass, JunctionBox};
use exo_app::starter_ship::machines::ShipMachines;

fn light(host: &mut App) {
    let at = anchor(host, "junction_box_1");
    host.world_mut().write_message(BoxChanged { event: BoxEventKind::Ignited, at });
}

fn fire(app: &App) -> &HoldBlaze {
    app.world().resource::<HoldBlaze>()
}

fn condition(app: &App) -> f64 {
    app.world().resource::<JunctionBox>().condition
}

fn vitality(host: &App, slot: u32) -> f64 {
    host.world().resource::<HealthState>().bodies[&slot].health.vitality()
}

fn at(app: &mut App, anchor_name: &str) {
    let p = anchor(app, anchor_name);
    stand(app, p + DVec3::Y * 0.02, true);
}

/// The host counts somebody at the extinguisher's place who sprays at the nearest flame.
fn spray(host: &mut App) {
    let eye = anchor(host, "extinguisher_use") + DVec3::Y * 1.6;
    let Some(to) = fire(host).flames.iter().map(|f| f.0).min_by(|a, b| a.distance(eye).total_cmp(&b.distance(eye))) else { return };
    host.world_mut().write_message(HoldSpray { player: 2, eye, look: to + DVec3::Y * 0.3 - eye });
}

#[test]
fn a_fire_burns_the_box_and_who_stands_in_it_alike_on_both_sides_until_it_is_sprayed() {
    let (h, port) = host(42000);
    let mut c = crew(h, port);
    with_state(&mut c);
    at(&mut c.host, "extinguisher_use");
    at(&mut c.guest, "junction_box_1_use");
    heard(&mut c);
    assert!(!fire(&c.host).burning() && fire(&c.host).smoke == 0.0);
    light(&mut c.host);
    c.until(10.0, "the guest sees the fire", |c| fire(&c.guest).burning());
    run_for(&mut c, 60 * 8);
    println!("after 8 s: {} squares, smoke {:.2}, box {:.2}, guest in the fire {:.0}, host at the extinguisher {:.0}", fire(&c.host).flames.len(), fire(&c.host).smoke, condition(&c.host), vitality(&c.host, 2), vitality(&c.host, 1));
    assert!(vitality(&c.host, 2) < 90.0 && vitality(&c.host, 1) > 99.0);
    assert!(condition(&c.host) < 0.9);
    // What the damaged box lets through is what the flight gets.
    let (through, power) = (c.host.world().resource::<BoxPass>().0, c.host.world().resource::<TrialPower>().fraction);
    assert!(through < 1.0 && (power - through * c.host.world().resource::<ShipMachines>().reactor.thrust).abs() < 0.01, "{through} {power}");

    let mut ticks = 0;
    while fire(&c.host).burning() {
        spray(&mut c.host);
        c.step();
        ticks += 1;
        assert!(ticks < 60 * 20, "still burning");
    }
    println!("out after {:.1} s of spray", ticks as f64 / 60.0);
    c.until(10.0, "the guest sees it out", |c| !fire(&c.guest).burning());
    let (kept, body) = (condition(&c.host), vitality(&c.host, 2));
    c.until(30.0, "the guest's clothes are out too", |c| !c.host.world().resource::<HealthState>().bodies[&2].health.burning());
    println!("box {kept:.2}, guest {body:.0} when the fire was out, {:.0} when the clothes were", vitality(&c.host, 2));
    run_for(&mut c, 60);
    assert!(condition(&c.host) == kept && vitality(&c.host, 2) > 0.0);

    // Under full thrust the damaged box smokes and burns again, on both sides.
    let mut ticks = 0;
    while !fire(&c.host).burning() {
        c.host.world_mut().resource_mut::<TrialPower>().effort = 1.0;
        c.step();
        ticks += 1;
        assert!(ticks < 60 * 25, "no second fire: heat {}", c.host.world().resource::<JunctionBox>().heat);
    }
    println!("burns again after {:.1} s of full load", ticks as f64 / 60.0);
    assert!(ticks > 60 * 5);
    c.until(10.0, "the guest sees the second fire", |c| fire(&c.guest).burning());
    assert!((fire(&c.host).smoke - fire(&c.guest).smoke).abs() < 0.02 && fire(&c.host).smoke > 0.0, "the smoke stays a while");
}

#[test]
fn a_guest_who_joins_late_comes_into_the_same_fire() {
    let (mut h, port) = host(42400);
    light(&mut h);
    for _ in 0..60 * 30 {
        h.update();
    }
    assert!(fire(&h).flames.len() > 1);
    let mut c = crew(h, port);
    with_state(&mut c);
    c.until(10.0, "the guest has the fire and the smoke", |c| fire(&c.guest).burning() && fire(&c.guest).smoke > 0.05);
    c.until(20.0, "the same squares", |c| {
        let places = |a: &App| fire(a).flames.iter().map(|f| f.0).collect::<Vec<_>>();
        places(&c.host) == places(&c.guest)
    });
}
