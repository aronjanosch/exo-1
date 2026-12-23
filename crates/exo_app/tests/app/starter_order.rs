//! The delivery order in co-op (#391): two app instances over loopback with `--delivery`. The
//! host owns the order; the guest's presses are asks and its screens the host's.
use exo_app::precision::Wide;
use crate::starter_cargo::*;
use crate::starter_crew::*;
use avian3d::prelude::*;
use bevy::math::DVec3;
use bevy::prelude::*;
use exo_app::cargo::Crate;
use exo_app::cargo_motion::SlidingCases;
use exo_app::crate_net::CrateId;
use exo_app::env::PlanetRes;
use exo_app::gameplay::{Gameplay, Goods};
use exo_app::home_run::flow::{DeskAction, Flow, FlowRequest};
use exo_app::map::MapRoute;
use exo_app::net_live::Net;
use exo_app::starter_ship::delivery::Delivery;
use exo_app::{build_app, Options};
use display_core::home_run::{CaseState, DispatchView, ReceiverView};
use jobs_core::JobState;

fn delivery_app() -> App {
    let o = Options { headless: true, trial: Some("starter_ship".into()), delivery: true, ..Default::default() };
    let mut app = build_app(&o);
    app.finish();
    app.cleanup();
    app.update();
    app
}

fn delivery_host(port_base: u16) -> (App, u16) {
    let port = port_base + (std::process::id() % 400) as u16;
    let mut host = delivery_app();
    exo_app::menu::start_session_with(host.world_mut(), &exo_app::menu::Session::Host { port }, &[]).expect("host");
    (host, port)
}

fn delivery_crew(host: App, port: u16) -> Crew {
    let mut guest = delivery_app();
    join(&mut guest, port);
    Crew { host, guest, port }
}

/// Both know each other, the guest has the two cases and the host's order.
fn ready(c: &mut Crew) {
    with_state(c);
    c.until(20.0, "the guest has the cases and the offer", |c| cases(&mut c.guest).len() == 2 && matches!(flow(&c.guest).desk, DeskAction::Accept(_)));
}

fn flow(app: &App) -> &Flow {
    app.world().resource::<Flow>()
}

fn gp(app: &App) -> &Gameplay {
    app.world().resource::<Gameplay>()
}

fn press(app: &mut App, r: FlowRequest) {
    app.world_mut().write_message(r);
}

/// Stands the player at a world point, outside.
fn place(app: &mut App, at: DVec3) {
    let up = (at - app.world().resource::<PlanetRes>().centre).normalize();
    player(app, |pl| {
        pl.ship = None;
        pl.w.pos = at + up * 0.05;
        pl.up = up;
        pl.w.halt();
    });
}

fn desk(app: &App) -> DVec3 {
    app.world().resource::<Delivery>().desk
}

fn active(app: &App) -> Vec<jobs_core::JobId> {
    let g = gp(app);
    g.jobs.active().filter(|j| g.is_trial_job(j.id)).map(|j| j.id).collect()
}

fn bound(app: &mut App) -> usize {
    let w = app.world_mut();
    w.query::<&Goods>().iter(w).count()
}

fn rows(v: Option<&DispatchView>) -> Vec<CaseState> {
    match v {
        Some(DispatchView::Active { rows, .. }) => rows.iter().map(|r| r.state).collect(),
        _ => Vec::new(),
    }
}

/// Both screens, the prompt state and the map say the same.
fn same_screens(c: &Crew) -> bool {
    let (h, g) = (flow(&c.host), flow(&c.guest));
    h.dispatch() == g.dispatch() && h.receiver() == g.receiver() && h.desk == g.desk && h.bay == g.bay && c.host.world().resource::<MapRoute>().destination.is_some() == c.guest.world().resource::<MapRoute>().destination.is_some()
}

fn guest_at_desk(c: &mut Crew) {
    let at = desk(&c.guest);
    place(&mut c.guest, at);
    heard(c);
}

fn accept_by_guest(c: &mut Crew) {
    guest_at_desk(c);
    press(&mut c.guest, FlowRequest::Desk);
    c.until(10.0, "the order runs on both", |c| active(&c.host).len() == 1 && matches!(flow(&c.guest).desk, DeskAction::Running { .. }) && same_screens(c));
}

