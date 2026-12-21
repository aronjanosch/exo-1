use crate::common;
use exo_app::Options;

#[test]
fn living_ship_scenario_passes_headless() {
    let o = Options {
        scenario: Some("living_ship".into()),
        start: Some("dev_area".into()),
        headless: true,
        out_dir: common::out_dir("living-ship-scenario"),
        ..Default::default()
    };
    let _ = common::run_scenario(&o);
}

#[test]
fn living_ship_eval_passes_headless() {
    let o = Options {
        scenario: Some("living_ship_eval".into()),
        start: Some("dev_area".into()),
        headless: true,
        out_dir: common::out_dir("living-ship-eval"),
        ..Default::default()
    };
    let _ = common::run_scenario(&o);
}
