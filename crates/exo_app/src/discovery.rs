//! Ship receiver, shared chart and crew commands. The host alone resolves contacts.
use bevy::math::DVec3;
use bevy::prelude::*;
use std::collections::BTreeMap;

#[derive(Clone, Debug, PartialEq)]
pub struct Contact {
    pub name: String,
    pub position: DVec3,
    pub uncertainty_m: f64,
    pub confirmed: bool,
    pub stale: bool,
}

#[derive(Resource, Default, Clone, Debug, PartialEq)]
pub struct CrewMap {
    pub contacts: BTreeMap<u32, Contact>,
    pub destination: Option<u32>,
}

#[derive(Resource, Default)]
pub struct Sensors {
    pub returns: BTreeMap<u32, Contact>,
    pub cooldown_s: f64,
    pub blank_s: f64,
    pub radio: String,
    pub warning: bool,
}

#[derive(Message, Clone, Debug)]
pub enum MapAction {
    Scan,
    Mark(u32),
    Rename(u32, String),
    SetDestination(Option<u32>),
}

#[derive(Message, Clone, Copy)]
pub struct ScanPulse {
    pub origin: DVec3,
}

pub fn plugin(app: &mut App) {
    app.add_systems(FixedUpdate, receive.in_set(crate::phases::Fx::Effects).run_if(not(resource_exists::<crate::savefile::PendingLoad>)));
    app.init_resource::<CrewMap>().init_resource::<Sensors>().add_message::<MapAction>().add_message::<ScanPulse>();
}

use crate::env::PlanetRes;
use crate::gameplay::Gameplay;
use crate::items_net::ShipLink;
use crate::net_live::Net;
use crate::precision::Wide;
use crate::starter_ship::{StarterShip, wreck::{self, Site, SiteKind}};
use avian3d::prelude::{Position, Rotation};
use flight_core::discovery::{Bearing, in_beam};
use item_core::discovery_wire::{Ask, Chart, Fix, Report};
use item_core::wire::{self, ToClient, ToHost};

fn pack(contacts: &BTreeMap<u32, Contact>) -> Vec<Fix> {
    contacts.iter().map(|(&id, c)| Fix {
        id, name: c.name.clone(), position: c.position.to_array(),
        uncertainty_m: c.uncertainty_m, confirmed: c.confirmed, stale: c.stale,
    }).collect()
}

fn unpack(fixes: Vec<Fix>) -> BTreeMap<u32, Contact> {
    fixes.into_iter().map(|f| (f.id, Contact {
        name: f.name, position: DVec3::from_array(f.position),
        uncertainty_m: f.uncertainty_m, confirmed: f.confirmed, stale: f.stale,
    })).collect()
}

impl CrewMap {
    pub(crate) fn chart(&self) -> Chart {
        Chart { contacts: pack(&self.contacts), destination: self.destination }
    }

    pub(crate) fn restore(&mut self, chart: Chart) {
        self.contacts = unpack(chart.contacts);
        self.destination = chart.destination.filter(|id| self.contacts.contains_key(id));
        for c in self.contacts.values_mut() {
            c.stale = !c.confirmed;
        }
    }

    fn apply(&mut self, ask: Ask, sensors: &Sensors) {
        match ask {
            Ask::Mark(id) => {
                let Some(c) = sensors.returns.get(&id).filter(|c| !c.stale) else { return };
                let mut mark = c.clone();
                if let Some(old) = self.contacts.get(&id) {
                    if old.confirmed && !c.confirmed { return }
                    if old.name != label(id, old.confirmed) { mark.name.clone_from(&old.name); }
                }
                self.contacts.insert(id, mark);
            }
            Ask::Rename(id, text) => {
                let name = text.trim();
                if let Some(c) = self.contacts.get_mut(&id)
                    && !name.is_empty() && name.chars().count() <= 24 && !name.chars().any(char::is_control)
                {
                    c.name = name.into();
                }
            }
            Ask::SetDestination(id) if id.is_none_or(|i| self.contacts.contains_key(&i)) => self.destination = id,
            _ => {}
        }
    }
}

fn label(id: u32, confirmed: bool) -> &'static str {
    let (sound, site) = match id {
        1 => ("Broken distress", "Freighter wreck"),
        2 => ("Slow chirp", "Emergency beacon"),
        3 => ("Repeating sweep", "Dormant radar"),
        4 => ("Navigation call", "Ridge Relay"),
        5 => ("Clipped telemetry", "Survey station"),
        _ => ("Uneven noise", "Unknown anomaly"),
    };
    if confirmed { site } else { sound }
}

fn fragment(id: u32) -> &'static str {
    match id {
        1 => "…lost the port engine… smoke…",
        2 => "Chirp… chirp… recovery transmitter.",
        3 => "Sweep repeating. Battery offline.",
        4 => "Ridge Relay calling. Receiving bay open.",
        5 => "…sample sixteen… do not thaw…",
        _ => "Static… three notes, then four.",
    }
}

