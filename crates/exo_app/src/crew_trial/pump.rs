//! The pump station of the crew trial (#343): the engineer walks up with a wrench, sees the worn
//! pump and why a repair is or is not possible, holds the button to repair, and reads the state of
//! the emergency cooling next to the pump mode and the tank.
//!
//! The controls are the existing ones: hold repair (`repair.rs`, gated there while `CrewTrial`
//! exists) and the pump panel's mode row with its E-COOL cell (`ReactorAsk::SetPumpMode`,
//! `ReactorAsk::EmergencyCool` to the one `ReactorSim`). This module reads the actual state and
//! never deducts: what the labels say is what the simulation reported.
//!
//! Everything here is active only while `CrewTrial` exists.

use super::{CrewTrial, StationId, TrialSnapshot, TrialStations};
use crate::controls::{Actions, Bindings, Tap};
use crate::displays::ActiveDisplay;
use crate::grab::Grab;
use crate::interact::Interaction;
use crate::items::Items;
use crate::phases::Fx;
use crate::repair::{RepairPlay, RepairSessions};
use crate::walker::{Player, EYE_HEIGHT};
use bevy::math::{DQuat, DVec3};
use avian3d::prelude::{Position, Rotation};
use bevy::prelude::*;
use display_core::hud::{PromptKind, PromptView};
use display_core::Tone as PromptTone;
use device_core::minigame::ray_hits_box;
use device_core::pump_trial::{ecool_state, repair_state, EcoolFacts, EcoolState, RepairFacts, RepairState};
use item_core::wire::{PumpMode, ReactorAsk, RepairDevice, RepairTool};
use walker_core::Frame;

/// A box the look has to hit, ship-local: its centre is the station (a floor point, where the
/// crew member stands) plus `offset`, and `half` are its half sizes, all m.
#[derive(Clone, Copy, Debug)]
pub struct AimBox {
    pub offset: DVec3,
    pub half: [f64; 3],
}

impl AimBox {
    fn radius(&self) -> f64 {
        self.half.iter().cloned().fold(0.0, f64::max)
    }
}

/// The rig's pump block (`rig::furnish`): 0.6 x 0.7 x 0.6 m, centre 0.35 m above and 0.1 m beside
/// the pump station. TODO(initiator): the room layout is temporary (#266).
pub const PUMP_BOX: AimBox = AimBox { offset: DVec3::new(-0.1, 0.35, 0.0), half: [0.3, 0.35, 0.3] };
/// The rig's panel face (0.2 x 0.9 x 0.9 m, its centre 0.35 m towards the wall and 0.8 m above the
/// panel station), split in two aim targets: the upper half is the pump mode, the lower E-COOL.
pub const MODE_BOX: AimBox = AimBox { offset: DVec3::new(0.35, 1.025, 0.0), half: [0.1, 0.225, 0.45] };
pub const ECOOL_BOX: AimBox = AimBox { offset: DVec3::new(0.35, 0.575, 0.0), half: [0.1, 0.225, 0.45] };
/// How far (m) the look reaches a panel target. The host's reach check on the pose decides.
pub const PANEL_AIM_REACH_M: f64 = 2.0;
/// The labels show within this distance (m) of their station.
pub const VIEW_RANGE_M: f64 = 4.0;
/// A label hangs this far (m) above its station, ship-local up.
const LABEL_LIFT_M: f64 = 1.3;

/// Where the local walker looks, in the trial ship's frame. Written by `repair_client` every tick
/// of the trial.
#[derive(Resource, Clone, Copy, Debug, Default, PartialEq)]
pub struct PumpAim {
    /// The eye, ship-local, m.
    pub eye: DVec3,
    /// Eye to the pump's centre, m.
    pub distance: f64,
    /// Close enough to repair: the box's near side is within the repair reach.
    pub near: bool,
    /// The look hits the pump box within reach.
    pub aimed: bool,
}

/// Aim at a ship-local station from where the walker is, in the ship's frame, whatever the walker's
/// own frame is (inside the cabin its numbers are ship-local, outside they are the world's). The
/// ship's motion and turn cancel out: only the ship-local numbers decide.
pub fn trial_aim(pl: &Player, frame: Frame, station: DVec3, reach: f64) -> PumpAim {
    let (eye_world, look_world) = eye_and_look(pl, frame);
    aim_in_frame(eye_world, look_world, frame, station, &PUMP_BOX, reach)
}

