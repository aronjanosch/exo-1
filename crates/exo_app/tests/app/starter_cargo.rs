//! Cases and deck rails in co-op on the starter ship (#391): two app instances over loopback.
//! Every wait polls for an outcome with a time limit.
use crate::starter_crew::*;
use avian3d::prelude::*;
use bevy::ecs::message::{MessageCursor, Messages};
use bevy::math::DVec3;
use bevy::prelude::*;
use exo_app::cargo::{Crate, Crates};
use exo_app::cargo_motion::{CaseCaught, CaseSetDown, CaseSlide, HullStress, ShipTouchdown, SlidePhase, SlidingCases};
use exo_app::controls::Controls;
use exo_app::crate_net::{CrateId, CrateNet, RemoteHeld};
use exo_app::grab::Grab;
use exo_app::items_net::LooseView;
use exo_app::menu::{start_session_with, Session};
use exo_app::net_live::Net;
use exo_app::ship::Ship;
use exo_app::restraint::{CaseImpact, CaseStruck, SecureRequest, Secured, SecuredAt, ShipRails};
use exo_app::walker::{Player, EYE_HEIGHT};
use device_core::leaf::Motion;
use exo_app::starter_ship::mechanisms::Which;
use grab_core::rails::SpotState;
use grab_core::Reach;
use item_core::cargo_wire::CrateAsk;
use item_core::wire::{self, ToHost};
use walker_core::Frame;

/// A case as a process has it.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Case {
    e: Entity,
    id: u32,
    aboard: bool,
    pub(crate) pos: DVec3,
    half: DVec3,
    asleep: bool,
    view: bool,
    remote_held: bool,
    secured: bool,
    condition: f64,
    size: usize,
}

pub(crate) fn cases(app: &mut App) -> Vec<Case> {
    let ship = trial_ship(app);
    let w = app.world_mut();
    let mut q = w.query::<(Entity, &CrateId, &Crate, Has<LooseView>, Has<RemoteHeld>, Has<Secured>)>();
    let mut v: Vec<Case> = q.iter(w).map(|(e, i, c, view, remote_held, secured)| Case { e, id: i.0, aboard: c.ship == Some(ship), pos: c.body.pos, half: c.body.half, asleep: c.body.asleep, view, remote_held, secured, condition: c.condition, size: c.size }).collect();
    v.sort_by_key(|c| c.id);
    v
}

pub(crate) fn case(app: &mut App, id: u32) -> Case {
    cases(app).into_iter().find(|c| c.id == id).expect("the case")
}

/// The id of the small (fragile) or medium (sturdy) case on the host.
pub(crate) fn id_of(app: &mut App, size: &str) -> u32 {
    let row = app.world().resource::<Crates>().0.sizes.iter().position(|s| s.name == size).unwrap();
    cases(app).into_iter().find(|c| c.size == row).expect("the trial's case").id
}

/// Connected, the guest has the host's two cases and their parts' state.
fn with_cases(c: &mut Crew) {
    with_state(c);
    c.until(20.0, "the guest has both cases", |c| {
        let g = cases(&mut c.guest);
        g.len() == 2 && g.iter().all(|x| x.view) && cases(&mut c.host).len() == 2
    });
}

pub(crate) fn book(app: &App, id: u32) -> Option<u32> {
    app.world().resource::<CrateNet>().book.holder(id)
}

fn holds(app: &App) -> bool {
    app.world().resource::<Grab>().held.is_some()
}

pub(crate) fn shown(app: &App, text: &str) -> bool {
    app.world().resource::<exo_app::gameplay::Gameplay>().shown.iter().any(|l| l.text == text)
}

fn rails(app: &mut App) -> Vec<SpotState> {
    let ship = trial_ship(app);
    app.world().get::<ShipRails>(ship).expect("rails").bay.state.clone()
}

fn spot_floor(app: &mut App, i: usize) -> DVec3 {
    let ship = trial_ship(app);
    app.world().get::<ShipRails>(ship).unwrap().bay.spots[i].floor()
}

/// Puts a case of the host's into its cabin at `at` (ship frame, floor point), at rest.
pub(crate) fn put_aboard(host: &mut App, id: u32, at: DVec3) {
    let ship = trial_ship(host);
    let w = host.world_mut();
    let mut q = w.query::<(&CrateId, &mut Crate)>();
    let (_, mut c) = q.iter_mut(w).find(|(i, _)| i.0 == id).expect("case");
    c.ship = Some(ship);
    c.planet = None;
    c.body.pos = at + DVec3::Y * (c.body.half.y + 0.006);
    c.body.vel = DVec3::ZERO;
    c.body.forward = DVec3::NEG_Z;
    c.body.up = DVec3::Y;
    c.body.wake();
}

/// Both sides have the case in the cabin at the same place, at rest on the host.
pub(crate) fn agreed(c: &mut Crew, id: u32) -> Option<f64> {
    let (h, g) = (case(&mut c.host, id), case(&mut c.guest, id));
    (h.aboard && g.aboard && h.asleep && g.view).then(|| h.pos.distance(g.pos)).filter(|d| *d < 0.02)
}

/// The grab, as F in front of the case starts it.
pub(crate) fn take(app: &mut App, id: u32) {
    let e = case(app, id).e;
    let ship = trial_ship(app);
    let w = app.world_mut();
    let cfg = w.resource::<exo_app::tuning::Tuning>().grab;
    let table = w.resource::<Crates>().0.clone();
    let (p, r) = (w.get::<Position>(ship).unwrap().0, w.get::<Rotation>(ship).unwrap().0);
    let frame = Frame { origin: p, rot: r };
    let (eye, look) = {
        let pl = w.query::<&Player>().single(w).unwrap();
        let f = if pl.ship.is_some() { frame } else { Frame::IDENTITY };
        (pl.world_pos(f) + pl.world_up(f) * EYE_HEIGHT, f.rot * pl.w.forward)
    };
    w.resource_scope(|w, mut grab: Mut<Grab>| {
        let c = w.get::<Crate>(e).unwrap();
        grab.start(&cfg, e, c, &table.sizes[c.size], Reach::Hands, eye, look, &frame);
    });
}

/// F with the case in the hands: a deliberate set-down.
fn set_down(app: &mut App) {
    let mut grab = app.world_mut().resource_mut::<Grab>();
    let e = grab.held.expect("holding").crate_e;
    grab.set_down.push(e);
    grab.release();
}

/// Walker position in the ship frame.
fn local_walker(app: &mut App) -> DVec3 {
    let ship = trial_ship(app);
    let (p, r) = (app.world().get::<Position>(ship).unwrap().0, app.world().get::<Rotation>(ship).unwrap().0);
    let (aboard, at) = player(app, |pl| (pl.ship.is_some(), pl.w.pos));
    if aboard { at } else { r.inverse() * (at - p) }
}

/// Turns the guest towards a ship-frame point.
pub(crate) fn face(app: &mut App, to: DVec3) {
    let ship = trial_ship(app);
    let (p, r) = (app.world().get::<Position>(ship).unwrap().0, app.world().get::<Rotation>(ship).unwrap().0);
    player(app, |pl| {
        let dir = if pl.ship.is_some() {
            let d = to - pl.w.pos;
            DVec3::new(d.x, 0.0, d.z)
        } else {
            let up = pl.up;
            let d = p + r * to - pl.w.pos;
            d - up * d.dot(up)
        };
        if dir.length() > 1e-3 {
            pl.w.forward = dir.normalize();
        }
    });
}

/// The guest walks with its own keys until it is within `near` of `to` (horizontally).
fn walk_to(c: &mut Crew, to: DVec3, near: f64) {
    c.guest.world_mut().resource_mut::<Controls>().held.insert(KeyCode::KeyW);
    c.until(30.0, "the guest walks there", |c| {
        face(&mut c.guest, to);
        let d = local_walker(&mut c.guest) - to;
        d.x.hypot(d.z) < near
    });
    c.guest.world_mut().resource_mut::<Controls>().held.remove(&KeyCode::KeyW);
}

/// Sends an ask of the guest's past its own checks.
fn ask(guest: &mut App, a: CrateAsk) {
    assert!(guest.world_mut().resource_mut::<Net>().send_reliable(None, &wire::encode(&ToHost::Crate(a))));
}

fn secure(app: &mut App, id: u32) {
    let e = case(app, id).e;
    app.world_mut().write_message(SecureRequest::Secure(e));
}

