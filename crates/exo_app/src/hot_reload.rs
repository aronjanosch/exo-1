use crate::controls::Bindings;
use crate::ship::Ship;
use crate::tuning::Tuning;
use crate::walker::Player;
use bevy::prelude::*;
use std::path::PathBuf;
use std::time::{Duration, Instant};

pub fn plugin(dir: PathBuf) -> impl Plugin {
    move |app: &mut App| {
        if cfg!(debug_assertions) {
            app.insert_resource(HotReload::new(dir.clone()));
            app.add_systems(Update, poll.before(crate::controls::read_input).in_set(crate::phases::Frame::Input));
        }
    }
}

const FILES: [&str; 22] = [
    "tuning/ground.json",
    "tuning/walker.json",
    "tuning/suit.json",
    "tuning/camera.json",
    "tuning/bindings.json",
    "tuning/grab.json",
    "tuning/hud.json",
    "ship/kackfass_1/sc_ship.json",
    "ship/kackfass_1/sc_modes.json",
    "ship/kackfass_1/sc_linear.json",
    "ship/kackfass_1/sc_angular.json",
    "ship/kackfass_1/sc_drive.json",
    "ship/kackfass_1/sc_air.json",
    "ship/kackfass_1/type.json",
    "tuning/cabin_field.json",
    "tuning/cabin_light.json",
    "tuning/terrain_table.json",
    "tuning/ship_machines.json",
    "tuning/sound.json",
    "tuning/junction_box.json",
    "tuning/junction_box_repair.json",
    "tuning/hold_fire.json",
];
const POLL: Duration = Duration::from_millis(250);

#[derive(Resource)]
pub struct HotReload {
    pub dir: PathBuf,
    loaded: Vec<String>,
    next: Instant,
    pub reloads: u32,
    pub last_error: Option<String>,
}

impl HotReload {
    /// Starts from the embedded files: shipped files on disk that equal them change nothing.
    pub fn new(dir: PathBuf) -> HotReload {
        let mut loaded = [crate::tuning::GROUND, crate::tuning::WALKER, crate::tuning::SUIT, crate::tuning::CAMERA, crate::controls::BINDINGS, crate::tuning::GRAB, crate::tuning::HUD].map(String::from).to_vec();
        loaded.extend(crate::tuning::SC.map(String::from));
        loaded.push(crate::tuning::SHIP_MODEL.to_string());
        loaded.push(crate::tuning::CABIN_FIELD.to_string());
        loaded.push(crate::tuning::CABIN_LIGHT.to_string());
        loaded.push(crate::tuning::TERRAIN_TABLE.to_string());
        loaded.push(crate::tuning::SHIP_MACHINES.to_string());
        loaded.push(crate::tuning::SOUND.to_string());
        loaded.push(crate::tuning::JUNCTION_BOX.to_string());
        loaded.push(crate::tuning::JUNCTION_BOX_REPAIR.to_string());
        loaded.push(crate::tuning::HOLD_FIRE.to_string());
        HotReload { dir, loaded, next: Instant::now(), reloads: 0, last_error: None }
    }

    pub fn source_dir() -> PathBuf {
        PathBuf::from(concat!(env!("CARGO_MANIFEST_DIR"), "/../../content"))
    }
}

fn parse(texts: &[String]) -> Result<(Tuning, Bindings), String> {
    Ok((
        Tuning {
            ground: flight_core::GroundTuning::from_json(&texts[0])?,
            walker: walker_core::WalkerConfig::from_json(&texts[1])?,
            suit: walker_core::SuitConfig::from_json(&texts[2])?,
            camera: flight_core::camera::CameraTuning::from_json(&texts[3])?,
            grab: grab_core::GrabConfig::from_json(&texts[5])?,
            cabin_field: grab_core::cabin_field::CabinField::from_json(&texts[14])?,
            ship_machines: reactor_core::aboard::AboardTuning::from_json(&texts[17])?,
            sound: crate::starter_ship::sound::mix_from_json(&texts[18])?,
            junction_box: reactor_core::box_damage::BoxTuning::from_json(&texts[19])?,
            junction_box_repair: crate::starter_ship::junction_box::RepairTuning::from_json(&texts[20])?,
            hold_fire: fire_core::hold::HoldTuning::from_json(&texts[21])?,
            hud: crate::hud::HudTuning::from_json(&texts[6])?,
            cabin_light: flight_core::cabin_light::CabinLight::from_json(&texts[15])?,
            terrain_table: flight_core::terrain_table::TableTuning::from_json(&texts[16])?,
            ship_type: flight_core::ship_type::ShipType::from_json(&texts[13], [&texts[7], &texts[8], &texts[9], &texts[10], &texts[11], &texts[12]])?,
        },
        Bindings::from_json(&texts[4])?,
    ))
}

#[allow(clippy::too_many_arguments)]
pub fn poll(
    mut hr: ResMut<HotReload>,
    mut tuning: ResMut<Tuning>,
    mut bindings: ResMut<Bindings>,
    controls: Res<crate::controls::Controls>,
    mut ships: Query<(&mut Ship, &mut Name)>,
    mut players: Query<&mut Player>,
) {
    let now = Instant::now();
    if now < hr.next {
        return;
    }
    hr.next = now + POLL;
    // A file missing or unreadable for a moment (an editor saving) keeps the loaded text.
    let texts: Vec<String> = FILES.iter().zip(&hr.loaded).map(|(f, old)| std::fs::read_to_string(hr.dir.join(f)).unwrap_or_else(|_| old.clone())).collect();
    if texts == hr.loaded {
        return;
    }
    hr.loaded = texts.clone();
    match parse(&texts) {
        Ok((t, mut b)) => {
            if t.ship_type.model.id != tuning.ship_type.model.id || t.ship_type.model.hull != tuning.ship_type.model.hull {
                let error = "ship type identity or hull changed: restart to apply it".to_string();
                println!("tuning: reload refused, old values stay: {error}");
                hr.last_error = Some(error);
                return;
            }
            // Scripted runs pin their mouse mode; a reload keeps it.
            if controls.scripted {
                b.mouse.ship_mode = bindings.mouse.ship_mode;
            }
            for (mut s, mut name) in &mut ships {
                s.ground.tuning = t.ground.clone();
                if s.model.id == t.ship_type.model.id {
                    s.model = t.ship_type.model.clone();
                    *name = Name::new(s.model.name.clone());
                    s.sc.tuning = t.ship_type.flight.clone();
                }
            }
            for mut p in &mut players {
                p.w.cfg = t.walker;
            }
            *tuning = t;
            *bindings = b;
            hr.reloads += 1;
            hr.last_error = None;
            println!("tuning: reloaded from {}", hr.dir.display());
        }
        Err(e) => {
            println!("tuning: reload refused, old values stay: {e}");
            hr.last_error = Some(e);
        }
    }
}
