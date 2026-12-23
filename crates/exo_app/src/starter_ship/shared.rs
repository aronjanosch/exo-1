//! Ramp and door in co-op (#391). The host owns both leaves. A guest's F moves its own copy at
//! once and asks; the host checks the ask against its own knowledge of the guest and tells every
//! peer the state whenever a motion, a block, the power or the landed answer changes. In between a
//! guest runs the leaf forward itself.
use super::mechanisms::{toast, MechControl, Mechanism, Mechanisms, Which, INTERLOCK_TEXT};
use super::support::ShipSupport;
use crate::interact::Usable;
use crate::items_net::ShipLink;
use crate::net_live::Net;
use crate::ship::Ship;
use crate::walker::{cabin_frame, CabinFloor, EYE_HEIGHT};
use avian3d::prelude::*;
use bevy::prelude::*;
use device_core::leaf::{Leaf, Motion};
use device_core::operate::{operate, press_intent, reach_margin, Ask, Denial};
use item_core::ship_wire::{Control, LeafMotion, LeafState, Part, RefuseReason, ShipAsk, ShipNews};
use item_core::wire::{self, ToClient, ToHost};
use std::collections::HashMap;

/// A correction larger than this share of the travel is shown at once.
const SNAP: f64 = 0.3;
/// A guest waits this long for the answer to an ask (s), then shows the host's state again.
const PENDING_S: f64 = 3.0;

#[derive(Resource, Default)]
pub struct SharedMechs {
    /// Guest: the last request number, per part the unanswered one and when it was sent, the
    /// part whose next state is a refusal's way back, and whether a state has arrived at all.
    seq: u32,
    pending: [Option<(u32, f64)>; 2],
    refused: [bool; 2],
    seen: bool,
    /// Host: per peer the last request number decided, and what was last told.
    ack: HashMap<u32, u32>,
    told: Option<[(LeafMotion, bool, bool, bool); 2]>,
    landed_told: bool,
    tell: bool,
    /// Per part who last set it moving and when. A guest only knows "somebody else" (slot 0).
    started: [Option<(u32, f64)>; 2],
}

impl SharedMechs {
    /// The direction `slot`'s press means (`device_core::operate::press_intent`).
    pub(super) fn intent(&self, slot: u32, which: Which, leaf: &Leaf, pressed_open: bool, now: f64) -> bool {
        let other = self.started[part_of(which) as usize].filter(|(by, _)| *by != slot).map(|(_, t)| now - t);
        press_intent(pressed_open, leaf.heading_open(), other)
    }

    /// `slot`'s command may have set the leaf moving; `before` is (moving, heading open).
    pub(super) fn note_start(&mut self, slot: u32, which: Which, before: (bool, bool), leaf: &Leaf, now: f64) {
        if leaf.moving() && (!before.0 || before.1 != leaf.heading_open()) {
            self.started[part_of(which) as usize] = Some((slot, now));
        }
    }
}

pub(super) fn is_guest(net: Option<&Net>) -> bool {
    net.is_some_and(|n| !n.cfg.host && n.refused.is_none())
}

fn part_of(which: Which) -> Part {
    match which {
        Which::Ramp => Part::Ramp,
        Which::Door => Part::Door,
    }
}

fn entity_of(handles: &Mechanisms, control: Control) -> Option<Entity> {
    match control {
        Control::Outside => handles.ramp_outside,
        Control::Inside => handles.ramp_inside,
        Control::DoorAft => handles.door_aft,
        Control::DoorForward => handles.door_fwd,
        Control::Release => handles.door_release,
    }
}

fn wire_motion(m: Motion) -> LeafMotion {
    match m {
        Motion::Closed => LeafMotion::Closed,
        Motion::Opening => LeafMotion::Opening,
        Motion::Open => LeafMotion::Open,
        Motion::Closing => LeafMotion::Closing,
        Motion::Stopped => LeafMotion::Stopped,
    }
}

fn leaf_motion(m: LeafMotion) -> Motion {
    match m {
        LeafMotion::Closed => Motion::Closed,
        LeafMotion::Opening => Motion::Opening,
        LeafMotion::Open => Motion::Open,
        LeafMotion::Closing => Motion::Closing,
        LeafMotion::Stopped => Motion::Stopped,
    }
}

fn state_of(m: &Mechanism) -> LeafState {
    let l: &Leaf = &m.leaf;
    LeafState { pos: l.pos(), motion: wire_motion(l.motion()), opening: l.heading_open(), blocked: l.blocked(), powered: m.powered }
}