fn release(app: &mut App, id: u32) {
    let e = case(app, id).e;
    app.world_mut().write_message(SecureRequest::Release(e));
}

fn ramp_down(c: &mut Crew) {
    use_control(&mut c.host, |m| m.ramp_inside);
    c.until(20.0, "both ramps are down", |c| both_at(c, Which::Ramp, Motion::Open));
}

#[test]
fn the_guest_carries_a_case_from_the_apron_into_the_bay_and_sets_it_down() {
    let (h, port) = host(31000);
    let mut c = crew(h, port);
    with_cases(&mut c);
    ramp_down(&mut c);
    let id = id_of(&mut c.host, "medium");
    let at = case(&mut c.guest, id).pos;
    // The case lies on the apron, in the planet frame: find it in the ship's.
    let ship = trial_ship(&c.guest);
    let (p, r) = (c.guest.world().get::<Position>(ship).unwrap().0, c.guest.world().get::<Rotation>(ship).unwrap().0);
    let local = r.inverse() * (at - p);
    stand(&mut c.guest, DVec3::new(local.x, 0.1, local.z + 1.3), false);
    face(&mut c.guest, local);
    heard(&mut c);
    take(&mut c.guest, id);
    c.until(10.0, "the host books the case to the guest", |c| book(&c.host, id) == Some(2) && case(&mut c.host, id).remote_held);

    let hinge = c.guest.world().resource::<exo_app::starter_ship::StarterShip>().geo.anchor("ramp_hinge");
    let foot = DVec3::new(0.0, 0.0, hinge.at.z + hinge.size.y + 1.5);
    walk_to(&mut c, DVec3::new(local.x, 0.0, foot.z), 0.5);
    walk_to(&mut c, foot, 0.4);
    let bay = anchor(&c.guest, "cargo_bay");
    walk_to(&mut c, DVec3::new(0.0, bay.y, bay.z + 1.0), 0.5);
    assert!(holds(&c.guest), "carried all the way, breaks {}", c.guest.world().resource::<Grab>().breaks);
    assert_eq!(player(&mut c.guest, |p| p.ship), Some(ship), "aboard");
    let carried = case(&mut c.guest, id);
    assert!(carried.aboard && !carried.view, "{carried:?}");
    assert!(case(&mut c.host, id).aboard && case(&mut c.host, id).remote_held);
    set_down(&mut c.guest);
    let mut gap = 0.0;
    c.until(20.0, "both agree where it stands in the bay", |c| agreed(c, id).is_some_and(|d| {
        gap = d;
        true
    }));
    run_for(&mut c, 60);
    let (hc, gc) = (case(&mut c.host, id), case(&mut c.guest, id));
    println!("set down: host {:?}, guest {:?}, apart {:.4} m (first agreement {gap:.4})", hc.pos, gc.pos, hc.pos.distance(gc.pos));
    assert!(hc.aboard && !hc.view && !hc.remote_held && hc.pos.distance(gc.pos) < 0.02);
    assert!((hc.pos.y - hc.half.y - bay.y).abs() < 0.05, "on the deck: {}", hc.pos.y);
    assert_eq!((cases(&mut c.host).len(), cases(&mut c.guest).len()), (2, 2));
    assert_eq!(book(&c.host, id), None);
    assert_eq!((hc.condition, gc.condition), (1.0, 1.0));
    // And a throw in the cabin goes on under the host's physics, with the guest's velocity.
    face(&mut c.guest, gc.pos);
    heard(&mut c);
    take(&mut c.guest, id);
    c.until(10.0, "picked up again", |c| book(&c.host, id) == Some(2));
    run_for(&mut c, 40);
    let stair = anchor(&c.guest, "stair_foot");
    face(&mut c.guest, stair);
    run_for(&mut c, 40);
    let before = case(&mut c.guest, id).pos;
    let e = case(&mut c.guest, id).e;
    c.guest.world_mut().get_mut::<Crate>(e).unwrap().body.vel = DVec3::new(0.0, 1.0, -4.0);
    c.guest.world_mut().resource_mut::<Grab>().release();
    c.until(20.0, "it flew on and lies where both see it", |c| agreed(c, id).is_some() && case(&mut c.host, id).pos.distance(before) > 0.5);
    println!("thrown {:.2} m", case(&mut c.host, id).pos.distance(before));
}

#[test]
fn guest_and_host_secure_and_release_each_others_cases() {
    let (h, port) = host(31400);
    let mut c = crew(h, port);
    with_cases(&mut c);
    let (small, medium) = (id_of(&mut c.host, "small"), id_of(&mut c.host, "medium"));
    let fore = spot_floor(&mut c.host, 0);
    put_aboard(&mut c.host, small, fore + DVec3::new(0.1, 0.0, 0.1));
    let bay = anchor(&c.guest, "cargo_bay");
    stand(&mut c.guest, DVec3::new(fore.x + 1.3, bay.y + 0.02, fore.z), true);
    c.until(20.0, "the case stands on the fore spot on both", |c| agreed(c, small).is_some());
    heard(&mut c);

    // The guest secures: at once on its side, then on the host.
    secure(&mut c.guest, small);
    c.guest.update();
    assert!(case(&mut c.guest, small).secured, "the guest's latch moves at once");
    assert!(matches!(rails(&mut c.guest)[0], SpotState::Secured(_)));
    c.until(10.0, "the host has it secured", |c| case(&mut c.host, small).secured && matches!(rails(&mut c.host)[0], SpotState::Secured(_)));
    run_for(&mut c, 60);
    let (hc, gc) = (case(&mut c.host, small), case(&mut c.guest, small));
    assert!(gc.secured && hc.pos.distance(gc.pos) < 0.02, "{hc:?} {gc:?}");
    let ship = trial_ship(&c.guest);
    let e = case(&mut c.guest, small).e;
    assert_eq!(c.guest.world().get::<SecuredAt>(e).map(|s| s.id.clone()), Some("fore".into()), "{ship:?}");

    // The guest releases.
    release(&mut c.guest, small);
    c.until(10.0, "released on both", |c| !case(&mut c.host, small).secured && !case(&mut c.guest, small).secured && matches!(rails(&mut c.host)[0], SpotState::Released(_)) && matches!(rails(&mut c.guest)[0], SpotState::Released(_)));
    run_for(&mut c, 60);
    assert!(case(&mut c.host, small).pos.distance(case(&mut c.guest, small).pos) < 0.02);

    // The host secures the other one on the aft spot; the guest sees it and releases it.
    let aft = spot_floor(&mut c.host, 1);
    put_aboard(&mut c.host, medium, aft);
    stand(&mut c.host, DVec3::new(aft.x + 1.3, bay.y + 0.02, aft.z), true);
    c.until(20.0, "the second case stands on the aft spot", |c| agreed(c, medium).is_some());
    secure(&mut c.host, medium);
    c.until(10.0, "the guest sees the host's secure", |c| case(&mut c.guest, medium).secured && matches!(rails(&mut c.guest)[1], SpotState::Secured(_)));
    assert!(case(&mut c.host, medium).secured);
    stand(&mut c.guest, DVec3::new(aft.x + 1.3, bay.y + 0.02, aft.z + 0.9), true);
    heard(&mut c);
    release(&mut c.guest, medium);
    c.until(10.0, "the host has the guest's release", |c| !case(&mut c.host, medium).secured && !case(&mut c.guest, medium).secured);
    // And the host releases what the guest secured.
    heard(&mut c);
    stand(&mut c.guest, DVec3::new(fore.x + 1.3, bay.y + 0.02, fore.z), true);
    heard(&mut c);
    // Lift it out of the just-released state, so F secures it again.
    put_aboard(&mut c.host, small, fore + DVec3::X * 1.5);
    run_for(&mut c, 30);
    put_aboard(&mut c.host, small, fore);
    c.until(20.0, "back on the fore spot", |c| agreed(c, small).is_some());
    // The case's solid copy pushed the guest aside on its way.
    stand(&mut c.guest, DVec3::new(fore.x + 1.3, bay.y + 0.02, fore.z), true);
    heard(&mut c);
    secure(&mut c.guest, small);
    c.until(10.0, "secured again", |c| case(&mut c.host, small).secured);
    stand(&mut c.host, DVec3::new(fore.x + 1.3, bay.y + 0.02, fore.z), true);
    run_for(&mut c, 10);
    release(&mut c.host, small);
    c.until(10.0, "the guest sees the host's release", |c| !case(&mut c.guest, small).secured && matches!(rails(&mut c.guest)[0], SpotState::Released(_)));
}

