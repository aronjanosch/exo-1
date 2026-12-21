use super::*;
use crate::engine_room::{Input, PumpMode, RoomEvent};
use crate::grid::Group;
use crate::reactor::ReactorEvent;

fn tuning() -> Tuning {
    Tuning::shipped()
}

// ---------- trace harness (measurements; run `-- --ignored --nocapture`) ----------

#[derive(Copy, Clone, Debug)]
struct Row {
    t: f64,
    u: f64,
    req: f64,
    del: f64,
    frac: f64,
    cut: Option<Cut>,
    output: f64,
    load: f64,
    overvolt: bool,
    temp: f64,
    temp_hi: f64,
    heat_allowed_hi: f64,
    fission: f64,
    turbine: f64,
    junction: f64,
    pump: f64,
    reactor: f64,
    tank: f64,
    flow: f64,
    ecool: bool,
    ecool_cd: f64,
    fire: bool,
    melt: bool,
}

#[derive(Default, Debug, Clone, Copy)]
struct Events {
    device: u32,
    fire: u32,
    sparks: u32,
    melt: u32,
}

struct Run {
    rows: Vec<Row>,
    ev: Events,
}

fn step_row(room: &mut EngineRoom, t: f64, u: f64, down: Slew, ev: &mut Events) -> Row {
    feed_slewed(room, u, down);
    let (mut fire, mut melt) = (false, false);
    for e in room.step(TICK_S, Input::auto()) {
        match e {
            RoomEvent::Device { .. } | RoomEvent::Reactor(ReactorEvent::Device(_)) => ev.device += 1,
            RoomEvent::Fire { .. } | RoomEvent::Reactor(ReactorEvent::Fire { .. }) => {
                ev.fire += 1;
                fire = true;
            }
            RoomEvent::Sparks(_) => ev.sparks += 1,
            RoomEvent::Reactor(ReactorEvent::Implosion) => {
                ev.melt += 1;
                melt = true;
            }
            _ => {}
        }
    }
    let s = supply(room);
    let b = room.reactor().bands();
    Row {
        t,
        u,
        req: s.requested_kw,
        del: s.delivered_kw,
        frac: s.fraction,
        cut: s.cut,
        output: room.reactor().output_kw(),
        load: room.main_load_kw(),
        overvolt: room.junction(0).overvolted(),
        temp: room.reactor().heat(),
        temp_hi: b.heat_optimal.hi,
        heat_allowed_hi: b.heat_allowed.hi,
        fission: room.reactor().injection(),
        turbine: room.reactor().converter(),
        junction: room.junction(0).condition().value(),
        pump: room.pump().condition().value(),
        reactor: room.reactor().condition().value(),
        tank: room.pump().tank(),
        flow: room.flow(),
        ecool: room.ecool_active(),
        ecool_cd: room.ecool_ready_in_s(),
        fire,
        melt,
    }
}

/// Runs `us` (one effort per tick); `hook(tick, room)` runs before each tick's feed (a repair or a press).
fn run_with(room: &mut EngineRoom, us: &[f64], down: Slew, mut hook: impl FnMut(usize, &mut EngineRoom)) -> Run {
    let mut ev = Events::default();
    let mut rows = Vec::with_capacity(us.len());
    for (i, &u) in us.iter().enumerate() {
        hook(i, room);
        rows.push(step_row(room, i as f64 * TICK_S, u, down, &mut ev));
    }
    Run { rows, ev }
}

fn run(room: &mut EngineRoom, us: &[f64]) -> Run {
    run_with(room, us, TRIAL_SLEW, |_, _| {})
}

fn n(s: f64) -> usize {
    (s / TICK_S).round() as usize
}

/// A profile from segments `(seconds, u)`.
fn prof(segs: &[(f64, f64)]) -> Vec<f64> {
    segs.iter().flat_map(|&(s, u)| std::iter::repeat_n(u, n(s))).collect()
}

fn pulses(on: f64, off: f64, count: usize, u: f64) -> Vec<(f64, f64)> {
    (0..count).flat_map(|_| [(on, u), (off, 0.0)]).collect()
}

fn cat(parts: Vec<Vec<f64>>) -> Vec<f64> {
    parts.into_iter().flatten().collect()
}

