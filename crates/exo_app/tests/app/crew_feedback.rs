//! Crew feedback (#344): the stopping estimate stays finite and honest, cues are debounced, one
//! onset and one recovery, a retry clears them, and the views say what they must.
use exo_app::crew_trial::feedback::cues::{Cue, CueTracker, ONSET_CUT_S, ONSET_LIMITED_S, RECOVER_S};
use exo_app::crew_trial::feedback::estimate::{stopping_estimate, Stopping, Why};
use exo_app::crew_trial::feedback::view::{engineer_lines, hum_level, observed, pilot_lines, show_for, Show};
use exo_app::crew_trial::{Constraint, Phase, TrialSnapshot};

const DT: f64 = 1.0 / 64.0;

fn run(t: &mut CueTracker, generation: u32, c: Constraint, secs: f64) -> Vec<Cue> {
    let mut out = Vec::new();
    for _ in 0..(secs / DT).round() as usize {
        out.extend(t.step(generation, c, DT));
    }
    out
}

#[test]
fn estimate_is_v_squared_over_two_a_and_margin_is_range_minus_it() {
    let Stopping::Estimate { distance, margin } = stopping_estimate(500.0, 20.0, 20.0, Some(2.0)) else { panic!() };
    assert!((distance - 100.0).abs() < 1e-9 && (margin - 400.0).abs() < 1e-9);
    let Stopping::Estimate { margin, .. } = stopping_estimate(50.0, 20.0, 20.0, Some(2.0)) else { panic!() };
    assert!(margin < 0.0, "too late to stop: {margin}");
}

#[test]
fn estimate_gives_a_word_instead_of_false_precision() {
    assert_eq!(stopping_estimate(500.0, -3.0, 3.0, Some(2.0)), Stopping::Receding, "never inbound for a negative speed");
    assert_eq!(stopping_estimate(500.0, 5.0, 20.0, Some(2.0)), Stopping::Unavailable(Why::Sideways));
    assert_eq!(stopping_estimate(500.0, 0.0, 20.0, Some(2.0)), Stopping::Unavailable(Why::Sideways));
    assert_eq!(stopping_estimate(500.0, 20.0, 20.0, None), Stopping::Unavailable(Why::NoSupply));
    assert_eq!(stopping_estimate(500.0, 20.0, 20.0, Some(0.0)), Stopping::Unavailable(Why::NoBraking));
    assert_eq!(stopping_estimate(30.0, 0.0, 0.0, None), Stopping::Estimate { distance: 0.0, margin: 30.0 }, "at rest needs no braking");
}

#[test]
fn estimate_outputs_are_finite_for_any_input() {
    let vals = [0.0, -0.0, 1.0, -1.0, 1e-300, 1e300, -1e300, f64::NAN, f64::INFINITY, f64::NEG_INFINITY, f64::MIN_POSITIVE];
    for &r in &vals {
        for &c in &vals {
            for &s in &vals {
                for a in vals.iter().map(|&a| Some(a)).chain([None]) {
                    if let Stopping::Estimate { distance, margin } = stopping_estimate(r, c, s, a) {
                        assert!(distance.is_finite() && margin.is_finite(), "{r} {c} {s} {a:?} -> {distance} {margin}");
                        assert!(distance >= 0.0);
                    }
                    let snap = TrialSnapshot { signed_range: r, closing_speed: c, speed: s, braking_accel: a, temperature: r, temperature_trend: c, requested_kw: s, delivered_kw: c, flow: r, power_fraction: c, pump_condition: s, ..Default::default() };
                    for ind in [None, Some(Constraint::Limited), Some(Constraint::Cut)] {
                        let text = format!("{:?} {:?}", pilot_lines(&snap, ind), engineer_lines(&snap, ind));
                        assert!(!text.contains("NaN") && !text.contains("inf"), "{text}");
                    }
                }
            }
        }
    }
}

