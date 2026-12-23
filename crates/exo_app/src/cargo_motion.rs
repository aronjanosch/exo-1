//! What loose cargo and the hull are doing (#392), the same names on host and guest: for sound
//! and for whatever reacts to a rough flight. Each side tells slides from the case's own motion
//! against the ship (`grab_core::slide`); touchdowns and the hull's stress come from the process
//! that flies the ship.
use crate::cargo::Crate;
use crate::crate_net::{frame_of, send, CrateId, CrateNet, Handback, RemoteHeld};
use crate::env::PlanetRes;
use crate::grab::Grab;
use crate::items::{Items, Role};
use crate::net_live::Net;
use crate::restraint::Secured;
use crate::ship::{RemoteShip, Ship};
use bevy::math::DVec3;
use bevy::prelude::*;
use grab_core::cabin_field::felt;
use grab_core::catch::{Jolt, HOST_WINDOW_S};
use grab_core::slide::Slide;
pub use grab_core::slide::SlidePhase;
use item_core::cargo_wire::CrateNews;
use item_core::FrameRef;
use std::collections::HashMap;

/// A case's place along the deck changed by more than this in a tick (m): 6 mm/s, well under
/// the speed a slide starts at.
const MOVED_M: f64 = 1e-4;

/// A loose case starts or stops sliding on the deck. Every `Start` gets one `End`.
#[derive(Message, Clone, Copy, Debug, PartialEq)]
pub struct CaseSlide {
    pub case: Entity,
    pub id: Option<u32>,
    pub phase: SlidePhase,
    /// Speed along the deck (m/s); at `End` that of the last moving tick.
    pub speed: f64,
    pub mass: f64,
    /// The frame `pos` is in.
    pub frame: FrameRef,
    pub pos: DVec3,
}

/// A case that slides now.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct SlidingCase {
    pub case: Entity,
    pub id: Option<u32>,
    pub speed: f64,
    pub mass: f64,
    pub frame: FrameRef,
    pub pos: DVec3,
}

/// Every case sliding right now, ordered by id; refreshed each fixed tick.
#[derive(Resource, Default, Debug)]
pub struct SlidingCases(pub Vec<SlidingCase>);

/// The ship of this crew touched down, once per landing, soft ones too.
#[derive(Message, Clone, Copy, Debug, PartialEq)]
pub struct ShipTouchdown {
    pub ship: Entity,
    /// Sink speed before the contact (m/s).
    pub sink: f64,
}

/// Somebody in the crew put this case down on purpose (F), not thrown, dropped or lost. Told once
/// on every side, before the case touches the deck.
#[derive(Message, Clone, Copy, Debug, PartialEq)]
pub struct CaseSetDown {
    pub case: Entity,
    pub id: Option<u32>,
}

/// Somebody in the crew took this case into the hands while it slid (#398). Told once on every
/// side: the catcher at once, the others when their picture gets there.
#[derive(Message, Clone, Copy, Debug, PartialEq)]
pub struct CaseCaught {
    pub case: Entity,
    pub id: Option<u32>,
    /// Player number of the catcher.
    pub by: u32,
    /// Speed along the deck (m/s) and the velocity it had, in the frame's axes.
    pub speed: f64,
    pub vel: DVec3,
    pub mass: f64,
    /// The frame `pos` is in.
    pub frame: FrameRef,
    pub pos: DVec3,
}

/// The push of the own view after an own catch; `view` moves it on and applies it.
#[derive(Resource, Default, Debug)]
pub struct CatchJolt(pub Jolt);

/// How hard the ship of this crew is being flown, at the middle of the hold: 0 the cabin field
/// swallows it, 1 the field's cap is reached. 0 while the ship rests, is parked or the warp
/// drive holds it.
#[derive(Resource, Default, Clone, Copy, Debug, PartialEq)]
pub struct HullStress(pub f32);

/// The motion of the ship of this crew this tick, ship frame: what the cabin field works from.
/// Anything aboard asks it what is felt at its place, so it reacts to the same thing as the
/// cargo. On a guest it comes from the streamed poses of the ship.
#[derive(Resource, Default, Clone, Copy, Debug, PartialEq)]
pub struct ShipMotion {
    /// Acceleration of the centre of mass (m/s²).
    pub accel: DVec3,
    pub omega: DVec3,
    pub alpha: DVec3,
    pub com: DVec3,
    /// Standing on the ground or held by the warp drive: `accel` is contact noise then.
    pub resting: bool,
}

impl ShipMotion {
    /// What something at `at` (ship frame) feels from the ship's motion (m/s²), without gravity
    /// and before the cabin field. Zero while the ship rests.
    pub fn felt_at(&self, at: DVec3) -> DVec3 {
        if self.resting {
            return DVec3::ZERO;
        }
        felt(self.accel, self.omega, self.alpha, at - self.com)
    }
}