fn profiles() -> Vec<(&'static str, Vec<f64>)> {
    let mut rep: Vec<(f64, f64)> = Vec::new();
    for _ in 0..4 {
        rep.extend([(15.0, 0.0), (20.0, 1.0), (10.0, 0.0), (6.0, 0.5), (4.0, 0.0)]);
        rep.extend(pulses(0.5, 1.5, 6, 1.0));
        rep.extend(pulses(2.0, 2.0, 4, 1.0));
    }
    vec![
        ("idle", prof(&[(120.0, 0.0)])),
        ("step+hold+release", prof(&[(20.0, 0.0), (30.0, 1.0), (40.0, 0.0)])),
        ("step half", prof(&[(20.0, 0.0), (30.0, 0.5), (40.0, 0.0)])),
        ("reverse 1>0.5s>1", prof(&[(20.0, 0.0), (15.0, 1.0), (0.5, 0.0), (15.0, 1.0), (40.0, 0.0)])),
        ("reverse 1>1 (no dip)", prof(&[(20.0, 0.0), (30.0, 1.0), (40.0, 0.0)])),
        ("pulses 0.5/1.5 x10", prof(&[(20.0, 0.0)].into_iter().chain(pulses(0.5, 1.5, 10, 1.0)).chain([(30.0, 0.0)]).collect::<Vec<_>>())),
        ("pulses 2/2 x10", prof(&[(20.0, 0.0)].into_iter().chain(pulses(2.0, 2.0, 10, 1.0)).chain([(30.0, 0.0)]).collect::<Vec<_>>())),
        ("repetition 5 min", cat(vec![prof(&[(20.0, 0.0)]), prof(&rep), prof(&[(20.0, 0.0)])])),
    ]
}

#[derive(Debug, Default)]
struct Sum {
    secs: f64,
    min_frac: f64,
    t_lt99: f64,
    t_lt90: f64,
    max_pass: f64,
    t_overvolt: f64,
    d_junction: f64,
    d_pump: f64,
    d_reactor: f64,
    t_min: f64,
    t_max: f64,
    t_above_band: f64,
    t_above_allowed: f64,
    cuts: usize,
    hard_cuts: usize,
}

fn summarize(r: &Run) -> Sum {
    let first = r.rows[0];
    let last = *r.rows.last().unwrap();
    let mut s = Sum { secs: r.rows.len() as f64 * TICK_S, min_frac: 1.0, t_min: f64::MAX, t_max: f64::MIN, ..Default::default() };
    for w in &r.rows {
        s.min_frac = s.min_frac.min(w.frac);
        if w.frac < 0.99 {
            s.t_lt99 += TICK_S;
        }
        if w.frac < 0.90 {
            s.t_lt90 += TICK_S;
        }
        // The junction box's pass before distribution: supply over load.
        let pass = if w.load > 0.0 { w.output / w.load } else { 0.0 };
        s.max_pass = s.max_pass.max(pass);
        if w.overvolt {
            s.t_overvolt += TICK_S;
        }
        s.t_min = s.t_min.min(w.temp);
        s.t_max = s.t_max.max(w.temp);
        if w.temp > w.temp_hi {
            s.t_above_band += TICK_S;
        }
        if w.temp > w.heat_allowed_hi {
            s.t_above_allowed += TICK_S;
        }
        if let Some(c) = w.cut {
            s.cuts += 1;
            if c != Cut::Shed {
                s.hard_cuts += 1;
            }
        }
    }
    s.d_junction = last.junction - first.junction;
    s.d_pump = last.pump - first.pump;
    s.d_reactor = last.reactor - first.reactor;
    s
}


fn header() {
    println!("{:<22} {:>4} {:>6} {:>6} {:>6} {:>5} {:>5} {:>6} {:>6} {:>5} {:>5} {:>5} {:>5} {:>5} {:>5} {:>4}", "profile", "s", "minf", "t<.99", "t<.9", "pass^", "tOV", "dJunc", "dPump", "Tmin", "Tmax", "t>opt", "t>all", "shed", "hard", "evt");
}

fn line(name: &str, r: &Run) {
    let s = summarize(r);
    println!(
        "{:<22} {:>4.0} {:>6.3} {:>6.2} {:>6.2} {:>5.2} {:>5.2} {:>6.2} {:>6.2} {:>5.1} {:>5.1} {:>5.1} {:>5.1} {:>5.2} {:>5} {:>4}",
        name, s.secs, s.min_frac, s.t_lt99, s.t_lt90, s.max_pass, s.t_overvolt, s.d_junction, s.d_pump, s.t_min, s.t_max, s.t_above_band, s.t_above_allowed, (s.cuts - s.hard_cuts) as f64 * TICK_S, s.hard_cuts, r.ev.device + r.ev.fire + r.ev.melt
    );
}

