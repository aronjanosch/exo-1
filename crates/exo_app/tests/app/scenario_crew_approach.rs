use crate::common;
use exo_app::crew_trial::TrialStart;
use exo_app::Options;

/// The crew flight trial (#339): A and B through Controls, headless (#345).
#[test]
fn crew_approach_scenario_passes_headless() {
    let o = Options { scenario: Some("crew_approach".into()), crew_approach: Some(TrialStart::Healthy), dev_area: true, headless: true, out_dir: common::out_dir("crew-approach-scenario"), ..Default::default() };
    let _ = common::run_scenario(&o);
}
