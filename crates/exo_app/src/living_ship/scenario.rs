//! Scripted scenarios for the Living Ship opt-in trial (#364).
//! Expanded after lanes #359–#363 land.

use crate::living_ship::contract::{LivingShipMode, LivingShipResetRequest, LivingShipTrial, PumpControlState};
use crate::scenario::{begin, check, end, wait, Step};
use bevy::prelude::*;
use std::path::Path;

pub fn steps(name: &str, s: &mut Vec<Step>, _out_dir: &Path, _windowed: bool) {
    let mode = match name {
        "living_ship_stalled" => LivingShipMode::Stalled,
        "living_ship_fire" => LivingShipMode::Fire,
        "living_ship_playback" => LivingShipMode::Playback,
        _ => LivingShipMode::Calm,
    };

    s.push(Box::new(move |w, c| {
        if c.t == 0.0 {
            begin(w, c, "living_ship_kickoff_contract");
            w.write_message(LivingShipResetRequest {
                next_mode: Some(mode),
                input_source: Some(crate::living_ship::InputSource::ScriptedControls),
                seed: None,
                reason: "scenario_start".into(),
            });
        }
        c.t >= 0.5
    }));

    s.push(wait(0.2));
    s.push(Box::new(move |w, c| {
        let trial = w.resource::<LivingShipTrial>().clone();
        let pump = w.resource::<PumpControlState>().clone();
        check(
            c,
            trial.initialized && trial.run.mode == mode,
            format!("living_ship initialized in mode {}", mode.as_str()),
        );
        check(
            c,
            pump.actual_flow.is_finite() && pump.needle_flow.is_finite(),
            format!("pump flow finite (actual={:.3}, needle={:.3})", pump.actual_flow, pump.needle_flow),
        );
        end(w, c, format!("run_id={} mode={}", trial.run.run_id, trial.run.mode.as_str()));
        true
    }));
}
