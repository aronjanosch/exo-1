//! Crew trial (#339, #345): the approach driven through `Controls`, headless. Measures the
//! uncoupled stop, A on the linked reactor, a power cut and its return, the first burn after a
//! coast, minutes of routine cycles, B in its three plans, and a retry with stale input.
//! Prints one comparison row per run (`ROW ...`). Asserts only what breaks the game: lost braking
//! that does not come back, a stale zero, nuisance cuts or damage in routine flight, non-finite
//! values, a retry that keeps old state. Feel and tuning are left to the playtest.
use super::*;
use crate::crew_trial::run::{approach, RetryAsk};
use crate::crew_trial::{Constraint, CrewTrial, Phase, TrialPower, TrialSnapshot, TrialStart};
use crate::dev_area::reactor::ReactorSim;
use item_core::wire::{BreakerGroup, ReactorAsk};
use reactor_core::AlarmLevel;

fn snap(w: &World) -> TrialSnapshot {
    w.resource::<TrialSnapshot>().clone()
}

fn room_state(w: &World) -> (f64, f64, f64, f64, AlarmLevel) {
    let room = &w.resource::<ReactorSim>().room;
    (room.junction().condition().value(), room.pump().condition().value(), room.pump().tank(), room.reactor().temperature(), room.level())
}

fn ask(w: &mut World, a: ReactorAsk) {
    w.resource_mut::<crate::items::Items>().ask_reactor(a);
}

/// Asks the trial for a fresh attempt and waits for it.
fn restart(name: &'static str, start: TrialStart, linked: bool) -> Step {
    Box::new(move |w, c| {
        if c.t == 0.0 {
            begin(w, c, name);
            c.v.insert("gen0", w.resource::<CrewTrial>().generation as f64);
            *w.resource_mut::<RetryAsk>() = RetryAsk { pending: true, start: Some(start) };
            w.resource_mut::<TrialPower>().linked = linked;
            return false;
        }
        let g = w.resource::<CrewTrial>().generation as f64;
        if g > c.v["gen0"] && w.resource::<TrialSnapshot>().generation as f64 == g {
            let s = snap(w);
            let (j, p, tank, temp, _) = room_state(w);
            for (k, v) in [("j0", j), ("p0", p), ("tank0", tank), ("peak", temp), ("cut_ticks", 0.0), ("cut_onsets", 0.0), ("shed_ticks", 0.0), ("limited_ticks", 0.0), ("alarm", 0.0), ("actions", 0.0), ("min_f", 1.0)] {
                c.v.insert(k, v);
            }
            c.v.insert("x0", s.signed_range);
            end(w, c, format!("attempt {} ({start:?}), range {:.0} m, speed {:.1} m/s", g, s.signed_range, s.speed));
            return true;
        }
        if c.t > 5.0 {
            check(c, false, format!("{name}: the retry did not start a new attempt"));
            return true;
        }
        false
    })
}

/// Per-tick bookkeeping for the comparison row.
fn track(w: &mut World, c: &mut Ctx) {
    let s = snap(w);
    let (_, _, _, temp, level) = room_state(w);
    let cut = s.constraint == Constraint::Cut;
    if cut && c.v.get("was_cut").copied().unwrap_or(0.0) == 0.0 {
        *c.v.get_mut("cut_onsets").unwrap() += 1.0;
    }
    c.v.insert("was_cut", cut as u8 as f64);
    *c.v.get_mut("cut_ticks").unwrap() += cut as u8 as f64;
    *c.v.get_mut("shed_ticks").unwrap() += s.shed as u8 as f64;
    *c.v.get_mut("limited_ticks").unwrap() += (s.constraint == Constraint::Limited) as u8 as f64;
    let peak = c.v["peak"].max(temp);
    c.v.insert("peak", peak);
    let a = c.v["alarm"].max(match level {
        AlarmLevel::None => 0.0,
        AlarmLevel::Warn => 1.0,
        AlarmLevel::Danger => 2.0,
    });
    c.v.insert("alarm", a);
    let mf = c.v["min_f"].min(s.power_fraction);
    c.v.insert("min_f", mf);
    for v in [s.signed_range, s.closing_speed, s.distance, s.speed, s.temperature, s.temperature_trend, s.power_fraction, s.requested_kw, s.delivered_kw, s.flow, s.tank] {
        if !v.is_finite() {
            check(c, false, format!("{}: non-finite snapshot value", c.phase));
        }
    }
}