#[derive(Default)]
struct Receiver {
    bearings: BTreeMap<u32, Bearing>,
    last_seen: BTreeMap<u32, f64>,
    next_sample: f64,
    next_radio: f64,
    radio_index: usize,
}

impl Receiver {
    fn sample(&mut self, sensors: &mut Sensors, p: &PlanetRes, site: Site, origin: DVec3, beam: Option<DVec3>, now: f64) {
        let Site { id, position, kind } = site;
        let offset = position - origin;
        let distance = offset.length();
        if distance > 5500.0 || beam.is_some_and(|nose| !in_beam(nose, offset)) { return }
        let visible = wreck::clear_sight(p, origin, position);
        // Nearby radio spills over a ridge. Its rough direction is useful on the apron,
        // but only a clear path gives a range or a second bearing for triangulation.
        if !visible && (beam.is_some() || distance > 2800.0) { return }
        self.last_seen.insert(id, now);
        let confirmed = visible && (beam.is_some() || distance <= 140.0);
        let (estimate, uncertainty_m) = if confirmed {
            (position, 0.)
        } else {
            let bias = if id % 2 == 0 { 0.032 } else { -0.032 };
            let bearing = Bearing::new(origin, position, p.up(origin), bias);
            let cross = visible.then(|| self.bearings.entry(id).or_insert(bearing).cross(bearing)).flatten();
            if let Some(fix) = cross {
                (fix, (distance * 0.05).max(55.))
            } else {
                let error = if visible { 0.20 } else { 0.40 };
                (bearing.estimate(distance * (1. + bias.signum() * error)), (distance * error * 1.2).max(90.))
            }
        };
        if matches!(kind, SiteKind::Radar) && visible && distance < 1400.0 {
            sensors.warning = true;
        }
        if let Some(old) = sensors.returns.get_mut(&id)
            && old.uncertainty_m <= uncertainty_m
        {
            old.stale = false;
            return;
        }
        sensors.returns.insert(id, Contact {
            name: label(id, confirmed).into(), position: estimate, uncertainty_m, confirmed, stale: false,
        });
    }

    fn age(&self, sensors: &mut Sensors, map: &mut CrewMap, now: f64) {
        sensors.returns.retain(|id, c| {
            let age = now - self.last_seen[id];
            c.stale = age > 6.;
            age < 20.
        });
        for (id, c) in &mut map.contacts {
            if !c.confirmed && self.last_seen.get(id).is_none_or(|t| now - t > 6.) {
                c.stale = true;
            }
        }
    }

    fn radio(&mut self, sensors: &mut Sensors, now: f64) {
        if now >= self.next_radio {
            let heard: Vec<_> = sensors.returns.iter().filter(|(_, c)| !c.stale).map(|(&id, _)| id).collect();
            if !heard.is_empty() {
                let id = heard[self.radio_index % heard.len()];
                sensors.radio = format!("{id:02}  {}", fragment(id));
                self.radio_index += 1;
                self.next_radio = now + 12.;
            }
        } else if now >= self.next_radio - 7. {
            sensors.radio.clear();
        }
    }
}

impl From<MapAction> for Ask {
    fn from(a: MapAction) -> Self {
        match a {
            MapAction::Scan => Self::Scan,
            MapAction::Mark(id) => Self::Mark(id),
            MapAction::Rename(id, name) => Self::Rename(id, name),
            MapAction::SetDestination(id) => Self::SetDestination(id),
        }
    }
}