#[test]
fn a_shed_or_a_burn_spool_up_stays_silent() {
    let mut t = CueTracker::default();
    assert!(run(&mut t, 1, Constraint::Cut, 0.6).is_empty(), "a 0.5 s shed");
    assert!(run(&mut t, 1, Constraint::None, 5.0).is_empty());
    assert!(run(&mut t, 1, Constraint::Limited, 1.6).is_empty(), "spool-up after a full command");
    assert!(run(&mut t, 1, Constraint::None, 5.0).is_empty());
    assert_eq!(t.indication(), None);
    let snap = TrialSnapshot { constraint: Constraint::Cut, shed: true, ..Default::default() };
    assert_eq!(observed(&snap), Constraint::None, "a shed is not an outage");
}

#[test]
fn a_flickering_constraint_never_counts_as_persistent() {
    let mut t = CueTracker::default();
    for _ in 0..20 {
        assert!(run(&mut t, 1, Constraint::Limited, ONSET_LIMITED_S - 0.5).is_empty());
        assert!(run(&mut t, 1, Constraint::None, 0.2).is_empty());
    }
}

#[test]
fn a_persistent_constraint_gives_one_onset_a_stable_indication_and_one_recovery() {
    let mut t = CueTracker::default();
    let on = run(&mut t, 1, Constraint::Limited, ONSET_LIMITED_S + 20.0);
    assert_eq!(on, vec![Cue::Onset(Constraint::Limited)], "one onset, no repeats");
    assert_eq!(t.indication(), Some(Constraint::Limited));
    assert!(run(&mut t, 1, Constraint::None, RECOVER_S - 0.5).is_empty(), "a short gap keeps the indication");
    assert_eq!(t.indication(), Some(Constraint::Limited));
    assert!(run(&mut t, 1, Constraint::Limited, 5.0).is_empty(), "back again: still the same episode");
    assert_eq!(run(&mut t, 1, Constraint::None, RECOVER_S + 1.0), vec![Cue::Recovered]);
    assert_eq!(t.indication(), None);
    assert!(run(&mut t, 1, Constraint::None, 10.0).is_empty(), "recovery once");
}

#[test]
fn a_hard_cut_is_heard_sooner_and_getting_worse_gets_one_more_onset() {
    let mut t = CueTracker::default();
    assert_eq!(run(&mut t, 1, Constraint::Cut, ONSET_CUT_S + 0.3), vec![Cue::Onset(Constraint::Cut)]);
    let mut t = CueTracker::default();
    run(&mut t, 1, Constraint::Limited, ONSET_LIMITED_S + 0.3);
    assert_eq!(run(&mut t, 1, Constraint::Cut, ONSET_CUT_S + 0.3), vec![Cue::Onset(Constraint::Cut)]);
    assert_eq!(t.indication(), Some(Constraint::Cut));
}

#[test]
fn a_retry_clears_the_indication_without_a_recovery_cue() {
    let mut t = CueTracker::default();
    run(&mut t, 1, Constraint::Cut, 3.0);
    assert_eq!(t.indication(), Some(Constraint::Cut));
    assert!(run(&mut t, 2, Constraint::None, 10.0).is_empty());
    assert_eq!(t.indication(), None);
    // A constraint pending at the retry does not carry over either.
    let mut t = CueTracker::default();
    run(&mut t, 1, Constraint::Limited, ONSET_LIMITED_S - 0.2);
    assert!(run(&mut t, 2, Constraint::Limited, 0.5).is_empty());
}

fn coast() -> TrialSnapshot {
    TrialSnapshot { signed_range: 412.0, closing_speed: 18.5, speed: 18.6, braking_accel: Some(2.0), requested_kw: 0.0, delivered_kw: 12.0, power_fraction: 1.0, temperature: 50.2, temperature_trend: 0.02, flow: 1.0, pump_condition: 100.0, pump_functioning: true, ..Default::default() }
}

