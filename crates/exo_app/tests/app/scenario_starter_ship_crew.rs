//! #390: `starter_ship_crew_host` and `_guest` as two app instances in one process over loopback,
//! and the guest's position error against the deck from the two logs.
use crate::common;
use exo_app::home_run::flow::Flow;
use exo_app::net_live::NetConfig;
use exo_app::scenario::Script;
use exo_app::walker::WalkStats;
use exo_app::{build_app, Options};
use std::path::Path;
use std::time::{Duration, Instant};

pub(crate) fn app(name: &str, args: &[(&str, String)], out: &Path) -> bevy::app::App {
    let args: Vec<(String, String)> = args.iter().map(|(k, v)| (k.to_string(), v.clone())).collect();
    let mut net = NetConfig::parse(&args).expect("net");
    net.headless = true;
    let o = Options { scenario: (!name.is_empty()).then(|| name.into()), trial: Some("starter_ship".into()), delivery: name.is_empty() || name.starts_with("starter_ship_crew_delivery"), cold_start: name.starts_with("starter_ship_crew_reactor"), headless: true, net: Some(net), out_dir: out.to_path_buf(), ..Default::default() };
    let mut app = build_app(&o);
    app.finish();
    app.cleanup();
    app
}

fn rows(path: &Path) -> Vec<Vec<f64>> {
    let text = std::fs::read_to_string(path).unwrap_or_else(|e| panic!("{}: {e}", path.display()));
    text.lines().skip(1).map(|l| l.split(',').map(|v| v.parse().unwrap()).collect()).collect()
}

/// The guest's own position at time `t`, and whether it walked then (`t,turning,walking,x,y,z`).
fn truth(g: &[Vec<f64>], t: f64) -> Option<([f64; 3], bool, bool)> {
    let i = g.partition_point(|r| r[0] < t);
    let (a, b) = (g.get(i.checked_sub(1)?)?, g.get(i)?);
    if b[0] - a[0] > 0.1 {
        return None;
    }
    let u = (t - a[0]) / (b[0] - a[0]).max(1e-9);
    Some((std::array::from_fn(|k| a[3 + k] + (b[3 + k] - a[3 + k]) * u), b[1] > 0.0, b[2] > 0.0))
}

fn stats(mut v: Vec<f64>) -> (f64, f64, f64, usize) {
    assert!(!v.is_empty() && v.iter().all(|x| x.is_finite()), "samples: {}", v.len());
    v.sort_by(f64::total_cmp);
    let n = v.len();
    (v.iter().sum::<f64>() / n as f64, v[((n as f64 * 0.95).ceil() as usize).clamp(1, n) - 1], v[n - 1], n)
}

/// Both scripts to their end, paced to real tick time: the network runs on the wall clock and each
/// update is 1/60 s of game time, so speeds and playout match. A slower step just goes on.
pub(crate) fn run(host: &mut bevy::app::App, guest: &mut bevy::app::App, limit_s: u64) {
    let t0 = Instant::now();
    let done = |a: &bevy::app::App| a.world().resource::<Script>().done;
    let mut next = Instant::now();
    while !(done(host) && done(guest)) {
        next = (next + Duration::from_secs_f64(1.0 / 60.0)).max(Instant::now());
        // A finished script stays connected and goes on sending until both are done.
        host.update();
        guest.update();
        std::thread::sleep(next.saturating_duration_since(Instant::now()));
        assert!(t0.elapsed().as_secs() < limit_s, "scenario timed out");
    }
    for (name, a) in [("host", &*host), ("guest", &*guest)] {
        let w = a.world();
        let (failures, rescues) = (w.resource::<Script>().ctx.failures, w.resource::<WalkStats>().rescues);
        println!("{name}: {failures} failures, {rescues} rescues, {:.1} s wall", t0.elapsed().as_secs_f64());
        assert_eq!((failures, rescues), (0, 0), "{name}: {:?}", w.resource::<Script>().ctx.report);
    }
}

#[test]
fn starter_ship_crew_two_instances_deliver_the_order_once() {
    let port = (23000 + std::process::id() % 400).to_string();
    let (h_dir, g_dir) = (common::out_dir("starter-crew-delivery-host"), common::out_dir("starter-crew-delivery-guest"));
    let mut host = app("starter_ship_crew_delivery_host", &[("--net-host", String::new()), ("--port", port.clone())], &h_dir);
    let mut guest = app("starter_ship_crew_delivery_guest", &[("--net-connect", format!("127.0.0.1:{port}")), ("--slot", "2".into())], &g_dir);
    run(&mut host, &mut guest, 900);
    // The two end states, compared directly.
    let line = |a: &bevy::app::App| a.world().resource::<Script>().ctx.report.iter().find(|l| l.starts_with("FINAL")).cloned().expect("final line");
    assert_eq!(line(&host), line(&guest));
    let (h, g) = (host.world().resource::<Flow>(), guest.world().resource::<Flow>());
    assert_eq!((h.receiver(), h.dispatch(), &h.desk), (g.receiver(), g.dispatch(), &g.desk));
}

