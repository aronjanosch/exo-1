//! The extinguisher aboard (#395): the one in the hold, the left button with it, and who sprays
//! where. What a spray does to a fire is the fire's. The host decides: it takes the eye from the
//! pose it knows, the direction from the ask, and the item and tank from its own books.
use super::shared::is_guest;
use super::StarterShip;
use crate::controls::Controls;
use crate::crew_trial::pump::eye_and_look;
use crate::dev_area::fire::{extinguisher::ITEM, Sprays, EXTINGUISH};
use crate::displays::ActiveDisplay;
use crate::grab::Grab;
use crate::items::{Items, Role};
use crate::items_net::ShipLink;
use crate::net_live::Net;
use crate::phases::Fx;
use crate::ship::Ship;
use crate::walker::{cabin_frame, CabinFloor, Player, EYE_HEIGHT};
use avian3d::prelude::*;
use bevy::ecs::system::SystemParam;
use bevy::math::DVec3;
use bevy::prelude::*;
use device_core::operate::POSE_MAX_AGE_S;
use item_core::supply::SupplyConfig;
use item_core::wire::{Doing, SprayAsk};
use item_core::{FrameRef, Placement, PlayerId};
use std::collections::{BTreeMap, BTreeSet};
use walker_core::Frame;

const ANCHOR: &str = "extinguisher";
const EMPTY_TEXT: &str = "The extinguisher is empty";
/// Seconds between two asks while the aim moves, and while it rests.
const AIM_EVERY_S: f64 = 0.1;
const STILL_EVERY_S: f64 = 0.5;
/// A guest not heard from for this long (s) is lost: several resting asks.
const LOST_S: f64 = 2.0;

/// A player sprays, in the ship frame. On the host (or alone) each fixed tick while the spray is on;
/// item, hand and tank are already checked, range and cone are not.
#[derive(Message, Clone, Copy, Debug, PartialEq)]
pub struct HoldSpray {
    pub player: PlayerId,
    pub eye: DVec3,
    /// Not normalised.
    pub look: DVec3,
}

/// Who sprays right now, on every side. A guest has itself from its own button and the others from
/// their public status.
#[derive(Resource, Default, Debug, PartialEq, Eq)]
pub struct Spraying(pub BTreeSet<PlayerId>);

/// Condition percent per second of spraying.
#[derive(Resource)]
struct Drain(f64);

/// The own left button.
#[derive(Resource, Default)]
struct Trigger {
    on: bool,
    was_down: bool,
    dir: DVec3,
    sent_at: f64,
}

/// Host and alone: per player the direction asked for and when it was heard.
#[derive(Resource, Default)]
struct Asked(BTreeMap<PlayerId, (DVec3, f64)>);

pub fn plugin(app: &mut App) {
    let files = crate::content_files("gameplay");
    let text = files.iter().find(|f| f.path == item_core::supply::FILE).map(|f| f.text.clone()).unwrap_or_default();
    let cfg = SupplyConfig::parse(&text).unwrap_or_else(|e| panic!("extinguisher: {e}"));
    app.add_message::<HoldSpray>();
    app.insert_resource(Drain(cfg.drain_per_s)).init_resource::<Spraying>().init_resource::<Trigger>().init_resource::<Asked>();
    app.add_systems(PostStartup, place);
    // With the dev area's fire in the app the asks are its own.
    app.add_systems(
        FixedUpdate,
        (trigger, decide)
            .chain()
            .run_if(not(resource_exists::<Sprays>))
            .after(crate::scenario::run_script)
            .after(crate::items_net::items_net_in)
            .before(crate::health::use_input)
            .before(crate::displays::use_display)
            .in_set(Fx::Input),
    );
}

/// Upright on the deck under the hull model's bracket (a guest's is dropped when it joins: the
/// host's items are the world's).
fn place(time: Res<Time>, trial: Res<StarterShip>, mut items: ResMut<Items>) {
    let Some(def) = items.defs.get(ITEM) else { return };
    let (stack, half) = (def.stack_of(1), def.shape.extents[1] * 0.5);
    let a = trial.geo.anchor(ANCHOR);
    let at = a.at + DVec3::Y * (half + 0.006);
    items.spawn(time.elapsed_secs_f64(), stack, Placement { frame: FrameRef::Ship(crate::items::LOCAL), pos: at.to_array(), vel: [0.0; 3], forward: a.forward.to_array() });
}

/// This walker in the ship's frame.
#[derive(SystemParam)]
struct Own<'w, 's> {
    trial: Res<'w, StarterShip>,
    ships: Query<'w, 's, (&'static Position, &'static Rotation), With<Ship>>,
    floors: Query<'w, 's, (&'static ChildOf, &'static Position, &'static Rotation, &'static ColliderTransform), With<CabinFloor>>,
    players: Query<'w, 's, &'static Player>,
}

impl Own<'_, '_> {
    fn frame(&self) -> Option<Frame> {
        let e = self.trial.ship?;
        let (p, r) = self.ships.get(e).ok()?;
        Some(cabin_frame(e, (p, r), &self.floors))
    }