struct Track {
    rule: Slide,
    /// Place along the deck at the last tick.
    at: DVec3,
    last: SlidingCase,
    /// Velocity along the deck at the last moving tick.
    vel: DVec3,
    /// When it last slid fast enough to be caught (s).
    fast_at: Option<f64>,
    /// Whose hands it was in at the last tick, as far as this process decides catches.
    hands: Option<u32>,
}

#[derive(Resource, Default)]
struct Tracks(HashMap<Entity, Track>);

pub fn plugin(app: &mut App) {
    app.add_message::<CaseSlide>().add_message::<ShipTouchdown>().add_message::<CaseSetDown>().add_message::<CaseCaught>();
    app.init_resource::<CatchJolt>();
    app.init_resource::<SlidingCases>().init_resource::<HullStress>().init_resource::<ShipMotion>().init_resource::<Tracks>();
    // After every system that moves or poses a case in this tick.
    app.add_systems(FixedLast, slides.after(crate::avian_crates::avian_post).before(crate::net_live::net_channels));
    app.add_systems(FixedLast, (tell_touchdowns.before(crate::net_live::net_channels), hear_touchdowns, others_set_downs, others_catches).run_if(resource_exists::<Net>));
}

#[allow(clippy::type_complexity, clippy::too_many_arguments)]
fn slides(
    time: Res<Time>,
    items: Res<Items>,
    planet: Res<PlanetRes>,
    grab: Res<Grab>,
    mut cn: ResMut<CrateNet>,
    net: Option<ResMut<Net>>,
    tuning: Res<crate::tuning::Tuning>,
    mut jolt: ResMut<CatchJolt>,
    mut tracks: ResMut<Tracks>,
    mut sliding: ResMut<SlidingCases>,
    crates: Query<(Entity, &Crate, Option<&CrateId>, Has<Secured>, Has<RemoteHeld>, Has<Handback>)>,
    remotes: Query<&RemoteShip>,
    mut out: MessageWriter<CaseSlide>,
    mut caught: MessageWriter<CaseCaught>,
) {
    let dt = time.delta_secs_f64();
    let now = time.elapsed_secs_f64();
    let (me, cfg) = (items.me(), tuning.grab.catch);
    let mut catches = Vec::new();
    let tracks = &mut tracks.0;
    let mut events = Vec::new();
    sliding.0.clear();
    for (e, c, id, secured, remote_held, handback) in &crates {
        if c.item {
            continue;
        }
        let id = id.map(|i| i.0);
        let own = grab.held.is_some_and(|h| h.crate_e == e);
        let holder = id.and_then(|i| cn.book.holder(i));
        let held = own || remote_held || handback || holder.is_some();
        let loose = c.ship.is_some() && !held && !secured && !c.locked;
        let at = DVec3::new(c.body.pos.x, 0.0, c.body.pos.z);
        let speed = c.body.vel.x.hypot(c.body.vel.z);
        let here = SlidingCase { case: e, id, speed, mass: c.body.mass, frame: frame_of(c, items.me(), &planet, &remotes), pos: c.body.pos };
        let t = tracks.entry(e).or_insert_with(|| Track { rule: Slide::default(), at, last: here, vel: DVec3::ZERO, fast_at: None, hands: None });
        let moved = loose && t.at.distance(at) > MOVED_M;
        t.at = at;
        // The hands this process decides about: its own, on the host everybody's.
        let hands = if own { Some(me) } else { holder.filter(|_| items.role == Role::Host) };
        if let Some(by) = hands.filter(|by| t.hands != Some(*by)) {
            // The own picture must show it sliding; a guest's view is behind the host's.
            let fast = if by == me {
                t.rule.sliding() && t.last.speed >= cfg.min_speed_mps
            } else {
                t.fast_at.is_some_and(|at| now - at <= HOST_WINDOW_S)
            };
            if let Some(id) = id.filter(|_| own) {
                cn.own_caught.retain(|c| *c != id);
            }
            if fast && !c.item {
                catches.push(CaseCaught { case: e, id, by, speed: t.vel.length(), vel: t.vel, mass: t.last.mass, frame: t.last.frame, pos: t.last.pos });
            }
        }
        t.hands = hands;
        if held || !loose {
            t.fast_at = None;
        }
        let phase = t.rule.step(loose.then_some(c.body.moving_vel()), moved, dt);
        // A case that stands, was taken or left keeps the speed it last slid at.
        if loose {
            t.last = SlidingCase { speed: if moved { speed } else { t.last.speed }, ..here };
            if moved {
                let v = c.body.moving_vel();
                t.vel = DVec3::new(v.x, 0.0, v.z);
            }
        }
        if let Some(phase) = phase {
            events.push((phase, t.last));
        }
        if t.rule.sliding() {
            if moved && speed >= cfg.min_speed_mps {
                t.fast_at = Some(now);
            }
            sliding.0.push(t.last);
        }
    }
    // Cases that are gone.
    tracks.retain(|e, t| {
        let here = crates.get(*e).is_ok_and(|x| !x.1.item);
        if !here && t.rule.sliding() {
            events.push((SlidePhase::End, t.last));
        }
        here
    });
    sliding.0.sort_by_key(|c| (c.id, c.case));
    events.sort_by_key(|(_, c)| (c.id, c.case));
    for (phase, c) in events {
        out.write(CaseSlide { case: c.case, id: c.id, phase, speed: c.speed, mass: c.mass, frame: c.frame, pos: c.pos });
    }
    catches.sort_by_key(|c| (c.id, c.case));
    let mut net = net;
    for c in catches {
        if c.by == me {
            jolt.0 = Jolt::kick(&cfg, c.vel, c.mass);
        }
        if let Some(id) = c.id {
            match net.as_mut() {
                Some(net) if items.role == Role::Host && net.connected() => {
                    let t = net.server_now();
                    send(net, None, CrateNews::CaseCaught { id, by: c.by, vel: c.vel.to_array(), mass: c.mass, frame: c.frame, pos: c.pos.to_array(), t });
                }
                _ if items.role == Role::Client => cn.own_caught.push(id),
                _ => {}
            }
        }
        caught.write(c);
    }
}

