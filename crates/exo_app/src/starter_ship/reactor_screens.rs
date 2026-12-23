//! The MX-03's two screens in the cabin: the main one is used with F like every display, the supply
//! strip is read only. Both show `ShipMachines`, which is the host's on every process; the tab is
//! this player's own.
use super::machines::ShipMachines;
use super::StarterShip;
use crate::displays::{Aboard, Bare, DisplayAction, DisplayPanel, Panels, ReadOnly};
use crate::phases::Fx;
use bevy::math::{DQuat, DVec2, DVec3};
use bevy::prelude::*;
use display_core::mx03;
use display_core::reactor_main::{Tab, TAB_CONTROL, TAB_HISTORY};
use display_core::PanelId;

pub const MAIN: PanelId = PanelId::new("mx03_main");
pub const SUPPLY: PanelId = PanelId::new("mx03_supply");
/// In front of the model's own dark quad (m).
const LIFT: f64 = 0.004;
/// Numbers that run are redrawn this often (s): a redraw builds the whole picture again.
const REDRAW_S: f64 = 0.25;

#[derive(Resource, Default, Clone, Copy, Debug, PartialEq, Eq)]
pub struct ScreenTab(pub Tab);

pub fn plugin(app: &mut App) {
    app.init_resource::<ScreenTab>();
    app.add_systems(PostStartup, spawn);
    app.add_systems(FixedUpdate, (press, write).chain().in_set(Fx::Effects));
}

fn spawn(mut commands: Commands, trial: Res<StarterShip>) {
    let Some(ship) = trial.ship else { return };
    let screen = |anchor: &str, id: PanelId, name: &str, size_m: DVec2| {
        let a = trial.geo.anchor(anchor);
        let rot = DQuat::from_rotation_arc(DVec3::Z, a.forward);
        let at = a.at + a.forward * LIFT;
        let panel = DisplayPanel { id, name: name.into(), size_m, centre: at, rot };
        (panel, Aboard::new(ship, at, rot), Bare, Visibility::default(), ChildOf(ship))
    };
    commands.spawn(screen("screen_main", MAIN, "Reactor screen", DVec2::new(1.10, 0.62)));
    commands.spawn((screen("screen_supply", SUPPLY, "Reactor supply", DVec2::new(1.10, 0.12)), ReadOnly));
}

fn press(mut clicks: MessageReader<DisplayAction>, mut tab: ResMut<ScreenTab>) {
    for c in clicks.read().filter(|c| c.panel == MAIN) {
        match c.action.as_str() {
            TAB_CONTROL => tab.0 = Tab::Control,
            TAB_HISTORY => tab.0 = Tab::History,
            _ => {}
        }
    }
}

fn write(time: Res<Time>, machines: Res<ShipMachines>, tab: Res<ScreenTab>, mut panels: ResMut<Panels>, mut last: Local<Option<(f64, mx03::Face, [bool; 3], u8)>>) {
    let (state, readings) = (machines.state(), &machines.readings);
    let now = time.elapsed_secs_f64();
    let face = mx03::face(&state, readings);
    if !tab.is_changed() && last.is_some_and(|(at, f, s, l)| now - at < REDRAW_S && (f, s, l) == (face, state.switches, state.lever)) {
        return;
    }
    *last = Some((now, face, state.switches, state.lever));
    panels.set(MAIN, mx03::main_panel(&state, readings, tab.0));
    panels.set(SUPPLY, mx03::supply_panel(&state, readings));
}
