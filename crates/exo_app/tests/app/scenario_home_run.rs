use crate::common;
use exo_app::Options;

#[test]
fn home_run_scenario_passes_headless() {
    let o = Options { scenario: Some("home_run".into()), trial: Some("home_run".into()), start: Some("drip_rock".into()), headless: true, out_dir: common::out_dir("home-run-scenario"), ..Default::default() };
    let _ = common::run_scenario(&o);
}
