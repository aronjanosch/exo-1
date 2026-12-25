//! Scripted verification, visual inspection, motion-capture, gameplay-evaluation and
//! baseline-vs-trial performance scenarios for Living Ship (#358–#364).
//!
//! All scenarios drive real `Controls` (`KeyF`, `Digit1`, `primary_held`, walking) and wait
//! for authoritative outcomes rather than fragile fixed delays where physics or network delay
//! applies.

use crate::controls::Controls;
use crate::dev_area::hull::doors::Slab;
use crate::dev_area::hull::{EngineDoor, ShipAir as EngineAir};
use crate::dev_area::layout::{ignition_at, COOLANT_PUMP_AT, CORRIDOR, DOOR_AT, REACTOR_AT};
use crate::dev_area::fire::extinguisher::ITEM as EXTINGUISHER_ITEM;
use crate::dev_area::fire::{FireGrid, FireModel, Sprays};
use crate::dev_area::ship::ReactorSim;
use crate::dev_area::DevArea;
use crate::items::{Items, LOCAL};
use crate::living_ship::contract::{
    DoorObserved, FireCueState, InputSource, LivingShipMode, LivingShipResetRequest,
    LivingShipTrial, ObservedActors, PresentationCues, PumpControlState, CORRIDOR_START,
    DEFAULT_FIRE_SEED, DEFAULT_FIRE_SOURCE, DOORWAY_VIEW, PREVIEW_STAND_AT, PUMP_CONTROLS_AT,
    PUMP_CONTROLS_LIFT,
};
use crate::living_ship::observe::ObservationRecorder;
use crate::living_ship::sound::render_living_ship_wav_samples;
use crate::scenario::{
    begin, check, end, face_towards, keys, place_walker, planet, ship_frame_of, shot, tap, wait,
    with_player, Step,
};
use avian3d::prelude::Position;
use bevy::math::DVec3;
use bevy::prelude::*;
use reactor_core::engine_room::PumpMode;
use std::path::{Path, PathBuf};
use std::time::Instant;

// The corridor rack's placeholder box (`fire::extinguisher`, local [-11.05, 0] in the corridor).
const CORRIDOR_RACK_AT: [f64; 2] = [CORRIDOR.centre[0] - 11.05, CORRIDOR.centre[1]];
const PUMP_VIEW_STAND: [f64; 2] = [-10.5, -15.35];
const PUMP_VIEW_TARGET: [f64; 2] = PUMP_CONTROLS_AT;
const PUMP_VIEW_TARGET_LIFT: f64 = PUMP_CONTROLS_LIFT + 0.16;

fn ground(w: &mut World, p: [f64; 2], lift: f64) -> DVec3 {
    let pl = planet(w);
    w.resource::<DevArea>()
        .ground(&pl, p, lift)
        .expect("dev_area frame ready")
        .0
}

fn look_at(w: &mut World, target: DVec3) {
    face_towards(w, target);
    let f = ship_frame_of(w);
    with_player(w, |p| {
        let eye = p.world_pos(f) + p.world_up(f) * crate::walker::EYE_HEIGHT;
        let d = target - eye;
        let up = p.world_up(f);
        p.pitch = d.dot(up).atan2((d - up * d.dot(up)).length());
    });
}

fn lmb(w: &mut World, down: bool) {
    w.resource_mut::<Controls>().primary_held = down;
}

fn door_pos(w: &mut World) -> DVec3 {
    w.query::<(&Slab, &Position)>()
        .iter(w)
        .next()
        .map(|(_, p)| p.0)
        .unwrap_or_else(|| ground(w, DOOR_AT, 1.4))
}

fn holding_extinguisher(w: &World) -> bool {
    let items = w.resource::<Items>();
    let sel = items.client.view.selected;
    items
        .client
        .view
        .slot(sel)
        .and_then(|s| items.defs.of(s))
        .is_some_and(|d| d.use_effect.as_deref() == Some(crate::dev_area::fire::EXTINGUISH))
}

fn held_extinguisher_condition(w: &World) -> Option<f64> {
    let items = w.resource::<Items>();
    let sel = items.client.view.selected;
    let s = items.client.view.slot(sel)?;
    if items
        .defs
        .of(s)
        .is_some_and(|d| d.use_effect.as_deref() == Some(crate::dev_area::fire::EXTINGUISH))
    {
        s.item.condition
    } else {
        None
    }
}

fn active_fire_count(w: &World) -> usize {
    match *w.resource::<FireModel>() {
        FireModel::Point => w.resource::<EngineAir>().deck.fires().len(),
        FireModel::Grid => w.resource::<FireGrid>().0.burning().count(),
    }
}

fn wait_dev_area() -> Step {
    Box::new(|w, c| {
        let ready = w.resource::<DevArea>().frame.is_some()
            && w.get_resource::<LivingShipTrial>()
                .is_none_or(|t| t.initialized);
        ready || c.t >= 6.0
    })
}

fn request_reset(
    mode: LivingShipMode,
    seed: u64,
    input_source: InputSource,
    reason: &'static str,
) -> Step {
    let mut target_run_id: Option<u64> = None;
    Box::new(move |w, c| {
        if c.t == 0.0 {
            let cur = w.resource::<LivingShipTrial>().run.run_id;
            target_run_id = Some(cur + 1);
            w.write_message(LivingShipResetRequest {
                next_mode: Some(mode),
                input_source: Some(input_source),
                seed: Some(seed),
                reason: reason.into(),
            });
            return false;
        }
        let now = w.resource::<LivingShipTrial>().run.run_id;
        (target_run_id.is_some_and(|want| now >= want) && c.t >= 0.25) || c.t >= 3.0
    })
}

