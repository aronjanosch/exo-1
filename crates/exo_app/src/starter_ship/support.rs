//! Glue for `flight_core::support` (#376): reads the landing feet's contacts and the terrain under
//! them each fixed tick, steps the one support decision and keeps a bounded trace.
//!
//! The hook for everything that asks "does the ship stand on its feet?" (ramp interlock, ramp
//! prompt, ramp lamp, landing aid, integration checks): `Res<ShipSupport>`, `ShipSupport::landed()`;
//! per-foot detail in `ShipSupport::feet` (contact, gap to the terrain).
//!
//! Contacts: Avian marks a pair "touching" also for speculative contacts that are still apart (a
//! contact point with negative penetration, up to the speculative margin), so a hovering foot can be
//! "touching". A foot counts as in contact only with a point at most `CONTACT_SLOP` apart.
//! Velocities are the body's real motion (position change per tick, after the physics step), not
//! `LinearVelocity`: `ship_control` writes a settle push into that which the contact then cancels.
use crate::precision::Wide;
use crate::cargo::Crate;
use crate::env::PlanetRes;
use crate::ship::Ship;
use avian3d::prelude::*;
use bevy::math::{DQuat, DVec3};
use bevy::prelude::*;
use flight_core::support::{Change, Foot, Reason, Sample, Support, CARRY_NORMAL};
use std::collections::VecDeque;
use std::fmt::Write as _;

/// A contact point this far apart (m, negative penetration) still counts as touching. Avian's
/// collision margin and solver slop leave a resting foot a few mm off.
const CONTACT_SLOP: f64 = 0.02;
/// Trace: the last samples kept (fixed ticks; 10 s at 60 Hz) and the last transitions kept.
const TRACE_SAMPLES: usize = 600;
const TRACE_CHANGES: usize = 128;
/// Log lines: at most one per this many seconds; the rest is counted and named in the next line.
const LOG_EVERY_S: f64 = 0.5;

/// A landing foot's collider: its bottom centre in the ship body frame.
#[derive(Component, Clone, Copy, Debug)]
pub struct LandingFoot {
    pub bottom: DVec3,
}

/// One traced tick.
#[derive(Clone, Copy, Debug)]
pub struct Row {
    pub t: f64,
    pub landed: bool,
    pub legacy: bool,
    pub reason: Reason,
    pub feet: [Foot; 4],
    pub n_feet: usize,
    pub sample: Sample,
    /// Support plane (body origin) above the terrain, m: the old rule's input.
    pub clearance: f64,
    /// Any hull contact (`Ship::grounded`, speculative contacts included).
    pub grounded: bool,
    pub pos: DVec3,
    pub ramp_pos: f64,
}

/// A traced transition: the decision, the old rule, or a ramp event.
#[derive(Clone, Debug)]
pub struct Transition {
    pub t: f64,
    pub what: String,
}

/// The ship's support decision, its inputs this tick and a bounded trace.
#[derive(Resource, Clone, Debug)]
pub struct ShipSupport {
    pub support: Support,
    pub feet: Vec<Foot>,
    pub sample: Sample,
    pub clearance: f64,
    /// The pre-#376 rule on the same tick (parked, or clearance < 0.6 and slow), for comparison only.
    pub legacy: bool,
    /// Guest (#391): the host's answer. A posed copy of the ship touches nothing itself.
    pub host: Option<bool>,
    /// Decision flips and old-rule flips since start.
    pub flips: u32,
    pub legacy_flips: u32,
    pub rows: VecDeque<Row>,
    pub changes: VecDeque<Transition>,
    /// Samples kept (`TRACE_SAMPLES`; a scenario may keep more).
    pub cap: usize,
    prev: Option<(DVec3, DQuat)>,
    last_log: f64,
    quiet: u32,
}

impl Default for ShipSupport {
    fn default() -> Self {
        ShipSupport {
            support: Support::new(true),
            feet: Vec::new(),
            sample: Sample { v_up: 0.0, v_lat: 0.0, w: 0.0, parked: true, dt: 0.0 },
            clearance: 0.0,
            legacy: true,
            host: None,
            flips: 0,
            legacy_flips: 0,
            rows: VecDeque::with_capacity(TRACE_SAMPLES),
            changes: VecDeque::with_capacity(TRACE_CHANGES),
            cap: TRACE_SAMPLES,
            prev: None,
            last_log: f64::NEG_INFINITY,
            quiet: 0,
        }
    }
}