/// The walker's eye and look direction in the world.
pub fn eye_and_look(pl: &Player, frame: Frame) -> (DVec3, DVec3) {
    (pl.world_pos(frame) + pl.world_up(frame) * EYE_HEIGHT, pl.world_look(frame))
}

/// The same from a world eye and look direction, against one box at a station.
pub fn aim_in_frame(eye_world: DVec3, look_world: DVec3, frame: Frame, station: DVec3, bx: &AimBox, reach: f64) -> PumpAim {
    let eye = frame.to_local(eye_world);
    let look = (DQuat::inverse(frame.rot) * look_world).normalize_or_zero();
    let centre = station + bx.offset;
    let distance = eye.distance(centre);
    let near = distance - bx.radius() <= reach;
    let aimed = near && ray_hits_box((eye - centre).to_array(), look.to_array(), bx.half, reach);
    PumpAim { eye, distance, near, aimed }
}

/// The two things to press at the pump panel.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PanelTarget {
    Mode,
    Ecool,
}

/// What the look is on at the panel, in the ship's frame.
pub fn panel_aim(eye_world: DVec3, look_world: DVec3, frame: Frame, station: DVec3) -> Option<PanelTarget> {
    let hit = |bx: &AimBox| {
        let a = aim_in_frame(eye_world, look_world, frame, station, bx, PANEL_AIM_REACH_M);
        a.aimed.then_some(a.distance)
    };
    match (hit(&MODE_BOX), hit(&ECOOL_BOX)) {
        (Some(a), Some(b)) => Some(if a <= b { PanelTarget::Mode } else { PanelTarget::Ecool }),
        (Some(_), None) => Some(PanelTarget::Mode),
        (None, Some(_)) => Some(PanelTarget::Ecool),
        _ => None,
    }
}

/// The order a press cycles the pump mode: High, Low, Off, High.
pub fn next_mode(m: PumpMode) -> PumpMode {
    match m {
        PumpMode::High => PumpMode::Low,
        PumpMode::Low => PumpMode::Off,
        PumpMode::Off => PumpMode::High,
    }
}

/// What the look is on at the panel, written by `panel_press` each tick.
#[derive(Resource, Clone, Copy, Debug, Default, PartialEq)]
pub struct PanelAim {
    pub target: Option<PanelTarget>,
}

/// The mode the last press asked for until the news shows it (a fast second press cycles on from
/// it instead of asking the same mode twice), with the time of that press.
#[derive(Resource, Default)]
pub struct PanelPending(Option<(PumpMode, f64)>);

/// What the labels say, from the simulation's own numbers.
#[derive(Resource, Clone, Debug, Default, PartialEq)]
pub struct PumpView {
    pub pump_visible: bool,
    pub panel_visible: bool,
    pub repair: Option<RepairState>,
    pub ecool: Option<EcoolState>,
    /// Pump condition 0..1, whether it works, flow 0..1, tank 0..100 %.
    pub share: f64,
    pub working: bool,
    pub flow: f64,
    pub tank: f64,
    pub mode: PumpMode,
}

impl PumpView {
    /// The label at the pump: its condition, why a repair can or cannot start, the flow.
    pub fn pump_text(&self) -> String {
        let state = if self.share >= 1.0 { "OK" } else if self.working { "WORN" } else { "BROKEN" };
        let mut s = format!("COOLANT PUMP  {:.0} %  {state}", self.share * 100.0);
        if let Some(r) = self.repair {
            s += &format!("\n{}", r.text());
        }
        s + &format!("\nFLOW {:.0} %", self.flow * 100.0)
    }

    /// The label at the panel: mode and tank, and the emergency cooling's state.
    pub fn panel_text(&self) -> String {
        let mode = match self.mode {
            PumpMode::Off => "OFF",
            PumpMode::Low => "LOW",
            PumpMode::High => "HIGH",
        };
        let mut s = format!("PUMP {mode}   TANK {:.0} %", self.tank);
        if let Some(e) = self.ecool {
            s += &format!("\n{}", e.text());
        }
        s
    }
}

