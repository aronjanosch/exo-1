//! Living Ship opt-in trial (#358–#364).
//!
//! All behaviour is gated on the presence of `LivingShipTrial` (inserted only when
//! `--living-ship=<mode>` or a `living_ship*` scenario is selected). Normal starts and
//! existing scenarios remain untouched.

pub mod contract;
pub mod controls;
pub mod crew;
pub mod fire;
pub mod observe;
pub mod scenario;
pub mod sound;

pub use contract::{
    ActionCue, ActionCueKind, CrewPoseKind, DoorObserved, FireCueState, InputSource,
    LivingShipMode, LivingShipReset, LivingShipResetRequest, LivingShipTrial, ObservedActorState,
    ObservedActors, PresentationCues, PumpControlState, PumpLampState, RunIdentity,
};

use crate::controls::Controls;
use crate::dev_area::hull::doors::Slab;
use crate::dev_area::hull::{EngineDoor, ShipAir as EngineAir};
use crate::dev_area::layout::{CORRIDOR, DOOR_AT, ROOM};
use crate::dev_area::fire::extinguisher::{Supply as ExtinguisherSupply, ITEM as EXTINGUISHER_ITEM, TAG as EXTINGUISHER_TAG};
use crate::dev_area::fire::{ignite, FireAlarm, FireConfig, FireGrid, FireHeat, FireModel, Sprays};
use crate::dev_area::ship::{ReactorConfig, ReactorCounts, ReactorSim};
use crate::dev_area::DevArea;
use crate::displays::ActiveDisplay;
use crate::env::PlanetRes;
use crate::health::HealthState;
use crate::items::{Items, LOCAL};
use crate::walker::Player;
use avian3d::prelude::Position;
use bevy::math::{DVec2, DVec3};
use bevy::prelude::*;
use fire_core::grid::Grid;
use item_core::wire::{Alarm, ReactorAsk};
use reactor_core::engine_room::PumpMode;

/// Repeatable initial fire size for the Fire preset (small, clearly visible, extinguishable
/// by one player with one extinguisher, away from the north exit door).
pub const REPEATABLE_FIRE_SIZE: f64 = 0.45;

pub fn plugin(app: &mut App) {
    app.add_message::<LivingShipResetRequest>()
        .add_message::<LivingShipReset>()
        .add_message::<ActionCue>()
        .init_resource::<DoorObserved>()
        .init_resource::<PumpControlState>()
        .init_resource::<ObservedActors>()
        .init_resource::<FireCueState>()
        .init_resource::<PresentationCues>();

    app.add_systems(
        FixedUpdate,
        (
            advance_trial_clock,
            handle_trial_hotkeys,
            initialize_and_reset_trial,
            sync_authoritative_contract,
        )
            .chain()
            .after(crate::scenario::run_script)
            // The reset rebuilds the room: never between the ship's step and its news.
            .before(crate::dev_area::ship::ShipSet::Asks)
            .in_set(crate::phases::Fx::Input),
    );

    // Register the five isolated lane plugins.
    sound::plugin(app);
    controls::plugin(app);
    fire::plugin(app);
    crew::plugin(app);
    observe::plugin(app);
}

pub fn window_plugin(app: &mut App) {
    sound::window_plugin(app);
    controls::window_plugin(app);
    fire::window_plugin(app);
    crew::window_plugin(app);
}

/// Marker helper not needed externally; we instead order after `room_step` via explicit ordering
/// below. Wait — keep ordering clean with `crate::dev_area::engine_room`.
fn advance_trial_clock(time: Res<Time>, mut trial: ResMut<LivingShipTrial>) {
    trial.run.current_tick = trial.run.current_tick.saturating_add(1);
    trial.run.current_sim_s = time.elapsed_secs_f64();
}

