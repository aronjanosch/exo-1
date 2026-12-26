//! The 60 t ship hits the ground (`scenario/ship_crash.rs`).
use crate::common;
use exo_app::Options;

#[test]
fn ship_crash_heavy() {
    let o = Options { scenario: Some("ship_crash".into()), trial: Some("starter_ship".into()), handling: exo_app::starter_ship::handling::Handling::Heavy, headless: true, out_dir: common::out_dir("ship-crash"), ..Default::default() };
    let _ = common::run_scenario(&o);
}