impl ShipSupport {
    /// The ship stands on its feet: the ramp may lower. The one answer for operation, prompt, lamp.
    pub fn landed(&self) -> bool {
        self.host.unwrap_or_else(|| self.support.landed())
    }

    /// Record a transition (also ramp events from the mechanisms), bounded.
    pub fn note(&mut self, t: f64, what: String) {
        if self.changes.len() >= TRACE_CHANGES {
            self.changes.pop_front();
        }
        self.changes.push_back(Transition { t, what });
    }

    /// Print a transition line, coalesced: at most one per `LOG_EVERY_S`.
    fn log(&mut self, t: f64, line: &str) {
        if t - self.last_log >= LOG_EVERY_S {
            let more = if self.quiet > 0 { format!(" (+{} more since last line)", self.quiet) } else { String::new() };
            println!("starter_ship: support {line}{more}");
            self.last_log = t;
            self.quiet = 0;
        } else {
            self.quiet += 1;
        }
    }

    /// The trace as CSV (samples, then transitions), for scenario reports. Written on demand only.
    pub fn csv(&self) -> String {
        let mut s = String::from("t,landed,legacy,reason,contacts,gap0,gap1,gap2,gap3,v_up,v_lat,w,parked,clearance,grounded,x,y,z,ramp\n");
        for r in &self.rows {
            let contacts: String = r.feet[..r.n_feet].iter().map(|f| if f.contact { '1' } else { '0' }).collect();
            let g = |i: usize| if i < r.n_feet { format!("{:.3}", r.feet[i].gap) } else { String::new() };
            let _ = writeln!(
                s,
                "{:.3},{},{},{:?},{contacts},{},{},{},{},{:.3},{:.3},{:.3},{},{:.3},{},{:.3},{:.3},{:.3},{:.2}",
                r.t, r.landed as u8, r.legacy as u8, r.reason, g(0), g(1), g(2), g(3), r.sample.v_up, r.sample.v_lat, r.sample.w, r.sample.parked as u8, r.clearance, r.grounded as u8, r.pos.x, r.pos.y, r.pos.z, r.ramp_pos
            );
        }
        s.push_str("\n# transitions\n");
        for c in &self.changes {
            let _ = writeln!(s, "{:.3},{}", c.t, c.what);
        }
        s
    }
}

/// The pre-#376 rule (parked, or the support plane below 0.6 m and slow, downward speed ignored).
/// Kept only to count its flips on the same run as the new decision.
fn legacy_landed(ship: &Ship, clearance: f64, v: DVec3, w: DVec3, up: DVec3) -> bool {
    let vu = v.dot(up);
    let speed = (v - up * vu).length().max(vu);
    ship.parked || (clearance < 0.6 && speed < 0.3 && w.length() < 0.05)
}

pub fn plugin(app: &mut App) {
    app.init_resource::<ShipSupport>();
}