const SEED: u64 = 7;

fn detail(name: &str, r: &Run, from: f64, to: f64, every: f64) {
    println!("-- {name} detail t={from}..{to}");
    println!("{:>6} {:>4} {:>6} {:>6} {:>6} {:>6} {:>6} {:>6} {:>6} {:>6}", "t", "u", "req", "del", "frac", "out", "pass", "temp", "turb", "fiss");
    let mut next = from;
    for w in &r.rows {
        if w.t >= next && w.t <= to {
            let pass = if w.load > 0.0 { w.output / w.load } else { 0.0 };
            println!("{:>6.2} {:>4.1} {:>6.0} {:>6.0} {:>6.3} {:>6.0} {:>6.2} {:>6.1} {:>6.1} {:>6.1}", w.t, w.u, w.req, w.del, w.frac, w.output, pass, w.temp, w.turbine, w.fission);
            next += every;
        }
    }
}

fn extra_profiles() -> Vec<(&'static str, Vec<f64>)> {
    vec![
        ("hold 60 s full", prof(&[(20.0, 0.0), (60.0, 1.0), (40.0, 0.0)])),
        ("approach 15/30/15", prof(&[(20.0, 0.0), (15.0, 1.0), (30.0, 0.0), (15.0, 1.0), (40.0, 0.0)])),
    ]
}

fn all_profiles() -> Vec<(&'static str, Vec<f64>)> {
    let mut p = profiles();
    p.extend(extra_profiles());
    p
}

fn healthy_unmodified(t: &Tuning) -> EngineRoom {
    trial_room_with(t, TrialFixture::Healthy, SEED)
}

// ---------- traces (run with `-- --ignored --nocapture`) ----------

#[test]
#[ignore = "trace: the unmodified room (file tuning, demand at once), healthy"]
fn trace_1_unmodified() {
    let t = tuning();
    println!("UNMODIFIED room (reactor.json as is, no slew), healthy pump, seed {SEED}, dt {TICK_S}");
    header();
    for (name, us) in all_profiles() {
        let mut room = healthy_unmodified(&t);
        let r = run_with(&mut room, &us, Slew::NONE, |_, _| {});
        line(name, &r);
        if name == "step+hold+release" {
            detail(name, &r, 19.5, 32.0, 1.0);
            detail(name, &r, 49.5, 62.0, 1.0);
        }
    }
}

#[test]
#[ignore = "trace: the trial room, healthy, against equal-duration idle"]
fn trace_2_trial_healthy() {
    let t = tuning();
    println!("TRIAL room (healthy), seed {SEED}, dt {TICK_S}");
    header();
    for (name, us) in all_profiles() {
        let mut room = trial_room(&t, TrialFixture::Healthy, SEED);
        let r = run(&mut room, &us);
        line(name, &r);
        let mut room = trial_room(&t, TrialFixture::Healthy, SEED);
        let idle = run(&mut room, &vec![0.0; us.len()]);
        line("  same-length idle", &idle);
        if name == "step+hold+release" {
            detail(name, &r, 19.9, 24.0, 0.25);
            detail(name, &r, 49.9, 56.0, 0.5);
        }
    }
}

/// kW·s the grid could not give the engines (up edge) and the reactor gave beyond the load (release),
/// over one full step, hold and release, healthy trial room.
#[test]
#[ignore = "trace: deficit and surplus integrals in kW·s"]
fn trace_3_edge_energy() {
    let t = tuning();
    for (label, slew) in [("trial slew", TRIAL_SLEW), ("no slew", Slew::NONE)] {
        let us = prof(&[(20.0, 0.0), (30.0, 1.0), (40.0, 0.0)]);
        let mut room = trial_room(&t, TrialFixture::Healthy, SEED);
        let r = run_with(&mut room, &us, slew, |_, _| {});
        let (mut deficit, mut surplus, mut ws) = (0.0, 0.0, 0.0);
        let (mut t50, mut t90, mut first_cut) = (None, None, None);
        for w in &r.rows {
            let d = (w.req - w.del).max(0.0);
            if w.t < 50.0 {
                deficit += d * TICK_S;
                if w.t >= 20.0 {
                    if t50.is_none() && w.frac >= 0.5 {
                        t50 = Some(w.t - 20.0);
                    }
                    if t90.is_none() && w.frac >= 0.9 {
                        t90 = Some(w.t - 20.0);
                    }
                    if first_cut.is_none() && w.cut.is_none() && w.frac > 0.0 {
                        first_cut = Some(w.t - 20.0);
                    }
                }
            } else {
                surplus += (w.output - w.load).max(0.0) * TICK_S;
                if w.output > 2.0 * w.load {
                    ws += (w.output - 2.0 * w.load) * TICK_S;
                }
            }
        }
        println!("{label}: engine deficit after the step {deficit:.0} kW*s, reactor surplus above the load after the release {surplus:.0} kW*s (above 2x load: {ws:.0} kW*s), fraction >= 0.5 after {t50:?} s, >= 0.9 after {t90:?} s, first thrust after {first_cut:?} s");
    }
}