/// Firm brake (X) from the current glide until the ship rests; records the stopping distance.
fn brake_to_rest(name: &'static str, limit: f64) -> Step {
    Box::new(move |w, c| {
        if c.t == 0.0 {
            begin(w, c, name);
            keys(w, &[KeyCode::KeyX], true);
            c.v.insert("brake_from", snap(w).signed_range);
            c.v.insert("brake_speed", ship_vel(w).length());
            *c.v.get_mut("actions").unwrap() += 1.0;
        }
        track(w, c);
        let v = ship_vel(w).length();
        if v < 0.3 || c.t >= limit {
            keys(w, &[KeyCode::KeyX], false);
            let d = c.v["brake_from"] - snap(w).signed_range;
            c.v.insert("stop_d", d);
            c.v.insert("stop_t", c.t);
            check(c, v < 0.3, format!("{name}: rest after {:.2} s over {d:.1} m from {:.1} m/s (speed now {v:.2})", c.t, c.v["brake_speed"]));
            end(w, c, format!("stopping distance {d:.1} m in {:.2} s", c.t));
            return true;
        }
        false
    })
}

/// Glide until the measured stopping distance (plus a small reserve) is left, then brake.
fn glide_to_brake_point(name: &'static str, reserve: f64) -> Step {
    Box::new(move |w, c| {
        if c.t == 0.0 {
            begin(w, c, name);
        }
        track(w, c);
        let s = snap(w);
        let at = c.v.get("ref_stop").copied().unwrap_or(approach::STOP_DISTANCE) + reserve;
        if s.signed_range <= at || c.t > 60.0 {
            end(w, c, format!("brake point {:.0} m before the marker after {:.1} s", s.signed_range, c.t));
            return true;
        }
        false
    })
}

/// After the stop: wait for the result (in the goal for 3 s).
fn await_result(name: &'static str, row: &'static str) -> Step {
    Box::new(move |w, c| {
        if c.t == 0.0 {
            begin(w, c, name);
        }
        track(w, c);
        let s = snap(w);
        let done = matches!(s.phase, Phase::Done { .. });
        if done || c.t > approach::GOAL_HOLD_S + 3.0 {
            let (j, p, tank, _, _) = room_state(w);
            let outcome = match s.phase {
                Phase::Done { recovered: false } => "first pass",
                Phase::Done { recovered: true } => "recovery",
                _ if s.signed_range > approach::GOAL_RADIUS => "short",
                _ => "not settled",
            };
            check(c, done, format!("{row}: {outcome}, closest {:.1} m", s.closest));
            let line = format!(
                "ROW {row} | stop {:.1} m | cuts {} ({:.2} s) shed {:.2} s limited {:.2} s min f {:.2} | peak {:.1} | tank used {:.1} | junction {:+.1} pump {:+.1} | alarm {} | actions {} | {outcome}, closest {:.1} m",
                c.v.get("stop_d").copied().unwrap_or(f64::NAN),
                c.v["cut_onsets"],
                c.v["cut_ticks"] / 60.0,
                c.v["shed_ticks"] / 60.0,
                c.v["limited_ticks"] / 60.0,
                c.v["min_f"],
                c.v["peak"],
                c.v["tank0"] - tank,
                j - c.v["j0"],
                p - c.v["p0"],
                ["none", "warn", "danger"][c.v["alarm"] as usize],
                c.v["actions"],
                s.closest
            );
            println!("{line}");
            c.report.push(line);
            end(w, c, String::new());
            return true;
        }
        false
    })
}

fn approach_run(steps: &mut Vec<Step>, row: &'static str, start: TrialStart, prep: Option<Step>) {
    steps.push(restart(row, start, true));
    if let Some(p) = prep {
        steps.push(p);
    }
    steps.push(glide_to_brake_point("glide", 20.0));
    steps.push(brake_to_rest("brake", 20.0));
    steps.push(await_result("result", row));
}

