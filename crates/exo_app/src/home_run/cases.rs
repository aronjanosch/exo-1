//! Trial cases (#353): a fragile instrument case and a standard hardware case, their models and
//! spawn. The ship's restraint and the impact rule live in `crate::restraint`. The cases are ordinary
//! small crates (`crate_bundle`), so every physics path (carry, cabin sweep, Avian body outside)
//! applies to them unchanged.
use crate::cargo::{crate_bundle, Crate};
use crate::restraint::{CaseKind, CaseLook, Fragile, Sturdy};
use bevy::math::DVec3;
use bevy::prelude::*;
use grab_core::fragility::ImpactMeter;
use grab_core::{CrateTable, GrabConfig};

/// A case below this condition shows its damaged model.
pub const DAMAGED_BELOW: f64 = 0.6;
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

/// Scene child of a case crate: which model it shows.
#[derive(Component)]
pub struct CaseScene {
    pub kind: CaseKind,
    pub damaged: bool,
}

pub fn window_plugin(app: &mut App) {
    app.add_systems(Update, (add_case_visuals, swap_damaged).chain().in_set(crate::phases::Frame::Sync));
}

fn case_path(kind: CaseKind, damaged: bool) -> &'static str {
    match (kind, damaged) {
        (CaseKind::Instrument, false) => "home_run/cases/case_instrument.glb",
        (CaseKind::Instrument, true) => "home_run/cases/case_instrument_damaged.glb",
        (CaseKind::Hardware, _) => "home_run/cases/case_hardware.glb",
    }
}

/// Model as the child of a crate, replacing the box mesh.
pub fn case_scene(kind: CaseKind, damaged: bool, assets: &AssetServer) -> impl Bundle {
    (CaseScene { kind, damaged }, WorldAssetRoot(assets.load(GltfAssetLabel::Scene(0).from_asset(case_path(kind, damaged)))), Transform::default(), Visibility::default())
}

fn swap_damaged(mut commands: Commands, assets: Res<AssetServer>, scenes: Query<(Entity, &ChildOf, &CaseScene)>, crates: Query<&Crate>) {
    for (e, parent, s) in &scenes {
        let Ok(c) = crates.get(parent.parent()) else { continue };
        if s.kind == CaseKind::Instrument && !s.damaged && c.condition < DAMAGED_BELOW {
            commands.entity(e).despawn();
            commands.spawn((case_scene(s.kind, true, &assets), ChildOf(parent.parent())));
        }
    }
}

/// A case shows its model instead of the generic crate box (`cargo::add_crate_visuals` skips it).
fn add_case_visuals(mut commands: Commands, assets: Res<AssetServer>, q: Query<(Entity, &CaseLook), Added<Crate>>) {
    for (e, look) in &q {
        commands.entity(e).insert(crate::origin::WorldPose::default()).with_children(|p| {
            p.spawn(case_scene(look.kind, false, &assets));
        });
    }
}