#[test]
fn the_guest_accepts_and_the_host_holds_the_order() {
    let (h, port) = delivery_host(34400);
    let mut c = delivery_crew(h, port);
    ready(&mut c);
    assert!(same_screens(&c));
    assert!(c.guest.world().resource::<MapRoute>().destination.is_none());

    // Out of reach: nothing, and a short reason.
    let far = desk(&c.guest) + DVec3::X * 8.0;
    place(&mut c.guest, far);
    heard(&mut c);
    press(&mut c.guest, FlowRequest::Desk);
    c.until(10.0, "refused with the reason", |c| shown(&c.guest, "Ridge Relay: out of reach"));
    assert!(active(&c.host).is_empty());

    accept_by_guest(&mut c);
    assert_eq!(bound(&mut c.host), 2, "the cases are bound on the host");
    assert_eq!(bound(&mut c.guest), 0, "and the guest binds none");
    assert!(active(&c.guest).is_empty(), "the guest's own jobs are untouched");
    assert_eq!((cases(&mut c.host).len(), cases(&mut c.guest).len()), (2, 2));
    assert!(c.guest.world().resource::<MapRoute>().destination.is_some());
}

#[test]
fn of_two_accepts_in_one_tick_one_counts() {
    let (h, port) = delivery_host(34800);
    let mut c = delivery_crew(h, port);
    ready(&mut c);
    let at = desk(&c.host);
    place(&mut c.host, at);
    guest_at_desk(&mut c);
    // The guest's ask is on the wire before the host's tick, so both are decided in it.
    press(&mut c.guest, FlowRequest::Desk);
    c.guest.update();
    std::thread::sleep(std::time::Duration::from_millis(20));
    press(&mut c.host, FlowRequest::Desk);
    c.until(10.0, "the guest is told the other was quicker", |c| shown(&c.guest, "Ridge Relay: already done"));
    run_for(&mut c, 60);
    assert_eq!(active(&c.host).len(), 1);
    assert_eq!((cases(&mut c.host).len(), bound(&mut c.host)), (2, 2));
    assert!(!gp(&c.host).log.iter().any(|l| l.starts_with("refused")), "no second event reached the jobs: {:?}", gp(&c.host).log);
    assert!(same_screens(&c));
}

/// The case as the guest takes it, standing beside it on the apron.
fn guest_takes(c: &mut Crew, id: u32) {
    let ship = trial_ship(&c.guest);
    let (p, r) = (c.guest.world().get::<Position>(ship).unwrap().0, c.guest.world().get::<Rotation>(ship).unwrap().0.wide());
    let local = r.inverse() * (case(&mut c.guest, id).pos - p);
    stand(&mut c.guest, DVec3::new(local.x, 0.1, local.z + 1.3), false);
    face(&mut c.guest, local);
    heard(c);
    take(&mut c.guest, id);
    c.until(10.0, "the guest holds it", |c| book(&c.host, id) == Some(2));
}

#[test]
fn a_case_first_grabbed_by_the_guest_is_picked_up_and_carried_on_both() {
    let (h, port) = delivery_host(35200);
    let mut c = delivery_crew(h, port);
    ready(&mut c);
    accept_by_guest(&mut c);
    let id = id_of(&mut c.host, "medium");
    guest_takes(&mut c, id);
    c.until(10.0, "carried on both", |c| rows(flow(&c.host).dispatch()).contains(&CaseState::Carried) && same_screens(c));
    let job = active(&c.host)[0];
    let carried = |c: &Crew| gp(&c.host).jobs.get(job).unwrap().legs.iter().flat_map(|l| l.crates.values()).filter(|m| **m == jobs_core::CrateMark::Carried).count();
    // The jobs hear of the pickup a tick after the screens show the hold.
    c.until(10.0, "the jobs count it as picked up", |c| carried(c) == 1);
    assert!(!gp(&c.host).log.iter().any(|l| l.starts_with("refused")), "{:?}", gp(&c.host).log);
}

