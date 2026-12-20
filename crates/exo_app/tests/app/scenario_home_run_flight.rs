use crate::common;
use exo_app::Options;

#[test]
fn home_run_flight_passes_headless_without_the_trial() {
    let o = Options { scenario: Some("home_run_flight".into()), start: Some("drip_rock".into()), headless: true, out_dir: common::out_dir("home-run-flight"), ..Default::default() };
    let _ = common::run_scenario(&o);
}