fn refusal_text(reason: RefuseReason) -> &'static str {
    match reason {
        RefuseReason::Interlock => INTERLOCK_TEXT,
        RefuseReason::OutOfReach => "out of reach",
        RefuseReason::NoPower => "no power: use the manual release",
        RefuseReason::Unknown => "the host does not see you there",
    }
}

/// Guest: F on control `e` of `m`. The leaf and lever start now; the host decides.
pub(super) fn predict(shared: &mut SharedMechs, net: &mut Net, handles: &Mechanisms, e: Entity, m: &mut Mechanism, now: f64) {
    let all = [Control::Outside, Control::Inside, Control::DoorAft, Control::DoorForward, Control::Release];
    let Some(control) = all.into_iter().find(|&c| entity_of(handles, c) == Some(e)) else { return };
    let part = part_of(m.which);
    let open = shared.intent(net.cfg.slot, m.which, &m.leaf, m.leaf.toggle_opens(), now);
    let before = (m.leaf.moving(), m.leaf.heading_open());
    // The interlock is the host's to judge.
    let _ = m.leaf.command(open, true);
    shared.note_start(net.cfg.slot, m.which, before, &m.leaf, now);
    shared.seq += 1;
    shared.pending[part as usize] = Some((shared.seq, now));
    net.send_reliable(None, &wire::encode(&ToHost::Ship(ShipAsk { seq: shared.seq, part, control, open })));
    println!("starter_ship: asked the host to {} the {part:?} (request {})", if open { "open" } else { "close" }, shared.seq);
}

/// Guest: the host's news onto the copies.
#[allow(clippy::too_many_arguments)]
pub(super) fn guest_news(
    time: Res<Time>,
    net: Option<Res<Net>>,
    link: Option<ResMut<ShipLink>>,
    mut shared: ResMut<SharedMechs>,
    mut support: ResMut<ShipSupport>,
    mut mechs: Query<&mut Mechanism>,
    mut gp: ResMut<crate::gameplay::Gameplay>,
) {
    let guest = is_guest(net.as_deref());
    if !guest {
        support.host = None;
        return;
    }
    // Until the host has said so, the ship does not stand: nothing is offered that it may refuse.
    if support.host.is_none() {
        support.host = Some(false);
    }
    // The news are run forward on the host's clock: they wait for it.
    let (Some(net), Some(mut link)) = (net.filter(|n| n.connected()), link) else { return };
    let now = time.elapsed_secs_f64();
    for p in &mut shared.pending {
        if p.is_some_and(|(_, since)| now - since > PENDING_S) {
            *p = None;
        }
    }
    for news in std::mem::take(&mut link.news) {
        match news {
            ShipNews::Refused { seq, part, reason } => {
                let i = part as usize;
                if shared.pending[i].is_some_and(|(s, _)| s == seq) {
                    shared.refused[i] = true;
                }
                let name = mechs.iter().find(|m| part_of(m.which) == part).map_or("", |m| m.name());
                toast(&mut gp, "starter_ship.refused", format!("{name}: {}", refusal_text(reason)));
            }
            ShipNews::State { t, ack, landed, ramp, door } => {
                support.host = Some(landed);
                for mut m in &mut mechs {
                    let part = part_of(m.which);
                    let i = part as usize;
                    if shared.pending[i].is_some_and(|(s, _)| ack < s) {
                        continue;
                    }
                    let own = shared.pending[i].take().is_some();
                    let before = (m.leaf.moving(), m.leaf.heading_open());
                    let s = if part == Part::Ramp { ramp } else { door };
                    let was = m.shown_pos();
                    m.powered = s.powered;
                    m.leaf.follow(s.pos, leaf_motion(s.motion), s.opening, s.blocked);
                    let late = net.server_now() - t;
                    if late > 0.0 && late.is_finite() {
                        m.leaf.step(late.min(60.0), false, true);
                    }
                    let off = was - m.leaf.pos();
                    // A refused prediction is seen going back, however far it got.
                    let back = std::mem::take(&mut shared.refused[i]);
                    if !own && shared.seen {
                        shared.note_start(0, m.which, before, &m.leaf, now);
                    }
                    m.ease = if shared.seen && (back || off.abs() <= SNAP) { off } else { 0.0 };
                }
                shared.seen = true;
            }
        }
    }
}