#[allow(clippy::too_many_arguments)]
fn receive(
    time: Res<Time>,
    planet: Res<PlanetRes>,
    trial: Res<StarterShip>,
    ships: Query<(&Position, &Rotation)>,
    mut map: ResMut<CrewMap>,
    mut sensors: ResMut<Sensors>,
    mut gp: ResMut<Gameplay>,
    mut actions: MessageReader<MapAction>,
    mut pulses: MessageWriter<ScanPulse>,
    mut net: Option<ResMut<Net>>,
    mut link: Option<ResMut<ShipLink>>,
    mut rx: Local<Receiver>,
) {
    let dt = time.delta_secs_f64();
    let now = time.elapsed_secs_f64();
    sensors.cooldown_s = (sensors.cooldown_s - dt).max(0.);
    sensors.blank_s = (sensors.blank_s - dt).max(0.);
    let local = actions.read().cloned().map(Ask::from);
    if let Some(n) = net.as_deref_mut().filter(|n| !n.cfg.host) {
        for a in local {
            n.send_reliable(None, &wire::encode(&ToHost::Discovery(a)));
        }
        if let Some(link) = link.as_deref_mut() {
            for r in link.map_news.drain(..) {
                map.contacts = unpack(r.chart.contacts);
                map.destination = r.chart.destination;
                sensors.returns = unpack(r.returns);
                sensors.cooldown_s = r.cooldown_s;
                sensors.blank_s = r.blank_s;
                sensors.radio = r.radio;
                sensors.warning = r.warning;
                if let Some(origin) = r.pulse {
                    pulses.write(ScanPulse { origin: DVec3::from_array(origin) });
                }
            }
        }
        return;
    }
    let Ok((pos, rot)) = ships.get(trial.ship.unwrap_or(Entity::PLACEHOLDER)) else { return };
    let origin = pos.0 + rot.0.wide() * DVec3::Y * 8.;
    let mut pulse = None;
    let mut asks = local.peekable();
    let joined = link.as_ref().is_some_and(|l| !l.new_peers.is_empty());
    let requested = asks.peek().is_some() || link.as_ref().is_some_and(|l| !l.map_asks.is_empty());
    if now < rx.next_sample && !requested && !joined { return }
    let before = map.clone();
    for ask in asks.chain(link.iter_mut().flat_map(|l| l.map_asks.drain(..))) {
        if ask == Ask::Scan && sensors.cooldown_s <= 0. {
            pulse = Some(origin.to_array());
            pulses.write(ScanPulse { origin });
            sensors.cooldown_s = 10.;
            sensors.blank_s = 3.;
        } else {
            map.apply(ask, &sensors);
        }
    }
    if pulse.is_some() || now >= rx.next_sample {
        rx.next_sample = now + 1.;
        if pulse.is_some() || sensors.blank_s <= 0. {
            sensors.warning = false;
            for site in wreck::sites(&planet) {
                if site.kind == SiteKind::Beacon && gp.progress.has_flag(&gameplay_core::Flag::new("salvage:ridge:beacon")) {
                    sensors.returns.remove(&site.id);
                    continue;
                }
                rx.sample(&mut sensors, &planet, site, origin, pulse.map(|_| rot.0.wide() * DVec3::NEG_Z), now);
            }
            rx.radio(&mut sensors, now);
        } else {
            sensors.radio.clear();
        }
        rx.age(&mut sensors, &mut map, now);
    }
    if *map != before {
        gp.save_wanted = true;
    }
    if let Some(n) = net.as_deref_mut() && !n.peer_slots().is_empty() {
        let report = Report { chart: map.chart(), returns: pack(&sensors.returns), cooldown_s: sensors.cooldown_s,
            blank_s: sensors.blank_s, radio: sensors.radio.clone(), warning: sensors.warning, pulse };
        n.send_reliable(None, &wire::encode(&ToClient::Discovery(report)));
    }
}

#[test]
#[ignore = "manual comparison of fixed receiver positions on the default Hearth terrain"]
fn discovery_bearing_and_occlusion() {
    let sys = crate::warp::build_system(&crate::Options::default());
    let home = warp_core::PlanetId(0);
    let (p, _) = PlanetRes::load_for_run(home, sys.planet(home), true);
    let site = wreck::sites(&p).into_iter().find(|s| s.kind == SiteKind::Wreck).unwrap();
    let target = site.position;
    let apron = p.centre + DVec3::Y * (p.surface(DVec3::Y) + 8.);
    let side = DVec3::Y.cross(target - apron).normalize();
    // Use a pair of clear sight lines. A turn on the spot supplies no baseline.
    let from = (1..=9).map(|step| target.lerp(apron, step as f64 / 10.) + p.up(target) * 230.)
        .filter(|a| wreck::clear_sight(&p, *a, target) && wreck::clear_sight(&p, *a + side * 300., target))
        .last().expect("two clear vantage points");
    let mut rx = Receiver::default();
    let mut sensors = Sensors::default();
    let mut sample = |name: &str, at: DVec3, dir: Option<DVec3>| {
        rx.sample(&mut sensors, &p, site, at, dir, 0.);
        let c = &sensors.returns[&site.id];
        let error = c.position.distance(target);
        println!("COMPARE {name} range {:.1} m LOS {} error {:.1} m radius {:.1} m confirmed {}",
            at.distance(target), wreck::clear_sight(&p, at, target), error, c.uncertainty_m, c.confirmed);
        c.clone()
    };
    let coarse = sample("apron", apron, None);
    assert_eq!(sample("directed behind terrain", apron, Some((target-apron).normalize())), coarse);
    assert!(!coarse.confirmed);
    let a = sample("clear passive", from, None);
    assert_eq!(sample("stationary turn", from, None), a);
    let across = from + side * 300.;
    let b = sample("lateral 300 m", across, None);
    assert!(b.position.distance(target) < a.position.distance(target));
    assert_eq!(sample("out of cone", across, Some((across-target).normalize())), b);
    let direct = sample("directed clear", across, Some((target-across).normalize()));
    assert!(direct.confirmed && direct.position == target);
}