fn wrench_selected(items: &Items) -> bool {
    let v = &items.client.view;
    let effect = v.slot(v.selected).and_then(|s| items.defs.of(s)).and_then(|d| d.use_effect.as_deref());
    effect.and_then(crate::repair::tool_of_effect) == Some(RepairTool::Wrench)
}

#[allow(clippy::too_many_arguments)]
fn update_view(
    items: Res<Items>, aim: Res<PumpAim>, play: Res<RepairPlay>, sessions: Res<RepairSessions>, stations: Res<TrialStations>, snapshot: Option<Res<TrialSnapshot>>, trial: Res<CrewTrial>, mut view: ResMut<PumpView>,
    players: Query<&crate::walker::Player>,
) {
    let Some(news) = items.reactor else {
        *view = PumpView::default();
        return;
    };
    let facts = RepairFacts {
        known: true,
        share: news.pump.share,
        tool_ok: wrench_selected(&items),
        in_reach: aim.near,
        aimed: aim.aimed,
        repairing: play.0.as_ref().is_some_and(|p| p.device == RepairDevice::CoolantPump),
        busy: sessions.sessions.iter().any(|h| h.device == RepairDevice::CoolantPump && h.player != items.me()),
    };
    // Seconds of the running extra cooling come from the host's snapshot of the same tick; a
    // guest without one still sees that it runs.
    let left = snapshot.filter(|s| s.generation == trial.generation).map(|s| s.ecool_active_s).filter(|s| *s > 0.0);
    let cool = EcoolFacts { pump_working: news.pump.working, active: news.ecool_active, active_left_s: left, cooldown_s: news.ecool_ready_in_s, allowed: news.ecool_ok };
    // The pilot's view stays clear: the labels are for the crew on foot.
    let seated = players.single().is_ok_and(|p| p.seated);
    let near = |id: StationId| !seated && stations.station(id).is_some_and(|(at, _)| aim.eye.distance(at) <= VIEW_RANGE_M);
    let next = PumpView {
        pump_visible: near(StationId::Pump),
        panel_visible: near(StationId::PumpPanel),
        repair: Some(repair_state(&facts)),
        ecool: Some(ecool_state(&cool)),
        share: news.pump.share,
        working: news.pump.working,
        flow: news.flow,
        tank: news.coolant,
        mode: news.pump_mode,
    };
    if *view != next {
        *view = next;
    }
}

/// The trial's panel is used on foot or in the cabin of the trial ship, not seated, not at a
/// display, not with a crate in the hands.
fn may_use_panel(pl: &Player, stations: &TrialStations, active: &ActiveDisplay, grab: &Grab) -> bool {
    (pl.ship.is_none() || pl.ship == stations.ship) && !pl.seated && !pl.fly && active.using().is_none() && grab.held.is_none()
}

fn ship_frame_of(stations: &TrialStations, ships: &Query<(&Position, &Rotation)>) -> Frame {
    stations.ship.and_then(|e| ships.get(e).ok()).map_or(Frame::IDENTITY, |(p, r)| crate::walker::ship_frame(p, r))
}

/// F at the panel: the aimed target acts, one ask per press, through the ordinary reactor ask
/// path (a guest's goes to the host, which decides and charges; nothing is deducted here). It
/// runs before the interaction system so that F is the panel's while it is aimed at.
#[allow(clippy::too_many_arguments)]
fn panel_press(
    mut actions: ResMut<Actions>, mut items: ResMut<Items>, players: Query<&Player>, ships: Query<(&Position, &Rotation)>, stations: Res<TrialStations>, active: Res<ActiveDisplay>, grab: Res<Grab>,
    time: Res<Time>, view: Res<PumpView>, mut aim: ResMut<PanelAim>, mut pending: ResMut<PanelPending>,
) {
    let (Ok(pl), Some((at, _))) = (players.single(), stations.station(StationId::PumpPanel)) else {
        aim.target = None;
        return;
    };
    let frame = ship_frame_of(&stations, &ships);
    let (eye, look) = eye_and_look(pl, frame);
    let target = may_use_panel(pl, &stations, &active, &grab).then(|| panel_aim(eye, look, frame, at)).flatten();
    if aim.target != target {
        aim.target = target;
    }
    let (Some(target), Some(news)) = (target, items.reactor) else { return };
    if !actions.take_tap(Tap::Interact) {
        return;
    }
    let now = time.elapsed_secs_f64();
    match target {
        PanelTarget::Mode => {
            let base = pending.0.filter(|(m, at)| now - at < 1.0 && *m != news.pump_mode).map_or(news.pump_mode, |(m, _)| m);
            let next = next_mode(base);
            pending.0 = Some((next, now));
            items.ask_reactor(ReactorAsk::SetPumpMode(next));
        }
        PanelTarget::Ecool => {
            if view.ecool.is_some_and(|e| e.pressable()) {
                items.ask_reactor(ReactorAsk::EmergencyCool);
            }
        }
    }
}

