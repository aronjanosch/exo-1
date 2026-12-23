//! Items that hang in their place until somebody takes them (#395). Taken, each is an ordinary item.
//! The host hangs them; a guest has its orientation from the host's `Event::Rest`.
use super::StarterShip;
use crate::cargo::{Crate, CrateInterp, Hung};
use crate::items::{Items, LooseItem};
use crate::items_net::{LooseView, ShipLink};
use crate::net_live::Net;
use crate::phases::Fx;
use bevy::math::DVec3;
use bevy::prelude::*;
use item_core::{FrameRef, LooseId, Placement};

/// An item and its anchor. The anchor's `at` is the hung item's box centre, its `forward` points out
/// of the wall.
#[derive(Clone, Copy)]
struct Hook {
    item: &'static str,
    anchor: &'static str,
    /// Standing, its +Z out of the wall; else flat on the wall, +Y out of it and -Z up.
    upright: bool,
}

const HOOKS: [Hook; 2] = [Hook { item: "wrench", anchor: "wrench_hook", upright: false }, Hook { item: "extinguisher", anchor: "extinguisher_hook", upright: true }];

/// Host and alone: what was hung at the start.
#[derive(Resource, Default)]
struct OnHooks(Vec<(LooseId, Hook)>);

pub fn plugin(app: &mut App) {
    app.init_resource::<OnHooks>();
    app.add_systems(PostStartup, place);
    // Between the item's entity and the first cargo step.
    app.add_systems(FixedUpdate, hang.after(crate::items::deliver).before(crate::walker::walker_step).in_set(Fx::Walker));
    app.add_systems(FixedUpdate, tell_joiners.run_if(resource_exists::<Net>).after(crate::items_net::items_net_in).in_set(Fx::Input));
}

fn place(time: Res<Time>, trial: Res<StarterShip>, mut items: ResMut<Items>, mut hooks: ResMut<OnHooks>) {
    for hook in HOOKS {
        let Some(stack) = items.defs.get(hook.item).map(|d| d.stack_of(1)) else { continue };
        let at = Placement { frame: FrameRef::Ship(crate::items::LOCAL), pos: trial.geo.anchor(hook.anchor).at.to_array(), vel: [0.0; 3], forward: DVec3::Y.to_array() };
        if let Some(id) = items.spawn(time.elapsed_secs_f64(), stack, at) {
            hooks.0.push((id, hook));
        }
    }
}

/// The placement says only a heading: the body gets its whole pose here.
fn hang(mut commands: Commands, trial: Res<StarterShip>, hooks: Res<OnHooks>, mut q: Query<(Entity, &LooseItem, &mut Crate, &mut CrateInterp), (Without<Hung>, Without<LooseView>)>) {
    for (e, li, mut c, mut interp) in &mut q {
        let Some(&(_, hook)) = hooks.0.iter().find(|(id, _)| li.id == Some(*id)) else { continue };
        let out = trial.geo.anchor(hook.anchor).forward.normalize();
        (c.body.up, c.body.forward) = if hook.upright { (DVec3::Y, -out) } else { (out, DVec3::Y) };
        c.body.vel = DVec3::ZERO;
        c.body.asleep = true;
        interp.prev = (c.body.pos, c.body.rot());
        interp.curr = interp.prev;
        commands.entity(e).insert(Hung);
    }
}

/// A joiner's items come with a heading only; the resting pose says the rest (to all: it repeats
/// what they know).
fn tell_joiners(time: Res<Time>, net: Res<Net>, link: Res<ShipLink>, mut items: ResMut<Items>, hung: Query<(&LooseItem, &Crate), With<Hung>>) {
    if !net.cfg.host || link.new_peers.is_empty() {
        return;
    }
    for (li, c) in &hung {
        let Some(id) = li.id else { continue };
        let at = Placement { frame: FrameRef::Ship(crate::items::LOCAL), pos: c.body.pos.to_array(), vel: [0.0; 3], forward: c.body.forward.to_array() };
        let r = c.body.rot();
        items.rest(time.elapsed_secs_f64(), id, at, [r.x, r.y, r.z, r.w], net.server_now());
    }
}