fn open_door_via_f() -> Step {
    let mut tapped = false;
    Box::new(move |w, c| {
        if c.t == 0.0 {
            tapped = false;
            let p = ground(w, [DOOR_AT[0], -9.3], 0.0);
            place_walker(w, p);
        }
        let dp = door_pos(w);
        look_at(w, dp);
        if !tapped && c.t >= 0.25 {
            tapped = true;
            if !w.resource::<EngineDoor>().open {
                tap(w, KeyCode::KeyF);
            }
        }
        let open = w.resource::<DoorObserved>().openness >= 0.95;
        open || c.t >= 4.0
    })
}

/// Picks up a fresh extinguisher from the corridor rack via real `Controls` (`Digit1` + `F`)
/// unless already holding a full one.
fn take_extinguisher_from_corridor_rack() -> Step {
    let mut tapped_slot = false;
    let mut tapped_f = false;
    Box::new(move |w, c| {
        if c.t == 0.0 {
            tapped_slot = false;
            tapped_f = false;
            let stand = ground(w, [CORRIDOR_RACK_AT[0] + 0.9, CORRIDOR_RACK_AT[1]], 0.0);
            place_walker(w, stand);
        }
        let rack = ground(w, CORRIDOR_RACK_AT, 0.75);
        look_at(w, rack);
        if !tapped_slot && c.t >= 0.15 {
            tapped_slot = true;
            tap(w, KeyCode::Digit1);
        }
        if holding_extinguisher(w) && held_extinguisher_condition(w).unwrap_or(100.0) >= 99.0 {
            return true;
        }
        if !tapped_f && c.t >= 0.35 {
            tapped_f = true;
            tap(w, KeyCode::KeyF);
        }
        // Retry swap once if rack already had a worn bottle or host delay.
        if tapped_f && c.t >= 1.2 && !holding_extinguisher(w) {
            tapped_f = false;
            // Ensure host gave a fresh extinguisher if rack was empty during repeated evals.
            let has_any = (0..item_core::BAR_SLOTS).any(|slot| {
                let items = w.resource::<Items>();
                items
                    .client
                    .view
                    .slot(slot)
                    .is_some_and(|s| s.item.kind.as_str() == EXTINGUISHER_ITEM)
            });
            if !has_any {
                let now = w.resource::<Time>().elapsed_secs_f64();
                let mut items = w.resource_mut::<Items>();
                if let Some(def) = items.defs.get(EXTINGUISHER_ITEM).cloned() {
                    let _ = items.give(now, LOCAL, def.stack_of(1));
                }
            }
            tap(w, KeyCode::Digit1);
        }
        (holding_extinguisher(w) && c.t >= 0.5) || c.t >= 3.0
    })
}

fn shot_wait(windowed: bool) -> Step {
    // Headless needs 0 extra ticks; windowed software rendering (lavapipe) needs enough
    // simulated time for at least one rendered frame to execute the screenshot observer
    // before the next step moves or resets the camera.
    wait(if windowed { 0.85 } else { 0.0 })
}

fn shot_at(out_dir: &Path, windowed: bool, tag: &'static str) -> Step {
    let dir = out_dir.to_path_buf();
    Box::new(move |w, c| {
        shot(w, c, &dir, windowed, tag);
        true
    })
}

pub fn steps(name: &str, s: &mut Vec<Step>, out_dir: &Path, windowed: bool) {
    match name {
        "living_ship_eval" => build_eval_steps(s, out_dir),
        "living_ship_motion" => build_motion_steps(s, out_dir, windowed),
        "living_ship_perf_base" => build_perf_steps(s, out_dir, "baseline", false),
        "living_ship_perf_trial" => build_perf_steps(s, out_dir, "trial", true),
        _ => build_main_steps(s, out_dir, windowed),
    }
}

