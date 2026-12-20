//! Cargo of the starter-ship trial (#371): the two apron crates become cases (symbols, impact
//! rule, the restraint's verbs), the lower bay gets one clamp from the manifest anchor `clamp`,
//! and the crate model gets the hull's ramp box and stern line (`cargo::CargoHull`). Everything
//! else (carry, the cabin hand-over, secure and release) is the ordinary cargo code.
use super::geometry::Geometry;
use super::StarterShip;
use crate::cargo::{CargoHull, Crate, Crates};
use crate::restraint::{CaseKind, CaseLook, Fragile, ShipRestraint, Sturdy};
use bevy::math::DVec3;
use bevy::prelude::*;
use grab_core::fragility::ImpactMeter;
use grab_core::restraint::{Restraint, RestraintState};

/// The clamp model, origin on the floor under the case centre (same convention as the Home Run
/// restraint: open side toward the restraint's forward, node `latch`).
pub const CLAMP_MODEL: &str = "ship/starter_trial/clamp.glb";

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
    CargoHull { ramp_min: DVec3::new(h.at.x - w * 0.5, -1.5, h.at.z - 1.0), ramp_max: DVec3::new(h.at.x + w * 0.5, h.at.y + 2.3, foot_z), stern_z: h.at.z }
}

/// The bay's one clamp, sized for the small case (0.5 m). TODO(initiator): the medium case gets no
/// clamp of its own; the prompt refuses it ("Does not fit").
pub fn clamp_restraint(geo: &Geometry, table: &grab_core::CrateTable) -> ShipRestraint {
    let a = geo.anchor("clamp");
    let half = table.get("small").expect("small crate").extents.map(|e| e * 0.5);
    ShipRestraint { def: Restraint::on_floor(a.at, a.forward, half), state: RestraintState::Empty, model: CLAMP_MODEL }
}

fn setup(mut commands: Commands, trial: Res<StarterShip>, table: Res<Crates>, tuning: Res<crate::tuning::Tuning>, crates: Query<(Entity, &Crate)>) {
    let Some(ship) = trial.ship else { return };
    commands.entity(ship).insert((cargo_hull(&trial.geo), clamp_restraint(&trial.geo, &table.0)));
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

/// The clamp's state lamp: red while open, green while it holds a case.
#[derive(Component)]
struct ClampLamp([Handle<StandardMaterial>; 2]);

pub fn window_plugin(app: &mut App) {
    // The case models and the damaged swap (the Home Run trial registers them for itself).
    crate::home_run::cases::window_plugin(app);
    app.add_systems(Update, (add_lamp, drive_lamp, scale_case_models).in_set(crate::phases::Frame::Sync));
}

fn add_lamp(mut commands: Commands, ships: Query<(Entity, &ShipRestraint), Added<ShipRestraint>>, mut meshes: ResMut<Assets<Mesh>>, mut materials: ResMut<Assets<StandardMaterial>>) {
    for (ship, r) in &ships {
        if r.model != CLAMP_MODEL {
            continue;
        }
        let mat = |m: &mut Assets<StandardMaterial>, c: Color, glow: LinearRgba| m.add(StandardMaterial { base_color: c, emissive: glow, ..default() });
        let mats = [mat(&mut materials, Color::srgb(0.9, 0.2, 0.15), LinearRgba::rgb(6.0, 0.6, 0.3)), mat(&mut materials, Color::srgb(0.2, 0.9, 0.35), LinearRgba::rgb(0.4, 6.0, 1.0))];
        // On top of the back frame, behind the case (forward points out of the open side).
        let at = r.def.floor() - r.def.forward * 0.36 + DVec3::Y * 0.82;
        commands.entity(ship).with_children(|c| {
            c.spawn((ClampLamp(mats.clone()), Mesh3d(meshes.add(Sphere::new(0.06))), MeshMaterial3d(mats[0].clone()), Transform::from_translation(at.as_vec3()), Visibility::default()));
        });
    }
}

fn drive_lamp(ships: Query<&ShipRestraint>, mut lamps: Query<(&ClampLamp, &mut MeshMaterial3d<StandardMaterial>)>) {
    let Some(r) = ships.iter().next() else { return };
    let want = (r.state != RestraintState::Empty) as usize;
    for (l, mut m) in &mut lamps {
        if m.0 != l.0[want] {
            m.0 = l.0[want].clone();
        }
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
