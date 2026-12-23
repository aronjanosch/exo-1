//! Trial cases (#353): a fragile instrument case and a standard hardware case, their models and
//! spawn. The ship's restraint and the impact rule live in `crate::restraint`. The cases are ordinary
//! small crates (`crate_bundle`), so every physics path (carry, cabin sweep, Avian body outside)
//! applies to them unchanged.
use crate::cargo::{crate_bundle, Crate};
use crate::restraint::{CaseKind, CaseLook, Fragile, Sturdy};
use bevy::math::DVec3;
use bevy::prelude::*;
use grab_core::fragility::ImpactMeter;
use grab_core::{CaseState, CrateTable, GrabConfig};

/// Crate size row both cases use (0.5 m, 15 kg).
pub const CASE_SIZE: &str = "small";

/// A case entity with its crate body, look and impact rule. The integration binds its goods.
pub fn spawn_case(commands: &mut Commands, table: &CrateTable, cfg: &GrabConfig, kind: CaseKind, ship: Option<Entity>, pos: DVec3, forward: DVec3) -> Entity {
    let mut e = commands.spawn((crate_bundle(table, CASE_SIZE, ship, pos, forward), CaseLook { kind }));
    match kind {
        CaseKind::Instrument => e.insert(Fragile(ImpactMeter::new(cfg.fragile))),
        CaseKind::Hardware => e.insert(Sturdy),
    };
    e.id()
}

// ---- Visuals (window only) ----

use bevy::world_serialization::WorldAssetRoot;

/// Scene child of a case crate: which state of its model it shows.
#[derive(Component)]
pub struct CaseScene {
    pub kind: CaseKind,
    pub state: CaseState,
}

/// One of the three models in a case's file; exactly one of them is visible.
#[derive(Component)]
struct StateModel {
    scene: Entity,
    state: CaseState,
}

pub fn window_plugin(app: &mut App) {
    app.add_systems(Update, (add_case_visuals, find_state_models, show_state, drop_stand_in).chain().in_set(crate::phases::Frame::Sync));
}

fn case_path(kind: CaseKind) -> &'static str {
    match kind {
        CaseKind::Instrument => "home_run/cases/case_instrument_states.glb",
        CaseKind::Hardware => "home_run/cases/case_hardware_states.glb",
    }
}

/// Model as the child of a crate, replacing the box mesh.
pub fn case_scene(kind: CaseKind, assets: &AssetServer) -> impl Bundle {
    (CaseScene { kind, state: CaseState::Intact }, WorldAssetRoot(assets.load(GltfAssetLabel::Scene(0).from_asset(case_path(kind)))), Transform::default(), Visibility::default())
}

/// The state nodes of a scene that just appeared.
fn find_state_models(mut commands: Commands, named: Query<(Entity, &Name), Added<Name>>, parents: Query<&ChildOf>, scenes: Query<(), With<CaseScene>>) {
    for (e, name) in &named {
        let state = match name.as_str() {
            "state_intact" => CaseState::Intact,
            "state_battered" => CaseState::Battered,
            "state_wrecked" => CaseState::Wrecked,
            _ => continue,
        };
        if let Some(scene) = parents.iter_ancestors(e).find(|a| scenes.contains(*a)) {
            // Hidden until `show_state` picks one: all three lie in the same place.
            commands.entity(e).insert((StateModel { scene, state }, Visibility::Hidden));
        }
    }
}

fn show_state(tuning: Res<crate::tuning::Tuning>, crates: Query<&Crate>, mut scenes: Query<(&ChildOf, &mut CaseScene)>, mut models: Query<(&StateModel, &mut Visibility)>) {
    for (parent, mut s) in &mut scenes {
        let Ok(c) = crates.get(parent.parent()) else { continue };
        let look = match s.kind {
            CaseKind::Instrument => tuning.grab.look,
            CaseKind::Hardware => tuning.grab.look_bolts,
        };
        let state = look.state(c.condition);
        if s.state != state {
            s.state = state;
        }
    }
    for (m, mut vis) in &mut models {
        let on = scenes.get(m.scene).is_ok_and(|(_, s)| s.state == m.state);
        vis.set_if_neq(if on { Visibility::Inherited } else { Visibility::Hidden });
    }
}

/// A case shows its model instead of the generic crate box (`cargo::add_crate_visuals` skips it).
fn add_case_visuals(
    mut commands: Commands,
    assets: Res<AssetServer>,
    mut meshes: ResMut<Assets<Mesh>>,
    mut materials: ResMut<Assets<StandardMaterial>>,
    q: Query<(Entity, &CaseLook, &Crate), Added<Crate>>,
) {
    for (e, look, c) in &q {
        // A plain box stands in until the model's scene has loaded, so a case is never invisible.
        let h = c.body.half.as_vec3();
        let colour = match look.kind {
            CaseKind::Instrument => Color::srgb(0.9, 0.75, 0.2),
            CaseKind::Hardware => Color::srgb(0.3, 0.55, 0.7),
        };
        commands.entity(e).insert((crate::origin::WorldPose::default(), StandIn, Mesh3d(meshes.add(Cuboid::from_size(h * 2.0))), MeshMaterial3d(materials.add(StandardMaterial { base_color: colour, perceptual_roughness: 0.9, ..default() })))).with_children(|p| {
            p.spawn(case_scene(look.kind, &assets));
        });
    }
}

/// The box shown while the model loads.
#[derive(Component)]
struct StandIn;

fn drop_stand_in(mut commands: Commands, boxes: Query<(Entity, &Children), With<StandIn>>, scenes: Query<&Children, With<CaseScene>>) {
    for (e, kids) in &boxes {
        if kids.iter().any(|k| scenes.get(k).is_ok_and(|c| !c.is_empty())) {
            commands.entity(e).remove::<(StandIn, Mesh3d, MeshMaterial3d<StandardMaterial>)>();
        }
    }
}
