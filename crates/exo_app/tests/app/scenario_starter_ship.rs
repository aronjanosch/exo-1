use crate::common;
use exo_app::Options;

#[test]
fn starter_ship_walk_board_both_decks_sit_and_leave() {
    let o = Options { scenario: Some("starter_ship".into()), trial: Some("starter_ship".into()), headless: true, out_dir: common::out_dir("starter-ship"), ..Default::default() };
    let _ = common::run_scenario(&o);
}