/// Waits until `n` cases lie still in the bay: while they settle, the contact comes and goes.
fn rests_in_bay(c: &mut Crew, n: usize, what: &str) {
    let mut still = 0;
    c.until(20.0, what, |c| {
        still = if flow(&c.host).bay.valid == n && flow(&c.guest).bay.valid == n && same_screens(c) { still + 1 } else { 0 };
        still > 30
    });
}

/// Both cases picked up once by the guest, then put by the host into the receiver bay, both
/// players standing at the receiver.
fn loaded_bay(c: &mut Crew) -> [u32; 2] {
    let ids = [id_of(&mut c.host, "small"), id_of(&mut c.host, "medium")];
    for id in ids {
        guest_takes(c, id);
        c.guest.world_mut().resource_mut::<exo_app::grab::Grab>().release();
        c.until(10.0, "let go", |c| book(&c.host, id).is_none());
    }
    into_bay(c, ids);
    ids
}

/// Both cases put by the host into the receiver bay, both players standing at the receiver.
fn into_bay(c: &mut Crew, ids: [u32; 2]) {
    let rw = c.host.world().resource::<exo_app::home_run::relay::RelayWorld>().clone();
    let at = flow(&c.host).receiver_at.expect("receiver");
    place(&mut c.host, at);
    place(&mut c.guest, at);
    // The jump outruns the terrain: its patch arriving later would wake the resting cases.
    c.until(20.0, "the host has the ground at the bay", |c| c.host.world().resource::<exo_app::ring::Ring>().has_patch_near(rw.receiver.pos));
    run_for(c, 30);
    let up = (rw.receiver.pos - c.host.world().resource::<PlanetRes>().centre).normalize();
    for (i, id) in ids.into_iter().enumerate() {
        let pos = rw.receiver.pos + rw.receiver.rot * DVec3::X * (i as f64 - 0.5) - rw.receiver.rot * DVec3::Z * 0.5 + up * 0.1;
        let w = c.host.world_mut();
        // A resting case has no physics parts.
        let mut q = w.query::<(&CrateId, &mut Crate, Option<&mut Position>, Option<&mut LinearVelocity>)>();
        let (_, mut k, p, v) = q.iter_mut(w).find(|(i, ..)| i.0 == id).expect("case");
        if let Some(mut p) = p {
            p.0 = pos;
        }
        if let Some(mut v) = v {
            v.0 = Vec3::ZERO;
        }
        k.ship = None;
        k.body.pos = pos;
        k.body.vel = DVec3::ZERO;
        k.body.wake();
    }
    rests_in_bay(c, 2, "both rest in the bay, on both screens");
}

fn paid_once(c: &mut Crew, wallet0: i64, guest_wallet: i64, job: jobs_core::JobId) {
    c.until(10.0, "paid, the same receipt on both", |c|  gp(&c.host).jobs.get(job).is_some_and(|j| j.state == JobState::Completed) && matches!(flow(&c.guest).receiver(), Some(ReceiverView::Receipt(_))) && same_screens(c));
    run_for(c, 90);
    let total = gp(&c.host).jobs.receipt(job).unwrap().total;
    assert!(total > 0);
    assert_eq!(gp(&c.host).progress.wallet() - wallet0, total, "paid once");
    assert_eq!(gp(&c.guest).progress.wallet(), guest_wallet, "the guest's own progress is not touched");
    assert!(matches!(flow(&c.guest).receiver(), Some(ReceiverView::Receipt(r)) if r.total == total));
    assert_eq!((cases(&mut c.host).len(), cases(&mut c.guest).len()), (0, 0));
    println!("receipt total {total} on both");
}