fn approach_cycles() -> Vec<f64> {
    let mut segs = vec![(20.0, 0.0)];
    for _ in 0..6 {
        segs.extend([(15.0, 1.0), (20.0, 0.0), (15.0, 1.0), (25.0, 0.0)]);
    }
    prof(&segs)
}

#[derive(Default, Debug)]
struct Consequence {
    temp_above_band: Option<f64>,
    temp_above_allowed: Option<f64>,
    frac_below_90_while_burning: Option<f64>,
    pump_broken: Option<f64>,
    fire: Option<f64>,
    melt: Option<f64>,
}

fn consequences(r: &Run) -> Consequence {
    let mut c = Consequence::default();
    for w in &r.rows {
        let at = Some(w.t);
        if c.temp_above_band.is_none() && w.temp > w.temp_hi {
            c.temp_above_band = at;
        }
        if c.temp_above_allowed.is_none() && w.temp > w.heat_allowed_hi {
            c.temp_above_allowed = at;
        }
        // Only after the first 2 s of a burn: the spool lag is in every run.
        if c.frac_below_90_while_burning.is_none() && w.u > 0.0 && w.frac < 0.9 && w.t > 25.0 && w.flow >= 0.0 {
            c.frac_below_90_while_burning = at;
        }
        if c.pump_broken.is_none() && w.pump < 20.0 {
            c.pump_broken = at;
        }
        if c.fire.is_none() && w.fire {
            c.fire = at;
        }
        if c.melt.is_none() && w.melt {
            c.melt = at;
        }
    }
    c
}

fn worn_log(name: &str, r: &Run) {
    println!("-- {name}");
    println!("{:>5} {:>4} {:>6} {:>5} {:>6} {:>6} {:>5} {:>5} {:>6} {:>5}", "t", "u", "temp", "band", "frac", "cooling", "tank", "pump", "ecoolcd", "ecool");
    let mut next = 0.0;
    for w in &r.rows {
        if w.t >= next {
            // cooling in degrees of target: cooling_max (40) times the flow, plus E-COOL's strength while active
            let cooling = 40.0 * w.flow + if w.ecool { 60.0 } else { 0.0 };
            println!("{:>5.0} {:>4.1} {:>6.1} {:>5} {:>6.3} {:>6.1} {:>5.1} {:>5.1} {:>6.1} {:>5}", w.t, w.u, w.temp, if w.temp > w.heat_allowed_hi { "ALARM" } else if w.temp > w.temp_hi { "high" } else { "ok" }, w.frac, cooling, w.tank, w.pump, w.ecool_cd, w.ecool);
            next += 30.0;
        }
    }
    println!("   consequences: {:?}", consequences(r));
}

const REPAIR_TO: f64 = 100.0;