#[test]
fn reach_taken_and_secured_are_refused_and_of_two_at_once_one_wins() {
    let (h, port) = host(31800);
    let mut c = crew(h, port);
    with_cases(&mut c);
    let (small, medium) = (id_of(&mut c.host, "small"), id_of(&mut c.host, "medium"));
    let bay = anchor(&c.guest, "cargo_bay");
    let (fore, aft) = (spot_floor(&mut c.host, 0), spot_floor(&mut c.host, 1));
    put_aboard(&mut c.host, small, fore);
    put_aboard(&mut c.host, medium, aft);
    c.until(20.0, "both cases stand in the bay", |c| agreed(c, small).is_some() && agreed(c, medium).is_some());

    // Out of reach: the asks prove nothing.
    stand(&mut c.guest, DVec3::new(2.5, bay.y + 0.02, fore.z + 1.5), true);
    heard(&mut c);
    ask(&mut c.guest, CrateAsk::Take { id: small });
    c.until(10.0, "the far take is refused", |c| c.guest.world().resource::<CrateNet>().refused.contains(&small));
    assert_eq!(book(&c.host, small), None);
    ask(&mut c.guest, CrateAsk::Secure { id: small });
    c.until(10.0, "the far secure is refused with the text", |c| shown(&c.guest, "Too far away"));
    assert!(!case(&mut c.host, small).secured);

    // Secured blocks a take.
    stand(&mut c.host, DVec3::new(fore.x + 1.3, bay.y + 0.02, fore.z), true);
    run_for(&mut c, 10);
    secure(&mut c.host, small);
    c.until(10.0, "the host secured it", |c| case(&mut c.guest, small).secured);
    stand(&mut c.guest, DVec3::new(fore.x + 1.3, bay.y + 0.02, fore.z + 0.8), true);
    heard(&mut c);
    c.guest.world_mut().resource_mut::<CrateNet>().refused.clear();
    ask(&mut c.guest, CrateAsk::Take { id: small });
    c.until(10.0, "a secured case is not given", |c| c.guest.world().resource::<CrateNet>().refused.contains(&small));
    assert!(shown(&c.guest, "Release it first") && book(&c.host, small).is_none() && case(&mut c.host, small).secured);

    // The host secures while the guest holds: refused, the guest keeps the case.
    stand(&mut c.guest, DVec3::new(aft.x + 1.3, bay.y + 0.02, aft.z), true);
    face(&mut c.guest, aft);
    heard(&mut c);
    take(&mut c.guest, medium);
    c.until(10.0, "the guest holds the medium case", |c| book(&c.host, medium) == Some(2));
    stand(&mut c.host, DVec3::new(aft.x + 1.3, bay.y + 0.02, aft.z - 0.8), true);
    run_for(&mut c, 30);
    secure(&mut c.host, medium);
    run_for(&mut c, 30);
    assert!(!case(&mut c.host, medium).secured && book(&c.host, medium) == Some(2) && holds(&c.guest));
    // The host takes what the guest holds: refused.
    face(&mut c.host, aft);
    take(&mut c.host, medium);
    run_for(&mut c, 30);
    assert!(!holds(&c.host) && book(&c.host, medium) == Some(2) && holds(&c.guest));
    set_down(&mut c.guest);
    put_aboard_after_release(&mut c, medium, aft);

    // The guest secures while the host grabs: the hold wins, the guest's latch goes back.
    face(&mut c.host, aft);
    take(&mut c.host, medium);
    c.host.update();
    assert_eq!(book(&c.host, medium), Some(1));
    secure(&mut c.guest, medium);
    c.guest.update();
    c.until(10.0, "the guest's secure is undone", |c| !case(&mut c.guest, medium).secured && matches!(rails(&mut c.guest)[1], SpotState::Free));
    assert!(!case(&mut c.host, medium).secured && holds(&c.host));
    set_down(&mut c.host);
    put_aboard_after_release(&mut c, medium, aft);

    // Both grab in the same tick: exactly one holds it.
    face(&mut c.host, aft);
    face(&mut c.guest, aft);
    heard(&mut c);
    take(&mut c.host, medium);
    take(&mut c.guest, medium);
    c.until(10.0, "one holder, agreed", |c| match book(&c.host, medium) {
        Some(1) => holds(&c.host) && !holds(&c.guest),
        Some(2) => holds(&c.guest) && !holds(&c.host),
        _ => false,
    });
    run_for(&mut c, 60);
    assert!(holds(&c.host) != holds(&c.guest), "it stays that way");
    let winner = if holds(&c.host) { &mut c.host } else { &mut c.guest };
    winner.world_mut().resource_mut::<Grab>().release();
    c.until(10.0, "free again", |c| book(&c.host, medium).is_none());
    assert_eq!((cases(&mut c.host).len(), cases(&mut c.guest).len()), (2, 2), "no case lost or doubled");

    // The host takes the case the guest has just thrown.
    put_aboard_after_release(&mut c, medium, aft);
    face(&mut c.guest, aft);
    heard(&mut c);
    take(&mut c.guest, medium);
    c.until(10.0, "the guest holds it", |c| book(&c.host, medium) == Some(2));
    run_for(&mut c, 20);
    c.guest.world_mut().resource_mut::<Grab>().release();
    c.until(10.0, "let go", |c| book(&c.host, medium).is_none());
    let at = case(&mut c.host, medium).pos;
    face(&mut c.host, at);
    take(&mut c.host, medium);
    c.until(10.0, "the host has it, the guest sees so", |c| holds(&c.host) && book(&c.guest, medium) == Some(1) && case(&mut c.guest, medium).view);

    // Despawned while held by the guest.
    set_down(&mut c.host);
    put_aboard_after_release(&mut c, medium, aft);
    face(&mut c.guest, aft);
    heard(&mut c);
    take(&mut c.guest, medium);
    c.until(10.0, "the guest holds it", |c| book(&c.host, medium) == Some(2));
    let e = case(&mut c.host, medium).e;
    c.host.world_mut().despawn(e);
    c.until(10.0, "gone on both, the guest's hands are free", |c| cases(&mut c.guest).len() == 1 && !holds(&c.guest));
    assert_eq!(book(&c.host, medium), None);
}

fn put_aboard_after_release(c: &mut Crew, id: u32, at: DVec3) {
    c.until(10.0, "free", |c| book(&c.host, id).is_none());
    run_for(c, 5);
    put_aboard(&mut c.host, id, at);
    c.until(20.0, "back on its place on both", |c| agreed(c, id).is_some());
}

#[test]
fn a_guest_who_drops_while_holding_in_the_flying_ship_leaves_the_case_aboard() {
    let (h, port) = host(32200);
    let mut c = crew(h, port);
    with_cases(&mut c);
    let id = id_of(&mut c.host, "medium");
    let aft = spot_floor(&mut c.host, 1);
    put_aboard(&mut c.host, id, aft);
    let bay = anchor(&c.guest, "cargo_bay");
    stand(&mut c.guest, DVec3::new(aft.x + 1.3, bay.y + 0.02, aft.z), true);
    c.until(20.0, "the case stands in the bay", |c| agreed(c, id).is_some());
    fly_host(&mut c.host, 60.0, DVec3::new(30.0, 0.0, 0.0));
    face(&mut c.guest, aft);
    heard(&mut c);
    take(&mut c.guest, id);
    c.until(10.0, "the guest holds it in flight", |c| book(&c.host, id) == Some(2) && case(&mut c.host, id).remote_held);
    run_for(&mut c, 60);
    let held = case(&mut c.host, id);
    assert!(held.aboard, "{held:?}");
    c.guest.world_mut().resource_mut::<Net>().say_bye();
    c.guest = app();
    let mut woke = false;
    for _ in 0..20 {
        c.host.update();
        let k = case(&mut c.host, id);
        woke |= !k.view && !k.asleep;
    }
    let after = case(&mut c.host, id);
    assert!(woke, "it falls to the deck under the host's physics: {after:?}");
    assert!(after.aboard && !after.view && !after.remote_held, "{after:?}");
    assert!(after.pos.distance(held.pos) < 1.5, "{:?} -> {:?}", held.pos, after.pos);
    assert_eq!(book(&c.host, id), None);
    assert_eq!(cases(&mut c.host).len(), 2, "once");

    // A second guest on the slot gets it where it is.
    let t0 = std::time::Instant::now();
    while t0.elapsed().as_millis() < 1300 {
        c.host.update();
        std::thread::sleep(std::time::Duration::from_millis(2));
    }
    join(&mut c.guest, c.port);
    c.until(30.0, "the rejoined guest has it", |c| cases(&mut c.guest).len() == 2 && agreed(c, id).is_some());
}