/// Interactive opt-in hotkeys (disabled during scripted runs):
/// - F6: repeatable clean reset of the active preset
/// - F7: cycle preset (Calm -> Stalled -> Fire -> Playback -> Calm) and cleanly reset
/// - F5: toggle isolated Flight A/B sound audition (#359)
fn handle_trial_hotkeys(
    keys: Option<Res<ButtonInput<KeyCode>>>,
    controls: Res<Controls>,
    mut trial: ResMut<LivingShipTrial>,
    mut reset_req: MessageWriter<LivingShipResetRequest>,
) {
    if controls.scripted {
        return;
    }
    let Some(keys) = keys else { return };
    if keys.just_pressed(KeyCode::F6) {
        let mode = trial.run.mode;
        reset_req.write(LivingShipResetRequest {
            next_mode: Some(mode),
            input_source: Some(InputSource::Interactive),
            seed: Some(trial.fire_seed),
            reason: "hotkey_f6_reset".into(),
        });
    } else if keys.just_pressed(KeyCode::F7) {
        let next = trial.run.mode.next();
        reset_req.write(LivingShipResetRequest {
            next_mode: Some(next),
            input_source: Some(InputSource::Interactive),
            seed: Some(trial.fire_seed),
            reason: "hotkey_f7_cycle".into(),
        });
    } else if keys.just_pressed(KeyCode::F5) {
        if !trial.ab_flight_active {
            trial.ab_flight_active = true;
            trial.ab_flight_gentle = false;
            println!("living_ship: flight A/B audition ON (A: baseline levels)");
        } else if !trial.ab_flight_gentle {
            trial.ab_flight_gentle = true;
            println!("living_ship: flight A/B audition (B: gentle living-ship sound set)");
        } else {
            trial.ab_flight_active = false;
            trial.ab_flight_gentle = false;
            println!("living_ship: flight A/B audition OFF");
        }
    }
}