    /// Eye and look, only on foot and not aboard another ship.
    fn aim(&self) -> Option<(DVec3, DVec3)> {
        let pl = self.players.single().ok()?;
        if pl.seated || pl.fly || pl.ship.is_some_and(|e| Some(e) != self.trial.ship) {
            return None;
        }
        let frame = self.frame()?;
        let (eye, look) = eye_and_look(pl, frame);
        Some((frame.to_local(eye), (frame.rot.inverse() * look).normalize_or_zero()))
    }
}

/// Percent left in the extinguisher in the selected slot.
fn tank(items: &Items, inv: &item_core::Inventory) -> Option<f64> {
    let s = inv.slot(inv.selected)?;
    (items.defs.of(s)?.use_effect.as_deref() == Some(EXTINGUISH)).then(|| s.item.condition.unwrap_or(0.0))
}

/// The own left button with the extinguisher: asked like any crewmate's.
#[allow(clippy::too_many_arguments)]
fn trigger(time: Res<Time>, mut controls: ResMut<Controls>, active: Res<ActiveDisplay>, grab: Res<Grab>, own: Own, mut items: ResMut<Items>, mut t: ResMut<Trigger>, mut gp: ResMut<crate::gameplay::Gameplay>) {
    let now = time.elapsed_secs_f64();
    let pressed = controls.primary_held && !t.was_down;
    t.was_down = controls.primary_held;
    let ready = controls.primary_held && !controls.free_cursor && active.using().is_none() && grab.held.is_none();
    let held = ready.then(|| own.aim().zip(tank(&items, &items.client.view))).flatten();
    let Some(((eye, dir), _)) = held.filter(|(_, left)| *left > 0.0) else {
        if pressed && held.is_some() {
            controls.click = false;
            super::mechanisms::toast(&mut gp, "starter_ship.extinguisher", EMPTY_TEXT.into());
        }
        if t.on {
            items.ask_spray(SprayAsk::Stop);
            t.on = false;
        }
        return;
    };
    // The button is the spray's: nothing else sees the click.
    controls.click = false;
    let every = if dir == t.dir { STILL_EVERY_S } else { AIM_EVERY_S };
    if !t.on || now - t.sent_at >= every {
        items.ask_spray(SprayAsk::Aim { eye: eye.to_array(), dir: dir.to_array() });
        (t.on, t.dir, t.sent_at) = (true, dir, now);
    }
}

/// Host and alone: every tick of every spray that the host's own books and poses allow. A guest only
/// fills `Spraying`.
#[allow(clippy::too_many_arguments)]
fn decide(time: Res<Time>, drain: Res<Drain>, own: Own, net: Option<Res<Net>>, link: Option<Res<ShipLink>>, trigger: Res<Trigger>, mut items: ResMut<Items>, mut asked: ResMut<Asked>, mut spraying: ResMut<Spraying>, mut out: MessageWriter<HoldSpray>) {
    let me = items.me();
    let mut now_spraying = BTreeSet::new();
    if items.role == Role::Client || is_guest(net.as_deref()) {
        now_spraying.extend(items.public.iter().filter(|(id, s)| *id != me && s.doing == Doing::Spraying).map(|(id, _)| *id));
        if trigger.on {
            now_spraying.insert(me);
        }
        spraying.set_if_neq(Spraying(now_spraying));
        return;
    }
    let now = time.elapsed_secs_f64();
    for (who, ask) in std::mem::take(&mut items.spray_asks) {
        match ask {
            SprayAsk::Aim { dir, .. } if DVec3::from_array(dir).try_normalize().is_some() => {
                asked.0.insert(who, (DVec3::from_array(dir), now));
            }
            _ => {
                asked.0.remove(&who);
            }
        }
    }
    let left = link.as_deref().map_or(&[][..], |l| &l.left_peers);
    asked.0.retain(|who, (_, heard)| !left.contains(who) && (*who == me || now - *heard <= LOST_S));
    let frame = own.frame();
    for (&player, &(look, _)) in &asked.0 {
        let eye = if player == me {
            own.aim().map(|a| a.0)
        } else {
            let pose = net.as_deref().and_then(|n| n.walker_pose_of(player)).filter(|p| p.age_s <= POSE_MAX_AGE_S);
            pose.zip(frame).map(|(p, f)| {
                let at = p.pos + p.up * EYE_HEIGHT;
                if p.aboard { at } else { f.to_local(at) }
            })
        };
        let Some(eye) = eye.filter(|e| e.is_finite()) else { continue };
        let inv = items.host.inventory(player);
        let slot = inv.selected;
        if tank(&items, &inv).is_none_or(|t| t <= 0.0) {
            continue;
        }
        items.wear(now, player, slot, drain.0 * time.delta_secs_f64());
        out.write(HoldSpray { player, eye, look });
        now_spraying.insert(player);
    }
    spraying.set_if_neq(Spraying(now_spraying));
}