#[test]
fn a_late_joiner_gets_the_secured_and_the_damaged_case() {
    let (mut h, port) = host(32600);
    for _ in 0..30 {
        h.update();
    }
    let (small, medium) = (id_of(&mut h, "small"), id_of(&mut h, "medium"));
    let fore = spot_floor(&mut h, 0);
    put_aboard(&mut h, medium, fore);
    let bay = anchor(&h, "cargo_bay");
    stand(&mut h, DVec3::new(fore.x + 1.3, bay.y + 0.02, fore.z), true);
    for _ in 0..90 {
        h.update();
    }
    secure(&mut h, medium);
    let e = case(&mut h, small).e;
    h.world_mut().get_mut::<Crate>(e).unwrap().condition = 0.4;
    for _ in 0..30 {
        h.update();
    }
    assert!(case(&mut h, medium).secured);
    let mut c = crew(h, port);
    with_state(&mut c);
    c.until(20.0, "the guest has both", |c| cases(&mut c.guest).len() == 2 && case(&mut c.guest, medium).secured);
    run_for(&mut c, 30);
    let (hm, gm) = (case(&mut c.host, medium), case(&mut c.guest, medium));
    assert!(gm.aboard && hm.pos.distance(gm.pos) < 0.02, "{hm:?} {gm:?}");
    assert!(matches!(rails(&mut c.guest)[0], SpotState::Secured(k) if k == gm.e.to_bits()));
    assert_eq!(c.guest.world().get::<SecuredAt>(gm.e).map(|s| s.id.clone()), Some("fore".into()));
    assert_eq!((case(&mut c.host, small).condition, case(&mut c.guest, small).condition), (0.4, 0.4));
    let e = case(&mut c.guest, small).e;
    assert!(c.guest.world().get::<exo_app::restraint::Fragile>(e).is_some());
    assert!(c.guest.world().get::<exo_app::restraint::Sturdy>(gm.e).is_some());
    assert_eq!(c.guest.world().get::<exo_app::starter_ship::cargo::TrialCase>(gm.e).map(|t| t.0), Some("case_medium"));
}

struct Hits {
    cursor: MessageCursor<CaseImpact>,
    seen: Vec<CaseImpact>,
}

impl Hits {
    fn new() -> Hits {
        Hits { cursor: MessageCursor::default(), seen: Vec::new() }
    }
    fn read(&mut self, app: &App) {
        self.seen.extend(self.cursor.read(app.world().resource::<Messages<CaseImpact>>()).copied());
    }
}

#[test]
fn a_loose_case_in_flight_slides_alike_on_both_and_its_hits_are_told_once() {
    let (h, port) = host(33000);
    let mut c = crew(h, port);
    with_cases(&mut c);
    let id = id_of(&mut c.host, "small");
    let bay = anchor(&c.guest, "cargo_bay");
    put_aboard(&mut c.host, id, DVec3::new(0.0, bay.y, bay.z));
    let mess = anchor(&c.guest, "mess");
    stand(&mut c.guest, mess + DVec3::Y * 0.02, true);
    c.until(20.0, "the case lies in the bay", |c| agreed(c, id).is_some());
    fly_host(&mut c.host, 80.0, DVec3::new(20.0, 0.0, 0.0));
    run_for(&mut c, 120);
    let (mut hh, mut gh) = (Hits::new(), Hits::new());
    hh.read(&c.host);
    gh.read(&c.guest);
    hh.seen.clear();
    gh.seen.clear();
    // (host time, place in the ship)
    let mut host_path: Vec<(f64, DVec3)> = Vec::new();
    let mut guest_path: Vec<(f64, DVec3)> = Vec::new();
    let kicks = [DVec3::new(6.0, 0.0, 0.0), DVec3::new(-6.0, 0.0, 0.0), DVec3::new(0.0, 1.0, -5.0), DVec3::new(0.0, 0.0, 5.0)];
    let mut travelled = 0.0;
    let mut last = case(&mut c.host, id).pos;
    for kick in kicks {
        let e = case(&mut c.host, id).e;
        let mut k = c.host.world_mut().get_mut::<Crate>(e).unwrap();
        k.body.vel = kick;
        k.body.wake();
        // Paced to real tick time: samples are stamped with shared (wall) time, so a test running
        // faster than the game would measure its own speed-up.
        let mut next = std::time::Instant::now();
        for _ in 0..120 {
            next = (next + std::time::Duration::from_secs_f64(1.0 / 60.0)).max(std::time::Instant::now());
            c.step();
            std::thread::sleep(next.saturating_duration_since(std::time::Instant::now()));
            hh.read(&c.host);
            gh.read(&c.guest);
            let at = case(&mut c.host, id);
            assert!(at.aboard, "{at:?}");
            travelled += at.pos.distance(last);
            last = at.pos;
            host_path.push((c.host.world().resource::<Net>().server_now(), at.pos));
            let g = case(&mut c.guest, id);
            assert!(g.aboard, "the guest's copy stays in the cabin: {g:?}");
            guest_path.push((c.guest.world().resource::<Net>().playout_time(), g.pos));
        }
    }
    run_for(&mut c, 60);
    hh.read(&c.host);
    gh.read(&c.guest);
    let mut errors: Vec<f64> = guest_path
        .iter()
        .filter_map(|&(t, p)| {
            let i = host_path.iter().position(|h| h.0 >= t)?;
            if i == 0 {
                return None;
            }
            let (a, b) = (host_path[i - 1], host_path[i]);
            Some(p.distance(a.1.lerp(b.1, ((t - a.0) / (b.0 - a.0).max(1e-9)).clamp(0.0, 1.0))))
        })
        .collect();
    errors.sort_by(f64::total_cmp);
    let mean = errors.iter().sum::<f64>() / errors.len() as f64;
    let p95 = errors[errors.len() * 95 / 100];
    let max = *errors.last().unwrap();
    println!("loose case in flight: slid {travelled:.1} m; guest against host at the same time, mm: mean {:.1}, p95 {:.1}, max {:.1} ({} samples)", mean * 1e3, p95 * 1e3, max * 1e3, errors.len());
    assert!(travelled > 3.0, "it did slide: {travelled}");
    assert!(p95 < 0.1 && max < 0.3, "p95 {p95} max {max}");
    let told = |h: &Hits| h.seen.iter().map(|x| (x.id, (x.condition * 1e6).round() as i64, (x.speed * 1e3).round() as i64)).collect::<Vec<_>>();
    println!("hits host {:?}\nhits guest {:?}", told(&hh), told(&gh));
    assert!(!hh.seen.is_empty());
    assert_eq!(told(&hh), told(&gh));
    assert!(hh.seen.iter().all(|x| x.id == Some(id) && x.mass > 0.0 && x.speed >= 1.0));
    assert_eq!(case(&mut c.host, id).condition, case(&mut c.guest, id).condition);
}