#[allow(clippy::too_many_arguments)]
fn initialize_and_reset_trial(
    (time, planet, area, reactor_cfg, fire_cfg, supply): (
        Res<Time>,
        Res<PlanetRes>,
        Res<DevArea>,
        Res<ReactorConfig>,
        Res<FireConfig>,
        Res<ExtinguisherSupply>,
    ),
    (mut trial, mut requests, mut reset_out, mut cues_out): (
        ResMut<LivingShipTrial>,
        MessageReader<LivingShipResetRequest>,
        MessageWriter<LivingShipReset>,
        MessageWriter<ActionCue>,
    ),
    (mut sim, mut counts, mut air, mut grid, fire_model, mut fire_alarm, mut fire_heat, mut sprays): (
        ResMut<ReactorSim>,
        ResMut<ReactorCounts>,
        ResMut<EngineAir>,
        ResMut<FireGrid>,
        Res<FireModel>,
        ResMut<FireAlarm>,
        ResMut<FireHeat>,
        ResMut<Sprays>,
    ),
    (mut door, mut slabs, mut items, mut health, mut active_display, mut players): (
        ResMut<EngineDoor>,
        Query<(&mut Slab, &mut Position)>,
        ResMut<Items>,
        ResMut<HealthState>,
        ResMut<ActiveDisplay>,
        Query<&mut Player>,
    ),
    (mut pump_state, mut fire_cue, mut pres, mut actors): (
        ResMut<PumpControlState>,
        ResMut<FireCueState>,
        ResMut<PresentationCues>,
        ResMut<ObservedActors>,
    ),
) {
    let Some(frame) = area.frame else { return };
    if players.single().is_err() {
        return;
    }

    let pending: Option<LivingShipResetRequest> = requests.read().last().cloned();
    let do_init = !trial.initialized;
    if !do_init && pending.is_none() {
        return;
    }

    let mode = pending
        .as_ref()
        .and_then(|r| r.next_mode)
        .unwrap_or(trial.run.mode);
    let input_source = pending
        .as_ref()
        .and_then(|r| r.input_source)
        .unwrap_or(trial.run.input_source);
    let seed = pending
        .as_ref()
        .and_then(|r| r.seed)
        .unwrap_or(trial.fire_seed);

    if do_init {
        trial.initialized = true;
    } else {
        trial.reset_count += 1;
        trial.run.run_id += 1;
    }
    trial.run.mode = mode;
    trial.run.input_source = input_source;
    trial.run.seed = seed;
    trial.run.origin_tick = trial.run.current_tick;
    trial.run.origin_sim_s = time.elapsed_secs_f64();
    trial.fire_seed = seed;
    if mode == LivingShipMode::AbFlight {
        trial.ab_flight_active = true;
    }

    // 1. Leave any active display and clear transient action states.
    *active_display = ActiveDisplay::Idle;
    fire_heat.0.clear();
    sprays.0.clear();
    fire_alarm.0 = Alarm::None;
    actors.actors.clear();

    // 2. Restore EngineAir and FireGrid with deterministic seed.
    // The same fresh air and grid rooms as the dev area's own reset (`dev_asks`, `fire::plugin`).
    let mut fresh_air = EngineAir::at_start(&reactor_cfg.0.airlock);
    let mut fresh_grid = Grid::new(fire_cfg.0.grid, seed);
    for (room, zone) in [(fresh_air.engine, ROOM), (fresh_air.corridor, CORRIDOR), (fresh_air.bridge, crate::dev_area::layout::BRIDGE)] {
        fresh_grid.add_room(
            room,
            DVec2::new(zone.centre[0] - zone.half[0], zone.centre[1] - zone.half[1]),
            DVec2::new(zone.half[0] * 2.0, zone.half[1] * 2.0),
        );
    }

    // 3. Restore door state (open for Playback observer view, closed for Calm/Stalled/Fire).
    let door_open = matches!(mode, LivingShipMode::Playback);
    door.open = door_open;
    let door_progress = if door_open { 1.0 } else { 0.0 };
    fresh_air.deck.set_open(fresh_air.door, door_progress);
    for (mut slab, mut pos) in &mut slabs {
        slab.progress = door_progress;
        pos.0 = slab.shut + slab.slide * door_progress;
    }

    // 4. Restore ReactorSim to warm calm baseline, then apply preset condition.
    sim.reset(&reactor_cfg.0);
    sim.room = ReactorSim::fresh_room(&reactor_cfg.0, seed, true);
    sim.manual = false;
    *counts = ReactorCounts::default();

    match mode {
        LivingShipMode::Calm | LivingShipMode::Playback | LivingShipMode::AbFlight => {
            sim.room.set_pump_mode(PumpMode::Low);
            sim.room.pump_mut().set_tank(100.0);
            sim.room.pump_mut().condition_mut().set_value(100.0);
        }
        LivingShipMode::Stalled => {
            // Selected HIGH with broken pump -> little or no real flow.
            sim.room.set_pump_mode(PumpMode::High);
            sim.room.pump_mut().set_tank(100.0);
            sim.room.pump_mut().condition_mut().set_value(0.0);
        }
        LivingShipMode::Fire => {
            sim.room.set_pump_mode(PumpMode::Low);
            sim.room.pump_mut().set_tank(100.0);
            sim.room.pump_mut().condition_mut().set_value(100.0);
        }
    }

    // Step briefly in-place to settle initial speed for Calm/Playback/Fire so LOW starts at
    // genuine settled LOW (~0.50, past `pump_run_down_s = 12 s`), while Stalled keeps 0 flow.
    let settle_steps = if mode == LivingShipMode::Stalled { 5 } else { 780 };
    for _ in 0..settle_steps {
        let _ = sim.room.step(1.0 / 60.0, reactor_core::Input::auto());
    }
    // Keep tank full after settling so every run starts from a clean 100 % tank baseline.
    sim.room.pump_mut().set_tank(100.0);

    // 5. Ignite repeatable fire away from the exit if in Fire mode.
    *air = fresh_air;
    *grid = FireGrid(fresh_grid);
    if mode == LivingShipMode::Fire {
        let source = trial.fire_source;
        ignite(&mut air, &mut grid, *fire_model, source, REPEATABLE_FIRE_SIZE);
        let pos = crate::dev_area::layout::ignition_at(source);
        let world_pos = area.ground(&planet, pos, 0.3).map(|(p, _)| p);
        cues_out.write(ActionCue {
            run_id: trial.run.run_id,
            tick: trial.run.current_tick,
            sim_s: trial.run.current_sim_s,
            kind: ActionCueKind::FireIgnited,
            world_pos,
            accepted: true,
        });
    }

    // 6. Restore player health and restock extinguisher racks / repair worn held extinguisher.
    health.forget(LOCAL);
    let now = time.elapsed_secs_f64();
    if let Some(ext_def) = items.defs.get(EXTINGUISHER_ITEM).cloned() {
        for r in &supply.0.racks {
            let stock = (0..r.stock).map(|_| ext_def.stack_of(1)).collect();
            items.add_rack(now, r.id, EXTINGUISHER_TAG, r.slots, stock);
        }
    }
    // Restore condition on any extinguisher in player's own action bar so retries start fresh.
    let to_restore: Vec<(usize, f64)> = (0..item_core::BAR_SLOTS)
        .filter_map(|slot| {
            let s = items.client.view.slot(slot)?;
            if items
                .defs
                .of(s)
                .is_some_and(|d| d.use_effect.as_deref() == Some(crate::dev_area::fire::EXTINGUISH))
            {
                s.item.condition.filter(|&c| c < 100.0).map(|c| (slot, c))
            } else {
                None
            }
        })
        .collect();
    for (slot, before) in to_restore {
        items.wear(now, LOCAL, slot, before - 100.0);
    }

    // 7. Position player in the corridor facing south toward the engine room door.
    let start_xy = match mode {
        LivingShipMode::Playback => contract::DOORWAY_VIEW,
        _ => contract::CORRIDOR_START,
    };
    if let Ok(mut pl) = players.single_mut() {
        let (pos, up) = frame.ground(&planet, start_xy[0], start_xy[1], 0.1);
        let (door_pos, _) = frame.ground(&planet, DOOR_AT[0], DOOR_AT[1], 1.2);
        let mut fwd = door_pos - pos;
        fwd -= up * fwd.dot(up);
        let fwd = fwd.normalize_or_zero();
        pl.ship = None;
        pl.seated = false;
        pl.fly = false;
        pl.w.pos = pos;
        pl.w.halt();
        pl.w.grounded = true;
        if fwd != DVec3::ZERO {
            pl.w.forward = fwd;
        }
        pl.pitch = 0.0;
    }

    // 8. Reset contract snapshot resources and broadcast reset to all lanes.
    let flow = sim.room.flow();
    let mode_now = sim.room.pump().mode();
    *pump_state = PumpControlState {
        selected_mode: mode_now,
        lever_detent: match mode_now {
            PumpMode::Off => 0,
            PumpMode::Low => 1,
            PumpMode::High => 2,
        },
        lever_angle_rad: 0.0,
        needle_flow: flow.clamp(0.0, 1.0) as f32,
        actual_flow: flow,
        pump_speed: sim.room.pump().speed(),
        tank_pct: sim.room.pump().tank(),
        condition: sim.room.pump().condition().value(),
        powered: sim.room.powered(),
        stalled: mode_now != PumpMode::Off && flow < 0.08,
        lamp_state: classify_lamp(mode_now, flow, sim.room.powered()),
        handle_world_pos: None,
        operator: None,
    };
    *fire_cue = FireCueState {
        run_id: trial.run.run_id,
        ..Default::default()
    };
    pres.reset(trial.run.run_id);

    reset_out.write(LivingShipReset {
        new_run: trial.run.clone(),
    });
    println!(
        "living_ship: run #{} started mode={} source={} seed={:#x}",
        trial.run.run_id,
        mode.as_str(),
        input_source.as_str(),
        seed
    );
}