#[test]
#[ignore = "trace: worn pump, same demand: unattended, immediate repair, E-COOL then repair"]
fn trace_4_worn() {
    let t = tuning();
    let us = approach_cycles();
    println!("approach demand: {} s, 6 x (15 s full, 20 s coast, 15 s full, 25 s coast) after 20 s idle", us.len() as f64 * TICK_S);
    header();
    // A: healthy reference at the same demand.
    let mut room = trial_room(&t, TrialFixture::Healthy, SEED);
    let r = run(&mut room, &us);
    line("healthy", &r);
    worn_log("healthy", &r);
    // U: unattended.
    let mut room = trial_room(&t, TrialFixture::Worn, SEED);
    println!("worn fixture: stream {:.3}, ecool_allowed {}, tank {:.0}", room.stream(), room.ecool_allowed(), room.pump().tank());
    let r = run(&mut room, &us);
    line("worn unattended", &r);
    worn_log("worn unattended", &r);
    // R: repair at t = 0 (the stand-in for a finished repair).
    let mut room = trial_room(&t, TrialFixture::Worn, SEED);
    let r = run_with(&mut room, &us, TRIAL_SLEW, |i, room| {
        if i == 0 {
            room.pump_mut().condition_mut().set_value(REPAIR_TO);
        }
    });
    line("worn, repair at 0", &r);
    // R2: repair when the pilot sees it, 60 s in.
    let mut room = trial_room(&t, TrialFixture::Worn, SEED);
    let r = run_with(&mut room, &us, TRIAL_SLEW, |i, room| {
        if i == n(60.0) {
            room.pump_mut().condition_mut().set_value(REPAIR_TO);
        }
    });
    line("worn, repair at 60 s", &r);
    // E: E-COOL at the first sign of heat (temperature above the optimal band minus 5), repair 30 s later.
    for (label, trigger, repair_after) in [("E-COOL at 60, repair +30", 60.0, 30.0), ("E-COOL at 55, repair +30", 55.0, 30.0)] {
        let mut room = trial_room(&t, TrialFixture::Worn, SEED);
        let mut pressed_at: Option<usize> = None;
        let mut pressed = 0;
        let r = run_with(&mut room, &us, TRIAL_SLEW, |i, room| {
            if pressed_at.is_none() && room.reactor().heat() > trigger && room.emergency_cool() {
                pressed_at = Some(i);
                pressed += 1;
            }
            if let Some(p) = pressed_at && i == p + n(repair_after) {
                room.pump_mut().condition_mut().set_value(REPAIR_TO);
            }
        });
        line(label, &r);
        println!("   pressed {pressed}x at {:?} s; tank after {:.1}", pressed_at.map(|p| p as f64 * TICK_S), r.rows.last().unwrap().tank);
        worn_log(label, &r);
    }
}

#[test]
#[ignore = "trace: how much the pump's condition matters, trial regulation and the file's Auto"]
fn trace_5_pump_sweep() {
    let t = tuning();
    let demands: [(&str, Vec<f64>); 2] = [("approach 470 s", approach_cycles()), ("hold full 300 s", prof(&[(20.0, 0.0), (300.0, 1.0), (30.0, 0.0)]))];
    for (regime, slew) in [("TRIAL (feed-forward Auto)", TRIAL_SLEW), ("FILE Auto, no slew", Slew::NONE)] {
        println!("== {regime}");
        println!("{:<16} {:>5} {:>6} {:>6} {:>6} {:>7} {:>6} {:>6} {:>6} {:>6} {:>6} {:>5}", "demand", "pump", "stream", "Tmin", "Tmax", "t>opt s", "t<.9 s", "fiss0", "tank", "dPump", "fire", "melt");
        for (dn, us) in &demands {
            for cond in [100.0, 79.0, 50.0, 25.0, 21.0] {
                let mut room = if slew == TRIAL_SLEW { trial_room(&t, TrialFixture::Healthy, SEED) } else { healthy_unmodified(&t) };
                room.pump_mut().condition_mut().set_value(cond);
                let stream = room.stream();
                let fiss0 = room.reactor().injection();
                let r = run_with(&mut room, us, slew, |_, _| {});
                let s = summarize(&r);
                let c = consequences(&r);
                println!("{:<16} {:>5.0} {:>6.3} {:>6.1} {:>6.1} {:>7.1} {:>6.1} {:>6.1} {:>6.1} {:>6.1} {:>6} {:>5}", dn, cond, stream, s.t_min, s.t_max, s.t_above_band, s.t_lt90, fiss0, r.rows.last().unwrap().tank, s.d_pump, c.fire.is_some(), c.melt.is_some());
            }
        }
    }
}

// ---------- behaviour tests ----------

fn finite_room(room: &EngineRoom) {
    let r = room.reactor();
    for v in [r.heat(), r.output_kw(), r.injection(), r.converter(), room.flow(), room.voltage(), room.pump().tank(), room.junction(0).condition().value(), room.pump().condition().value()] {
        assert!(v.is_finite(), "{v}");
    }
    let s = supply(room);
    for v in [s.fraction, s.requested_kw, s.delivered_kw] {
        assert!(v.is_finite(), "{s:?}");
    }
    assert!((0.0..=1.0).contains(&s.fraction), "{s:?}");
}

fn tick(room: &mut EngineRoom, u: f64) -> Supply {
    feed(room, u);
    let _ = room.step(TICK_S, Input::auto());
    finite_room(room);
    supply(room)
}

