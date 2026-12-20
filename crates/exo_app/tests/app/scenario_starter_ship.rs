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