/// One tick: feet, real motion, decision, trace. Runs before the ramp's systems (same tick).
#[allow(clippy::too_many_arguments, clippy::type_complexity)]
pub fn update(
    time: Res<Time>,
    planet: Res<PlanetRes>,
    mut sup: ResMut<ShipSupport>,
    ships: Query<(Entity, &Ship, &Position, &Rotation, &LinearVelocity, &AngularVelocity)>,
    feet: Query<(Entity, &LandingFoot, &ColliderOf)>,
    crates: Query<(), With<Crate>>,
    colliders: Query<&ColliderOf>,
    collisions: Collisions,
    mechs: Query<&super::mechanisms::Mechanism>,
) {
    let dt = time.delta_secs_f64();
    let now = time.elapsed_secs_f64();
    let Some((ship_e, ship, pos, rot, lv, av)) = ships.iter().next() else { return };
    let up = planet.up(pos.0);
    let mut list: Vec<(DVec3, Foot)> = Vec::with_capacity(4);
    for (fe, foot, of) in &feet {
        if of.body != ship_e {
            continue;
        }
        let contact = collisions.collisions_with(fe).any(|p| {
            let (other, sign) = if p.collider1 == fe { (p.collider2, -1.0) } else { (p.collider1, 1.0) };
            // A loose crate under a foot does not carry the ship; nor does the ship itself.
            if crates.contains(other) || colliders.get(other).is_ok_and(|o| o.body == ship_e) {
                return false;
            }
            // The manifold normal points from collider 1 to 2; turned to push the foot up.
            p.manifolds.iter().any(|m| (m.normal.wide() * sign).dot(up) > CARRY_NORMAL && m.points.iter().any(|c| c.penetration.wide() > -CONTACT_SLOP))
        });
        let gap = planet.above_ground(pos.0 + rot.0.wide() * foot.bottom);
        list.push((foot.bottom, Foot { contact, gap: if gap.is_finite() { gap } else { f64::INFINITY } }));
    }
    // A stable order (fore to aft, port to starboard) for the trace columns.
    list.sort_by(|a, b| (a.0.z, a.0.x).partial_cmp(&(b.0.z, b.0.x)).unwrap_or(std::cmp::Ordering::Equal));
    let foot_list: Vec<Foot> = list.into_iter().map(|(_, f)| f).collect();
    // Real motion since the last tick (after the physics step).
    let (v, w) = match sup.prev {
        Some((p, r)) if dt > 0.0 => {
            let (axis, angle) = (rot.0.wide() * r.inverse()).to_axis_angle();
            let angle = if angle > std::f64::consts::PI { angle - std::f64::consts::TAU } else { angle };
            ((pos.0 - p) / dt, (axis * angle / dt).length())
        }
        _ => (DVec3::ZERO, 0.0),
    };
    sup.prev = Some((pos.0, rot.0.wide()));
    let v_up = v.dot(up);
    let sample = Sample { v_up, v_lat: (v - up * v_up).length(), w, parked: ship.parked, dt };
    let clearance = ship.ground.clearance_at(planet.as_ref(), pos.0);
    let legacy = legacy_landed(ship, clearance, lv.0.wide(), av.0.wide(), up);
    let change = sup.support.step(&foot_list, &sample);
    let ramp_pos = mechs.iter().find(|m| m.which == super::mechanisms::Which::Ramp).map_or(0.0, |m| m.leaf.pos());
    let contacts = foot_list.iter().filter(|f| f.contact).count();
    let gaps: Vec<String> = foot_list.iter().map(|f| format!("{:.2}", f.gap)).collect();
    if let Some(Change { landed, reason }) = change {
        sup.flips += 1;
        let line = format!(
            "{} ({reason:?}): feet in contact {contacts}/{}, gaps [{}] m, v_up {v_up:+.3} m/s, lateral {:.3} m/s, turn {w:.3} rad/s, clearance {clearance:.2} m, grounded {}, parked {}, ramp {ramp_pos:.2}",
            if landed { "LANDED: ramp may lower" } else { "AIRBORNE: ramp locked" },
            foot_list.len(),
            gaps.join(" "),
            sample.v_lat,
            ship.grounded,
            ship.parked
        );
        // A guest's ship stands when the host says so: its own feet are not the answer.
        if sup.host.is_none() {
            sup.log(now, &line);
        }
        sup.note(now, line);
    }
    if legacy != sup.legacy {
        sup.legacy_flips += 1;
        let line = format!("old rule {} (clearance {clearance:.2} m, |v| {:.3} m/s)", if legacy { "landed" } else { "not landed" }, lv.0.length());
        sup.note(now, line);
    }
    sup.legacy = legacy;
    let mut fa = [Foot { contact: false, gap: f64::INFINITY }; 4];
    for (i, f) in foot_list.iter().take(4).enumerate() {
        fa[i] = *f;
    }
    let row = Row { t: now, landed: sup.landed(), legacy, reason: sup.support.reason(), feet: fa, n_feet: foot_list.len().min(4), sample, clearance, grounded: ship.grounded, pos: pos.0, ramp_pos };
    while sup.rows.len() >= sup.cap.max(1) {
        sup.rows.pop_front();
    }
    sup.rows.push_back(row);
    sup.feet = foot_list;
    sup.sample = sample;
    sup.clearance = clearance;
}