#[test]
fn the_guest_cannot_walk_through_a_case_in_the_cabin_and_can_stand_on_it() {
    let (h, port) = host(33400);
    let mut c = crew(h, port);
    with_cases(&mut c);
    let id = id_of(&mut c.host, "medium");
    let bay = anchor(&c.guest, "cargo_bay");
    let spot = DVec3::new(0.0, bay.y, bay.z);
    put_aboard(&mut c.host, id, spot);
    stand(&mut c.guest, spot + DVec3::new(0.0, 0.02, 2.0), true);
    c.until(20.0, "the case stands in the bay", |c| agreed(c, id).is_some());
    for flying in [false, true] {
        if flying {
            fly_host(&mut c.host, 60.0, DVec3::new(30.0, 0.0, 0.0));
            run_for(&mut c, 120);
        }
        stand(&mut c.guest, spot + DVec3::new(0.0, 0.02, 2.0), true);
        heard(&mut c);
        let at = case(&mut c.guest, id);
        c.guest.world_mut().resource_mut::<Controls>().held.insert(KeyCode::KeyW);
        let mut closest = f64::MAX;
        for _ in 0..120 {
            face(&mut c.guest, spot - DVec3::Z * 3.0);
            c.step();
            let p = local_walker(&mut c.guest);
            if (p.y - spot.y).abs() < 0.2 {
                closest = closest.min(p.z - at.pos.z);
            }
        }
        c.guest.world_mut().resource_mut::<Controls>().held.remove(&KeyCode::KeyW);
        println!("flying {flying}: the guest stopped {closest:.3} m short of the case's middle (half {:.2})", at.half.z);
        assert!(closest > at.half.z, "walked into it: {closest}");

        // On top of it.
        stand(&mut c.guest, at.pos + DVec3::Y * (at.half.y + 0.15), true);
        run_for(&mut c, 90);
        let (p, grounded) = (local_walker(&mut c.guest), player(&mut c.guest, |p| p.w.grounded));
        let top = case(&mut c.guest, id).pos.y + at.half.y;
        println!("flying {flying}: standing {:.3} m above the case's top", p.y - top);
        assert!(grounded && (p.y - top).abs() < 0.05, "stands on it: {p:?}, top {top}");
    }
    // A case sliding into the standing guest pushes, but neither throws nor squeezes it out.
    // Towards port, where the deck is clear (starboard of the case a fixture stops it).
    let port_of = case(&mut c.host, id).pos.x - 1.5;
    stand(&mut c.guest, DVec3::new(port_of, spot.y + 0.02, spot.z), true);
    heard(&mut c);
    let e = case(&mut c.host, id).e;
    let (from, mut nearest) = (case(&mut c.host, id).pos, f64::MAX);
    let mut k = c.host.world_mut().get_mut::<Crate>(e).unwrap();
    k.body.vel = DVec3::new(-5.0, 0.0, 0.0);
    k.body.wake();
    let start = local_walker(&mut c.guest);
    let (mut last, mut worst) = (start, 0.0_f64);
    for _ in 0..180 {
        c.step();
        let p = local_walker(&mut c.guest);
        assert_eq!(player(&mut c.guest, |p| p.ship), Some(trial_ship(&c.guest)), "still aboard");
        worst = worst.max(p.distance(last));
        last = p;
        let at = case(&mut c.guest, id).pos;
        nearest = nearest.min((p.x - at.x).hypot(p.z - at.z));
    }
    let slid = case(&mut c.host, id).pos.distance(from);
    println!("a case slid {slid:.2} m at the guest, down to {nearest:.2} m between their middles");
    assert!(slid > 0.4 && nearest < 1.0, "it reached the guest: slid {slid}, nearest {nearest}");
    println!("a case slid at the guest: it moved {:.2} m in all, at most {worst:.3} m in a step", last.distance(start));
    assert!(worst < 0.3 && last.distance(start) < 2.0, "{worst} {}", last.distance(start));
}

/// What disturbs the guest while the case slides at it.
#[derive(Clone, Copy, Debug)]
enum Trouble {
    None,
    /// The guest's machine stands still for this long once (ms).
    GuestStall(u64),
    /// The host's does, the guest goes on.
    HostStall(u64),
    /// Every packet to the guest comes up to this much later (ms), some never.
    Late(u32),
}

#[test]
#[ignore = "measurement (#395): what shoves the guest further in a step than the case goes in one"]
fn how_far_a_sliding_case_moves_the_guest_in_a_step_measured() {
    for (n, trouble) in [Trouble::None, Trouble::GuestStall(75), Trouble::GuestStall(200), Trouble::HostStall(200), Trouble::HostStall(400), Trouble::Late(150), Trouble::Late(300)].into_iter().enumerate() {
        let (h, port) = host(37000 + n as u16 * 400);
        let mut guest = app();
        let args: Vec<(String, String)> = if let Trouble::Late(ms) = trouble { vec![("--sim-jitter".into(), ms.to_string()), ("--sim-loss".into(), "5".into())] } else { Vec::new() };
        start_session_with(guest.world_mut(), &Session::Join { address: format!("127.0.0.1:{port}"), slot: 2 }, &args).expect("join");
        let mut c = Crew { host: h, guest, port };
        with_cases(&mut c);
        let id = id_of(&mut c.host, "medium");
        let bay = anchor(&c.guest, "cargo_bay");
        put_aboard(&mut c.host, id, bay);
        c.until(20.0, "the case stands in the bay", |c| agreed(c, id).is_some());
        let at = case(&mut c.host, id);
        stand(&mut c.guest, DVec3::new(at.pos.x - 1.5, bay.y + 0.02, bay.z), true);
        heard(&mut c);
        let mut k = c.host.world_mut().get_mut::<Crate>(at.e).unwrap();
        k.body.vel = DVec3::new(-5.0, 0.0, 0.0);
        k.body.wake();
        let (mut me, mut it) = (local_walker(&mut c.guest), case(&mut c.guest, id).pos);
        let (from, mut worst, mut beyond, mut at_worst) = (me, 0.0f64, f64::MIN, String::new());
        let mut last = std::time::Instant::now();
        let (mut silent, mut armed) = (0, true);
        for i in 0..180 {
            // In real time, as in play.
            let due = std::time::Duration::from_micros(16_667);
            std::thread::sleep(due.saturating_sub(last.elapsed()));
            // Once, as the case is about to reach the guest.
            if armed && it.x < at.pos.x - 0.3 {
                armed = false;
                match trouble {
                    Trouble::GuestStall(ms) => std::thread::sleep(std::time::Duration::from_millis(ms)),
                    Trouble::HostStall(ms) => silent = ms / 17,
                    _ => {}
                }
            }
            let took = last.elapsed().as_secs_f64();
            last = std::time::Instant::now();
            if silent > 0 {
                silent -= 1;
            } else {
                c.host.update();
            }
            c.guest.update();
            let (p, q) = (local_walker(&mut c.guest), case(&mut c.guest, id).pos);
            let (moved, case_moved) = (p.distance(me), q.distance(it));
            beyond = beyond.max(moved - case_moved);
            if moved > worst {
                worst = moved;
                at_worst = format!("step {i}, {:.0} ms after the last, the case went {case_moved:.3} m in it", took * 1e3);
            }
            (me, it) = (p, q);
        }
        assert!(!armed, "the case slid");
        println!("SHOVE | {trouble:?} | guest at most {worst:.3} m in a step ({at_worst}) | at most {beyond:.3} m further than the case | {:.2} m in all", me.distance(from));
    }
}

/// F right after setting a case down: the host has only just let it go.
#[test]
fn a_secure_right_after_setting_down_waits_for_the_case_to_rest() {
    let (h, port) = host(34000);
    let mut c = crew(h, port);
    with_cases(&mut c);
    let id = id_of(&mut c.host, "medium");
    let fore = spot_floor(&mut c.host, 0);
    let bay = anchor(&c.guest, "cargo_bay");
    put_aboard(&mut c.host, id, fore);
    stand(&mut c.guest, DVec3::new(fore.x + 1.3, bay.y + 0.02, fore.z), true);
    c.until(20.0, "the case stands on the fore spot", |c| agreed(c, id).is_some());
    // The case leaves the guest's hands sliding, so the host has to wait for it. Once the guest
    // presses F right after (its own copy stands still), once the ask reaches the host in the very
    // tick of the release.
    for same_tick in [false, true] {
        face(&mut c.guest, fore);
        heard(&mut c);
        take(&mut c.guest, id);
        c.step();
        let e = case(&mut c.guest, id).e;
        c.guest.world_mut().get_mut::<Crate>(e).unwrap().body.vel = DVec3::new(0.6, 0.0, 0.0);
        set_down(&mut c.guest);
        c.guest.update();
        if same_tick {
            // Past the guest's own check: the release and the ask are read by one host tick.
            ask(&mut c.guest, CrateAsk::Secure { id });
            c.until(10.0, "secured on both", |c| case(&mut c.host, id).secured && case(&mut c.guest, id).secured);
        } else {
            c.guest.world_mut().get_mut::<Crate>(e).unwrap().body.vel = DVec3::ZERO;
            secure(&mut c.guest, id);
            c.guest.update();
            assert!(case(&mut c.guest, id).secured, "the guest's latch moves");
        }
        for tick in 0..90 {
            c.step();
            assert!(case(&mut c.guest, id).secured, "same tick {same_tick}: rolled back on the guest after {tick} ticks");
        }
        assert!(case(&mut c.host, id).secured, "same tick {same_tick}: secured on the host");
        assert!(!shown(&c.guest, "Still moving"));
        release(&mut c.guest, id);
        c.until(10.0, "released again", |c| !case(&mut c.host, id).secured && !case(&mut c.guest, id).secured);
        run_for(&mut c, 30);
        put_aboard(&mut c.host, id, fore + DVec3::X * 1.5);
        run_for(&mut c, 30);
        put_aboard(&mut c.host, id, fore);
        c.until(20.0, "back on the spot", |c| agreed(c, id).is_some());
        stand(&mut c.guest, DVec3::new(fore.x + 1.3, bay.y + 0.02, fore.z), true);
    }

    // A case that never comes to rest: refused when the time is up, with the reason.
    heard(&mut c);
    secure(&mut c.guest, id);
    let e = case(&mut c.host, id).e;
    let t0 = std::time::Instant::now();
    let mut refused_after = None;
    while refused_after.is_none() {
        let mut k = c.host.world_mut().get_mut::<Crate>(e).unwrap();
        k.body.vel = DVec3::new(0.0, 0.0, 0.4);
        k.body.pos = fore + DVec3::Y * (k.body.half.y + 0.006);
        k.body.wake();
        c.step();
        if shown(&c.guest, "Still moving") {
            refused_after = Some(t0.elapsed());
        }
        assert!(t0.elapsed().as_secs() < 10, "no answer");
    }
    println!("never at rest: refused after {refused_after:?}");
    c.until(10.0, "undone on the guest", |c| !case(&mut c.guest, id).secured);
    assert!(!case(&mut c.host, id).secured);
}