/// #394: the guest starts the dark ship by hand, STOPs it in flight and brings it back.
#[test]
fn starter_ship_crew_two_instances_start_stop_and_restart_the_reactor() {
    let port = (22000 + std::process::id() % 400).to_string();
    let (h_dir, g_dir) = (common::out_dir("starter-crew-reactor-host"), common::out_dir("starter-crew-reactor-guest"));
    let mut host = app("starter_ship_crew_reactor_host", &[("--net-host", String::new()), ("--port", port.clone())], &h_dir);
    let mut guest = app("starter_ship_crew_reactor_guest", &[("--net-connect", format!("127.0.0.1:{port}")), ("--slot", "2".into())], &g_dir);
    run(&mut host, &mut guest, 600);
}

#[test]
fn starter_ship_crew_two_instances_board_fly_and_leave() {
    let port = (28000 + std::process::id() % 400).to_string();
    let (h_dir, g_dir) = (common::out_dir("starter-crew-host"), common::out_dir("starter-crew-guest"));
    let mut host = app("starter_ship_crew_host", &[("--net-host", String::new()), ("--port", port.clone())], &h_dir);
    let mut guest = app("starter_ship_crew_guest", &[("--net-connect", format!("127.0.0.1:{port}")), ("--slot", "2".into())], &g_dir);
    run(&mut host, &mut guest, 900);

    let g = rows(&g_dir.join("pose_guest.csv"));
    // t,shown_t,raw_t,turning,x,y,z,raw_x,raw_y,raw_z
    let h = rows(&h_dir.join("pose_host.csv"));
    let dist = |a: [f64; 3], b: &[f64]| (0..3).map(|k| (a[k] - b[k]).powi(2)).sum::<f64>().sqrt();
    let mut standing_matching = 0.0;
    println!("guest position against the deck while the ship turns, mm (mean / p95 / max, samples):");
    for (label, walking) in [("standing", false), ("walking", true)] {
        for (what, time, at) in [("displayed, matching time", 1, 4), ("displayed, current time", 0, 4), ("raw snapshot, matching time", 2, 7), ("raw snapshot, current time", 0, 7)] {
            let v: Vec<f64> = h
                .iter()
                .filter_map(|r| {
                    let (p, turning, walks) = truth(&g, r[time])?;
                    (turning && walks == walking).then(|| dist(p, &r[at..at + 3]))
                })
                .collect();
            let (mean, p95, max, n) = stats(v);
            println!("  {label:8} {what:28} {:7.1} {:7.1} {:7.1}  {n}", mean * 1e3, p95 * 1e3, max * 1e3);
            if !walking && time == 1 {
                standing_matching = max;
            }
        }
    }
    assert!(standing_matching < 0.05, "the standing guest is drawn {standing_matching:.3} m off its spot");
}

