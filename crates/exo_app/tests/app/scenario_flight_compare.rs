//! #381: the same manoeuvres for the original Rustbucket box hull and the walkable freighter (`scenario/flight_compare.rs`).
use crate::common;
use exo_app::Options;

#[test]
fn flight_compare_rustbucket_prototype() {
    let o = Options { scenario: Some("flight_compare".into()), headless: true, out_dir: common::out_dir("flight-compare-k1"), ..Default::default() };
    let _ = common::run_scenario(&o);
}

#[test]
fn flight_compare_starter_ship() {
    let o = Options { scenario: Some("flight_compare".into()), trial: Some("starter_ship".into()), headless: true, out_dir: common::out_dir("flight-compare-trial"), ..Default::default() };
    let _ = common::run_scenario(&o);
}

#[test]
fn flight_compare_starter_ship_freighter_handling() {
    let o = Options { scenario: Some("flight_compare".into()), trial: Some("starter_ship".into()), handling: exo_app::starter_ship::handling::Handling::Freighter, headless: true, out_dir: common::out_dir("flight-compare-freighter"), ..Default::default() };
    let _ = common::run_scenario(&o);
}

/// The 60 t profile: the same manoeuvres, landings included.
#[test]
fn flight_compare_starter_ship_heavy_handling() {
    let o = Options { scenario: Some("flight_compare".into()), trial: Some("starter_ship".into()), handling: exo_app::starter_ship::handling::Handling::Heavy, headless: true, out_dir: common::out_dir("flight-compare-heavy"), ..Default::default() };
    let _ = common::run_scenario(&o);
}
