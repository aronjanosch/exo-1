//! Cargo of the starter-ship trial (#371, #382): the two apron crates become cases (symbols, impact
//! rule, the restraint's verbs), the lower bay gets deck rails with independent restraint spots
//! (`content/ship/starter_trial/rails.json`, written by `art/starter_ship/rails.py`), and the crate
//! model gets the hull's ramp box and stern line (`cargo::CargoHull`). Everything else (carry, the
//! cabin hand-over, secure and release) is the ordinary cargo code. The single-case clamp of #371
//! (`clamp.glb`, anchor `clamp`) is no longer mounted here.
use super::geometry::Geometry;
use super::StarterShip;
use crate::cargo::{CargoHull, Crate, Crates};
use crate::restraint::{CaseKind, CaseLook, Fragile, SecureResult, ShipRails, Sturdy};
use bevy::math::DVec3;
use bevy::prelude::*;
use grab_core::fragility::ImpactMeter;
use grab_core::rails::{RailBay, RailSpot, SpotState};

/// One restraint spot's model: flush rails, footprint marks, a post with the node `latch`. Built in
/// ship axes, origin on the deck at the footprint's middle.
pub const RAIL_MODEL: &str = "ship/starter_trial/rail_spot.glb";
/// The spots of the bay (asset path relative to `content/`).
pub const RAILS_PATH: &str = "ship/starter_trial/rails.json";

/// The bay's rails from `rails.json`.
pub fn deck_rails() -> ShipRails {
    let path = std::path::Path::new(&crate::content_dir()).join(RAILS_PATH);
    let text = std::fs::read_to_string(&path).unwrap_or_else(|e| panic!("{}: {e}", path.display()));
    let v: serde_json::Value = serde_json::from_str(&text).unwrap_or_else(|e| panic!("{}: {e}", path.display()));
    let spots: Vec<RailSpot> = serde_json::from_value(v["spots"].clone()).unwrap_or_else(|e| panic!("{}: spots: {e}", path.display()));
    let bay = RailBay::new(spots).unwrap_or_else(|e| panic!("{}: {e}", path.display()));
    ShipRails { bay, model: RAIL_MODEL }
}

