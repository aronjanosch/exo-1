//! What shakes junction box 1 in the hold (#395): a loose case that strikes the box or its foot, and
//! the ship's touchdown. Only this; what a blow does to the box is `reactor_core::box_damage`.
//! Bare wall beside the box does not count: the crew must be able to point at what broke.
use super::shared::is_guest;
use super::StarterShip;
use crate::cargo::Crate;
use crate::cargo_motion::ShipTouchdown;
use crate::net_live::Net;
use crate::restraint::CaseStruck;
use bevy::math::DVec3;
use bevy::prelude::*;
use reactor_core::box_damage::Blow;

/// The box and its foot in geometry.json.
const PARTS: [&str; 2] = ["junction_box_1", "junction_box_1_foot"];
/// Room for the sweep's skin and a case that strikes turned (m): 0.03 was measured.
const SLACK_M: f64 = 0.05;

/// Something shook junction box 1. Only where damage is decided: on the host, or alone.
#[derive(Message, Clone, Copy, Debug, PartialEq)]
pub struct BoxBlow {
    pub blow: Blow,
    /// Where (ship frame), for sparks and sound; a landing shakes the box itself.
    pub at: DVec3,
}

pub fn plugin(app: &mut App) {
    app.add_message::<BoxBlow>();
    app.add_systems(FixedLast, blows.after(crate::avian_crates::avian_post));
}

/// Does the struck surface belong to a box (`centre`, full `size`, ship frame)? `at` is the middle of
/// the case's side, which reaches `half` along the surface.
fn strikes(centre: DVec3, size: DVec3, at: DVec3, normal: DVec3, half: DVec3) -> bool {
    let along = (DVec3::ONE - normal.abs()).max(DVec3::ZERO) * half;
    let (lo, hi) = (centre - size * 0.5 - SLACK_M, centre + size * 0.5 + SLACK_M);
    let meets = (at + along).cmpge(lo).all() && (at - along).cmple(hi).all();
    // The side it came from must be the box's own face, not the wall behind it.
    let face = centre.dot(normal) + (size * 0.5).dot(normal.abs());
    meets && (at.dot(normal) - face).abs() <= SLACK_M
}

fn blows(net: Option<Res<Net>>, trial: Res<StarterShip>, crates: Query<&Crate>, mut struck: MessageReader<CaseStruck>, mut landings: MessageReader<ShipTouchdown>, mut out: MessageWriter<BoxBlow>) {
    if is_guest(net.as_deref()) {
        struck.clear();
        landings.clear();
        return;
    }
    let boxes = || trial.geo.boxes.iter().filter(|b| PARTS.contains(&b.name.as_str()));
    for s in struck.read() {
        let Ok(c) = crates.get(s.case) else { continue };
        if boxes().any(|b| strikes(b.centre, b.size, s.at, s.normal, c.body.half)) {
            out.write(BoxBlow { blow: Blow::Case { mass: s.mass, speed: s.speed }, at: s.at });
        }
    }
    let Some(b) = boxes().next() else { return };
    for l in landings.read() {
        out.write(BoxBlow { blow: Blow::Landing { sink: l.sink }, at: b.centre });
    }
}