/// Complete end-to-end playable machine room verification + eye-height screenshots + WAV export.
fn build_main_steps(s: &mut Vec<Step>, out_dir: &Path, windowed: bool) {
    let out = out_dir.to_path_buf();
    s.push(wait_dev_area());

    // 1. Calm start in corridor behind closed door.
    s.push(Box::new(|w, c| {
        if c.t == 0.0 {
            begin(w, c, "living_ship: calm corridor start");
            let p = ground(w, CORRIDOR_START, 0.0);
            place_walker(w, p);
        }
        let target = ground(w, DOOR_AT, 1.35);
        look_at(w, target);
        if c.t < 0.35 {
            return false;
        }
        let trial = w.resource::<LivingShipTrial>().clone();
        let door = *w.resource::<DoorObserved>();
        let pump = w.resource::<PumpControlState>().clone();
        check(
            c,
            trial.initialized && trial.run.mode == LivingShipMode::Calm,
            format!("calm start active (run_id={})", trial.run.run_id),
        );
        check(
            c,
            !door.open && door.openness < 0.05,
            format!("door starts shut in calm corridor (openness={:.2})", door.openness),
        );
        check(
            c,
            pump.selected_mode == PumpMode::Low && pump.actual_flow > 0.25 && !pump.stalled,
            format!(
                "calm pump running LOW (mode={:?}, flow={:.3}, stalled={})",
                pump.selected_mode, pump.actual_flow, pump.stalled
            ),
        );
        check(c, active_fire_count(w) == 0, "calm start has zero fires".into());
        end(w, c, "calm corridor verified".into());
        true
    }));
    s.push(shot_at(&out, windowed, "corridor-door-closed"));
    s.push(wait(0.15));

    // 2. Open door with F and view doorway.
    s.push(open_door_via_f());
    s.push(Box::new(|w, c| {
        if c.t == 0.0 {
            let p = ground(w, DOORWAY_VIEW, 0.0);
            place_walker(w, p);
        }
        let look = ground(w, [-13.2, -17.0], 1.25);
        look_at(w, look);
        c.t >= 0.3
    }));
    s.push(shot_at(&out, windowed, "corridor-doorway-open"));
    s.push(wait(0.15));

    // 3. Approach coolant pump, inspect LOW, flip physical lever LOW -> HIGH with F, verify spin-up & needle.
    s.push(Box::new(|w, c| {
        if c.t == 0.0 {
            begin(w, c, "living_ship: operate physical pump lever LOW -> HIGH");
            let p = ground(w, PUMP_VIEW_STAND, 0.0);
            place_walker(w, p);
            c.v.insert("flow_low", w.resource::<PumpControlState>().actual_flow);
            c.v.insert("tapped_lever", 0.0);
        }
        let lever_target = w
            .resource::<PumpControlState>()
            .handle_world_pos
            .unwrap_or_else(|| ground(w, PUMP_VIEW_TARGET, PUMP_VIEW_TARGET_LIFT));
        look_at(w, lever_target);
        if c.v["tapped_lever"] == 0.0 && c.t >= 0.3 {
            c.v.insert("tapped_lever", 1.0);
            tap(w, KeyCode::KeyF);
        }
        let pump = w.resource::<PumpControlState>().clone();
        // Wait for the rise the check below asks for: a fixed 0.90 stopped the wait 0.008 short of
        // it when LOW was still running down at the start (#386 integration, both branches).
        if (pump.selected_mode == PumpMode::High && pump.actual_flow > c.v["flow_low"] + 0.30 && pump.needle_flow > 0.85)
            || c.t >= 6.0
        {
            let flow_low = c.v["flow_low"];
            check(
                c,
                pump.selected_mode == PumpMode::High,
                format!("F on physical pump lever switched mode LOW -> {:?}", pump.selected_mode),
            );
            check(
                c,
                pump.actual_flow > flow_low + 0.30 && pump.needle_flow > 0.80,
                format!(
                    "pump spun up and mechanical needle tracked real flow (low={flow_low:.3} -> high={:.3}, needle={:.3})",
                    pump.actual_flow, pump.needle_flow
                ),
            );
            check(
                c,
                pump.lever_angle_rad.is_finite() && pump.needle_flow.is_finite(),
                format!("pump control transforms finite (lever_rad={:.3})", pump.lever_angle_rad),
            );
            end(w, c, format!("HIGH flow={:.3} needle={:.3}", pump.actual_flow, pump.needle_flow));
            return true;
        }
        false
    }));
    // Frame pump control panel cleanly for HIGH running vs HIGH stalled A/B comparison.
    s.push(Box::new(|w, c| {
        let p = ground(w, PUMP_VIEW_STAND, 0.0);
        place_walker(w, p);
        let t = ground(w, PUMP_VIEW_TARGET, PUMP_VIEW_TARGET_LIFT);
        look_at(w, t);
        c.t >= 0.2
    }));
    s.push(shot_at(&out, windowed, "pump-high-running"));
    s.push(shot_wait(windowed));

    // 4. Stalled pump fixture: same camera angle shows selected HIGH with 0 flow & fault lamp; test rejected unpowered lever press.
    s.push(request_reset(
        LivingShipMode::Stalled,
        DEFAULT_FIRE_SEED,
        InputSource::ScriptedControls,
        "stalled_comparison",
    ));
    s.push(Box::new(|w, c| {
        if c.t == 0.0 {
            begin(w, c, "living_ship: stalled HIGH pump & rejected unpowered use");
            let p = ground(w, PUMP_VIEW_STAND, 0.0);
            place_walker(w, p);
        }
        let t = ground(w, PUMP_VIEW_TARGET, PUMP_VIEW_TARGET_LIFT);
        look_at(w, t);
        if c.t < 0.8 {
            return false;
        }
        let pump = w.resource::<PumpControlState>().clone();
        check(
            c,
            pump.selected_mode == PumpMode::High && pump.actual_flow < 0.05 && pump.stalled,
            format!(
                "stalled fixture shows selected HIGH with no real flow (flow={:.3}, stalled={})",
                pump.actual_flow, pump.stalled
            ),
        );
        check(
            c,
            pump.needle_flow < 0.12,
            format!("needle refuses to invent flow when stalled (needle={:.3})", pump.needle_flow),
        );
        end(w, c, format!("stalled flow={:.3} needle={:.3}", pump.actual_flow, pump.needle_flow));
        true
    }));
    s.push(shot_at(&out, windowed, "pump-high-stalled"));
    s.push(shot_wait(windowed));

    // Rejected use check: unpowered pump lever must NOT latch.
    s.push(Box::new(|w, c| {
        if c.t == 0.0 {
            begin(w, c, "living_ship: blocked unpowered lever refusal");
            w.resource_mut::<ReactorSim>().room.set_power(false);
            c.v.insert("tapped", 0.0);
        }
        let lever_target = w
            .resource::<PumpControlState>()
            .handle_world_pos
            .unwrap_or_else(|| ground(w, PUMP_VIEW_TARGET, PUMP_VIEW_TARGET_LIFT));
        look_at(w, lever_target);
        if c.v["tapped"] == 0.0 && c.t >= 0.2 {
            c.v.insert("tapped", 1.0);
            tap(w, KeyCode::KeyF);
        }
        if c.t < 0.65 {
            return false;
        }
        let mode = w.resource::<ReactorSim>().room.pump().mode();
        check(
            c,
            mode == PumpMode::High,
            format!("unpowered pump lever refused without latching (mode stayed {mode:?})"),
        );
        end(w, c, format!("mode={mode:?}"));
        true
    }));

    // 5. Calm approach with extinguisher held + East wall preview kit view.
    s.push(request_reset(
        LivingShipMode::Calm,
        DEFAULT_FIRE_SEED,
        InputSource::ScriptedControls,
        "approach_and_preview",
    ));
    s.push(take_extinguisher_from_corridor_rack());
    s.push(open_door_via_f());
    s.push(Box::new(|w, c| {
        let p = ground(w, [-11.4, -14.2], 0.0);
        place_walker(w, p);
        let t = ground(w, COOLANT_PUMP_AT, 1.25);
        look_at(w, t);
        c.t >= 0.25
    }));
    s.push(shot_at(&out, windowed, "pump-approach-with-tool"));
    s.push(wait(0.15));

    s.push(Box::new(|w, c| {
        let p = ground(w, [-11.0, PREVIEW_STAND_AT[1]], 0.0);
        place_walker(w, p);
        let t = ground(w, PREVIEW_STAND_AT, 1.15);
        look_at(w, t);
        c.t >= 0.25
    }));
    s.push(shot_at(&out, windowed, "preview-kit-stand"));
    s.push(shot_wait(windowed));

    // 6. Repeatable Fire incident: doorway view -> ignition closeup -> miss -> hit -> extinguish -> dry bottle -> clean reset to Calm.
    s.push(request_reset(
        LivingShipMode::Fire,
        DEFAULT_FIRE_SEED,
        InputSource::ScriptedControls,
        "fire_incident",
    ));
    s.push(take_extinguisher_from_corridor_rack());
    s.push(open_door_via_f());
    s.push(Box::new(|w, c| {
        if c.t == 0.0 {
            begin(w, c, "living_ship: fire visible from doorway");
            let p = ground(w, DOORWAY_VIEW, 0.0);
            place_walker(w, p);
        }
        let fpos = ignition_at(DEFAULT_FIRE_SOURCE);
        let t = ground(w, fpos, 0.7);
        look_at(w, t);
        if c.t < 0.4 {
            return false;
        }
        let fc = active_fire_count(w);
        check(c, fc >= 1, format!("repeatable fire active away from exit (count={fc})"));
        end(w, c, format!("flames={fc}"));
        true
    }));
    s.push(shot_at(&out, windowed, "fire-corridor-view"));
    s.push(wait(0.15));

    // Ignition closeup
    s.push(Box::new(|w, c| {
        let fpos = ignition_at(DEFAULT_FIRE_SOURCE);
        let stand = ground(w, [fpos[0] + 1.8, fpos[1] + 2.3], 0.0);
        place_walker(w, stand);
        let t = ground(w, fpos, 0.55);
        look_at(w, t);
        c.t >= 0.35
    }));
    s.push(shot_at(&out, windowed, "fire-ignition-closeup"));
    s.push(wait(0.15));

    // Initial miss (aim well east of flame, spray for 0.8s -> fire stays active).
    let out_miss = out.clone();
    s.push(Box::new(move |w, c| {
        let fpos = ignition_at(DEFAULT_FIRE_SOURCE);
        if c.t == 0.0 {
            begin(w, c, "living_ship: missed spray leaves fire active");
            let stand = ground(w, [fpos[0] + 1.8, fpos[1] + 2.3], 0.0);
            place_walker(w, stand);
            c.v.insert("shot_miss", 0.0);
            lmb(w, true);
        }
        let miss_target = ground(w, [fpos[0] + 3.2, fpos[1]], 0.35);
        look_at(w, miss_target);
        if c.v["shot_miss"] == 0.0 && c.t >= 0.45 {
            c.v.insert("shot_miss", 1.0);
            shot(w, c, &out_miss, windowed, "fire-spray-miss");
        }
        if c.t >= 0.9 {
            lmb(w, false);
            let still_burning = active_fire_count(w) >= 1;
            check(c, still_burning, "missed spray did not extinguish fire".into());
            end(w, c, format!("flames={}", active_fire_count(w)));
            return true;
        }
        false
    }));

    // Aimed hit & extinguish.
    let out_hit = out.clone();
    s.push(Box::new(move |w, c| {
        let fpos = ignition_at(DEFAULT_FIRE_SOURCE);
        if c.t == 0.0 {
            begin(w, c, "living_ship: aimed spray suppresses and extinguishes fire");
            let stand = ground(w, [fpos[0] + 1.5, fpos[1] + 2.0], 0.0);
            place_walker(w, stand);
            c.v.insert("shot_hit", 0.0);
            lmb(w, true);
        }
        let target = ground(w, fpos, 0.35);
        look_at(w, target);
        if c.v["shot_hit"] == 0.0 && c.t >= 0.55 {
            c.v.insert("shot_hit", 1.0);
            shot(w, c, &out_hit, windowed, "fire-spray-hit");
        }
        if active_fire_count(w) == 0 || c.t >= 20.0 {
            lmb(w, false);
            let out_now = active_fire_count(w) == 0;
            check(c, out_now, format!("aimed spray extinguished fire in {:.2} s", c.t));
            end(w, c, format!("extinguished={out_now} in {:.2} s", c.t));
            return true;
        }
        false
    }));
    s.push(wait(0.8));
    s.push(shot_at(&out, windowed, "fire-extinguished-recovery"));
    s.push(wait(0.15));

    // Dry bottle diagnosability check.
    s.push(Box::new(|w, c| {
        if c.t == 0.0 {
            begin(w, c, "living_ship: dry extinguisher diagnosable");
            let now = w.resource::<Time>().elapsed_secs_f64();
            let sel = w.resource::<Items>().client.view.selected;
            w.resource_mut::<Items>().wear(now, LOCAL, sel, 100.0);
            c.v.insert("saw_dry", 0.0);
        }
        if c.t >= 0.15 && c.t < 0.6 {
            lmb(w, true);
        } else {
            lmb(w, false);
        }
        if w.resource::<FireCueState>().spray_dry {
            c.v.insert("saw_dry", 1.0);
        }
        if c.t >= 0.8 {
            lmb(w, false);
            let saw_dry = c.v["saw_dry"] > 0.5;
            check(c, saw_dry, "depleted extinguisher reported dry spray state".into());
            end(w, c, format!("saw_dry={saw_dry}"));
            return true;
        }
        false
    }));

    // Reopen Calm after Fire and verify zero state leak across reset.
    s.push(request_reset(
        LivingShipMode::Calm,
        DEFAULT_FIRE_SEED,
        InputSource::ScriptedControls,
        "reopen_calm_after_fire",
    ));
    s.push(Box::new(|w, c| {
        if c.t == 0.0 {
            begin(w, c, "living_ship: reopen calm after fire leaves zero leaks");
        }
        if c.t < 0.4 {
            return false;
        }
        let fc = active_fire_count(w);
        let sprays = w.resource::<Sprays>().0.len();
        let fc_state = w.resource::<FireCueState>().clone();
        let cond = held_extinguisher_condition(w).unwrap_or(100.0);
        check(
            c,
            fc == 0 && sprays == 0 && fc_state.active_flames == 0 && !fc_state.spray_active,
            format!(
                "clean reset cleared fires and sprays (flames={fc}, sprays={sprays}, cue_flames={})",
                fc_state.active_flames
            ),
        );
        check(
            c,
            cond >= 99.0,
            format!("extinguisher restored across reset (condition={cond:.1}%)"),
        );
        end(w, c, "zero leaks verified".into());
        true
    }));

    // 7. Separate Observer Playback: doorway walk view, side aim/spray view, front idle view.
    s.push(request_reset(
        LivingShipMode::Playback,
        DEFAULT_FIRE_SEED,
        InputSource::LocalPlayback,
        "observer_playback",
    ));
    s.push(Box::new(|w, c| {
        if c.t == 0.0 {
            begin(w, c, "living_ship: observer playback walk from doorway");
            let p = ground(w, DOORWAY_VIEW, 0.0);
            place_walker(w, p);
        }
        let actor_pos = w
            .resource::<ObservedActors>()
            .actors
            .iter()
            .find(|a| a.is_local_playback)
            .map(|a| a.world_pos + DVec3::Y * 0.9)
            .unwrap_or_else(|| ground(w, [-14.2, -13.8], 1.1));
        look_at(w, actor_pos);
        if c.t < 1.3 {
            return false;
        }
        let has_playback = w
            .resource::<ObservedActors>()
            .actors
            .iter()
            .any(|a| a.is_local_playback);
        check(c, has_playback, "local playback crew actor active and labeled".into());
        end(w, c, "doorway walk captured".into());
        true
    }));
    s.push(shot_at(&out, windowed, "crew-doorway-walk"));
    s.push(wait(0.15));

    // Wait for playback BraceSpray phase and view from side.
    s.push(Box::new(|w, c| {
        if c.t == 0.0 {
            begin(w, c, "living_ship: observer playback aim & brace spray");
            let p = ground(w, [-12.6, -15.2], 0.0);
            place_walker(w, p);
        }
        let playback = w
            .resource::<ObservedActors>()
            .actors
            .iter()
            .find(|a| a.is_local_playback)
            .cloned();
        if let Some(ref a) = playback {
            look_at(w, a.world_pos + DVec3::Y * 0.95);
            if a.spraying {
                let nozzle_ok = a.nozzle_world_pos.is_some_and(|p| p.is_finite())
                    && a.nozzle_world_dir.is_some_and(|d| d.is_finite() && d.length() > 0.5);
                check(
                    c,
                    nozzle_ok,
                    format!("playback spraying exposes finite nozzle pose ({:?})", a.pose),
                );
                end(w, c, format!("pose={:?} nozzle_ok={nozzle_ok}", a.pose));
                return true;
            }
        }
        if c.t >= 9.0 {
            check(c, false, "playback actor did not reach BraceSpray within 9 s".into());
            end(w, c, "timeout".into());
            return true;
        }
        false
    }));
    s.push(shot_at(&out, windowed, "crew-aim-spray-side"));
    s.push(wait(0.15));

    // Front close-up of goofy crew member once playback returns to rest/idle.
    s.push(Box::new(|w, c| {
        let p = ground(w, [-15.8, -16.8], 0.0);
        place_walker(w, p);
        if let Some(a) = w
            .resource::<ObservedActors>()
            .actors
            .iter()
            .find(|a| a.is_local_playback)
            .cloned()
        {
            look_at(w, a.world_pos + DVec3::Y * 1.15);
            if !a.spraying && c.t >= 3.2 {
                return true;
            }
        }
        c.t >= 5.0
    }));
    s.push(shot_at(&out, windowed, "crew-front-idle"));
    s.push(shot_wait(windowed));

    // 8. Export all 11 WAV audio samples during windowed capture runs (headless sound unit
    // test verifies WAV export separately to keep `cargo ts scenario_living_ship` fast).
    if windowed {
        let out_wav = out.clone();
        s.push(Box::new(move |_w, c| {
            let audio_dir = out_wav.join("audio_samples");
            if audio_dir.join("audio_report.json").exists() {
                return true;
            }
            match render_living_ship_wav_samples(&audio_dir) {
                Ok(rep) => {
                    let clipped: usize = rep.samples.iter().map(|s| s.clip_count).sum();
                    let stats_json: Vec<serde_json::Value> = rep
                        .samples
                        .iter()
                        .map(|s| {
                            serde_json::json!({
                                "file": s.file,
                                "duration_s": s.duration_s,
                                "rms_db": s.rms_db,
                                "peak_db": s.peak_db,
                                "low_band_rms": s.low_band_rms,
                                "mid_band_rms": s.mid_band_rms,
                                "high_band_rms": s.high_band_rms,
                                "clip_count": s.clip_count,
                            })
                        })
                        .collect();
                    let _ = std::fs::write(
                        audio_dir.join("audio_report.json"),
                        serde_json::to_string_pretty(&serde_json::json!({
                            "sample_rate": rep.sample_rate,
                            "max_voices": rep.max_voices,
                            "samples": stats_json,
                        }))
                        .unwrap_or_default(),
                    );
                    check(
                        c,
                        rep.samples.len() == 11 && clipped == 0,
                        format!(
                            "exported {} WAV audio samples with {} clipped samples to {}",
                            rep.samples.len(),
                            clipped,
                            audio_dir.display()
                        ),
                    );
                }
                Err(e) => check(c, false, format!("WAV sample export failed: {e}")),
            }
            true
        }));
    }
    s.push(wait(0.2));
}

