use crate::common;
use exo_app::Options;

#[test]
fn starter_ship_walk_board_both_decks_sit_and_leave() {
    let o = Options { scenario: Some("starter_ship".into()), trial: Some("starter_ship".into()), headless: true, out_dir: common::out_dir("starter-ship"), ..Default::default() };
    let _ = common::run_scenario(&o);
}

#[test]
fn starter_ship_helm_sit_fly_stand_in_flight_and_reseat() {
    let o = Options { scenario: Some("starter_ship_helm".into()), trial: Some("starter_ship".into()), headless: true, out_dir: common::out_dir("starter-ship-helm"), ..Default::default() };
    let _ = common::run_scenario(&o);
}

/// #399, #162: START, the gear, a belly landing and a landing on the feet.
#[test]
fn starter_ship_desk_start_gear_and_belly_landing() {
    let _ = common::run_scenario(&starter("starter_ship_desk", "starter-ship-desk"));
}

#[test]
fn starter_ship_cargo_same_case_apron_rails_flight_and_back() {
    let o = Options { scenario: Some("starter_ship_cargo".into()), trial: Some("starter_ship".into()), headless: true, out_dir: common::out_dir("starter-ship-cargo"), ..Default::default() };
    let _ = common::run_scenario(&o);
}

/// #382: both cases loose, then both secured on the deck rails, through the same flight.
#[test]
fn starter_ship_rails_loose_vs_secured_same_flight() {
    let _ = common::run_scenario(&starter("starter_ship_rails", "starter-ship-rails"));
}

/// #392: every manoeuvre from the same start, cases loose and secured; writes the table.
#[test]
fn starter_ship_field_manoeuvres_loose_and_secured_table() {
    let _ = common::run_scenario(&starter("starter_ship_field", "starter-ship-field"));
}

#[test]
fn starter_ship_mech_ramp_and_door_spam_reverse_obstruction_interlock() {
    let o = Options { scenario: Some("starter_ship_mech".into()), trial: Some("starter_ship".into()), headless: true, out_dir: common::out_dir("starter-ship-mech"), ..Default::default() };
    let _ = common::run_scenario(&o);
}

#[test]
fn starter_ship_physics_probes_rolls_lands_and_steps_off() {
    let o = Options { scenario: Some("starter_ship_physics".into()), trial: Some("starter_ship".into()), headless: true, out_dir: common::out_dir("starter-ship-physics"), ..Default::default() };
    let _ = common::run_scenario(&o);
}

#[test]
fn starter_ship_route_with_the_ship_turned() {
    let o = Options { scenario: Some("starter_ship_turned".into()), trial: Some("starter_ship".into()), headless: true, out_dir: common::out_dir("starter-ship-turned"), ..Default::default() };
    let _ = common::run_scenario(&o);
}

fn starter(name: &str, dir: &str) -> Options {
    Options { scenario: Some(name.into()), trial: Some("starter_ship".into()), headless: true, out_dir: common::out_dir(dir), ..Default::default() }
}

/// #372: turned heading, ramp retry, 3 km on the controls, walls and roll in flight, blocked seat exit, return.
#[test]
fn starter_ship_verify_heading_far_flight_walls_roll_and_return() {
    let _ = common::run_scenario(&starter("starter_ship_verify_turned", "starter-ship-verify-turned"));
}

/// #372: three take-off/landing loops without a restart; nothing piles up.
#[test]
fn starter_ship_cycles_three_loops_without_growth() {
    let _ = common::run_scenario(&starter("starter_ship_cycles", "starter-ship-cycles"));
}

/// #372: the review tour headless (shots are no-ops): every viewpoint step runs.
#[test]
fn starter_ship_tour_runs_headless() {
    let _ = common::run_scenario(&starter("starter_ship_tour", "starter-ship-tour"));
}

/// #375: without the scenario licence grant, from the spawn to the helm, sit and fly; then a
/// returning trial save with older jobs in it, the same walk and seat. No licence, no job cue.
#[test]
fn starter_ship_access_without_licence_empty_and_returning_profile() {
    let _ = common::run_scenario(&starter("starter_ship_access", "starter-ship-access"));
}

/// #376: the ramp's support decision on one approach (unpark drop, low hover, descent, lift-off,
/// keel on a rock); flips of the new decision and the old rule side by side.
#[test]
fn starter_ship_support_hover_descent_liftoff_rock() {
    let _ = common::run_scenario(&starter("starter_ship_support", "starter-ship-support"));
}

/// #378: cockpit, landing scope (K) and exterior view (L): switching keeps the flight controls,
/// free-look does not steer, standing up returns to first person.
#[test]
fn starter_ship_view_switches_keep_controls_and_free_look_does_not_steer() {
    let _ = common::run_scenario(&starter("starter_ship_view", "starter-ship-view"));
}

/// #399: the terrain table through the same landing, switched against the old look on the way.
#[test]
fn starter_ship_table_model_lands_with_the_ship() {
    let _ = common::run_scenario(&starter("starter_ship_table", "starter-ship-table"));
}

/// #399: a hard landing jams a corner of the terrain table, a gentle one does not, F at the frame frees it.
#[test]
fn starter_ship_table_jam_and_the_thump_that_frees_it() {
    let _ = common::run_scenario(&starter("starter_ship_table_jam", "starter-ship-table-jam"));
}

/// #378: scripted approach from the parked start to the nearest pad, the three views over it, touchdown.
#[test]
fn starter_ship_approach_to_the_pad_and_touchdown() {
    let _ = common::run_scenario(&starter("starter_ship_approach", "starter-ship-approach"));
}

/// #380: first-person movement trace aboard the trial (empty, small and medium case), the first F
/// after touchdown; finite pose, right frame, no wall penetration, first F takes a valid case.
#[test]
fn starter_ship_move_trace_route_and_first_f_after_landing() {
    let _ = common::run_scenario(&starter("starter_ship_move", "starter-ship-move"));
}
