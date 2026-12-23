use bevy::prelude::*;
use flight_core::camera::CameraTuning;
use flight_core::ship_type::ShipType;
use flight_core::GroundTuning;
use grab_core::cabin_field::CabinField;
use reactor_core::aboard::AboardTuning;
use reactor_core::box_damage::BoxTuning;
use crate::starter_ship::junction_box::RepairTuning as BoxRepairTuning;
use grab_core::GrabConfig;
use walker_core::{SuitConfig, WalkerConfig};

pub const GROUND: &str = include_str!("../../../content/tuning/ground.json");
pub const WALKER: &str = include_str!("../../../content/tuning/walker.json");
pub const SUIT: &str = include_str!("../../../content/tuning/suit.json");
pub const CAMERA: &str = include_str!("../../../content/tuning/camera.json");
pub const GRAB: &str = include_str!("../../../content/tuning/grab.json");
pub const CABIN_FIELD: &str = include_str!("../../../content/tuning/cabin_field.json");
pub const CABIN_LIGHT: &str = include_str!("../../../content/tuning/cabin_light.json");
pub const TERRAIN_TABLE: &str = include_str!("../../../content/tuning/terrain_table.json");
pub const SHIP_MACHINES: &str = include_str!("../../../content/tuning/ship_machines.json");
pub const SOUND: &str = include_str!("../../../content/tuning/sound.json");
pub const JUNCTION_BOX: &str = include_str!("../../../content/tuning/junction_box.json");
pub const JUNCTION_BOX_REPAIR: &str = include_str!("../../../content/tuning/junction_box_repair.json");
pub const HOLD_FIRE: &str = include_str!("../../../content/tuning/hold_fire.json");
pub const HUD: &str = include_str!("../../../content/tuning/hud.json");
pub const SHIP_MODEL: &str = include_str!("../../../content/ship/kackfass_1/type.json");
/// The SC flight model's six files, in the order of `flight_core::sc::tuning::FILES`.
pub const SC: [&str; 6] = [
    include_str!("../../../content/ship/kackfass_1/sc_ship.json"),
    include_str!("../../../content/ship/kackfass_1/sc_modes.json"),
    include_str!("../../../content/ship/kackfass_1/sc_linear.json"),
    include_str!("../../../content/ship/kackfass_1/sc_angular.json"),
    include_str!("../../../content/ship/kackfass_1/sc_drive.json"),
    include_str!("../../../content/ship/kackfass_1/sc_air.json"),
];

#[derive(Resource, Clone, Debug)]
pub struct Tuning {
    pub ground: GroundTuning,
    pub walker: WalkerConfig,
    pub suit: SuitConfig,
    pub camera: CameraTuning,
    pub grab: GrabConfig,
    pub cabin_field: CabinField,
    /// The reactor aboard the starter ship (#394).
    pub ship_machines: AboardTuning,
    pub sound: sound_core::Mix,
    /// The junction box in the hold (#395): the rule's values, and ours for wrench and switch.
    pub junction_box: BoxTuning,
    pub junction_box_repair: BoxRepairTuning,
    /// The fire in the hold (#395).
    pub hold_fire: fire_core::hold::HoldTuning,
    pub hud: crate::hud::HudTuning,
    pub cabin_light: flight_core::cabin_light::CabinLight,
    pub terrain_table: flight_core::terrain_table::TableTuning,
    /// Starting ship definition; each instance receives its own flight state.
    pub ship_type: ShipType,
}

impl Tuning {
    pub fn load() -> Tuning {
        Tuning { ground: ok(GroundTuning::from_json(GROUND)), walker: ok(WalkerConfig::from_json(WALKER)), suit: ok(SuitConfig::from_json(SUIT)), camera: ok(CameraTuning::from_json(CAMERA)), grab: ok(GrabConfig::from_json(GRAB)), cabin_field: ok(CabinField::from_json(CABIN_FIELD)), ship_machines: ok(AboardTuning::from_json(SHIP_MACHINES)), sound: ok(crate::starter_ship::sound::mix_from_json(SOUND)), junction_box: ok(BoxTuning::from_json(JUNCTION_BOX)), junction_box_repair: ok(BoxRepairTuning::from_json(JUNCTION_BOX_REPAIR)), hold_fire: ok(fire_core::hold::HoldTuning::from_json(HOLD_FIRE)), hud: ok(crate::hud::HudTuning::from_json(HUD)), cabin_light: ok(flight_core::cabin_light::CabinLight::from_json(CABIN_LIGHT)), terrain_table: ok(flight_core::terrain_table::TableTuning::from_json(TERRAIN_TABLE)), ship_type: ok(ShipType::from_json(SHIP_MODEL, SC)) }
    }
}

fn ok<T>(r: Result<T, String>) -> T {
    r.unwrap_or_else(|e| panic!("tuning: {e}"))
}
