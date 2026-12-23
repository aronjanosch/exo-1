//! The extinguisher aboard the Rustbucket (#395): taken in the hold, sprayed with the left button,
//! decided by the host, alone and in co-op.
use exo_app::precision::Wide;
use crate::starter_box::{button, joined, look};
use crate::starter_crew::*;
use avian3d::prelude::*;
use bevy::ecs::message::{MessageCursor, Messages};
use bevy::math::{DQuat, DVec3};
use bevy::prelude::*;
use exo_app::cargo::Crate;
use exo_app::controls::Controls;
use exo_app::items::{Items, LooseItem};
use exo_app::net_live::Net;
use exo_app::starter_ship::hold_spray::{HoldSpray, Spraying};
use exo_app::starter_ship::StarterShip;
use exo_app::walker::EYE_HEIGHT;
use item_core::wire::{self, Doing, SprayAsk, ToHost};

fn extinguishers(app: &mut App) -> Vec<DVec3> {
    let w = app.world_mut();
    w.query::<(&LooseItem, &Crate)>().iter(w).filter(|(l, _)| l.def == "extinguisher").map(|(_, c)| c.body.pos).collect()
}

/// The one extinguisher is on its hook, upright, its front to the hold.
fn hangs(app: &mut App) -> bool {
    let hook = app.world().resource::<StarterShip>().geo.anchor("extinguisher_hook");
    let w = app.world_mut();
    let all: Vec<_> = w.query::<(&LooseItem, &Crate)>().iter(w).filter(|(l, _)| l.def == "extinguisher").map(|(_, c)| (c.body.pos, c.body.rot())).collect();
    all.len() == 1 && all.iter().all(|(p, r)| p.distance(hook.at) < 0.01 && (*r * DVec3::Y).dot(DVec3::Y) > 0.999 && (*r * DVec3::Z).dot(hook.forward) > 0.999)
}

/// Percent in the extinguisher in this player's hand, as this side shows it.
fn tank(app: &App) -> Option<f64> {
    let v = &app.world().resource::<Items>().client.view;
    v.slot(v.selected).filter(|s| s.item.kind.as_str() == "extinguisher").and_then(|s| s.item.condition)
}

/// The same on the host's books.
fn booked(host: &App, player: u32) -> f64 {
    let inv = host.world().resource::<Items>().host.inventory(player);
    inv.slot(inv.selected).and_then(|s| s.item.condition).expect("an extinguisher in the hand")
}

/// F on the extinguisher from its spot.
fn take(app: &mut App) {
    let at = extinguishers(app)[0];
    let spot = anchor(app, "extinguisher_use");
    stand(app, spot + DVec3::Y * 0.02, true);
    look(app, at);
    app.world_mut().resource_mut::<Controls>().taps.push(KeyCode::KeyF);
}

/// Into the middle of the hold, looking at a ship-frame point; the direction there.
fn aim_in_hold(app: &mut App) -> DVec3 {
    let feet = anchor(app, "cargo_bay") + DVec3::Y * 0.02;
    stand(app, feet, true);
    let to = feet + DVec3::new(-2.0, 0.5, -1.5);
    look(app, to);
    (to - (feet + DVec3::Y * EYE_HEIGHT)).normalize()
}

#[derive(Default)]
struct Sprayed(MessageCursor<HoldSpray>);

impl Sprayed {
    fn read(&mut self, app: &App) -> Vec<HoldSpray> {
        self.0.read(app.world().resource::<Messages<HoldSpray>>()).copied().collect()
    }

    /// Messages over `ticks` updates of the host alone.
    fn count(&mut self, host: &mut App, ticks: usize) -> usize {
        (0..ticks)
            .map(|_| {
                host.update();
                self.read(host).len()
            })
            .sum()
    }
}

fn spraying(app: &App) -> Vec<u32> {
    app.world().resource::<Spraying>().0.iter().copied().collect()
}

/// The guest holds the extinguisher, stands in the hold and the host sprays for it.
fn guest_sprays(c: &mut Crew) -> (DVec3, Sprayed) {
    take(&mut c.guest);
    c.until(10.0, "the guest has the extinguisher", |c| tank(&c.guest).is_some() && extinguishers(&mut c.host).is_empty());
    let dir = aim_in_hold(&mut c.guest);
    heard(c);
    let mut seen = Sprayed::default();
    seen.read(&c.host);
    button(&mut c.guest, true);
    c.until(10.0, "the host sprays for the guest", |c| !seen.read(&c.host).is_empty());
    (dir, seen)
}