#[test]
fn free_site_late_guest_contests_the_same_find() {
    use bevy::prelude::*;
    use exo_app::{cargo::Crate, controls::Controls, crate_net::{CrateId, CrateNet}, grab::Grab,
        home_run::flow::Salvage, restraint::Sturdy, walker::{Player, EYE_HEIGHT}};
    let port = (27000 + std::process::id() % 400).to_string();
    let mut host = app("", &[("--net-host", String::new()), ("--port", port.clone())], &common::out_dir("free-site-host"));
    for _ in 0..30 { host.update(); }
    let w = host.world_mut();
    let finds: Vec<_> = w.query_filtered::<(&CrateId, &Crate), With<Salvage>>().iter(w)
        .map(|(id, c)| (*id, c.body.pos)).collect();
    assert_eq!(finds.len(), 3);
    let planet = w.resource::<exo_app::env::PlanetRes>();
    let beacon = exo_app::starter_ship::wreck::beacon(planet).unwrap();
    assert_eq!(finds.iter().filter(|(_, at)| at.distance(beacon.pos) < 4.).count(), 1);
    let mast = beacon.pos + beacon.rot * bevy::math::DVec3::Y * 4.;
    assert!(exo_app::starter_ship::wreck::clear_sight(planet, mast, mast + planet.up(mast) * 100.));
    assert!(!exo_app::starter_ship::wreck::clear_sight(planet, mast, 2. * planet.centre - mast));
    let (id, pos) = finds[0];
    let mut guest = app("", &[("--net-connect", format!("127.0.0.1:{port}")), ("--slot", "2".into())], &common::out_dir("free-site-guest"));
    let step = |h: &mut App, g: &mut App| {
        h.update();
        g.update();
        std::thread::sleep(Duration::from_secs_f64(1.0 / 60.0));
    };
    for _ in 0..300 {
        step(&mut host, &mut guest);
        let w = guest.world_mut();
        if w.query_filtered::<&CrateId, With<Sturdy>>().iter(w).any(|i| *i == id) { break }
    }
    let w = guest.world_mut();
    assert_eq!(w.query::<&Salvage>().iter(w).count(), 0);
    for (key, at) in &finds {
        assert_eq!(w.query_filtered::<(&CrateId, &Crate), With<Sturdy>>().iter(w)
            .filter(|(i, c)| **i == *key && c.body.pos.distance(*at) < 0.25).count(), 1);
    }
    let up = pos.normalize();
    let side = up.cross(finds[1].1 - pos).normalize();
    for (a, sign) in [(&mut host, 1.), (&mut guest, -1.)] {
        let w = a.world_mut();
        w.resource_mut::<Controls>().scripted = true;
        let mut p = w.query::<&mut Player>().single_mut(w).unwrap();
        p.ship = None;
        p.w.pos = pos + side * sign * 1.1 - up * 0.2;
        p.w.vel = default();
        (p.w.forward, p.pitch) = walker_core::split_look(pos - p.w.pos - up * EYE_HEIGHT, up, side);
    }
    for _ in 0..40 { step(&mut host, &mut guest); }
    for a in [&mut host, &mut guest] {
        a.world_mut().resource_mut::<Controls>().taps.push(KeyCode::KeyF);
    }
    for _ in 0..40 { step(&mut host, &mut guest); }
    let owner = host.world().resource::<CrateNet>().book.holder(id.0).unwrap();
    assert_eq!(guest.world().resource::<CrateNet>().book.holder(id.0), Some(owner));
    for (a, slot) in [(&host, 1), (&guest, 2)] {
        let w = a.world();
        assert_eq!(w.resource::<Grab>().held.map(|h| *w.get::<CrateId>(h.crate_e).unwrap()), (slot == owner).then_some(id));
    }

    // Skip the flight. Move the same released body to the intake, then use the real
    // receiver and network. The first sale races both players, the others are guest-only.
    use exo_app::{gameplay::Gameplay, home_run::relay::RelayWorld, net_live::Net};
    use bevy::math::DVec3;
    let press = |a: &mut App| a.world_mut().resource_mut::<Controls>().taps.push(KeyCode::KeyF);
    press(if owner == 1 { &mut host } else { &mut guest });
    for _ in 0..30 { step(&mut host, &mut guest); }
    let start = host.world().resource::<Gameplay>().progress.wallet();
    let relay = host.world().resource::<RelayWorld>();
    let intake = relay.receiver.pos;
    let desk = relay.receiver_use.pos;
    let ahead = relay.receiver_use.rot * DVec3::NEG_Z;
    let mut sold = Vec::new();
    for (i, (key, _)) in finds.iter().enumerate() {
        for a in [&mut host, &mut guest] {
            let w = a.world_mut();
            let mut p = w.query::<&mut Player>().single_mut(w).unwrap();
            p.w.pos = desk;
            p.w.vel = default();
            p.w.forward = ahead;
            p.pitch = 0.;
        }
        let w = host.world_mut();
        let (_, mut c, flag) = w.query::<(&CrateId, &mut Crate, &Salvage)>().iter_mut(w)
            .find(|(k, ..)| *k == key).unwrap();
        sold.push(flag.0.clone());
        c.body.pos = intake;
        c.body.vel = default();
        c.body.wake();
        let mut ready = 0;
        for _ in 0..300 {
            step(&mut host, &mut guest);
            // Direct placement skips the walk. The host must receive the new guest pose before F.
            if guest.world().resource::<Flow>().salvage_offer() > 0
                && host.world().resource::<Net>().walker_pose_of(2).is_some_and(|p| !p.aboard && p.pos.distance(desk) < 1.6)
                && matches!(guest.world().resource::<exo_app::interact::Interaction>().target, Some(exo_app::interact::Target::Receiver))
            {
                ready += 1;
                if ready >= 3 { break }
            } else { ready = 0 }
        }
        assert!(ready >= 3, "find {i}: guest prompt {:?}, offer {}, host offer {}", guest.world().resource::<exo_app::interact::Interaction>().prompt, guest.world().resource::<Flow>().salvage_offer(), host.world().resource::<Flow>().salvage_offer());
        let offer = guest.world().resource::<Flow>().salvage_offer();
        assert!(offer > 0);
        if i == 0 { press(&mut host); }
        press(&mut guest);
        let expected = start + (i as i64 + 1) * offer;
        for _ in 0..120 {
            step(&mut host, &mut guest);
            if guest.world().resource::<Gameplay>().progress.wallet() == expected { break }
        }
        for a in [&host, &guest] {
            assert_eq!(a.world().resource::<Gameplay>().progress.wallet(), expected, "find {i}, guest prompt {:?}, offer {}, host offer {}", guest.world().resource::<exo_app::interact::Interaction>().prompt, guest.world().resource::<Flow>().salvage_offer(), host.world().resource::<Flow>().salvage_offer());
        }
        guest.world_mut().resource_mut::<Net>().say_bye();
        drop(guest);
        host.update();
        guest = app("", &[("--net-connect", format!("127.0.0.1:{port}")), ("--slot", "2".into())], &common::out_dir("free-site-rejoin"));
        for _ in 0..180 {
            step(&mut host, &mut guest);
            let w = guest.world_mut();
            if w.resource::<Gameplay>().progress.wallet() == expected && w.query::<&CrateId>().iter(w).count() >= 2 { break }
        }
        let w = guest.world_mut();
        let progress = &w.resource::<Gameplay>().progress;
        assert_eq!(progress.wallet(), expected);
        assert!(sold.iter().all(|flag| progress.has_flag(flag)));
        let ids: Vec<_> = w.query::<&CrateId>().iter(w).copied().collect();
        for (j, (id, _)) in finds.iter().enumerate() {
            assert_eq!(ids.contains(id), j > i);
        }
    }
}