/// #363 Matched Gameplay Evaluation Suite across 2 independent seeds.
fn build_eval_steps(s: &mut Vec<Step>, out_dir: &Path) {
    let out = out_dir.to_path_buf();
    s.push(wait_dev_area());
    s.push(take_extinguisher_from_corridor_rack());

    let seeds: [u64; 2] = [DEFAULT_FIRE_SEED, DEFAULT_FIRE_SEED + 1];

    // Atomic same-tick transition: archive previous trace with its true label, arm next label,
    // and emit `LivingShipResetRequest` on the exact same tick so `initialize_and_reset_trial`
    // and `observe::handle_reset_events` open the new `run_id` with zero stray ticks.
    let reset_for_condition = |label: &'static str, mode: LivingShipMode, seed: u64, reason: &'static str| -> Step {
        let mut target_run_id: Option<u64> = None;
        Box::new(move |w, c| {
            if c.t == 0.0 {
                {
                    let mut rec = w.resource_mut::<ObservationRecorder>();
                    rec.enable(label);
                }
                let cur = w.resource::<LivingShipTrial>().run.run_id;
                target_run_id = Some(cur + 1);
                w.write_message(LivingShipResetRequest {
                    next_mode: Some(mode),
                    input_source: Some(InputSource::ScriptedControls),
                    seed: Some(seed),
                    reason: reason.into(),
                });
                return false;
            }
            let now = w.resource::<LivingShipTrial>().run.run_id;
            (target_run_id.is_some_and(|want| now >= want) && c.t >= 0.25) || c.t >= 3.0
        })
    };

    for seed in seeds {
        // 1. Baseline: fire_no_intervention (12 s observed, unresolved)
        s.push(reset_for_condition(
            "fire_no_intervention",
            LivingShipMode::Fire,
            seed,
            "eval_fire_no_intervention",
        ));
        s.push(Box::new(|w, c| {
            let p = ground(w, DOORWAY_VIEW, 0.0);
            if c.t == 0.0 {
                place_walker(w, p);
            }
            c.t >= 12.0
        }));

        // 2. fire_prompt_spray: open door, move in, aim directly, extinguish
        s.push(reset_for_condition(
            "fire_prompt_spray",
            LivingShipMode::Fire,
            seed,
            "eval_fire_prompt_spray",
        ));
        s.push(open_door_via_f());
        s.push(Box::new(|w, c| {
            let fpos = ignition_at(DEFAULT_FIRE_SOURCE);
            if c.t == 0.0 {
                let stand = ground(w, [fpos[0] + 1.5, fpos[1] + 2.0], 0.0);
                place_walker(w, stand);
                lmb(w, true);
            }
            let target = ground(w, fpos, 0.35);
            look_at(w, target);
            if active_fire_count(w) == 0 || c.t >= 20.0 {
                lmb(w, false);
                return true;
            }
            false
        }));
        s.push(wait(0.5));

        // 3. fire_miss_then_correct: 2.5 s initial miss, then aim and extinguish
        s.push(reset_for_condition(
            "fire_miss_then_correct",
            LivingShipMode::Fire,
            seed,
            "eval_fire_miss_then_correct",
        ));
        s.push(open_door_via_f());
        s.push(Box::new(|w, c| {
            let fpos = ignition_at(DEFAULT_FIRE_SOURCE);
            if c.t == 0.0 {
                let stand = ground(w, [fpos[0] + 1.5, fpos[1] + 2.0], 0.0);
                place_walker(w, stand);
                lmb(w, true);
            }
            let target = if c.t < 2.5 {
                ground(w, [fpos[0] + 3.2, fpos[1]], 0.35)
            } else {
                ground(w, fpos, 0.35)
            };
            look_at(w, target);
            if active_fire_count(w) == 0 || c.t >= 22.0 {
                lmb(w, false);
                return true;
            }
            false
        }));
        s.push(wait(0.5));

        // 4. fire_delayed_entry: wait 6.0 s before entering and extinguishing
        s.push(reset_for_condition(
            "fire_delayed_entry",
            LivingShipMode::Fire,
            seed,
            "eval_fire_delayed_entry",
        ));
        s.push(wait(6.0));
        s.push(open_door_via_f());
        s.push(Box::new(|w, c| {
            let fpos = ignition_at(DEFAULT_FIRE_SOURCE);
            if c.t == 0.0 {
                let stand = ground(w, [fpos[0] + 1.5, fpos[1] + 2.0], 0.0);
                place_walker(w, stand);
                lmb(w, true);
            }
            let target = ground(w, fpos, 0.35);
            look_at(w, target);
            if active_fire_count(w) == 0 || c.t >= 22.0 {
                lmb(w, false);
                return true;
            }
            false
        }));
        s.push(wait(0.5));

        // 5. pump_high_running: identical HIGH command via F on healthy pump
        s.push(reset_for_condition(
            "pump_high_running",
            LivingShipMode::Calm,
            seed,
            "eval_pump_high_running",
        ));
        s.push(Box::new(|w, c| {
            if c.t == 0.0 {
                let p = ground(w, PUMP_VIEW_STAND, 0.0);
                place_walker(w, p);
                c.v.insert("tapped", 0.0);
            }
            let target = w
                .resource::<PumpControlState>()
                .handle_world_pos
                .unwrap_or_else(|| ground(w, PUMP_VIEW_TARGET, PUMP_VIEW_TARGET_LIFT));
            look_at(w, target);
            if c.v["tapped"] == 0.0 && c.t >= 0.3 {
                c.v.insert("tapped", 1.0);
                tap(w, KeyCode::KeyF);
            }
            c.t >= 5.5
        }));

        // 6. pump_high_stalled: identical HIGH selected on damaged pump
        s.push(reset_for_condition(
            "pump_high_stalled",
            LivingShipMode::Stalled,
            seed,
            "eval_pump_high_stalled",
        ));
        s.push(Box::new(|w, c| {
            if c.t == 0.0 {
                let p = ground(w, PUMP_VIEW_STAND, 0.0);
                place_walker(w, p);
            }
            let target = ground(w, PUMP_VIEW_TARGET, PUMP_VIEW_TARGET_LIFT);
            look_at(w, target);
            c.t >= 5.5
        }));
    }

    // Archive last trace and export Markdown + JSON reports.
    s.push(Box::new(move |w, c| {
        let mut rec = w.resource_mut::<ObservationRecorder>();
        rec.archive_active();
        let n_traces = rec.all_traces().len();
        match rec.write_report(&out, "fire_no_intervention") {
            Ok((json_path, md_path)) => {
                let pump_rep = rec.build_report("pump_high_running");
                let _ = std::fs::write(
                    out.join("living_ship_pump_comparison.md"),
                    pump_rep.render_markdown_table(),
                );
                let _ = std::fs::write(
                    out.join("living_ship_pump_comparison.json"),
                    pump_rep.to_json_pretty(),
                );
                check(
                    c,
                    n_traces >= 12,
                    format!(
                        "recorded {n_traces} matched runs and wrote {} & {}",
                        md_path.display(),
                        json_path.display()
                    ),
                );
            }
            Err(e) => check(c, false, format!("failed writing observation report: {e}")),
        }
        true
    }));
}