#[test]
fn the_guest_takes_the_extinguisher_and_the_host_sprays_for_it() {
    let mut c = joined(42000);
    c.until(10.0, "both see it hang upright on its hook", |c| hangs(&mut c.host) && hangs(&mut c.guest));
    let (dir, mut seen) = guest_sprays(&mut c);
    let eye = anchor(&c.guest, "cargo_bay") + DVec3::Y * (0.02 + EYE_HEIGHT);
    let every_tick = |c: &mut Crew, seen: &mut Sprayed, ticks: usize| {
        for i in 0..ticks {
            c.step();
            let got = seen.read(&c.host);
            assert_eq!(got.len(), 1, "tick {i}");
            let s = got[0];
            assert!(s.player == 2 && s.eye.distance(eye) < 0.3 && s.look.normalize().dot(dir) > 0.999, "tick {i}: {s:?}, eye {eye:?}, look {dir:?}");
        }
    };
    every_tick(&mut c, &mut seen, 90);
    // The ship flies and turns: ship-frame values do not move.
    fly_host(&mut c.host, 300.0, DVec3::new(30.0, 0.0, 0.0));
    let ship = trial_ship(&c.host);
    let turned = c.host.world().get::<Rotation>(ship).unwrap().0.wide() * DQuat::from_rotation_y(1.3);
    c.host.world_mut().get_mut::<Rotation>(ship).unwrap().0 = turned.as_quat();
    c.host.world_mut().get_mut::<AngularVelocity>(ship).unwrap().0 = (turned * DVec3::Y * 0.2).as_vec3();
    every_tick(&mut c, &mut seen, 90);

    let (h, g) = (booked(&c.host, 2), tank(&c.guest).unwrap());
    assert!(h < 98.0 && g < 98.0 && (h - g).abs() <= 1.0, "host {h}, guest {g}");
    assert_eq!((spraying(&c.host), spraying(&c.guest)), (vec![2], vec![2]));
    let public = |c: &Crew| c.guest.world().resource::<Items>().public.iter().any(|(p, s)| *p == 2 && s.doing == Doing::Spraying);
    assert!(public(&c), "the others hear of it by the public status");

    button(&mut c.guest, false);
    run_for(&mut c, 30);
    seen.read(&c.host);
    let left = booked(&c.host, 2);
    for _ in 0..30 {
        c.step();
        assert!(seen.read(&c.host).is_empty());
    }
    assert_eq!((booked(&c.host, 2), spraying(&c.host), spraying(&c.guest)), (left, vec![], vec![]));
}

#[test]
fn a_bare_ask_and_an_empty_tank_spray_nothing() {
    let mut c = joined(42400);
    let mut seen = Sprayed::default();
    let ask = |c: &mut Crew| {
        let a = SprayAsk::Aim { eye: [0.0; 3], dir: [0.0, 0.0, -1.0] };
        assert!(c.guest.world_mut().resource_mut::<Net>().send_reliable(None, &wire::encode(&ToHost::Spray(a))));
    };
    aim_in_hold(&mut c.guest);
    heard(&mut c);
    button(&mut c.guest, true);
    ask(&mut c);
    for _ in 0..30 {
        c.step();
        assert!(seen.read(&c.host).is_empty(), "nothing in the hand");
    }
    button(&mut c.guest, false);

    take(&mut c.guest);
    c.until(10.0, "the guest has the extinguisher", |c| tank(&c.guest).is_some() && extinguishers(&mut c.host).is_empty());
    let w = c.host.world_mut();
    let slot = w.resource::<Items>().host.inventory(2).selected;
    w.resource_mut::<Items>().wear(0.0, 2, slot, 200.0);
    c.until(10.0, "the guest's tank is empty", |c| tank(&c.guest) == Some(0.0));
    aim_in_hold(&mut c.guest);
    heard(&mut c);
    button(&mut c.guest, true);
    ask(&mut c);
    for _ in 0..30 {
        c.step();
        assert!(seen.read(&c.host).is_empty(), "empty");
    }
    let shown = &c.guest.world().resource::<exo_app::gameplay::Gameplay>().shown;
    assert_eq!(shown.iter().filter(|l| l.text == "The extinguisher is empty").count(), 1, "{shown:?}");
}

#[test]
fn a_guest_who_is_lost_or_leaves_stops_spraying() {
    let mut c = joined(42800);
    let (_, mut seen) = guest_sprays(&mut c);
    // Lost: no word at all.
    seen.count(&mut c.host, 180);
    assert_eq!(seen.count(&mut c.host, 30), 0, "a lost guest still sprays");

    c.until(10.0, "heard again, it sprays again", |c| !seen.read(&c.host).is_empty());
    c.guest.world_mut().resource_mut::<Net>().say_bye();
    std::thread::sleep(std::time::Duration::from_millis(50));
    seen.count(&mut c.host, 10);
    assert_eq!(seen.count(&mut c.host, 30), 0, "a guest who left still sprays");
    assert!(spraying(&c.host).is_empty());
}

#[test]
fn alone_the_player_sprays_until_they_let_go() {
    let mut a = app();
    a.update();
    take(&mut a);
    for _ in 0..30 {
        a.update();
    }
    assert_eq!(tank(&a), Some(100.0));
    let dir = aim_in_hold(&mut a);
    let mut seen = Sprayed::default();
    seen.read(&a);
    button(&mut a, true);
    a.update();
    a.update();
    seen.read(&a);
    for _ in 0..120 {
        a.update();
        let got = seen.read(&a);
        assert_eq!(got.len(), 1);
        assert!(got[0].player == 1 && got[0].look.dot(dir) > 0.999, "{:?}", got[0]);
    }
    assert!((95.0..97.0).contains(&tank(&a).unwrap()), "{:?}", tank(&a));
    assert_eq!(spraying(&a), [1]);
    button(&mut a, false);
    seen.count(&mut a, 3);
    assert_eq!(seen.count(&mut a, 30), 0);
    assert!(spraying(&a).is_empty());
}
