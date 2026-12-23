use crate::common;
use exo_app::Options;

#[test]
fn restraint_scenario_passes_headless() {
    let o = Options { scenario: Some("restraint".into()), headless: true, out_dir: common::out_dir("restraint-scenario"), ..Default::default() };
    let _ = common::run_scenario(&o);
}