#[test]
fn discovery_chart_survives_rejoin_and_host_restart() {
    use exo_app::{discovery::{CrewMap, MapAction, Sensors}, net_live::Net, savefile};
    use gameplay_core::save::Envelope;
    let port = 25000 + std::process::id() % 400;
    let host_args = [("--net-host", String::new()), ("--port", port.to_string())];
    let join = || app("", &[("--net-connect", format!("127.0.0.1:{port}")), ("--slot", "2".into())], &common::out_dir("discovery-guest"));
    let mut host = app("", &host_args, &common::out_dir("discovery-host"));
    let mut guest = join();
    let until = |h: &mut bevy::app::App, g: &mut bevy::app::App, ready: fn(&bevy::app::App) -> bool| {
        for _ in 0..240 {
            h.update();
            g.update();
            if ready(g) { return }
            std::thread::sleep(Duration::from_millis(17));
        }
        panic!("guest chart: {:?}", g.world().resource::<CrewMap>());
    };
    until(&mut host, &mut guest, |g| !g.world().resource::<Sensors>().returns.is_empty());
    let returns = &guest.world().resource::<Sensors>().returns;
    println!("Passive returns on the apron: {returns:?}");
    let id = *returns.keys().next().unwrap();
    assert!(guest.world().resource::<CrewMap>().contacts.is_empty());
    for action in [
        MapAction::Mark(99), MapAction::SetDestination(Some(99)), MapAction::Mark(id),
        MapAction::Rename(id, "Moss kettle".into()), MapAction::SetDestination(Some(id)),
        MapAction::Scan, MapAction::Scan,
    ] {
        guest.world_mut().write_message(action);
    }
    until(&mut host, &mut guest, |g| g.world().resource::<CrewMap>().destination.is_some() && g.world().resource::<Sensors>().blank_s > 0.);
    let chart = host.world().resource::<CrewMap>().clone();
    assert_eq!(chart.contacts.len(), 1);
    assert_eq!(chart.destination, Some(id));
    assert_eq!(chart.contacts[&id].name, "Moss kettle");
    assert_eq!(guest.world().resource::<CrewMap>(), &chart);
    guest.world_mut().resource_mut::<Net>().say_bye();
    drop(guest);
    host.update();
    let mut guest = join();
    until(&mut host, &mut guest, |g| g.world().resource::<CrewMap>().destination.is_some());
    assert_eq!(guest.world().resource::<CrewMap>(), &chart);
    savefile::save_now(host.world_mut()).unwrap();
    let dir = &host.world().resource::<savefile::SaveDir>().0;
    let text = savefile::read_slot(dir, savefile::SLOT).unwrap().unwrap();
    drop(guest);
    drop(host);
    let mut restart = app("", &[("--net-host", String::new()), ("--port", "0".into())], &common::out_dir("discovery-restart"));
    restart.world_mut().insert_resource(savefile::PendingLoad(Envelope::from_json(&text).unwrap()));
    for _ in 0..120 {
        restart.update();
        if !restart.world().contains_resource::<savefile::PendingLoad>() { break }
        std::thread::sleep(Duration::from_millis(17));
    }
    let map = restart.world().resource::<CrewMap>();
    assert_eq!(map.destination, Some(id));
    assert_eq!(map.contacts[&id].name, "Moss kettle");
    assert_eq!(map.contacts[&id].stale, !chart.contacts[&id].confirmed);
}