#[test]
fn the_guest_hands_in_and_the_payout_comes_once() {
    let (h, port) = delivery_host(35600);
    let mut c = delivery_crew(h, port);
    ready(&mut c);
    accept_by_guest(&mut c);
    let job = active(&c.host)[0];
    let (w0, g0) = (gp(&c.host).progress.wallet(), gp(&c.guest).progress.wallet());
    let [_, medium] = loaded_bay(&mut c);
    // The host still holds one: only the other counts.
    let at = case(&mut c.host, medium).pos;
    take_at(&mut c.host, medium, at);
    c.until(10.0, "the host holds it", |c| book(&c.host, medium) == Some(1) && flow(&c.guest).bay.valid == 1);
    press(&mut c.guest, FlowRequest::Receiver);
    c.until(10.0, "one received", |c| matches!(flow(&c.guest).desk, DeskAction::Running { received: 1, .. }) && same_screens(c));
    assert_eq!(cases(&mut c.host).len(), 1, "the held case is not lost");
    assert_eq!(gp(&c.host).progress.wallet(), w0);
    c.host.world_mut().resource_mut::<exo_app::grab::Grab>().release();
    rests_in_bay(&mut c, 1, "it rests in the bay again");
    press(&mut c.guest, FlowRequest::Receiver);
    paid_once(&mut c, w0, g0, job);
    assert_eq!((saved_lines(&c.host), saved_lines(&c.guest)), (Vec::new(), Vec::new()), "nothing was caught");
}

fn saved_lines(app: &App) -> Vec<String> {
    match flow(app).receiver() {
        Some(ReceiverView::Receipt(r)) => r.saved.clone(),
        other => panic!("no receipt: {other:?}"),
    }
}

/// A case caught while the ship flies is on the receipt, on both screens (#398).
#[test]
fn a_case_caught_in_flight_is_named_on_the_receipt_of_both() {
    let (h, port) = delivery_host(38000);
    let mut c = delivery_crew(h, port);
    ready(&mut c);
    accept_by_guest(&mut c);
    let job = active(&c.host)[0];
    let (w0, g0) = (gp(&c.host).progress.wallet(), gp(&c.guest).progress.wallet());
    let ids = [id_of(&mut c.host, "small"), id_of(&mut c.host, "medium")];
    let [small, medium] = ids;
    guest_takes(&mut c, medium);
    c.guest.world_mut().resource_mut::<exo_app::grab::Grab>().release();
    c.until(10.0, "let go", |c| book(&c.host, medium).is_none());

    let bay = anchor(&c.host, "cargo_bay");
    let lies = DVec3::new(0.0, bay.y, bay.z);
    put_aboard(&mut c.host, small, lies);
    stand(&mut c.host, lies + DVec3::new(0.0, 0.02, 1.3), true);
    c.until(20.0, "the case lies in the hold", |c| agreed(c, small).is_some());
    fly_host(&mut c.host, 200.0, DVec3::ZERO);
    run_for(&mut c, 60);
    {
        let w = c.host.world_mut();
        let mut q = w.query::<(&CrateId, &mut Crate)>();
        let (_, mut k) = q.iter_mut(w).find(|(i, _)| i.0 == small).unwrap();
        k.body.vel = DVec3::new(6.0, 0.0, 0.0);
        k.body.wake();
    }
    c.until(10.0, "it slides", |c| c.host.world().resource::<SlidingCases>().0.iter().any(|s| s.speed > 1.0));
    let at = case(&mut c.host, small).pos;
    face(&mut c.host, at);
    take(&mut c.host, small);
    c.until(10.0, "caught", |c| flow(&c.host).saved.len() == 1);
    c.host.world_mut().resource_mut::<exo_app::grab::Grab>().release();
    c.until(10.0, "let go", |c| book(&c.host, small).is_none());

    into_bay(&mut c, ids);
    press(&mut c.guest, FlowRequest::Receiver);
    paid_once(&mut c, w0, g0, job);
    let line = vec!["INSTRUMENT CASE  caught in flight by PILOT 1".to_string()];
    assert_eq!((saved_lines(&c.host), saved_lines(&c.guest)), (line.clone(), line));

    // A state from before the field still reads.
    let mut old = serde_json::to_value(flow(&c.host).receiver().unwrap()).unwrap();
    old["Receipt"].as_object_mut().unwrap().remove("saved");
    assert!(matches!(serde_json::from_value::<ReceiverView>(old).unwrap(), ReceiverView::Receipt(r) if r.saved.is_empty()));
}

/// The host's grab of a case in the bay.
fn take_at(app: &mut App, id: u32, at: DVec3) {
    let ship = trial_ship(app);
    let (p, r) = (app.world().get::<Position>(ship).unwrap().0, app.world().get::<Rotation>(ship).unwrap().0.wide());
    face(app, r.inverse() * (at - p));
    take(app, id);
}