/// Host: decide the peers' asks.
#[allow(clippy::too_many_arguments, clippy::type_complexity)]
pub(super) fn host_asks(
    time: Res<Time>,
    tuning: Res<crate::tuning::Tuning>,
    net: Option<ResMut<Net>>,
    link: Option<ResMut<ShipLink>>,
    mut shared: ResMut<SharedMechs>,
    mut support: ResMut<ShipSupport>,
    handles: Res<Mechanisms>,
    controls: Query<(&MechControl, &Usable)>,
    mut mechs: Query<&mut Mechanism>,
    ships: Query<(Entity, &Position, &Rotation), With<Ship>>,
    floors: Query<(&ChildOf, &Position, &Rotation, &ColliderTransform), With<CabinFloor>>,
) {
    let (Some(mut net), Some(mut link)) = (net.filter(|n| n.cfg.host), link) else { return };
    let Some((ship_e, sp, sr)) = ships.iter().next() else { return };
    let frame = cabin_frame(ship_e, (sp, sr), &floors);
    // A peer that left or (re)joined starts its request numbers again.
    for slot in link.left_peers.iter().chain(&link.new_peers) {
        shared.ack.remove(slot);
    }
    for (slot, ask) in std::mem::take(&mut link.asks) {
        let landed = support.landed();
        let pose = net.walker_pose_of(slot);
        let eye = pose.map(|p| {
            let at = p.pos + p.up * EYE_HEIGHT;
            (if p.aboard { at } else { frame.to_local(at) }).to_array()
        });
        let age_s = pose.map_or(f64::INFINITY, |p| p.age_s);
        let found = entity_of(&handles, ask.control).and_then(|e| controls.get(e).ok()).and_then(|(ctl, u)| Some((ctl, u, mechs.get_mut(ctl.mech).ok()?)));
        let result = match found {
            Some((ctl, u, mut m)) if part_of(m.which) == ask.part => {
                let request = Ask {
                    eye,
                    age_s,
                    control: u.at.to_array(),
                    reach: u.reach,
                    margin: reach_margin(age_s, tuning.walker.walk_speed),
                    open: ask.open,
                    powered: m.powered,
                    manual: ctl.manual,
                    interlocked: m.interlocked,
                    landed,
                };
                let now = time.elapsed_secs_f64();
                let request = Ask { open: shared.intent(slot, m.which, &m.leaf, request.open, now), ..request };
                let before = (m.leaf.moving(), m.leaf.heading_open());
                let result = operate(&mut m.leaf, &request);
                shared.note_start(slot, m.which, before, &m.leaf, now);
                let line = format!("slot {slot}: {} {} -> {result:?} at {:.2}", if ask.open { "open" } else { "close" }, m.name(), m.leaf.pos());
                println!("starter_ship: {line}");
                if m.which == Which::Ramp {
                    support.note(time.elapsed_secs_f64(), line);
                }
                result
            }
            _ => Err(Denial::Unknown),
        };
        shared.ack.insert(slot, ask.seq);
        if let Err(why) = result {
            let reason = match why {
                Denial::Unknown => RefuseReason::Unknown,
                Denial::OutOfReach => RefuseReason::OutOfReach,
                Denial::NoPower => RefuseReason::NoPower,
                Denial::Interlock => RefuseReason::Interlock,
            };
            net.send_reliable(Some(slot), &wire::encode(&ToClient::Ship(ShipNews::Refused { seq: ask.seq, part: ask.part, reason })));
        }
        // The asker always gets an answer, also when the state is as it was.
        shared.tell = true;
    }
}

/// Host: after the leaves' step, tell what changed, and everything to a new peer.
pub(super) fn host_news(net: Option<ResMut<Net>>, link: Option<Res<ShipLink>>, mut shared: ResMut<SharedMechs>, support: Res<ShipSupport>, mechs: Query<&Mechanism>) {
    let (Some(mut net), Some(link)) = (net.filter(|n| n.cfg.host), link) else { return };
    let (Some(ramp), Some(door)) = (mechs.iter().find(|m| m.which == Which::Ramp), mechs.iter().find(|m| m.which == Which::Door)) else { return };
    let (ramp, door, landed) = (state_of(ramp), state_of(door), support.landed());
    let told = [ramp, door].map(|s| (s.motion, s.opening, s.blocked, s.powered));
    let changed = std::mem::take(&mut shared.tell) || shared.told != Some(told) || shared.landed_told != landed;
    shared.told = Some(told);
    shared.landed_told = landed;
    let t = net.server_now();
    for slot in net.peer_slots() {
        if changed || link.new_peers.contains(&slot) {
            let ack = shared.ack.get(&slot).copied().unwrap_or(0);
            net.send_reliable(Some(slot), &wire::encode(&ToClient::Ship(ShipNews::State { t, ack, landed, ramp, door })));
        }
    }
}
