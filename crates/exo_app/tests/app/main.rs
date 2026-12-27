//! One test binary: each file in tests/ would link Bevy again.
mod common;

mod collision_t1;
mod crew_pump;
mod contacts;
mod crew_feedback;
mod scenario_crew_approach;
mod headless_ticks;
mod mouse_look;
mod out_dirs;
mod scenario_camera_g;
mod scenario_coolant;
mod scenario_canisters;
mod scenario_reactor_room;
mod scenario_coupled_loop;
mod scenario_blast;
mod scenario_reactor_end;
mod scenario_faults;
mod scenario_hand_lamp;
mod scenario_interior_look;
mod scenario_container;
mod scenario_equipment;
mod scenario_crate_budget;
mod scenario_crate_carry;
mod scenario_crate_hull;
mod scenario_crate_lock;
mod scenario_crate_ramp;
mod scenario_crate_ride;
mod scenario_crate_unload;
mod scenario_crate_wake_stream;
mod scenario_town;
mod scenario_daynight;
mod scenario_delivery;
mod scenario_dev_area;
mod scenario_items;
mod scenario_dev_menu;
mod scenario_dig;
mod scenario_dig_save;
mod scenario_fabricator;
mod scenario_sniffer;
mod scenario_ore_tub;
mod scenario_orders;
mod scenario_first_person_settings;
mod scenario_help;
mod scenario_home_run;
mod scenario_home_run_flight;
mod scenario_home_run_look;
mod scenario_engine_room;
mod scenario_extinguisher;
mod scenario_fire;
mod scenario_fire_grid;
mod scenario_flight_compare;
mod scenario_ship_crash;
mod scenario_repair;
mod scenario_rescue;
mod scenario_hud;
mod scenario_foreign;
mod scenario_foreign_warp;
mod scenario_full;
mod scenario_interact;
mod scenario_islands;
mod scenario_licence;
mod scenario_living_ship;
mod scenario_look;
mod scenario_map;
mod scenario_radius;
mod scenario_reload;
mod scenario_restraint;
mod scenario_savefile;
mod scenario_sc_flight_hud;
mod scenario_airlock;
mod scenario_site;
mod scenario_slope_landing;
mod scenario_space;
mod scenario_spike_starts;
mod scenario_starter_ship;
mod scenario_starter_ship_crew;
mod scenario_starter_ship_loose_cargo;
mod scenario_swap;
mod items_net;
mod crate_net;
mod sniffer_net;
mod crew_rig;
mod starter_box;
mod starter_cargo;
mod starter_crew;
mod starter_fire;
mod starter_sound;
mod starter_spray;
mod starter_order;
mod session;

#[test]
fn tests_folder_holds_one_app_binary_and_perf() {
    let dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("tests");
    let mut extra: Vec<String> = std::fs::read_dir(&dir)
        .unwrap()
        .map(|e| e.unwrap().file_name().to_string_lossy().into_owned())
        .filter(|n| n != "app" && n != "perf.rs")
        .collect();
    extra.sort();
    assert!(extra.is_empty(), "move {extra:?} into tests/app/ as a module of the one app test binary");
}