fn ticks(room: &mut EngineRoom, secs: f64, u: f64) -> Supply {
    let mut s = supply(room);
    for _ in 0..n(secs) {
        s = tick(room, u);
    }
    s
}

#[test]
fn trial_room_is_warm_stable_and_idle_is_ready() {
    let t = tuning();
    for fx in [TrialFixture::Healthy, TrialFixture::Worn] {
        let mut room = trial_room(&t, fx, SEED);
        assert!(room.reactor().power_on());
        assert!(!room.engine_wander());
        assert!(!room.aux_enabled());
        assert_eq!(room.pump().mode(), PumpMode::High);
        assert_eq!(room.pump().tank(), 100.0);
        let band = room.reactor().bands().heat_optimal;
        let mut worst: f64 = 0.0;
        for _ in 0..n(60.0) {
            let s = tick(&mut room, 0.0);
            assert_eq!(s.fraction, 1.0, "ready idle");
            assert_eq!(s.cut, None);
            assert_eq!(s.requested_kw, 0.0);
            assert!(band.contains(room.reactor().heat()), "temp {}", room.reactor().heat());
            worst = worst.max((room.reactor().output_kw() - room.main_load_kw()).abs());
        }
        assert!(worst < 1.0, "the reactor carries the 480 kW idle load, off by {worst}");
        assert!(room.reactor().condition().functioning() && room.junction(0).condition().functioning());
    }
}

#[test]
fn trial_tuning_leaves_the_files_values_alone() {
    let t = tuning();
    assert!(!t.reactor.auto_feed_forward, "the file's Auto has no feed-forward");
    let tt = trial_tuning(&t);
    assert!(tt.reactor.auto_feed_forward);
    assert_eq!(tt.grid, t.grid, "demands, priorities and the engines' 0.5 minimum ratio");
    assert_eq!(tt.room.junction, t.room.junction);
    assert_eq!(tt.room.pump, t.room.pump);
    assert_eq!(tt.room.overvolt_ratio, t.room.overvolt_ratio);
    assert_eq!(tt.reactor.auto_injection_speed, t.reactor.auto_injection_speed);
    assert_eq!(tt.reactor.auto_converter_speed, t.reactor.auto_converter_speed);
}

#[test]
fn worn_fixture_works_is_repairable_and_may_use_ecool() {
    let t = tuning();
    let healthy = trial_room(&t, TrialFixture::Healthy, SEED);
    let mut worn = trial_room(&t, TrialFixture::Worn, SEED);
    let c = worn.pump().condition();
    assert!(c.functioning() && c.needs_repair(), "works and is eligible for repair");
    assert_eq!(c.value(), WORN_PUMP_CONDITION);
    assert!(worn.ecool_allowed());
    assert!(worn.stream() < healthy.stream() - 0.2, "worn {} healthy {}", worn.stream(), healthy.stream());
    assert!(worn.stream() > 0.0);
    // One press takes the charge once, a second press is refused and takes nothing.
    let tank = worn.pump().tank();
    assert!(worn.emergency_cool());
    let after = worn.pump().tank();
    assert_eq!(tank - after, worn.tuning().ecool_tank_cost);
    assert!(!worn.emergency_cool());
    assert!(!worn.ecool_allowed());
    ticks(&mut worn, 5.0, 0.0);
    assert!(!worn.emergency_cool(), "still cooling down");
    // The tank only falls by what the pump uses, not by a second charge.
    assert!(worn.pump().tank() > after - 1.0, "tank {} after {}", worn.pump().tank(), after);
    assert!(worn.ecool_active());
}

