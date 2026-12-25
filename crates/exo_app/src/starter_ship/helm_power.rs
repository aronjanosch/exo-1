//! The cockpit on batteries (#399, window runs): what the pilot sees at the helm when the reactor stops,
//! in daylight too. The light picture over the projector collapses and climbs back weaker on battery
//! power, and the little ship's engines go out (`terrain_table.rs`). The cabin's own lamps are
//! `machines_view.rs`.
use super::machines::{Mains, ShipMachines};
use super::model_smoke::BoxSeen;
use bevy::prelude::*;

/// Seconds the picture lies dead after a STOP, and then take to climb back.
const DEAD_S: f32 = 1.0;
const CLIMB_S: f32 = 1.4;
const HOP_S: f32 = 0.18;
/// The model's engines with the engine group switched off at the junction box: weak but steady.
const WEAK: f32 = 0.12;
/// The cabin's share of light on batteries, as in `machines_view.rs`.
const CABIN_ON_BATTERIES: f32 = 0.10;
/// And with its power switched off at the junction box: the helm's screens and the hand lamp are left.
const CABIN_DARK: f32 = 0.03;

#[derive(Resource)]
pub struct HelmPower {
    /// 0 on batteries .. 1 on mains, stuttering in between: lamps, windows.
    pub mains: f32,
    /// 0 out .. 1 running: the model's engines.
    pub engines: f32,
    /// How far the picture has dropped, 0..1.
    pub drop: f32,
    /// The jammed corner of the picture, 0 for none (`flight_core::terrain_table::hit_corner`).
    pub jam: u8,
    /// The hop of the picture under a thump, 1 at the blow and gone soon after.
    pub hop: f32,
    /// Hard landings per corner since the game started; both players count the same jams.
    pub dents: [u8; 4],
    /// STOPs seen so far; None before the first look, so a cold start is not taken for one.
    stops: Option<u32>,
    since_stop: f32,
}

impl Default for HelmPower {
    fn default() -> Self {
        HelmPower { mains: 1.0, engines: 1.0, drop: 0.0, jam: 0, hop: 0.0, dents: [0; 4], stops: None, since_stop: f32::INFINITY }
    }
}

pub fn window_plugin(app: &mut App) {
    app.init_resource::<HelmPower>();
    app.add_systems(Update, follow.in_set(crate::phases::Frame::World).before(super::terrain_table::draw_field));
}

pub(super) fn follow(time: Res<Time>, machines: Option<Res<ShipMachines>>, (seen, junction): (Res<BoxSeen>, Option<Res<super::junction_box::JunctionBox>>), trial: Res<super::StarterShip>, ships: Query<&crate::ship::Ship>, mut power: ResMut<HelmPower>, mut interior: ResMut<crate::interior::Interior>) {
    let Some(machines) = machines else { return };
    let (dt, now, r) = (time.delta_secs(), time.elapsed_secs(), &machines.reactor);
    let first = power.stops.is_none();
    if power.stops.replace(r.stops).is_some_and(|was| r.stops > was) {
        power.since_stop = 0.0;
    } else {
        power.since_stop += dt;
    }
    power.hop = if power.jam != 0 && machines.table_jam == 0 { 1.0 } else { (power.hop - dt / HOP_S).max(0.0) };
    if machines.table_jam != power.jam && let Some(n) = (machines.table_jam as usize).checked_sub(1).and_then(|i| power.dents.get_mut(i)) {
        *n = n.saturating_add(1);
    }
    power.jam = machines.table_jam;
    let mains = match machines.mains {
        Mains::On => 1.0,
        Mains::Off => 0.0,
        // As the cabin's lamps: they catch in stutters, longer the fuller the charge.
        Mains::Starting => if (now * 23.0).sin() + (now * 7.3).sin() > 0.9 { r.trap.max(r.glow) as f32 } else { 0.0 },
    };
    let k = if first { 1.0 } else { 1.0 - (-dt / 0.04).exp() };
    power.mains += (mains - power.mains) * k;
    // A damaged box lets the engines stutter: the less gets through, the longer they are out.
    let wave = ((now * 11.0).sin() + (now * 4.7).sin() + (now * 2.3).sin()) / 3.0;
    let gets = if !seen.engines_on {
        WEAK
    } else if seen.passes >= 0.99 || wave < 1.2 * seen.passes - 0.4 {
        1.0
    } else {
        0.0
    };
    let released = trial.ship.and_then(|e| ships.get(e).ok()).is_none_or(|s| s.drive.on);
    let engines = if released { r.glow as f32 * gets } else { 0.0 };
    power.engines += (engines - power.engines) * k;
    power.drop = 1.0 - ((power.since_stop - DEAD_S) / CLIMB_S).clamp(0.0, 1.0);
    interior.lamps = if junction.is_some_and(|j| !j.cabin_on) { CABIN_DARK } else { CABIN_ON_BATTERIES + (1.0 - CABIN_ON_BATTERIES) * power.mains };
}