// ---- What loose cargo and the hull are doing, told alike on both sides (#392). ----

/// The messages and values of one side, tick by tick.
#[derive(Default)]
struct Told {
    slides: MessageCursor<CaseSlide>,
    landings: MessageCursor<ShipTouchdown>,
    events: Vec<CaseSlide>,
    catches: MessageCursor<CaseCaught>,
    caught: Vec<CaseCaught>,
    sinks: Vec<f64>,
    stress_max: f32,
    /// (host time this side shows, speed of the sliding case).
    speeds: Vec<(f64, f64)>,
}

impl Told {
    fn read(&mut self, app: &App, at: f64, id: u32) {
        let w = app.world();
        self.events.extend(self.slides.read(w.resource::<Messages<CaseSlide>>()).copied());
        self.caught.extend(self.catches.read(w.resource::<Messages<CaseCaught>>()).copied());
        self.sinks.extend(self.landings.read(w.resource::<Messages<ShipTouchdown>>()).map(|l| l.sink));
        self.stress_max = self.stress_max.max(w.resource::<HullStress>().0);
        let speed = w.resource::<SlidingCases>().0.iter().find(|c| c.id == Some(id)).map_or(0.0, |c| c.speed);
        self.speeds.push((at, speed));
    }

    fn count(&self, id: u32, phase: SlidePhase) -> usize {
        self.events.iter().filter(|e| e.id == Some(id) && e.phase == phase).count()
    }
}

/// Steps both at the game's tick rate: the guest plays the stream out by wall time.
fn paced(c: &mut Crew, ticks: usize, id: u32, host: &mut Told, guest: &mut Told) {
    let mut next = std::time::Instant::now();
    for _ in 0..ticks {
        next = (next + std::time::Duration::from_secs_f64(1.0 / 60.0)).max(std::time::Instant::now());
        c.step();
        std::thread::sleep(next.saturating_duration_since(std::time::Instant::now()));
        let now = c.host.world().resource::<Net>().server_now();
        host.read(&c.host, now, id);
        let then = c.guest.world().resource::<Net>().playout_time();
        guest.read(&c.guest, then, id);
    }
}

/// The host walks up to the helm and takes it with F.
fn take_the_helm(c: &mut Crew) {
    let (stand_at, seat) = (anchor(&c.host, "seat_stand"), anchor(&c.host, "seat"));
    stand(&mut c.host, stand_at + DVec3::Y * 0.02, true);
    let ship = trial_ship(&c.host);
    let rot = c.host.world().get::<Rotation>(ship).unwrap().0;
    player(&mut c.host, |p| {
        let eye = p.w.pos + DVec3::Y * EYE_HEIGHT;
        let (fwd, pitch) = walker_core::split_look(rot * (seat + DVec3::Y * 0.6 - eye), rot * DVec3::Y, rot * p.w.forward);
        p.w.forward = rot.inverse() * fwd;
        p.pitch = pitch;
    });
    run_for(c, 20);
    c.host.world_mut().resource_mut::<Controls>().taps.push(KeyCode::KeyF);
    c.until(10.0, "the host sits at the helm", |c| player(&mut c.host, |p| p.seated));
}

/// D held for a second, then `after` ticks without input.
fn sideways_burst(c: &mut Crew, after: usize, id: u32, host: &mut Told, guest: &mut Told) {
    c.host.world_mut().resource_mut::<Controls>().held.insert(KeyCode::KeyD);
    paced(c, 60, id, host, guest);
    c.host.world_mut().resource_mut::<Controls>().held.remove(&KeyCode::KeyD);
    paced(c, after, id, host, guest);
}

/// Largest difference of the guest's sliding speed from the host's at the same host time.
fn speed_gap(host: &Told, guest: &Told) -> (f64, usize) {
    let mut worst = 0.0_f64;
    let mut n = 0;
    for &(t, v) in &guest.speeds {
        let Some(i) = host.speeds.iter().position(|h| h.0 >= t).filter(|i| *i > 0) else { continue };
        let (a, b) = (host.speeds[i - 1], host.speeds[i]);
        let at = a.1 + (b.1 - a.1) * ((t - a.0) / (b.0 - a.0).max(1e-9)).clamp(0.0, 1.0);
        if v > 0.0 || at > 0.0 {
            worst = worst.max((v - at).abs());
            n += 1;
        }
    }
    (worst, n)
}

#[test]
fn a_hard_burst_from_the_helm_tells_slide_and_stress_alike_on_both() {
    let (h, port) = host(34400);
    let mut c = crew(h, port);
    with_cases(&mut c);
    let id = id_of(&mut c.host, "small");
    let bay = anchor(&c.guest, "cargo_bay");
    let mess = anchor(&c.guest, "mess");
    put_aboard(&mut c.host, id, DVec3::new(0.0, bay.y, bay.z));
    stand(&mut c.guest, mess + DVec3::Y * 0.02, true);
    c.until(20.0, "the case lies in the bay", |c| agreed(c, id).is_some());
    fly_host(&mut c.host, 200.0, DVec3::ZERO);
    take_the_helm(&mut c);
    let (mut host, mut guest) = (Told::default(), Told::default());
    paced(&mut c, 120, id, &mut host, &mut guest);
    // Messages from before the flight do not count.
    (host.events, guest.events) = (Vec::new(), Vec::new());
    (host.stress_max, guest.stress_max) = (0.0, 0.0);
    assert!(c.host.world().resource::<SlidingCases>().0.is_empty() && c.guest.world().resource::<SlidingCases>().0.is_empty());
    let from = case(&mut c.host, id).pos;

    sideways_burst(&mut c, 300, id, &mut host, &mut guest);
    let (hc, gc) = (case(&mut c.host, id), case(&mut c.guest, id));
    let slid = hc.pos.distance(from);
    let (gap, samples) = speed_gap(&host, &guest);
    let apart = hc.pos.distance(gc.pos);
    let at_end = [&c.host, &c.guest].map(|a| a.world().resource::<HullStress>().0);
    let told = |t: &Told| t.events.iter().map(|e| (e.phase, (e.speed * 100.0).round() / 100.0)).collect::<Vec<_>>();
    println!("burst: slid {slid:.2} m; host {:?} guest {:?}", told(&host), told(&guest));
    println!("burst: largest slide speed difference {gap:.3} m/s over {samples} samples; top speed host {:.2} guest {:.2} m/s", host.speeds.iter().map(|s| s.1).fold(0.0, f64::max), guest.speeds.iter().map(|s| s.1).fold(0.0, f64::max));
    println!("burst: rest positions {:.3} mm apart; stress max host {:.2} guest {:.2}, at end {at_end:?}", apart * 1e3, host.stress_max, guest.stress_max);
    assert!(slid > 0.1, "it slid: {slid}");
    for (side, t) in [("host", &host), ("guest", &guest)] {
        assert_eq!(t.count(id, SlidePhase::Start), 1, "{side} {:?}", t.events);
        assert_eq!(t.count(id, SlidePhase::End), 1, "{side} {:?}", t.events);
        assert_eq!(t.events.len(), 2, "{side}: only this case {:?}", t.events);
        assert!(t.stress_max > 0.5, "{side}: stress {}", t.stress_max);
        assert!(t.events.iter().all(|e| e.mass > 0.0 && e.frame == item_core::FrameRef::Ship(1) && e.pos.is_finite()), "{side} {:?}", t.events);
    }
    assert_eq!(at_end, [0.0, 0.0]);
    assert!(c.host.world().resource::<SlidingCases>().0.is_empty() && c.guest.world().resource::<SlidingCases>().0.is_empty());
    assert!(apart < 0.01, "{hc:?} {gc:?}");

    // Secured, the same burst moves nothing and tells nothing.
    let fore = spot_floor(&mut c.host, 0);
    put_aboard(&mut c.host, id, fore);
    stand(&mut c.guest, DVec3::new(fore.x + 1.3, bay.y + 0.02, fore.z), true);
    c.until(20.0, "the case stands on the fore spot", |c| agreed(c, id).is_some());
    heard(&mut c);
    secure(&mut c.guest, id);
    c.until(10.0, "secured", |c| case(&mut c.host, id).secured && case(&mut c.guest, id).secured);
    stand(&mut c.guest, mess + DVec3::Y * 0.02, true);
    paced(&mut c, 60, id, &mut host, &mut guest);
    (host.events, guest.events) = (Vec::new(), Vec::new());
    (host.stress_max, guest.stress_max) = (0.0, 0.0);
    sideways_burst(&mut c, 120, id, &mut host, &mut guest);
    println!("secured burst: stress max host {:.2} guest {:.2}", host.stress_max, guest.stress_max);
    assert!(host.stress_max > 0.5 && guest.stress_max > 0.5, "the burst happened");
    assert!(host.events.is_empty() && guest.events.is_empty(), "host {:?} guest {:?}", host.events, guest.events);
}