fn classify_lamp(mode: PumpMode, flow: f64, powered: bool) -> PumpLampState {
    if !powered {
        PumpLampState::Unpowered
    } else if mode == PumpMode::Off {
        PumpLampState::Off
    } else if flow < 0.08 {
        PumpLampState::StalledFault
    } else if mode == PumpMode::High {
        PumpLampState::RunningHigh
    } else {
        PumpLampState::RunningLow
    }
}

/// Syncs authoritative simulation facts into shared read-only contract resources every fixed tick.
/// Emits `ActionCueKind::DoorMoved` once on authoritative door transitions (never on reset).
fn sync_authoritative_contract(
    trial: Res<LivingShipTrial>,
    planet: Res<PlanetRes>,
    area: Res<DevArea>,
    door: Res<EngineDoor>,
    slabs: Query<&Slab>,
    sim: Res<ReactorSim>,
    mut door_obs: ResMut<DoorObserved>,
    mut pump_state: ResMut<PumpControlState>,
    mut cues_out: MessageWriter<ActionCue>,
    mut prev_door: Local<Option<(u64, bool)>>,
) {
    let openness = slabs
        .iter()
        .next()
        .map(|s| s.progress.clamp(0.0, 1.0))
        .unwrap_or(if door.open { 1.0 } else { 0.0 });
    door_obs.open = door.open;
    door_obs.openness = openness;

    let run_id = trial.run.run_id;
    if let Some((prev_run, was_open)) = *prev_door {
        if prev_run == run_id && was_open != door.open {
            let world_pos = area.ground(&planet, DOOR_AT, 1.5).map(|(p, _)| p);
            cues_out.write(ActionCue {
                run_id,
                tick: trial.run.current_tick,
                sim_s: trial.run.current_sim_s,
                kind: ActionCueKind::DoorMoved { open: door.open },
                world_pos,
                accepted: true,
            });
        }
    }
    *prev_door = Some((run_id, door.open));

    let mode = sim.room.pump().mode();
    let flow = sim.room.flow();
    let powered = sim.room.powered();
    pump_state.selected_mode = mode;
    pump_state.lever_detent = match mode {
        PumpMode::Off => 0,
        PumpMode::Low => 1,
        PumpMode::High => 2,
    };
    pump_state.actual_flow = flow;
    pump_state.pump_speed = sim.room.pump().speed();
    pump_state.tank_pct = sim.room.pump().tank();
    pump_state.condition = sim.room.pump().condition().value();
    pump_state.powered = powered;
    pump_state.stalled = mode != PumpMode::Off && flow < 0.08;
    pump_state.lamp_state = classify_lamp(mode, flow, powered);
    // `needle_flow`, `lever_angle_rad`, `handle_world_pos` and `operator` are owned by `controls.rs`.
}