/// The prompt while a panel target is aimed at: what F will do, or why it will not.
#[allow(clippy::too_many_arguments)]
fn panel_prompt(
    mut inter: ResMut<Interaction>, aim: Res<PanelAim>, view: Res<PumpView>, items: Res<Items>, bindings: Res<Bindings>, stations: Res<TrialStations>, ships: Query<(&Position, &Rotation)>, pending: Res<PanelPending>,
    time: Res<Time>,
) {
    let (Some(target), Some(news), Some((at, _))) = (aim.target, items.reactor, stations.station(StationId::PumpPanel)) else { return };
    let key = crate::interact::key_label(&bindings, Tap::Interact);
    let mut v = PromptView::default();
    let (text, kind, bx) = match target {
        PanelTarget::Mode => {
            let now = time.elapsed_secs_f64();
            let base = pending.0.filter(|(m, t)| now - t < 1.0 && *m != news.pump_mode).map_or(news.pump_mode, |(m, _)| m);
            let (from, to) = (mode_word(base), mode_word(next_mode(base)));
            v.verb = "Set".into();
            v.name = "Pump mode".into();
            v.sub = format!("{from} > {to}");
            (format!("[{key}] set pump mode {from} > {to}"), PromptKind::Use, &MODE_BOX)
        }
        PanelTarget::Ecool => {
            let state = view.ecool;
            v.verb = "Press".into();
            v.name = "E-COOL".into();
            if state.is_some_and(|e| e.pressable()) {
                v.sub = "ready".into();
                (format!("[{key}] E-COOL"), PromptKind::Use, &ECOOL_BOX)
            } else {
                let why = state.map_or("NO READING".to_string(), |e| e.text());
                v.note = format!("▲ {why}");
                v.note_tone = PromptTone::Warn;
                (format!("[{key}] E-COOL ({why})"), PromptKind::Blocked, &ECOOL_BOX)
            }
        }
    };
    let frame = ship_frame_of(&stations, &ships);
    inter.prompt = text;
    inter.kind = kind;
    inter.view = v;
    inter.edge = None;
    inter.at = Some(frame.to_world(at + bx.offset));
}

fn mode_word(m: PumpMode) -> &'static str {
    match m {
        PumpMode::Off => "OFF",
        PumpMode::Low => "LOW",
        PumpMode::High => "HIGH",
    }
}

/// Registered by the integration (#345) while the trial runs. Headless-safe.
pub fn plugin(app: &mut App) {
    app.init_resource::<PumpAim>().init_resource::<PumpView>().init_resource::<PanelAim>().init_resource::<PanelPending>();
    app.add_systems(FixedUpdate, panel_press.run_if(resource_exists::<CrewTrial>).run_if(resource_exists::<TrialStations>).before(crate::interact::interaction).in_set(Fx::Walker));
    app.add_systems(FixedUpdate, panel_prompt.run_if(resource_exists::<CrewTrial>).run_if(resource_exists::<TrialStations>).after(crate::interact::interaction).in_set(Fx::Walker));
    app.add_systems(FixedUpdate, update_view.run_if(resource_exists::<CrewTrial>).run_if(resource_exists::<TrialStations>).in_set(Fx::Effects));
}

#[derive(Component, Clone, Copy, PartialEq, Eq)]
enum Label {
    Pump,
    Panel,
}