pub(super) fn crew_approach_steps(s: &mut Vec<Step>, out_dir: &std::path::Path, windowed: bool) {
    // The rig seats the pilot at the helm for every attempt.
    s.push(Box::new(|w, c| {
        let seated = w.resource::<CrewTrial>().generation >= 1 && with_player(w, |p| p.seated);
        if seated || c.t > 5.0 {
            check(c, seated, "the pilot starts seated at the helm".into());
            return true;
        }
        false
    }));

    // Uncoupled: the same ship at full authority, brake at once from the approach speed.
    s.push(restart("uncoupled", TrialStart::Healthy, false));
    s.push(brake_to_rest("uncoupled brake", 20.0));
    s.push(Box::new(|w, c| {
        c.v.insert("uncoupled_stop", c.v["stop_d"]);
        let line = format!("ROW uncoupled | stop {:.1} m in {:.2} s", c.v["stop_d"], c.v["stop_t"]);
        println!("{line}");
        c.report.push(line);
        w.resource_mut::<TrialPower>().linked = true;
        true
    }));

    // A, linked: the same brake at once on the healthy reactor; this stop is the reference.
    s.push(restart("A linked stop", TrialStart::Healthy, true));
    s.push(brake_to_rest("A linked brake", 20.0));
    s.push(Box::new(|_, c| {
        let (u, l) = (c.v["uncoupled_stop"], c.v["stop_d"]);
        c.v.insert("ref_stop", l);
        let line = format!("ROW A stop at once | stop {l:.1} m ({:+.1} m vs uncoupled) | cuts {} shed {:.2} s min f {:.2} | peak {:.1}", l - u, c.v["cut_onsets"], c.v["shed_ticks"] / 60.0, c.v["min_f"], c.v["peak"]);
        println!("{line}");
        c.report.push(line);
        check(c, c.v["cut_onsets"] == 0.0, format!("A linked: no hard cut in a full brake ({} onsets)", c.v["cut_onsets"]));
        true
    }));

    // A: the approach with a late brake, nobody at the panel.
    let dir = out_dir.to_path_buf();
    s.push(restart("A solo", TrialStart::Healthy, true));
    s.push(Box::new(move |w, c| {
        shot(w, c, &dir, windowed, "pilot-approach-start");
        true
    }));
    s.push(glide_to_brake_point("glide", 20.0));
    s.push(brake_to_rest("brake", 20.0));
    let dir = out_dir.to_path_buf();
    s.push(Box::new(move |w, c| {
        shot(w, c, &dir, windowed, "pilot-stopped");
        true
    }));
    s.push(await_result("result", "A solo"));

    // A power cut takes real braking, its return gives it back.
    s.push(restart("cut", TrialStart::Healthy, true));
    s.push(Box::new(|w, c| {
        if c.t == 0.0 {
            begin(w, c, "brake with the engines cut");
            ask(w, ReactorAsk::SetBreaker(BreakerGroup::Engines, false));
            keys(w, &[KeyCode::KeyX], true);
            c.v.insert("v_cut0", ship_vel(w).length());
        }
        track(w, c);
        if c.t >= 2.0 {
            let v = ship_vel(w).length();
            let lost = c.v["v_cut0"] - v;
            check(c, lost < 1.0, format!("cut: 2 s of firm brake without engine power lose {lost:.2} m/s (gravity compensation off too)"));
            check(c, snap(w).constraint == Constraint::Cut, "cut: the snapshot names the cut".into());
            ask(w, ReactorAsk::SetBreaker(BreakerGroup::Engines, true));
            c.v.insert("v_back0", v);
            end(w, c, format!("speed {v:.1} m/s"));
            return true;
        }
        false
    }));
    s.push(Box::new(|w, c| {
        track(w, c);
        let v = ship_vel(w).length();
        if c.v["v_back0"] - v > 20.0 || c.t > 5.0 {
            check(c, c.v["v_back0"] - v > 20.0, format!("restored: braking resumes, {:.1} m/s lost {:.2} s after the breaker closed", c.v["v_back0"] - v, c.t));
            keys(w, &[KeyCode::KeyX], false);
            return true;
        }
        false
    }));

    // No permanent zero after idle: a long coast, then the first burn brakes.
    s.push(restart("coast then burn", TrialStart::Healthy, true));
    s.push(wait(12.0));
    s.push(Box::new(|w, c| {
        if c.t == 0.0 {
            keys(w, &[KeyCode::KeyX], true);
            c.v.insert("v0", ship_vel(w).length());
        }
        let lost = c.v["v0"] - ship_vel(w).length();
        if lost > 10.0 || c.t > 3.0 {
            keys(w, &[KeyCode::KeyX], false);
            check(c, lost > 10.0, format!("first burn after 12 s of coast: {lost:.1} m/s off in {:.2} s", c.t));
            return true;
        }
        false
    }));

    // Routine flight for minutes, coupled: acceleration, full brake, reversal, boost, coast.
    s.push(restart("routine", TrialStart::Healthy, true));
    s.push(Box::new(|w, c| {
        if c.t == 0.0 {
            begin(w, c, "routine cycles, 180 s");
            with_ship(w, |s| {
                s.sc.modes.coupled = true;
                s.sc.modes.coupling = 1.0;
            });
        }
        track(w, c);
        let ph = c.t % 20.0;
        keys(w, &[KeyCode::KeyW], ph < 4.0);
        keys(w, &[KeyCode::KeyX], (4.0..6.5).contains(&ph));
        keys(w, &[KeyCode::KeyS], (6.5..9.0).contains(&ph));
        keys(w, &[KeyCode::KeyW, KeyCode::ShiftLeft], (10.0..12.0).contains(&ph));
        keys(w, &[KeyCode::KeyD], (14.0..15.0).contains(&ph) || (16.0..16.5).contains(&ph));
        if c.t >= 180.0 {
            keys(w, &[KeyCode::KeyW, KeyCode::KeyX, KeyCode::KeyS, KeyCode::ShiftLeft, KeyCode::KeyD], false);
            let (j, p, tank, _, _) = room_state(w);
            let line = format!(
                "ROW A routine 180 s | cuts {} ({:.2} s) shed {:.2} s limited {:.2} s min f {:.2} | peak {:.1} | tank used {:.1} | junction {:+.1} pump {:+.1} | alarm {}",
                c.v["cut_onsets"],
                c.v["cut_ticks"] / 60.0,
                c.v["shed_ticks"] / 60.0,
                c.v["limited_ticks"] / 60.0,
                c.v["min_f"],
                c.v["peak"],
                c.v["tank0"] - tank,
                j - c.v["j0"],
                p - c.v["p0"],
                ["none", "warn", "danger"][c.v["alarm"] as usize]
            );
            println!("{line}");
            c.report.push(line);
            check(c, c.v["cut_onsets"] == 0.0, "routine: no hard cut".into());
            check(c, j - c.v["j0"] > -1.0, format!("routine: junction box undamaged ({:+.1})", j - c.v["j0"]));
            check(c, c.v["alarm"] < 2.0, "routine: no danger alarm".into());
            end(w, c, String::new());
            return true;
        }
        false
    }));

    // B: the worn pump, three plans at the same approach.
    s.push(restart("B check", TrialStart::Worn, true));
    s.push(Box::new(|w, c| {
        let room = &w.resource::<ReactorSim>().room;
        let (ok, stream, cond) = (room.ecool_allowed(), room.stream(), room.pump().condition().value());
        check(c, ok && stream < 0.9 && room.pump().condition().functioning(), format!("B: worn pump works (condition {cond:.0}), stream {stream:.2}, E-COOL allowed {ok}"));
        true
    }));
    approach_run(s, "B unattended", TrialStart::Worn, None);
    approach_run(
        s,
        "B E-COOL first",
        TrialStart::Worn,
        Some(Box::new(|w, c| {
            if c.t == 0.0 {
                c.v.insert("tank_e0", room_state(w).2);
                ask(w, ReactorAsk::EmergencyCool);
                ask(w, ReactorAsk::EmergencyCool);
                *c.v.get_mut("actions").unwrap() += 1.0;
            }
            if c.t >= 0.5 {
                let spent = c.v["tank_e0"] - room_state(w).2;
                check(c, (24.0..27.0).contains(&spent), format!("E-COOL: one charge of the tank ({spent:.1} points for two presses)"));
                return true;
            }
            false
        })),
    );
    approach_run(
        s,
        "B repair first",
        TrialStart::Worn,
        // Stand-in for the engineer's hold repair at the pump (#343 drives the real one).
        Some(Box::new(|w, c| {
            w.resource_mut::<ReactorSim>().room.pump_mut().condition_mut().set_value(100.0);
            *c.v.get_mut("actions").unwrap() += 1.0;
            true
        })),
    );

    // A retry drops queued controls and old state.
    s.push(restart("stale", TrialStart::Healthy, true));
    s.push(Box::new(|w, c| {
        ask(w, ReactorAsk::SetPumpMode(item_core::wire::PumpMode::Off));
        ask(w, ReactorAsk::Reset);
        *w.resource_mut::<RetryAsk>() = RetryAsk { pending: true, start: Some(TrialStart::Healthy) };
        c.v.insert("gen_s", w.resource::<CrewTrial>().generation as f64);
        true
    }));
    s.push(wait(1.0));
    s.push(Box::new(|w, c| {
        let room = &w.resource::<ReactorSim>().room;
        let g = w.resource::<CrewTrial>().generation as f64;
        let mode = room.pump().mode();
        check(c, g > c.v["gen_s"] && mode == reactor_core::engine_room::PumpMode::High, format!("retry: a new attempt, the queued pump-off ask dropped (pump {mode:?})"));
        let s = snap(w);
        check(c, s.phase == Phase::Approach && s.closest > 1000.0, format!("retry: the result starts over (closest {:.0} m)", s.closest));
        true
    }));
}
