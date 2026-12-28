//! #384: the Rustbucket delivery variant (`--trial=starter_ship --delivery`).
use crate::common;
use exo_app::Options;

fn delivery(name: &str, dir: &str) -> Options {
    Options { scenario: Some(name.into()), trial: Some("starter_ship".into()), delivery: true, headless: true, out_dir: common::out_dir(dir), ..Default::default() }
}

/// Broken rules without the flight: one order, no second case, a wrong crate refused and taken
/// back, one payment, a clean retry after the receipt and after an abandoned run.
#[test]
fn delivery_rules_one_order_one_payment_wrong_crate_retry_abandon() {
    let _ = common::run_scenario(&delivery("starter_ship_delivery_rules", "delivery-rules"));
}

/// Two whole trips with the cases secured on the rails: the freighter apron, home, the retry,
/// the broad pad, home. Real controls, no teleport.
#[test]
fn delivery_two_trips_secured() {
    let _ = common::run_scenario(&delivery("starter_ship_delivery_secured", "delivery-secured"));
}

/// The same two trips with both cases loose on the deck.
#[test]
fn delivery_two_trips_loose() {
    let _ = common::run_scenario(&delivery("starter_ship_delivery_loose", "delivery-loose"));
}