#[test]
fn engines_conservation_and_finite_values_over_every_profile() {
    let t = tuning();
    for fx in [TrialFixture::Healthy, TrialFixture::Worn] {
        for (name, us) in all_profiles() {
            let mut room = trial_room(&t, fx, SEED);
            for (i, &u) in us.iter().enumerate() {
                feed(&mut room, u);
                let _ = room.step(TICK_S, Input::auto());
                finite_room(&room);
                let s = supply(&room);
                let delivered: f64 = Group::ALL.iter().map(|&g| room.grid().supply(g).delivered_kw).sum();
                assert!(delivered <= room.reactor().output_kw() + 1e-6, "{name} tick {i}: delivered {delivered} > output {}", room.reactor().output_kw());
                for g in Group::ALL {
                    let gs = room.grid().supply(g);
                    assert!(gs.delivered_kw <= gs.request_kw + 1e-6);
                }
                // Never free thrust. Under the Engine model (#386 integration) the thrust share is the
                // engine's own at JB-1's voltage, and its demand follows force^1.5, so the share is not
                // bounded by delivered/requested kW (u = 0.5 asks 35 % of full for 50 % thrust). What
                // holds: no kW to the engines while the pilot asks means no thrust, and never above the
                // breaker limit.
                assert!(s.fraction <= room.grid().limit(Group::Engines).clamp(0.0, 1.0) + 1e-9 && s.delivered_kw >= 0.0, "{name} tick {i}");
                if s.requested_kw > 0.0 && s.delivered_kw <= 0.0 {
                    assert_eq!(s.fraction, 0.0, "{name} tick {i}: thrust without power");
                }
            }
        }
    }
}

#[test]
fn a_real_cutoff_gives_zero_and_a_reason_and_restoration_resumes() {
    let t = tuning();
    // Engine breaker.
    let mut room = trial_room(&t, TrialFixture::Healthy, SEED);
    assert_eq!(ticks(&mut room, 1.0, 0.0).fraction, 1.0);
    room.set_breaker(Group::Engines, false);
    for u in [0.0, 1.0] {
        let s = ticks(&mut room, 1.0, u);
        assert_eq!((s.fraction, s.cut), (0.0, Some(Cut::Breaker)), "u {u}");
    }
    room.set_breaker(Group::Engines, true);
    let s = ticks(&mut room, 0.1, 0.0);
    assert_eq!((s.fraction, s.cut), (1.0, None), "restored at idle, ready for the next burn");
    // Junction box broken (a surge past its limit).
    let mut room = trial_room(&t, TrialFixture::Healthy, SEED);
    room.junction_mut(0).condition_mut().set_value(5.0);
    for u in [0.0, 1.0] {
        let s = ticks(&mut room, 1.0, u);
        assert_eq!((s.fraction, s.cut, s.delivered_kw), (0.0, Some(Cut::Junction), 0.0), "u {u}");
    }
    room.junction_mut(0).condition_mut().set_value(100.0);
    let s = ticks(&mut room, 0.1, 0.0);
    assert_eq!((s.fraction, s.cut), (1.0, None));
    // The reactor SCRAMmed: off, then restarted.
    let mut room = trial_room(&t, TrialFixture::Healthy, SEED);
    room.reactor_mut().scram();
    let s = ticks(&mut room, 2.0, 0.0);
    assert_eq!((s.fraction, s.cut), (0.0, Some(Cut::ReactorOff)), "{s:?}");
    let s = ticks(&mut room, 1.0, 1.0);
    assert_eq!((s.fraction, s.cut), (0.0, Some(Cut::ReactorOff)), "{s:?}");
    assert!(room.set_power(true));
    // The restart needs the warm-up time of the reactor; the cut goes once it delivers again.
    let mut back = None;
    for i in 0..n(400.0) {
        let s = tick(&mut room, 0.0);
        if s.cut.is_none() {
            back = Some(i as f64 * TICK_S);
            assert_eq!(s.fraction, 1.0);
            break;
        }
    }
    assert!(back.is_some(), "restored after a restart");
    // A melted core.
    let mut room = trial_room(&t, TrialFixture::Healthy, SEED);
    let _ = room.implode_now();
    let s = ticks(&mut room, 1.0, 0.0);
    assert_eq!((s.fraction, s.cut), (0.0, Some(Cut::ReactorBroken)), "{s:?}");
}

#[test]
fn the_first_burn_after_a_long_coast_is_not_blocked() {
    let t = tuning();
    for fx in [TrialFixture::Healthy, TrialFixture::Worn] {
        let mut room = trial_room(&t, fx, SEED);
        let s = ticks(&mut room, 180.0, 0.0);
        assert_eq!((s.fraction, s.cut), (1.0, None));
        // Full effort: the requested kW are the pilot's, from the very first tick.
        let first = tick(&mut room, 1.0);
        assert_eq!(first.requested_kw, room.engines_full_kw());
        let mut seen = 0.0_f64;
        for _ in 0..n(6.0) {
            seen = seen.max(tick(&mut room, 1.0).fraction);
        }
        assert!(seen > 0.99, "full authority within 6 s of the command, got {seen}");
    }
}