/// Sequential motion-capture frames for GIF/WebM assembly (#358/#364).
fn build_motion_steps(s: &mut Vec<Step>, out_dir: &Path, windowed: bool) {
    let dir = out_dir.to_path_buf();
    s.push(wait_dev_area());

    // Sequence A: Crewmate local playback (walk -> turn -> lift -> aim -> brace spray -> release),
    // plus clean still frames for the pump HIGH running / stalled / preview-kit comparison.
    s.push(request_reset(
        LivingShipMode::Calm,
        DEFAULT_FIRE_SEED,
        InputSource::ScriptedControls,
        "motion_pump_and_preview",
    ));
    let mut pump_frame: u32 = 0;
    let mut next_pt: f64 = 0.25;
    let mut flipped = false;
    let dir_b = dir.clone();
    s.push(Box::new(move |w, c| {
        if c.t == 0.0 {
            let p = ground(w, PUMP_VIEW_STAND, 0.0);
            place_walker(w, p);
        }
        let target = w
            .resource::<PumpControlState>()
            .handle_world_pos
            .unwrap_or_else(|| ground(w, PUMP_VIEW_TARGET, PUMP_VIEW_TARGET_LIFT));
        look_at(w, target);
        if !flipped && c.t >= 0.7 {
            flipped = true;
            tap(w, KeyCode::KeyF);
        }
        if c.t >= next_pt && pump_frame < 12 {
            pump_frame += 1;
            next_pt += 0.35;
            if windowed {
                use bevy::render::view::screenshot::save_to_disk;
                let sub = dir_b.join("motion_pump");
                let _ = std::fs::create_dir_all(&sub);
                let p = sub.join(format!("frame-{pump_frame:03}.png"));
                let shot = crate::offscreen::screenshot(w);
            w.spawn(shot).observe(save_to_disk(p));
            }
        }
        pump_frame >= 12 || c.t >= 5.2
    }));
    // Still: pump HIGH running (settled)
    s.push(Box::new(|w, c| {
        let p = ground(w, PUMP_VIEW_STAND, 0.0);
        place_walker(w, p);
        let t = ground(w, PUMP_VIEW_TARGET, PUMP_VIEW_TARGET_LIFT);
        look_at(w, t);
        c.t >= 0.3
    }));
    s.push(shot_at(&dir, windowed, "pump-high-running-fixed"));
    s.push(shot_wait(windowed));

    // Still: east-wall preview kit stand
    s.push(Box::new(|w, c| {
        let p = ground(w, [-11.0, PREVIEW_STAND_AT[1]], 0.0);
        place_walker(w, p);
        let t = ground(w, PREVIEW_STAND_AT, 1.15);
        look_at(w, t);
        c.t >= 0.3
    }));
    s.push(shot_at(&dir, windowed, "preview-kit-stand-fixed"));
    s.push(shot_wait(windowed));

    // Still: pump HIGH stalled from EXACT same camera angle (now with fixed red/amber StatusLamp!)
    s.push(request_reset(
        LivingShipMode::Stalled,
        DEFAULT_FIRE_SEED,
        InputSource::ScriptedControls,
        "motion_stalled_still",
    ));
    s.push(Box::new(|w, c| {
        let p = ground(w, PUMP_VIEW_STAND, 0.0);
        place_walker(w, p);
        let t = ground(w, PUMP_VIEW_TARGET, PUMP_VIEW_TARGET_LIFT);
        look_at(w, t);
        c.t >= 0.7
    }));
    s.push(shot_at(&dir, windowed, "pump-high-stalled-fixed"));
    s.push(shot_wait(windowed));

    // Sequence B: Crewmate local playback (walk -> turn -> lift -> aim -> brace spray -> release).
    s.push(request_reset(
        LivingShipMode::Playback,
        DEFAULT_FIRE_SEED,
        InputSource::LocalPlayback,
        "motion_crew_playback",
    ));
    let mut crew_frame: u32 = 0;
    let mut next_t: f64 = 0.35;
    let dir_a = dir.clone();
    s.push(Box::new(move |w, c| {
        if c.t == 0.0 {
            let p = ground(w, [-12.2, -12.8], 0.0);
            place_walker(w, p);
        }
        if let Some(a) = w
            .resource::<ObservedActors>()
            .actors
            .iter()
            .find(|a| a.is_local_playback)
            .cloned()
        {
            look_at(w, a.world_pos + DVec3::Y * 0.95);
        }
        if c.t >= next_t && crew_frame < 16 {
            crew_frame += 1;
            next_t += 0.5;
            if windowed {
                use bevy::render::view::screenshot::save_to_disk;
                let sub = dir_a.join("motion_crew");
                let _ = std::fs::create_dir_all(&sub);
                let p = sub.join(format!("frame-{crew_frame:03}.png"));
                let shot = crate::offscreen::screenshot(w);
            w.spawn(shot).observe(save_to_disk(p));
            }
        }
        crew_frame >= 16 || c.t >= 8.8
    }));
    // Front close-up of crewmate at rest
    s.push(Box::new(|w, c| {
        let p = ground(w, [-15.8, -16.8], 0.0);
        place_walker(w, p);
        if let Some(a) = w
            .resource::<ObservedActors>()
            .actors
            .iter()
            .find(|a| a.is_local_playback)
            .cloned()
        {
            look_at(w, a.world_pos + DVec3::Y * 1.15);
        }
        c.t >= 0.4
    }));
    s.push(shot_at(&dir, windowed, "crew-front-idle-fixed"));
    s.push(shot_wait(windowed));
}