#[test]
fn both_hand_in_at_once_and_one_payout_comes() {
    let (h, port) = delivery_host(36000);
    let mut c = delivery_crew(h, port);
    ready(&mut c);
    accept_by_guest(&mut c);
    let job = active(&c.host)[0];
    let (w0, g0) = (gp(&c.host).progress.wallet(), gp(&c.guest).progress.wallet());
    loaded_bay(&mut c);
    heard(&mut c);
    press(&mut c.guest, FlowRequest::Receiver);
    c.guest.update();
    std::thread::sleep(std::time::Duration::from_millis(20));
    press(&mut c.host, FlowRequest::Receiver);
    paid_once(&mut c, w0, g0, job);
    assert!(!gp(&c.host).log.iter().any(|l| l.starts_with("refused")), "{:?}", gp(&c.host).log);
}

#[test]
fn a_late_joiner_has_the_screens_of_the_running_order() {
    let (mut h, port) = delivery_host(36400);
    for _ in 0..30 {
        h.update();
    }
    let at = desk(&h);
    place(&mut h, at);
    for _ in 0..30 {
        h.update();
    }
    press(&mut h, FlowRequest::Desk);
    for _ in 0..60 {
        h.update();
    }
    assert_eq!(active(&h).len(), 1);
    let mut c = delivery_crew(h, port);
    with_state(&mut c);
    c.until(20.0, "the joiner has the running order", |c| matches!(flow(&c.guest).desk, DeskAction::Running { received: 0, asked: 2 }) && same_screens(c));
    assert!(flow(&c.guest).bay.job && c.guest.world().resource::<MapRoute>().destination.is_some());
    assert_eq!((cases(&mut c.guest).len(), bound(&mut c.guest)), (2, 0));
}

#[test]
fn only_one_of_them_with_the_delivery_is_refused_with_the_text() {
    for (host_has, base) in [(true, 36800), (false, 37200)] {
        let (h, port) = if host_has { delivery_host(base) } else { host(base) };
        let mut guest = if host_has { app() } else { delivery_app() };
        join(&mut guest, port);
        let mut c = Crew { host: h, guest, port };
        c.until(20.0, "the guest is told why", |c| c.guest.world().resource::<Net>().refused.is_some());
        run_for(&mut c, 60);
        assert!(c.host.world().resource::<Net>().peer_slots().is_empty());
        let text = c.guest.world().resource::<Net>().refusal_text().unwrap();
        assert!(text.contains("--delivery"), "{text}");
    }
}

/// The host simulates the crew's cases wherever its own walker is (the receiver bay, with the
/// pilot still at the ship).
#[test]
fn a_case_the_guest_drops_far_from_the_host_still_falls_and_rests() {
    let (h, port) = delivery_host(37600);
    let mut c = delivery_crew(h, port);
    ready(&mut c);
    let id = id_of(&mut c.host, "medium");
    // As a case the sweep model set down is left.
    {
        let w = c.host.world_mut();
        let mut q = w.query::<(&CrateId, &mut Crate)>();
        q.iter_mut(w).find(|(i, _)| i.0 == id).unwrap().1.body.grounded = true;
    }
    guest_takes(&mut c, id);
    let far = desk(&c.host) + DVec3::X * 60.0;
    place(&mut c.host, far);
    run_for(&mut c, 30);
    c.guest.world_mut().resource_mut::<exo_app::grab::Grab>().release();
    c.until(5.0, "the host lets go", |c| book(&c.host, id).is_none());
    {
        let w = c.host.world_mut();
        let mut q = w.query::<(&CrateId, &Crate)>();
        let k = q.iter(w).find(|(i, _)| i.0 == id).unwrap().1;
        assert!(!k.body.grounded && !k.body.asleep, "a case let go in the air is not at rest");
    }
    c.until(20.0, "let go and at rest on the host", |c| {
        let w = c.host.world_mut();
        let mut q = w.query::<(&CrateId, &Crate)>();
        let k = q.iter(w).find(|(i, _)| i.0 == id).unwrap().1;
        let rest = k.body.asleep || k.body.grounded;
        book(&c.host, id).is_none() && rest
    });
}
