//! The shared terrain recipe places both landmarks and their radio sources.
//! IDs belong to the site, never to a transient Bevy entity or cargo ID.
use super::{centre, tower, wreck};
use crate::env::PlanetRes;
use crate::home_run::anchors::WorldSpot;
use bevy::math::DVec3;

const BEACON: &str = "ridge_beacon";
const RESEARCH: &str = "ridge_research";
const ANOMALY: &str = "ridge_anomaly";

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SiteKind { Wreck, Beacon, Radar, Relay, Research, Anomaly }

#[derive(Clone, Copy, Debug)]
pub struct Site {
    pub id: u32,
    pub kind: SiteKind,
    pub position: DVec3,
}

/// Vary the side trip without moving the original wreck, sentry or delivery.
pub(super) fn clearings(seed: i32, end: DVec3) -> impl Iterator<Item = (&'static str, DVec3, f64, f64)> {
    let along = |t| DVec3::Y.lerp(end, t).normalize();
    let mut rng = campaign_core::Rng::derive(seed as u64, 0x5249_4447); // RIDG
    [
        Some((BEACON, along(rng.range(0.30, 0.57)), -rng.range(420., 690.), 45.)),
        (rng.unit() > 0.35).then_some((RESEARCH, along(0.73), 680., 55.)),
        (rng.unit() > 0.35).then_some((ANOMALY, along(0.18), 540., 50.)),
    ].into_iter().flatten()
}

pub fn beacon(p: &PlanetRes) -> Option<WorldSpot> { centre(p, BEACON) }
pub(super) fn research(p: &PlanetRes) -> Option<WorldSpot> { centre(p, RESEARCH) }
pub(super) fn anomaly(p: &PlanetRes) -> Option<WorldSpot> { centre(p, ANOMALY) }

pub fn sites(p: &PlanetRes) -> Vec<Site> {
    p.ridge_sites.to_vec()
}

pub(crate) fn resolve_sites(p: &PlanetRes) -> Vec<Site> {
    use SiteKind::*;
    let Some(hulk) = wreck(p) else { return Vec::new() };
    [
        (1, Wreck, Some(hulk), 6.),
        (2, Beacon, beacon(p), 4.),
        (3, Radar, tower(p), 34.),
        (4, Relay, centre(p, crate::home_run::RELAY_PLACE), 10.),
        (5, Research, research(p), 13.),
        (6, Anomaly, anomaly(p), 9.),
    ].into_iter().filter_map(|(id, kind, site, height)| {
        let at = site?;
        Some(Site { id, kind, position: at.pos + at.rot * DVec3::Y * height })
    }).collect()
}

/// World coordinates, using the sentry's 18 m sampling interval. Check the
/// midpoint first so distant contacts behind the horizon are cheap to reject.
pub fn clear_sight(p: &PlanetRes, from: DVec3, to: DVec3) -> bool {
    let distance = from.distance(to);
    if !distance.is_finite() { return false }
    let above = |at: DVec3| {
        let radius = at.distance(p.centre);
        radius > p.radius + p.relief || (radius > 0. && p.above_ground(at) > 0.)
    };
    if !above(from.midpoint(to)) { return false }
    let steps = (distance / 18.).ceil().min(1024.) as usize;
    (1..steps).all(|i| above(from.lerp(to, i as f64 / steps as f64)))
}
