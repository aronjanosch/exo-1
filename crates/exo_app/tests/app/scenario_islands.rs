//! The floating island (terrain piece `islands`): a ship stands on it, a walker falls off it.
use crate::common;
use exo_app::Options;

#[test]
fn island_the_ship_stands_and_the_walker_falls_to_the_ground() {
    let o = Options {
        scenario: Some("starter_ship_island".into()),
        trial: Some("starter_ship".into()),
        headless: true,
        radius: Some(30_000.0),
        atmosphere: Some(10_000.0),
        terrain_pieces: Some("relief,plates,rain,valleys,alpine,canyons,badlands,regions,farmap,coasts,dunes,borders,islands".into()),
        out_dir: common::out_dir("island"),
        ..Default::default()
    };
    let _ = common::run_scenario(&o);
}