/// Which apron case a crate is, for scenarios and the report: the manifest anchor it started on.
#[derive(Component, Clone, Copy, Debug, PartialEq, Eq)]
pub struct TrialCase(pub &'static str);

pub fn plugin(app: &mut App) {
    app.add_systems(Startup, setup.after(super::spawn));
}

/// Ramp box and stern line from the manifest's `ramp_hinge` (the leaf at its lowered angle).
pub fn cargo_hull(geo: &Geometry) -> CargoHull {
    let h = geo.anchor("ramp_hinge");
    let drop = geo.anchor("ramp_lowered_deg").at.x.to_radians();
    let (w, len) = (h.size.x, h.size.y);
    // The stern ramp runs aft (+z, README); the box starts 1 m inside the bay as the Kackfass-1's did.
    let foot_z = h.at.z + len * drop.cos();
    CargoHull { ramp_min: DVec3::new(h.at.x - w * 0.5, -1.5, h.at.z - 1.0), ramp_max: DVec3::new(h.at.x + w * 0.5, h.at.y + 2.3, foot_z), stern_z: h.at.z, hold: geo.anchor("cargo_bay").at }
}

fn setup(mut commands: Commands, trial: Res<StarterShip>, table: Res<Crates>, tuning: Res<crate::tuning::Tuning>, crates: Query<(Entity, &Crate)>) {
    let Some(ship) = trial.ship else { return };
    commands.entity(ship).insert((cargo_hull(&trial.geo), deck_rails()));
    // The apron crates (`starter_ship::spawn`): the small one is the fragile instrument case, the
    // medium one a sturdy bolts case. TODO(initiator): which goods they stand for.
    for (e, c) in &crates {
        if c.ship.is_some() || c.item {
            continue;
        }
        match table.0.sizes[c.size].name.as_str() {
            "small" => commands.entity(e).insert((TrialCase("case_small"), CaseLook { kind: CaseKind::Instrument }, Fragile(ImpactMeter::new(tuning.grab.fragile)))),
            "medium" => commands.entity(e).insert((TrialCase("case_medium"), CaseLook { kind: CaseKind::Hardware }, Sturdy)),
            _ => continue,
        };
    }
}

// ---- Visuals (window only) ----

/// One spot's model on the ship, and its latch's angle about the ship's x axis.
#[derive(Component)]
pub struct RailVisual {
    pub spot: usize,
    /// 0 secured (arm lying aft along the wall), -pi/2 open (arm standing up).
    pub angle: f32,
}

/// A spot's state lamp: red while free, green while it holds a case.
#[derive(Component)]
struct RailLamp {
    spot: usize,
    mats: [Handle<StandardMaterial>; 2],
}

/// Latch swing speed (rad/s): about 0.3 s from open to secured.
const LATCH_SPEED: f32 = 5.0;
const LATCH_OPEN: f32 = -std::f32::consts::FRAC_PI_2;
/// Lamp on the post's inboard face just under the pivot (spot frame, m): `art/starter_ship/rails.py`
/// puts the post at x -0.85 and the pivot 1.2 m up, over a medium case.
const LAMP_AT: Vec3 = Vec3::new(-0.79, 1.03, 0.0);

pub fn window_plugin(app: &mut App) {
    // The case models and the damaged swap (the Home Run trial registers them for itself).
    crate::home_run::cases::window_plugin(app);
    app.add_systems(Update, (mount_rails, drive_rail_latches, rail_sounds.run_if(not(resource_exists::<super::sound::ShipAudio>)), scale_case_models).in_set(crate::phases::Frame::Sync));
}

fn mount_rails(mut commands: Commands, assets: Res<AssetServer>, ships: Query<(Entity, &ShipRails), Added<ShipRails>>, mut meshes: ResMut<Assets<Mesh>>, mut materials: ResMut<Assets<StandardMaterial>>) {
    for (ship, r) in &ships {
        // Shared by every spot: one mesh, two lamp materials.
        let lamp = meshes.add(Sphere::new(0.05).mesh().ico(1).unwrap());
        let mat = |m: &mut Assets<StandardMaterial>, c: Color, glow: LinearRgba| m.add(StandardMaterial { base_color: c, emissive: glow, ..default() });
        let mats = [mat(&mut materials, Color::srgb(0.9, 0.2, 0.15), LinearRgba::rgb(6.0, 0.6, 0.3)), mat(&mut materials, Color::srgb(0.2, 0.9, 0.35), LinearRgba::rgb(0.4, 6.0, 1.0))];
        let scene = assets.load(GltfAssetLabel::Scene(0).from_asset(r.model));
        for (i, spot) in r.bay.spots.iter().enumerate() {
            let at = spot.floor().as_vec3();
            commands.entity(ship).with_children(|c| {
                c.spawn((Name::new(format!("rail_spot_{}", spot.id)), RailVisual { spot: i, angle: LATCH_OPEN }, bevy::world_serialization::WorldAssetRoot(scene.clone()), Transform::from_translation(at), Visibility::default()));
                c.spawn((RailLamp { spot: i, mats: mats.clone() }, Mesh3d(lamp.clone()), MeshMaterial3d(mats[0].clone()), Transform::from_translation(at + LAMP_AT), Visibility::default()));
            });
        }
    }
}

fn drive_rail_latches(
    time: Res<Time>,
    ships: Query<&ShipRails>,
    parents: Query<&ChildOf>,
    mut visuals: Query<&mut RailVisual>,
    mut latches: Query<(Entity, &Name, &mut Transform)>,
    mut lamps: Query<(&RailLamp, &mut MeshMaterial3d<StandardMaterial>)>,
) {
    let Some(r) = ships.iter().next() else { return };
    let held = |i: usize| matches!(r.bay.state.get(i), Some(SpotState::Secured(_)));
    for (e, name, mut t) in &mut latches {
        if name.as_str() != "latch" {
            continue;
        }
        let Some(root) = parents.iter_ancestors(e).find(|a| visuals.contains(*a)) else { continue };
        let Ok(mut v) = visuals.get_mut(root) else { continue };
        let want = if held(v.spot) { 0.0 } else { LATCH_OPEN };
        let step = LATCH_SPEED * time.delta_secs();
        v.angle += (want - v.angle).clamp(-step, step);
        let rot = Quat::from_rotation_x(v.angle);
        if t.rotation != rot {
            t.rotation = rot;
        }
    }
    for (l, mut m) in &mut lamps {
        let want = &l.mats[held(l.spot) as usize];
        if m.0 != *want {
            m.0 = want.clone();
        }
    }
}

/// A short clack when a spot locks, a lighter clunk when it lets go.
fn rail_sounds(mut commands: Commands, mut results: MessageReader<SecureResult>, ships: Query<(), With<ShipRails>>, assets: Option<ResMut<Assets<crate::audio::SynthAudio>>>, mut handles: Local<Option<[Handle<crate::audio::SynthAudio>; 2]>>) {
    let Some(mut assets) = assets else { return };
    if ships.is_empty() {
        results.clear();
        return;
    }
    let [lock, clunk] = handles.get_or_insert_with(|| [assets.add(crate::audio::SynthAudio(crate::audio::Sound::Lock)), assets.add(crate::audio::SynthAudio(crate::audio::Sound::Clunk))]).clone();
    for r in results.read() {
        let (h, v) = match r {
            SecureResult::Secured(_) => (&lock, 0.7),
            SecureResult::Released(_) => (&clunk, 0.6),
            _ => continue,
        };
        commands.spawn((AudioPlayer(h.clone()), PlaybackSettings { mode: bevy::audio::PlaybackMode::Despawn, volume: bevy::audio::Volume::Linear(v), ..default() }));
    }
}

/// The case models are 0.5 m; a bigger case shows its model scaled to its box.
fn scale_case_models(crates: Query<&Crate>, mut scenes: Query<(&ChildOf, &mut Transform), With<crate::home_run::cases::CaseScene>>) {
    for (parent, mut t) in &mut scenes {
        let Ok(c) = crates.get(parent.parent()) else { continue };
        let s = (c.body.half / 0.25).as_vec3();
        if t.scale != s {
            t.scale = s;
        }
    }
}
