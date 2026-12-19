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
use crate::items::Items;
use crate::phases::Fx;
use crate::repair::{RepairPlay, RepairSessions};
use crate::walker::{Player, EYE_HEIGHT};
use bevy::math::{DQuat, DVec3};
use bevy::prelude::*;
use device_core::minigame::ray_hits_box;
use device_core::pump_trial::{ecool_state, repair_state, EcoolFacts, EcoolState, RepairFacts, RepairState};
use item_core::wire::{PumpMode, RepairDevice, RepairTool};
use walker_core::Frame;

/// Half sizes (m) of the box the look has to hit to aim at the pump, centred on its station.
pub const AIM_HALF: [f64; 3] = [0.45, 0.45, 0.45];
/// The labels show within this distance (m) of their station.
pub const VIEW_RANGE_M: f64 = 4.0;
/// A label hangs this far (m) above its station, ship-local up.
const LABEL_LIFT_M: f64 = 0.55;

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
    let eye_world = pl.world_pos(frame) + pl.world_up(frame) * EYE_HEIGHT;
    aim_in_frame(eye_world, pl.world_look(frame), frame, station, reach)
}

/// The same from a world eye and look direction.
pub fn aim_in_frame(eye_world: DVec3, look_world: DVec3, frame: Frame, station: DVec3, reach: f64) -> PumpAim {
    let eye = frame.to_local(eye_world);
    let look = (DQuat::inverse(frame.rot) * look_world).normalize_or_zero();
    let distance = eye.distance(station);
    let near = distance - AIM_HALF[0] <= reach;
    let aimed = near && ray_hits_box((eye - station).to_array(), look.to_array(), AIM_HALF, reach);
    PumpAim { eye, distance, near, aimed }
}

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
    let near = |id: StationId| stations.station(id).is_some_and(|(at, _)| aim.eye.distance(at) <= VIEW_RANGE_M);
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

/// Registered by the integration (#345) while the trial runs. Headless-safe.
pub fn plugin(app: &mut App) {
    app.init_resource::<PumpAim>().init_resource::<PumpView>();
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