#[test]
fn a_landing_is_told_once_on_both_with_the_same_sink() {
    let (h, port) = host(34800);
    let mut c = crew(h, port);
    with_cases(&mut c);
    let id = id_of(&mut c.host, "small");
    // Direct: the ship is lifted and, once clear of the ground long enough, thrown down.
    let ship = trial_ship(&c.host);
    fly_host(&mut c.host, 8.0, DVec3::ZERO);
    let (mut host, mut guest) = (Told::default(), Told::default());
    paced(&mut c, 90, id, &mut host, &mut guest);
    assert!(host.sinks.is_empty() && guest.sinks.is_empty(), "not landed yet: {:?} {:?}", host.sinks, guest.sinks);
    // The assists brake before the ground: off, the ship drops.
    let mut s = c.host.world_mut().get_mut::<Ship>(ship).unwrap();
    s.sc.modes.grav_comp = false;
    s.sc.modes.proximity = false;
    paced(&mut c, 600, id, &mut host, &mut guest);
    println!("landing: sink host {:?} guest {:?} m/s", host.sinks, guest.sinks);
    assert_eq!((host.sinks.len(), guest.sinks.len()), (1, 1));
    assert!(host.sinks[0] > 1.5, "a real sink: {:?}", host.sinks);
    assert!((host.sinks[0] - guest.sinks[0]).abs() < 0.1);
    assert_eq!([&c.host, &c.guest].map(|a| a.world().resource::<HullStress>().0), [0.0, 0.0], "at rest");
}

#[test]
fn a_slide_ends_when_the_case_is_gone_or_the_host_falls_silent() {
    let (h, port) = host(35200);
    let mut c = crew(h, port);
    with_cases(&mut c);
    let (small, medium) = (id_of(&mut c.host, "small"), id_of(&mut c.host, "medium"));
    let bay = anchor(&c.guest, "cargo_bay");
    let mess = anchor(&c.guest, "mess");
    stand(&mut c.guest, mess + DVec3::Y * 0.02, true);
    let kick = |c: &mut Crew, id: u32| {
        put_aboard(&mut c.host, id, DVec3::new(0.0, bay.y, bay.z));
        c.until(20.0, "the case lies in the bay", |c| agreed(c, id).is_some());
        let mut told = (Told::default(), Told::default());
        paced(c, 30, id, &mut told.0, &mut told.1);
        (told.0.events, told.1.events) = (Vec::new(), Vec::new());
        let e = case(&mut c.host, id).e;
        let mut k = c.host.world_mut().get_mut::<Crate>(e).unwrap();
        k.body.vel = DVec3::new(6.0, 0.0, 0.0);
        k.body.wake();
        told
    };
    let (mut host, mut guest) = kick(&mut c, small);
    paced(&mut c, 15, small, &mut host, &mut guest);
    assert_eq!((host.count(small, SlidePhase::Start), guest.count(small, SlidePhase::Start)), (1, 1));
    let e = case(&mut c.host, small).e;
    c.host.world_mut().despawn(e);
    paced(&mut c, 60, small, &mut host, &mut guest);
    for t in [&host, &guest] {
        assert_eq!((t.count(small, SlidePhase::Start), t.count(small, SlidePhase::End), t.events.len()), (1, 1, 2), "despawned: {:?}", t.events);
    }

    let (mut host, mut guest) = kick(&mut c, medium);
    paced(&mut c, 15, medium, &mut host, &mut guest);
    assert_eq!(guest.count(medium, SlidePhase::Start), 1);
    // The host stops: nothing more reaches the guest.
    for _ in 0..90 {
        c.guest.update();
        guest.read(&c.guest, 0.0, medium);
        std::thread::sleep(std::time::Duration::from_secs_f64(1.0 / 60.0));
    }
    assert_eq!((guest.count(medium, SlidePhase::Start), guest.count(medium, SlidePhase::End)), (1, 1), "{:?}", guest.events);
    assert!(c.guest.world().resource::<SlidingCases>().0.is_empty());
}

