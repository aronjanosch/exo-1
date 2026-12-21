use crate::common;
use exo_app::Options;

#[test]
fn map_scenario_passes_headless() {
    let o = Options { scenario: Some("map".into()), headless: true, out_dir: common::out_dir("map-scenario"), ..Default::default() };
    let _ = common::run_scenario(&o);
}

/// #383: the local map in the starter trial: separations, open, timings, rapid open and close.
#[test]
fn starter_ship_map_scenario_passes_headless() {
    let o = Options { scenario: Some("starter_ship_map".into()), trial: Some("starter_ship".into()), headless: true, out_dir: common::out_dir("starter-ship-map"), ..Default::default() };
    let _ = common::run_scenario(&o);
}