/// Guest: the catches the host saw, when the picture gets there. An own one that was told with the
/// key press is not told again.
#[allow(clippy::too_many_arguments)]
fn others_catches(net: Res<Net>, items: Res<Items>, tuning: Res<crate::tuning::Tuning>, mut cn: ResMut<CrateNet>, mut jolt: ResMut<CatchJolt>, crates: Query<(Entity, &CrateId)>, mut out: MessageWriter<CaseCaught>) {
    if items.role != Role::Client || !net.connected() {
        cn.catches.clear();
        cn.own_caught.clear();
        return;
    }
    let (me, playout) = (items.me(), net.playout_time());
    let cn = &mut *cn;
    let own_caught = &mut cn.own_caught;
    cn.catches.retain(|n| {
        let CrateNews::CaseCaught { id, by, vel, mass, frame, pos, t } = *n else { return false };
        if by != me && playout < t {
            return true;
        }
        if by == me && let Some(i) = own_caught.iter().position(|c| *c == id) {
            own_caught.remove(i);
            return false;
        }
        if let Some((case, _)) = crates.iter().find(|(_, i)| i.0 == id) {
            let (vel, pos) = (DVec3::from_array(vel), DVec3::from_array(pos));
            if vel.is_finite() && pos.is_finite() && mass.is_finite() {
                if by == me {
                    jolt.0 = Jolt::kick(&tuning.grab.catch, vel, mass);
                }
                out.write(CaseCaught { case, id: Some(id), by, speed: vel.length(), vel, mass, frame, pos });
            }
        }
        false
    });
}

/// Host: the own ship's touchdown to the crew.
fn tell_touchdowns(mut net: ResMut<Net>, items: Res<Items>, mut landings: MessageReader<ShipTouchdown>) {
    for l in landings.read() {
        if items.role == Role::Host && net.connected() {
            let t = net.server_now();
            send(&mut net, None, CrateNews::Touchdown { sink: l.sink, t });
        }
    }
}

/// Guest: the host's touchdown, when the picture of the ship gets there.
fn hear_touchdowns(net: Res<Net>, items: Res<Items>, mut cn: ResMut<CrateNet>, ships: Query<(Entity, &RemoteShip), With<Ship>>, mut out: MessageWriter<ShipTouchdown>) {
    if items.role != Role::Client || !net.connected() {
        cn.touchdowns.clear();
        return;
    }
    let playout = net.playout_time();
    cn.touchdowns.retain(|&(sink, t)| {
        if playout < t {
            return true;
        }
        if let Some((ship, _)) = ships.iter().find(|(_, r)| r.owner == 1) {
            out.write(ShipTouchdown { ship, sink });
        }
        false
    });
}

/// The set-downs of the others: on the host at once, on a guest when the picture gets there. The
/// own ones come from `restraint_step`.
fn others_set_downs(net: Res<Net>, items: Res<Items>, mut cn: ResMut<CrateNet>, crates: Query<(Entity, &CrateId)>, mut out: MessageWriter<CaseSetDown>) {
    if !net.connected() {
        cn.set_downs.clear();
        return;
    }
    let shown = if items.role == Role::Client { net.playout_time() } else { f64::INFINITY };
    cn.set_downs.retain(|&(id, t)| {
        if shown < t {
            return true;
        }
        if let Some((case, _)) = crates.iter().find(|(_, i)| i.0 == id) {
            out.write(CaseSetDown { case, id: Some(id) });
        }
        false
    });
}