#[test]
fn views_for_coast_reduced_cooling_hard_cut_and_recovery() {
    let mut out = String::new();
    let mut show = |name: &str, s: &TrialSnapshot, ind: Option<Constraint>| {
        let (p, e) = (pilot_lines(s, ind), engineer_lines(s, ind));
        out += &format!("--- {name}\n[pilot]\n  {}\n  {}\n  {}\n", p.range.text, p.closing.text, p.stop.text);
        if let Some(r) = &p.reason {
            out += &format!("  {}\n", r.text);
        }
        out += &format!("[engineer]\n  {}\n  {}\n  {}\n  {}\n", e.power.text, e.temperature.text, e.flow.text, e.constraint.text);
        (p, e)
    };
    let (p, e) = show("coast", &coast(), None);
    assert!(p.reason.is_none(), "no reason unless constrained");
    assert!(p.stop.text.contains("(est.)") && e.constraint.text.contains("none"));

    let worn = TrialSnapshot { temperature: 58.0, temperature_trend: 0.6, flow: 0.54, pump_condition: 25.0, requested_kw: 800.0, delivered_kw: 496.0, power_fraction: 0.62, constraint: Constraint::Limited, braking_accel: Some(1.2), ..coast() };
    let (p, e) = show("reduced cooling, limited power", &worn, Some(Constraint::Limited));
    assert!(p.reason.as_ref().unwrap().text.contains("62%"));
    assert!(e.temperature.text.contains("rising") && e.flow.text.contains("worn") && e.constraint.text.contains("LIMITED"));

    let cut = TrialSnapshot { delivered_kw: 0.0, power_fraction: 0.0, constraint: Constraint::Cut, braking_accel: Some(0.0), ..worn.clone() };
    let (p, e) = show("hard cut", &cut, Some(Constraint::Cut));
    assert!(p.reason.as_ref().unwrap().text.contains("CUT") && p.stop.text.contains("no braking power"));
    assert!(e.constraint.text.contains("CUT"));

    let back = TrialSnapshot { constraint: Constraint::None, delivered_kw: 800.0, power_fraction: 1.0, temperature_trend: -0.3, braking_accel: Some(2.0), ..worn };
    let (p, _) = show("recovery", &back, None);
    assert!(p.reason.is_none());
    println!("{out}");

    let past = TrialSnapshot { signed_range: -35.0, closing_speed: -2.0, speed: 2.0, phase: Phase::Overshot, ..coast() };
    assert!(pilot_lines(&past, None).closing.text.starts_with("RECEDING"));
}

#[test]
fn which_view_the_local_player_gets() {
    use bevy::math::DVec3;
    let panel = Some((DVec3::new(2.0, 0.0, 0.0), 1.5));
    assert_eq!(show_for(true, None, panel), Show { pilot: true, engineer: false });
    assert_eq!(show_for(false, Some(DVec3::new(2.5, 0.0, 0.0)), panel), Show { pilot: false, engineer: true });
    assert_eq!(show_for(false, Some(DVec3::new(20.0, 0.0, 0.0)), panel), Show::default());
    assert_eq!(show_for(false, None, panel), Show::default(), "not aboard");
    assert_eq!(show_for(false, Some(DVec3::NAN), panel), Show::default());
    assert!(hum_level(f64::NAN) == 0.0 && hum_level(80.0) > hum_level(40.0));
}

#[test]
fn the_plugin_follows_a_synthetic_snapshot_and_a_retry_drops_pending_cues() {
    use bevy::prelude::*;
    use exo_app::crew_trial::feedback::{plugin, FeedbackState, FeedbackView};
    use exo_app::crew_trial::CrewTrial;
    let mut app = App::new();
    app.add_plugins(MinimalPlugins);
    exo_app::phases::plugin(&mut app);
    plugin(&mut app);
    app.insert_resource(CrewTrial::default());
    app.insert_resource(TrialSnapshot { tick: 0, ..coast() });
    let mut tick = 0u64;
    let mut step = |app: &mut App, snap: TrialSnapshot, n: usize| {
        for _ in 0..n {
            tick += 1;
            app.insert_resource(TrialSnapshot { tick, ..snap.clone() });
            app.world_mut().run_schedule(FixedUpdate);
        }
    };
    let cut = TrialSnapshot { constraint: Constraint::Cut, braking_accel: Some(0.0), ..coast() };
    step(&mut app, cut.clone(), 64 * 2);
    assert_eq!(app.world().resource::<FeedbackState>().cues, vec![Cue::Onset(Constraint::Cut)]);
    assert!(app.world().resource::<FeedbackView>().pilot.reason.is_some());
    step(&mut app, TrialSnapshot { generation: 1, ..coast() }, 1);
    assert!(app.world().resource::<FeedbackState>().cues.is_empty(), "retry clears pending cues");
    assert!(app.world().resource::<FeedbackView>().pilot.reason.is_none());
}
