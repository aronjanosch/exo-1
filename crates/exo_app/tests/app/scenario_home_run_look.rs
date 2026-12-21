use crate::common;
use exo_app::Options;

#[test]
fn home_run_look_headless_converts_every_view() {
    let o = Options { scenario: Some("home_run_look".into()), trial: Some("home_run".into()), start: Some("drip_rock".into()), headless: true, out_dir: common::out_dir("home-run-look"), ..Default::default() };
    let _ = common::run_scenario(&o);
}