/// What the crewmate in the hold can do before the case hits (#398): from 3 m away, walking with
/// their own keys and pressing F, after different reaction times. A case in the hands takes nothing.
#[test]
fn a_crewmate_in_the_hold_catches_a_sliding_case_before_it_hits() {
    let (h, port) = host(34800);
    let mut c = crew(h, port);
    with_cases(&mut c);
    let id = id_of(&mut c.host, "small");
    let deck = anchor(&c.guest, "cargo_bay").y;
    let (lies, stands) = (DVec3::new(0.0, deck, 8.2), DVec3::new(0.0, deck, 11.2));
    put_aboard(&mut c.host, id, lies);
    stand(&mut c.guest, stands + DVec3::Y * 0.02, true);
    c.until(20.0, "the case lies in the hold", |c| agreed(c, id).is_some());
    fly_host(&mut c.host, 200.0, DVec3::ZERO);
    take_the_helm(&mut c);
    let mut saved = Vec::new();
    for reaction in [0.3, 0.6, 0.9, 1.2] {
        let e = case(&mut c.host, id).e;
        c.host.world_mut().get_mut::<Crate>(e).unwrap().condition = 1.0;
        put_aboard(&mut c.host, id, lies);
        stand(&mut c.guest, stands + DVec3::Y * 0.02, true);
        c.until(20.0, "the case lies there, whole", |c| agreed(c, id).is_some() && case(&mut c.guest, id).condition == 1.0);
        heard(&mut c);
        let (mut ht, mut gt) = (Told::default(), Told::default());
        paced(&mut c, 30, id, &mut ht, &mut gt);
        (ht.events, gt.events) = (Vec::new(), Vec::new());
        (ht.caught, gt.caught) = (Vec::new(), Vec::new());
        let (mut seen, mut pressed, mut caught, mut hurt) = (None, None, None, None);
        for tick in 0..360 {
            let t = tick as f64 / 60.0;
            let burst = t < 2.2;
            let slow = c.host.world().get::<LinearVelocity>(trial_ship(&c.host)).unwrap().0.length() < 0.5;
            let mut keys = c.host.world_mut().resource_mut::<Controls>();
            for (key, on) in [(KeyCode::KeyD, burst), (KeyCode::KeyX, !burst && !slow)] {
                if on { keys.held.insert(key) } else { keys.held.remove(&key) };
            }
            if gt.count(id, SlidePhase::Start) > 0 {
                seen.get_or_insert(t);
            }
            let k = case(&mut c.guest, id);
            let goes = seen.is_some_and(|s| t - s >= reaction) && caught.is_none() && hurt.is_none();
            let mut near = false;
            if goes {
                face(&mut c.guest, k.pos);
                near = player(&mut c.guest, |p| {
                    let d = k.pos - (p.w.pos + DVec3::Y * EYE_HEIGHT);
                    p.pitch = (d.y / d.length()).asin();
                    d.length() - k.half.max_element() < 1.9
                });
            }
            let mut keys = c.guest.world_mut().resource_mut::<Controls>();
            if goes && !near { keys.held.insert(KeyCode::KeyW) } else { keys.held.remove(&KeyCode::KeyW) };
            if near && pressed.is_none() {
                keys.taps.push(KeyCode::KeyF);
                pressed = Some(t);
            }
            paced(&mut c, 1, id, &mut ht, &mut gt);
            if caught.is_none() && holds(&c.guest) && book(&c.host, id) == Some(2) {
                caught = Some(t);
            }
            if hurt.is_none() && case(&mut c.host, id).condition < 1.0 {
                hurt = Some(t);
            }
        }
        let since = |x: Option<f64>| x.zip(seen).map_or("-".into(), |(x, s): (f64, f64)| format!("{:.2} s", x - s));
        let ends = [case(&mut c.host, id).condition, case(&mut c.guest, id).condition];
        println!("CATCH reaction {reaction:.1} s: F after {}, in the hands after {}, first damage after {}, condition host and guest {ends:.3?}", since(pressed), since(caught), since(hurt));
        assert_eq!(ends[0], ends[1]);
        assert!(!shown(&c.guest, "Too far away"), "the host refused a catch the guest saw");
        saved.push(caught.is_some() && ends[0] == 1.0);
        let told = [&ht, &gt].map(|t| t.caught.iter().map(|x| (x.by, x.id, x.speed >= 1.0)).collect::<Vec<_>>());
        println!("CATCH told host and guest {told:?}");
        assert_eq!(told[0], told[1], "the same on both sides");
        assert!(told[0].len() <= caught.is_some() as usize, "once, and only with the case in the hands: {told:?}");
        if reaction < 0.7 {
            assert_eq!(told[0], [(2, Some(id), true)], "an early F catches it in flight");
        }
        if holds(&c.guest) {
            set_down(&mut c.guest);
            c.until(10.0, "let go", |c| book(&c.host, id).is_none());
        }
    }
    println!("CATCH saved by reaction time: {saved:?}");
    assert!(saved[0] && saved[1], "an attentive crewmate can save it: {saved:?}");

    // A case that rests is only picked up, by either of them.
    for by_guest in [true, false] {
        put_aboard(&mut c.host, id, lies);
        stand(&mut c.guest, lies + DVec3::new(0.0, 0.02, 1.3), true);
        stand(&mut c.host, lies + DVec3::new(1.3, 0.02, 0.0), true);
        // The pilot has left the helm: seated hands hold nothing.
        player(&mut c.host, |p| p.seated = false);
        c.until(20.0, "the case rests", |c| agreed(c, id).is_some());
        let (mut ht, mut gt) = (Told::default(), Told::default());
        paced(&mut c, 60, id, &mut ht, &mut gt);
        (ht.caught, gt.caught) = (Vec::new(), Vec::new());
        let who = if by_guest { &mut c.guest } else { &mut c.host };
        face(who, lies);
        take(who, id);
        paced(&mut c, 60, id, &mut ht, &mut gt);
        assert_eq!(book(&c.host, id), Some(if by_guest { 2 } else { 1 }));
        assert!(ht.caught.is_empty() && gt.caught.is_empty(), "host {:?} guest {:?}", ht.caught, gt.caught);
        set_down(if by_guest { &mut c.guest } else { &mut c.host });
        c.until(10.0, "let go", |c| book(&c.host, id).is_none());
    }
}

/// A set-down is told once on each side, whoever did it; letting go in another way is not one.
#[test]
fn a_set_down_is_told_once_on_both_and_a_drop_is_none() {
    let (h, port) = host(35200);
    let mut c = crew(h, port);
    with_cases(&mut c);
    let id = id_of(&mut c.host, "small");
    let bay = anchor(&c.guest, "cargo_bay");
    let lies = DVec3::new(0.0, bay.y, bay.z);
    let mut cursors = [MessageCursor::<CaseSetDown>::default(), MessageCursor::<CaseSetDown>::default()];
    for (by_guest, on_purpose) in [(true, true), (false, true), (true, false), (false, false)] {
        put_aboard(&mut c.host, id, lies);
        stand(&mut c.guest, lies + DVec3::new(0.0, 0.02, 1.3), true);
        stand(&mut c.host, lies + DVec3::new(1.3, 0.02, 0.0), true);
        c.until(20.0, "the case lies in the bay", |c| agreed(c, id).is_some());
        heard(&mut c);
        let who = if by_guest { &mut c.guest } else { &mut c.host };
        face(who, lies);
        take(who, id);
        c.until(10.0, "in the hands, known to both", |c| book(&c.host, id).is_some() && book(&c.guest, id) == book(&c.host, id));
        let who = if by_guest { &mut c.guest } else { &mut c.host };
        if on_purpose {
            set_down(who);
        } else {
            who.world_mut().resource_mut::<Grab>().release();
        }
        let mut told = [0, 0];
        for _ in 0..120 {
            c.step();
            for (k, app) in [&c.host, &c.guest].into_iter().enumerate() {
                told[k] += cursors[k].read(app.world().resource::<Messages<CaseSetDown>>()).filter(|m| m.id == Some(id)).count();
            }
        }
        println!("by guest {by_guest}, on purpose {on_purpose}: told host and guest {told:?}");
        assert_eq!(told, [on_purpose as usize; 2], "by guest {by_guest}");
    }
}

/// What a flying case hits is known where damage is decided, with the wall and the place. Only the
/// junction box itself takes the blow, not the bare wall beside it.
#[test]
fn a_case_thrown_forward_strikes_the_junction_box_or_only_the_wall_and_the_guest_decides_nothing() {
    use exo_app::starter_ship::box_blows::BoxBlow;
    use reactor_core::box_damage::Blow;
    let (h, port) = host(35600);
    let mut c = crew(h, port);
    with_cases(&mut c);
    let id = id_of(&mut c.host, "medium");
    let e = case(&mut c.host, id).e;
    let bay = anchor(&c.guest, "cargo_bay");
    for (x, on_box) in [(-2.2, true), (-1.4, false)] {
        let lies = DVec3::new(x, bay.y, 7.0);
        put_aboard(&mut c.host, id, lies);
        c.until(20.0, "the case lies in the bay", |c| agreed(c, id).is_some());
        let (mut host, mut guest) = (MessageCursor::<CaseStruck>::default(), MessageCursor::<CaseStruck>::default());
        let (mut hb, mut gb) = (MessageCursor::<BoxBlow>::default(), MessageCursor::<BoxBlow>::default());
        host.clear(c.host.world().resource::<Messages<CaseStruck>>());
        hb.clear(c.host.world().resource::<Messages<BoxBlow>>());
        let mut k = c.host.world_mut().get_mut::<Crate>(e).unwrap();
        k.body.vel = DVec3::new(0.0, 0.0, -7.0);
        k.body.wake();
        let (mut seen, mut blows, mut on_guest) = (Vec::new(), Vec::new(), 0);
        for _ in 0..180 {
            c.step();
            seen.extend(host.read(c.host.world().resource::<Messages<CaseStruck>>()).copied());
            blows.extend(hb.read(c.host.world().resource::<Messages<BoxBlow>>()).copied());
            on_guest += guest.read(c.guest.world().resource::<Messages<CaseStruck>>()).count() + gb.read(c.guest.world().resource::<Messages<BoxBlow>>()).count();
        }
        println!("struck: {seen:?} blows: {blows:?}");
        let wall: Vec<_> = seen.iter().filter(|s| s.normal.z > 0.9).collect();
        assert_eq!(wall.len(), 1, "one hit on something ahead: {seen:?}");
        let w = wall[0];
        assert!(w.case == e && w.speed > 1.0 && w.mass > 50.0 && w.at.z < lies.z - 0.5 && (w.at.x - lies.x).abs() < 0.3, "{w:?}");
        assert_eq!(on_guest, 0);
        let want: Vec<_> = on_box.then_some(BoxBlow { blow: Blow::Case { mass: w.mass, speed: w.speed }, at: w.at }).into_iter().collect();
        assert_eq!(blows, want, "x {x}");
    }
}