/// Identical warm camera route for Baseline (no LivingShipTrial) vs Trial performance comparison.
fn build_perf_steps(s: &mut Vec<Step>, out_dir: &Path, tag: &'static str, is_trial: bool) {
    let out: PathBuf = out_dir.to_path_buf();
    s.push(wait_dev_area());
    // Warm up 1.5 s in corridor, open door, then walk a deterministic loop through the engine room.
    s.push(Box::new(|w, c| {
        if c.t == 0.0 {
            let p = ground(w, [DOOR_AT[0], -9.3], 0.0);
            place_walker(w, p);
            w.resource_mut::<EngineDoor>().open = true;
        }
        let look = ground(w, REACTOR_AT, 1.3);
        look_at(w, look);
        c.t >= 1.5
    }));

    let mut tick_ms: Vec<f64> = Vec::with_capacity(600);
    let mut last_instant: Option<Instant> = None;
    s.push(Box::new(move |w, c| {
        let now = Instant::now();
        if let Some(prev) = last_instant {
            tick_ms.push(now.duration_since(prev).as_secs_f64() * 1000.0);
        }
        last_instant = Some(now);

        // Deterministic warm camera path: corridor -> doorway -> pump -> junction -> corridor.
        let path: [([f64; 2], [f64; 2]); 5] = [
            (DOORWAY_VIEW, REACTOR_AT),
            ([-13.0, -13.5], COOLANT_PUMP_AT),
            (PUMP_VIEW_STAND, PUMP_CONTROLS_AT),
            ([-14.5, -15.2], ignition_at(DEFAULT_FIRE_SOURCE)),
            (DOORWAY_VIEW, REACTOR_AT),
        ];
        let seg_s = 1.6;
        let idx = ((c.t / seg_s).floor() as usize).min(path.len() - 1);
        let (stand, aim) = path[idx];
        let p = ground(w, stand, 0.0);
        place_walker(w, p);
        let t = ground(w, aim, 1.25);
        look_at(w, t);
        // Keep keys released so camera path is purely repeatable.
        keys(w, &[KeyCode::KeyW], false);

        if c.t >= seg_s * path.len() as f64 {
            let mut sorted = tick_ms.clone();
            sorted.sort_by(|a, b| a.total_cmp(b));
            let pct = |p: f64| -> f64 {
                if sorted.is_empty() {
                    return 0.0;
                }
                let i = ((sorted.len() - 1) as f64 * p).round() as usize;
                sorted[i]
            };
            let p50 = pct(0.50);
            let p95 = pct(0.95);
            let max = sorted.last().copied().unwrap_or(0.0);

            let (voices, peak_voices, fire_em, smoke_p, spray_p, fire_l, crew_m) =
                if let Some(pres) = w.get_resource::<PresentationCues>() {
                    (
                        pres.live_voices,
                        pres.peak_voices,
                        pres.active_fire_emitters,
                        pres.active_smoke_particles,
                        pres.active_spray_particles,
                        pres.active_fire_lights,
                        pres.crew_render_meshes,
                    )
                } else {
                    (0, 0, 0, 0, 0, 0, 0)
                };

            let json = serde_json::json!({
                "tag": tag,
                "living_ship_trial_active": is_trial,
                "samples": sorted.len(),
                "wall_tick_ms_p50": p50,
                "wall_tick_ms_p95": p95,
                "wall_tick_ms_max": max,
                "gpu_time_ms": serde_json::Value::Null,
                "live_voices": voices,
                "peak_voices": peak_voices,
                "active_fire_emitters": fire_em,
                "active_smoke_particles": smoke_p,
                "active_spray_particles": spray_p,
                "active_fire_lights": fire_l,
                "crew_render_meshes": crew_m,
            });
            let _ = std::fs::create_dir_all(&out);
            let path = out.join(format!("perf_compare_{tag}.json"));
            let _ = std::fs::write(&path, serde_json::to_string_pretty(&json).unwrap_or_default());
            println!(
                "perf_compare[{tag}]: samples={} p50={p50:.3}ms p95={p95:.3}ms max={max:.3}ms voices={voices}/{peak_voices} fire_emitters={fire_em} smoke={smoke_p} spray={spray_p} lights={fire_l} crew_meshes={crew_m}",
                sorted.len()
            );
            check(c, !sorted.is_empty(), format!("perf_compare[{tag}] recorded {} samples", sorted.len()));
            return true;
        }
        false
    }));
}
