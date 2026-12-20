use crate::common;
use exo_app::Options;

#[test]
fn starter_ship_walk_board_both_decks_sit_and_leave() {
    let o = Options { scenario: Some("starter_ship".into()), trial: Some("starter_ship".into()), headless: true, out_dir: common::out_dir("starter-ship"), ..Default::default() };
    let _ = common::run_scenario(&o);
}

#[test]
fn starter_ship_mech_ramp_and_door_spam_reverse_obstruction_interlock() {
    let o = Options { scenario: Some("starter_ship_mech".into()), trial: Some("starter_ship".into()), headless: true, out_dir: common::out_dir("starter-ship-mech"), ..Default::default() };
    let _ = common::run_scenario(&o);
}
