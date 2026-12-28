use crate::common;
use exo_app::Options;

#[test]
fn scenario_frontier() {
    let o = Options { scenario: Some("frontier".into()), start: Some("frontier_port".into()), headless: true, out_dir: common::out_dir("frontier-scenario"), ..Default::default() };
    let _ = common::run_scenario(&o);
}