#[test]
fn a_stale_zero_does_not_survive_a_restored_supply() {
    let t = tuning();
    let mut room = trial_room(&t, TrialFixture::Healthy, SEED);
    room.set_breaker(Group::Engines, false);
    assert_eq!(ticks(&mut room, 1.0, 1.0).fraction, 0.0);
    room.set_breaker(Group::Engines, true);
    // Back at full effort at once: the supply is read from this step's grid, no memory of the zero.
    let mut best = 0.0_f64;
    for _ in 0..n(8.0) {
        best = best.max(tick(&mut room, 1.0).fraction);
    }
    assert!(best > 0.99, "{best}");
}

#[test]
fn bad_efforts_are_zero_or_clamped_and_demand_ignores_delivered_thrust() {
    let t = tuning();
    let mut room = trial_room(&t, TrialFixture::Healthy, SEED);
    for u in [f64::NAN, f64::INFINITY, f64::NEG_INFINITY, -3.0] {
        feed(&mut room, u);
        assert_eq!(room.drive_effort(), 0.0, "{u}");
    }
    feed(&mut room, 7.0);
    assert_eq!(room.drive_effort(), 1.0);
    assert!(room.engine_throttle() > 0.0);
    // Cut the supply while burning: the demand stays what the pilot asks for.
    room.set_breaker(Group::Engines, false);
    let s = ticks(&mut room, 1.0, 0.6);
    assert!((room.drive_effort() - 0.6).abs() < 1e-12);
    assert_eq!(s.fraction, 0.0);
    room.set_breaker(Group::Engines, true);
    let s = tick(&mut room, 0.6);
    assert!((s.requested_kw - 0.6 * room.engines_full_kw()).abs() < 1e-9);
}

#[test]
fn a_release_keeps_the_junction_box_below_the_overvoltage_line() {
    let t = tuning();
    let us = prof(&[(20.0, 0.0), (30.0, 1.0), (40.0, 0.0), (10.0, 0.5), (10.0, 0.0), (5.0, 1.0), (30.0, 0.0)]);
    let mut room = trial_room(&t, TrialFixture::Healthy, SEED);
    let before = room.junction(0).condition().value();
    let r = run(&mut room, &us);
    let s = summarize(&r);
    assert_eq!(s.t_overvolt, 0.0, "{s:?}");
    assert_eq!(room.junction(0).condition().value(), before);
}

#[test]
fn routine_flight_costs_no_more_wear_than_idle_and_starts_no_fire() {
    let t = tuning();
    for fx in [TrialFixture::Healthy, TrialFixture::Worn] {
        for (name, us) in all_profiles() {
            let mut room = trial_room(&t, fx, SEED);
            let r = run(&mut room, &us);
            let mut idle_room = trial_room(&t, fx, SEED);
            let idle = run(&mut idle_room, &vec![0.0; us.len()]);
            let (a, b) = (summarize(&r), summarize(&idle));
            assert_eq!(r.ev.fire + r.ev.melt, 0, "{fx:?} {name}: {:?}", r.ev);
            // Device events no more than idle: round/all's oxygen generator wears on its own and asks
            // for repair at about 200 s with or without flight (#386 integration).
            assert!(r.ev.device <= idle.ev.device, "{fx:?} {name}: {:?} against idle {:?}", r.ev, idle.ev);
            assert!(a.t_above_band == 0.0, "{fx:?} {name}: left the optimal band for {} s", a.t_above_band);
            assert_eq!(a.max_pass.min(2.0), a.max_pass, "{fx:?} {name}: supply above twice the load");
            assert_eq!(a.t_overvolt, 0.0);
            for (x, y, what) in [(a.d_junction, b.d_junction, "junction"), (a.d_pump, b.d_pump, "pump"), (a.d_reactor, b.d_reactor, "reactor")] {
                assert!((x - y).abs() < 0.5, "{fx:?} {name}: {what} wear {x} against idle {y}");
            }
            assert_eq!(a.hard_cuts, 0, "{fx:?} {name}");
        }
    }
}

#[test]
fn the_same_seed_gives_the_same_trace() {
    let t = tuning();
    let us = prof(&[(5.0, 0.0), (10.0, 1.0), (10.0, 0.0)]);
    let a = run(&mut trial_room(&t, TrialFixture::Worn, 3), &us);
    let b = run(&mut trial_room(&t, TrialFixture::Worn, 3), &us);
    assert!(a.rows.iter().zip(&b.rows).all(|(x, y)| x.temp == y.temp && x.del == y.del && x.pump == y.pump));
}