/// The two labels in the window: one at the pump, one at the panel, each hung above its station.
pub fn window_plugin(app: &mut App) {
    use crate::phases::Frame as Ph;
    app.add_systems(Update, (spawn_labels, update_labels).chain().in_set(Ph::Hud));
}

fn spawn_labels(mut commands: Commands, fonts: Option<Res<crate::crew_hud::HudFonts>>, look: Option<Res<crate::displays::DisplayLook>>, existing: Query<(), With<Label>>, trial: Option<Res<CrewTrial>>) {
    let (Some(fonts), Some(look), Some(_)) = (fonts, look, trial) else { return };
    if !existing.is_empty() {
        return;
    }
    for which in [Label::Pump, Label::Panel] {
        let node = Node { position_type: PositionType::Absolute, left: px(0), top: px(0), display: Display::None, ..default() };
        commands.spawn((which, node, crate::crew_hud::hud_text(&fonts.mono, "", 18.0, crate::crew_hud::col(look.0.colours.fg_title), &look.0.hud)));
    }
}

#[allow(clippy::too_many_arguments, clippy::type_complexity)]
fn update_labels(
    view: Res<PumpView>, trial: Option<Res<CrewTrial>>, stations: Res<TrialStations>, look: Res<crate::displays::DisplayLook>, origin: Res<crate::origin::RenderOrigin>,
    cam: Query<(&Camera, &crate::origin::WorldPose), With<crate::view::MainCamera>>, ships: Query<(&avian3d::prelude::Position, &avian3d::prelude::Rotation)>,
    mut labels: Query<(&Label, &mut Node, &mut Text, &mut TextColor)>,
) {
    use crate::crew_hud::{col, set_display, set_text, set_text_colour};
    let k = &look.0.colours;
    let frame = stations.ship.and_then(|e| ships.get(e).ok()).map_or(Frame::IDENTITY, |(p, r)| crate::walker::ship_frame(p, r));
    for (which, mut n, mut t, mut c) in &mut labels {
        let (id, visible, text, tone) = match which {
            Label::Pump => (StationId::Pump, view.pump_visible, view.pump_text(), repair_tone(view.repair)),
            Label::Panel => (StationId::PumpPanel, view.panel_visible, view.panel_text(), ecool_tone(view.ecool)),
        };
        let screen = (trial.is_some() && visible).then(|| stations.station(id)).flatten().and_then(|(at, _)| {
            let (camera, wp) = cam.single().ok()?;
            let world = frame.to_world(at + DVec3::Y * LABEL_LIFT_M);
            let gt = GlobalTransform::from(Transform::from_translation((wp.pos - origin.origin).as_vec3()).with_rotation(wp.rot.as_quat()));
            let rel = (world - origin.origin).as_vec3();
            if gt.forward().dot(rel - gt.translation()) <= 0.0 {
                return None;
            }
            camera.world_to_viewport(&gt, rel).ok()
        });
        match screen {
            Some(v) => {
                set_display(&mut n, Display::Flex);
                n.left = px(v.x - 120.0);
                n.top = px(v.y);
                set_text(&mut t, &text);
                set_text_colour(&mut c, col(match tone {
                    Tone::Good => k.good,
                    Tone::Warn => k.warn,
                    Tone::Bad => k.bad,
                    Tone::Plain => k.fg_title,
                }));
            }
            None => set_display(&mut n, Display::None),
        }
    }
}

#[derive(Clone, Copy)]
enum Tone {
    Good,
    Warn,
    Bad,
    Plain,
}

fn repair_tone(r: Option<RepairState>) -> Tone {
    match r {
        Some(RepairState::Whole) | Some(RepairState::Ready) | Some(RepairState::Repairing { .. }) => Tone::Good,
        Some(RepairState::Unknown) | None => Tone::Plain,
        Some(_) => Tone::Warn,
    }
}

fn ecool_tone(e: Option<EcoolState>) -> Tone {
    match e {
        Some(EcoolState::Ready) | Some(EcoolState::Active { .. }) => Tone::Good,
        Some(EcoolState::PumpBroken) => Tone::Bad,
        Some(EcoolState::Cooldown { .. }) | Some(EcoolState::NoCoolant) => Tone::Warn,
        None => Tone::Plain,
    }
}
