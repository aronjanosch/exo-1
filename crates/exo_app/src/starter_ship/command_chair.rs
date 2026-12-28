//! Command is a physical seat but never a pilot. A seated operator still uses the
//! ordinary display cursor, cabin view and networked walker pose.
use super::bridge_furniture::{CHAIR, EYE, mounts};
use super::discovery_bridge::CHART;
use super::StarterShip;
use crate::controls::Controls;
use crate::displays::{Aboard, ActiveDisplay, Bare, DisplayPanel, ReadOnly};
use crate::interact::{Usable, UseRequest};
use crate::net_live::{Aboard as RemotePose, Net, RemoteWalker};
use crate::phases::Fx;
use crate::walker::{EYE_HEIGHT, Player};
use bevy::math::DVec3;
use bevy::prelude::*;
use display_core::PanelId;

pub(super) const RADIO: PanelId = PanelId::new("command_radio");
pub(super) const STATUS: PanelId = PanelId::new("command_status");
pub(super) const COURSE: PanelId = PanelId::new("command_course");
/// Inner arm and seat back face the open central aisle.
pub const HANDLE: DVec3 = DVec3::new(0.33, 1.16, 0.0);

#[derive(Resource)]
pub struct CommandChair {
    screen: Entity,
    arm: Entity,
    entry: Option<(DVec3, DVec3, f64)>,
}

impl CommandChair {
    pub fn occupied(&self) -> bool { self.entry.is_some() }
}

pub(super) fn plugin(app: &mut App) {
    app.add_systems(PostStartup, mount);
    app.add_systems(FixedUpdate, offer.before(crate::interact::interaction).in_set(Fx::Walker));
    app.add_systems(FixedUpdate, take_seat.after(crate::interact::interaction).before(crate::displays::use_display).in_set(Fx::Walker));
    app.add_systems(FixedUpdate, hold_seat.after(crate::displays::use_display).before(crate::walker::walker_step).in_set(Fx::Walker));
}

fn mount(mut commands: Commands, trial: Res<StarterShip>) {
    let Some(ship) = trial.ship else { return };
    let arm = commands.spawn((
        Usable { verb: "Sit".into(), name: "Captain's chair".into(), at: CHAIR + HANDLE, ship: Some(ship), reach: 0., blocked: None },
        Transform::from_translation((CHAIR + HANDLE).as_vec3()), ChildOf(ship),
    )).id();
    let names = [(CHART, "Crew chart"), (RADIO, "Radio"), (STATUS, "Systems"), (COURSE, "Course")];
    for ((at, rot, size_m), (id, name)) in mounts().into_iter().zip(names) {
        let panel = DisplayPanel { id: id.clone(), name: name.into(), size_m, centre: at, rot };
        // F belongs to the chair. The chart is activated only once its operator sits.
        let screen = commands.spawn((panel, Aboard::new(ship, at, rot), Bare, ReadOnly, Visibility::default(), ChildOf(ship))).id();
        if id == CHART {
            commands.insert_resource(CommandChair { arm, screen, entry: None });
        }
    }
}

// Only the exact anchored pose counts. A friend walking past the chair must not dislodge us.
fn occupant(ship: Option<Entity>, others: &Query<(&RemoteWalker, &RemotePose)>) -> Option<u32> {
    others.iter().filter(|(_, p)| Some(p.ship) == ship && p.pos.distance(EYE - DVec3::Y * EYE_HEIGHT) < 0.22).map(|(w, _)| w.owner).min()
}

fn offer(
    chair: Res<CommandChair>,
    trial: Res<StarterShip>,
    players: Query<&Player>,
    others: Query<(&RemoteWalker, &RemotePose)>,
    mut uses: Query<&mut Usable>,
) {
    let (Ok(p), Ok(mut arm)) = (players.single(), uses.get_mut(chair.arm)) else { return };
    let rel = p.w.pos - CHAIR;
    // Nothing through the bridge bulkhead, the console or the deck below.
    let aisle = p.ship == trial.ship && rel.x > 0.35 && rel.z > -0.6 && rel.z < 1.0 && rel.y.abs() < 0.40;
    let reach = if aisle { 1.65 } else { 0. };
    if arm.reach != reach { arm.reach = reach; }
    let occupied = occupant(trial.ship, &others).is_some();
    if arm.blocked.is_some() != occupied {
        arm.blocked = occupied.then(|| "occupied".into());
    }
}

fn take_seat(
    mut requests: MessageReader<UseRequest>,
    mut chair: ResMut<CommandChair>,
    mut active: ResMut<ActiveDisplay>,
    mut players: Query<&mut Player>,
) {
    if !requests.read().any(|r| r.0 == chair.arm) || active.using().is_some() { return }
    let Ok(mut p) = players.single_mut() else { return };
    if p.seated || p.ship.is_none() || p.fly || p.body.is_some() { return }
    chair.entry = Some((p.w.pos, p.w.forward, p.pitch));
    p.w.halt();
    p.w.pos = EYE - DVec3::Y * EYE_HEIGHT;
    p.cabin_up = DVec3::Y;
    *active = ActiveDisplay::Using(chair.screen);
}

#[allow(clippy::too_many_arguments)]
fn hold_seat(
    mut chair: ResMut<CommandChair>,
    mut active: ResMut<ActiveDisplay>,
    mut players: Query<&mut Player>,
    trial: Res<StarterShip>,
    controls: Res<Controls>,
    others: Query<(&RemoteWalker, &RemotePose)>,
    net: Option<Res<Net>>,
    mobility: Res<crate::health::OwnMobility>,
) {
    let Some((at, forward, pitch)) = chair.entry else { return };
    let Ok(mut p) = players.single_mut() else { return };
    // Simultaneous claims converge on the lower slot once each sees the other's
    // cabin snapshot. An established occupant blocks F regardless of their slot.
    let raced = occupant(trial.ship, &others).is_some_and(|slot| net.is_some_and(|n| slot < n.cfg.slot));
    if active.using() != Some(chair.screen) || raced || p.ship != trial.ship || mobility.0.walk <= 0. {
        if active.using() == Some(chair.screen) { *active = ActiveDisplay::Idle; }
        chair.entry = None;
        if p.ship == trial.ship && p.w.pos.distance(EYE - DVec3::Y * EYE_HEIGHT) < 0.22 {
            p.w.pos = at;
            p.w.forward = forward;
            p.pitch = pitch;
            p.w.halt();
        }
        return;
    }
    let held = |k| controls.held.contains(&k);
    let aim = if held(KeyCode::AltLeft) || held(KeyCode::AltRight) {
        trial.geo.anchor("seat").at + DVec3::Y * 1.55 - EYE
    } else if held(KeyCode::KeyA) {
        mounts()[1].0 - EYE
    } else if held(KeyCode::KeyD) {
        mounts()[2].0 - EYE
    } else {
        DVec3::new(0., -0.29, -1.)
    };
    p.w.forward = DVec3::new(aim.x, 0., aim.z).normalize();
    p.pitch = aim.y.atan2(aim.x.hypot(aim.z));
}
