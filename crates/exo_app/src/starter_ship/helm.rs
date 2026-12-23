//! The starter ship's bridge helm (#369): the seated pilot eye, a safe spot to stand up at, the
//! chair's collider and (window runs) the chair-and-console model `helm.glb`.
//!
//! Ships without these components keep the old helm: the chase camera while seated and the fixed
//! `Helm::stand` spot on F.
use super::geometry::Geometry;
use super::StarterShip;
use crate::cargo::{crate_world, Crate};
use crate::ship::{in_cabin, CabinShape, Helm, Ship};
use crate::walker::{cabin_frame, CabinFloor, Player};
use crate::Layer;
use avian3d::prelude::*;
use bevy::math::{DQuat, DVec2, DVec3};
use bevy::prelude::*;
use bevy::world_serialization::WorldAssetRoot;

/// Model of the chair, console instruments, grab rail and sight notch (`art/starter_ship/helm.py`).
pub const MODEL: &str = "ship/starter_trial/helm.glb";

/// Seated eye above the deck (m): a sitting adult's eye, so the bow sill and console stay below
/// the line of sight and the ground ahead shows through the lower glass.
pub const EYE_ABOVE_DECK: f64 = 1.2;
/// Eye ahead of the seat's floor point (m, along the view): the head leans a little over the pan.
pub const EYE_AHEAD: f64 = 0.05;
/// Resting view pitch while seated (deg, negative looks down): the horizon sits in the upper third
/// of the glass and the ground ahead in the lower.
pub const PITCH_DEG: f64 = -6.0;

/// The chair's collider in seat space (x starboard, y up, z along -forward), metres: pan, back
/// and pedestal as one box, so nobody walks through the chair. Stand spots keep clear of it.
pub const CHAIR_HALF: DVec3 = DVec3::new(0.36, 0.67, 0.37);
/// Chair box centre above and behind the seat's floor point (back sits behind the pan).
pub const CHAIR_CENTRE: DVec3 = DVec3::new(0.0, 0.67, 0.07);

/// First-person seated view of a ship's helm, ship space. A ship without it keeps the chase camera.
#[derive(Component, Clone, Copy, Debug, PartialEq)]
pub struct HelmView {
    pub eye: DVec3,
    /// Level view direction (unit, ship space).
    pub forward: DVec3,
    pub pitch: f64,
}

impl HelmView {
    pub fn for_helm(h: &Helm) -> HelmView {
        let fwd = DVec3::new(h.forward.x, 0.0, h.forward.z).normalize_or(DVec3::NEG_Z);
        HelmView { eye: h.seat + DVec3::Y * EYE_ABOVE_DECK + fwd * EYE_AHEAD, forward: fwd, pitch: PITCH_DEG.to_radians() }
    }

    /// Eye and view rotation in ship space; `look` is the flight camera's look-ahead (x pitch, y yaw, rad).
    /// `head` is where the pilot turned their head (x pitch, y yaw to port, rad, `hands.rs`).
    pub fn local_pose(&self, look: DVec2, head: DVec2) -> (DVec3, DQuat) {
        let base = walker_core::look_rot(walker_core::look_dir(self.forward, DVec3::Y, self.pitch), DVec3::Y);
        (self.eye, DQuat::from_rotation_y(head.y) * base * DQuat::from_rotation_x(head.x) * DQuat::from_rotation_y(look.y) * DQuat::from_rotation_x(look.x))
    }
}

/// Where F would put a seated pilot of this ship: refreshed every tick while someone sits.
/// `None` while nobody sits; `Err` carries the reason shown in the prompt.
#[derive(Component, Clone, Debug, Default, PartialEq)]
pub struct HelmExit {
    pub spot: Option<Result<DVec3, String>>,
}

impl HelmExit {
    /// The stand spot F uses, or the refusal; the fixed `Helm::stand` when nothing was checked.
    pub fn resolve(exit: Option<&HelmExit>, helm: &Helm) -> Result<DVec3, String> {
        match exit.and_then(|e| e.spot.clone()) {
            Some(r) => r,
            None => Ok(helm.stand),
        }
    }
}

#[derive(Component)]
pub struct HelmModel;

#[derive(Component)]
pub struct HelmChair;

pub fn plugin(app: &mut App) {
    app.add_systems(Startup, setup.after(super::spawn));
    app.add_systems(FixedUpdate, update_exit.before(crate::interact::interaction).in_set(crate::phases::Fx::Walker));
}

/// Window runs: the helm model.
pub fn window(app: &mut App) {
    app.add_systems(PostStartup, add_model);
}

/// Floor spots to stand on after F, ship space: the manifest's stand spot first, then beside it,
/// beside the chair, and further back. All at the stand spot's height (one deck).
pub fn exit_candidates(seat: DVec3, stand: DVec3, forward: DVec3) -> Vec<DVec3> {
    let fwd = DVec3::new(forward.x, 0.0, forward.z).normalize_or(DVec3::NEG_Z);
    let right = fwd.cross(DVec3::Y);
    let on_deck = |p: DVec3| DVec3::new(p.x, stand.y, p.z);
    vec![
        stand,
        stand + right * 0.8,
        stand - right * 0.8,
        on_deck(seat + right * 0.95),
        on_deck(seat - right * 0.95),
        stand - fwd * 0.7,
        stand - fwd * 0.7 + right * 0.8,
        stand - fwd * 0.7 - right * 0.8,
    ]
}

/// What keeps a spot from being stood on.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Blocker {
    Crate,
    Structure,
    OutsideCabin,
}

impl Blocker {
    pub fn text(self) -> &'static str {
        match self {
            Blocker::Crate => "no room to stand: cargo in the way",
            Blocker::Structure => "no room to stand: blocked",
            Blocker::OutsideCabin => "no room to stand",
        }
    }
}

/// The first clear candidate, or the reason the first one (the usual stand spot) is blocked.
pub fn choose_exit(candidates: &[DVec3], mut blocked: impl FnMut(DVec3) -> Option<Blocker>) -> Result<DVec3, Blocker> {
    let mut first = None;
    for &c in candidates {
        match blocked(c) {
            None => return Ok(c),
            Some(b) => {
                first.get_or_insert(b);
            }
        }
    }
    Err(first.unwrap_or(Blocker::OutsideCabin))
}

/// Does an upright capsule (feet point, `radius`, total `height`, along +y) overlap a box
/// (`centre`, `rot`, half extents)? All in one frame. Conservative enough for a stand-spot check:
/// points along the capsule's axis against the box grown by the radius.
pub fn capsule_hits_box(feet: DVec3, radius: f64, height: f64, centre: DVec3, rot: DQuat, half: DVec3) -> bool {
    let inv = rot.inverse();
    let (a, b) = (feet + DVec3::Y * radius, feet + DVec3::Y * (height - radius));
    (0..=8).any(|i| {
        let p = a.lerp(b, i as f64 / 8.0);
        let l = inv * (p - centre);
        let q = l.clamp(-half, half);
        (l - q).length() < radius
    })
}

/// The trial ship gets the seated view, the exit check and the chair collider.
fn setup(mut commands: Commands, trial: Res<StarterShip>, helms: Query<&Helm>) {
    let Some(ship) = trial.ship else { return };
    // `hull::add_hull` inserted the Helm through commands; read it from the manifest the same way.
    let helm = helms.get(ship).copied().unwrap_or_else(|_| helm_from(&trial.geo));
    let (pos, rot) = chair_pose(&helm);
    // #378: the manifest's `pilot_eye` anchor places the seated eye; without it the default height.
    let mut view = HelmView::for_helm(&helm);
    if let Some(eye) = trial.geo.anchors.get("pilot_eye") {
        view.eye = eye.at;
    }
    commands.entity(ship).insert((view, HelmExit::default(), crate::view::ExteriorHull::from_boxes(trial.geo.boxes.iter().map(|b| (b.centre, b.size)))));
    commands.entity(ship).with_children(|c| {
        c.spawn((
            Transform::from_translation(pos.as_vec3()).with_rotation(rot.as_quat()),
            Collider::cuboid((CHAIR_HALF.x * 2.0) as f32, (CHAIR_HALF.y * 2.0) as f32, (CHAIR_HALF.z * 2.0) as f32),
            CollisionLayers::new(Layer::Ship, [Layer::World, Layer::Ship, Layer::Crate]),
            HelmChair,
            Name::new("hull:helm_chair"),
        ));
    });
}

pub fn helm_from(geo: &Geometry) -> Helm {
    let seat = geo.anchor("seat");
    Helm { seat: seat.at + DVec3::Y * 0.02, stand: geo.anchor("seat_stand").at + DVec3::Y * 0.02, forward: seat.forward }
}

/// Seat space to ship space: the rotation turns -z onto the helm's forward.
fn seat_rot(helm: &Helm) -> DQuat {
    let fwd = DVec3::new(helm.forward.x, 0.0, helm.forward.z).normalize_or(DVec3::NEG_Z);
    DQuat::from_rotation_arc(DVec3::NEG_Z, fwd)
}

/// Chair collider centre and rotation, ship space.
pub fn chair_pose(helm: &Helm) -> (DVec3, DQuat) {
    let r = seat_rot(helm);
    (helm.seat + r * CHAIR_CENTRE, r)
}

#[allow(clippy::too_many_arguments)]
fn update_exit(
    tuning: Res<crate::tuning::Tuning>,
    trial: Res<StarterShip>,
    spatial: SpatialQuery,
    players: Query<&Player>,
    mut ships: Query<(&Position, &Rotation, &Helm, Option<&CabinShape>, &mut HelmExit), With<Ship>>,
    floors: Query<(&ChildOf, &Position, &Rotation, &ColliderTransform), With<CabinFloor>>,
    crates: Query<&Crate>,
) {
    let Some(ship) = trial.ship else { return };
    let Ok((sp, sr, helm, shape, mut exit)) = ships.get_mut(ship) else { return };
    let seated = players.single().is_ok_and(|p| p.seated && p.ship == Some(ship));
    if !seated {
        if exit.spot.is_some() {
            exit.spot = None;
        }
        return;
    }
    let frame = cabin_frame(ship, (sp, sr), &floors);
    let cfg = &tuning.walker;
    let (radius, height) = (cfg.radius, cfg.height);
    // Lifted off the floor top so the deck itself is not an overlap; the walker's step handles the rest.
    let lift = 0.06;
    let capsule = Collider::capsule(radius as f32, (height - 2.0 * radius) as f32);
    let filter = SpatialQueryFilter::from_mask([Layer::Ship, Layer::Crate]);
    let local_crates: Vec<(DVec3, DQuat, DVec3)> = crates
        .iter()
        .map(|c| {
            let (centre, rot) = crate_world(c, &frame);
            (frame.to_local(centre), frame.rot.inverse() * rot, c.body.half)
        })
        .collect();
    let blocked = |p: DVec3| {
        if !in_cabin(shape, p + DVec3::Y * 0.05, -0.05) {
            return Some(Blocker::OutsideCabin);
        }
        let feet = p + DVec3::Y * lift;
        if local_crates.iter().any(|&(c, r, h)| capsule_hits_box(feet, radius, height - lift, c, r, h)) {
            return Some(Blocker::Crate);
        }
        let centre = frame.to_world(feet + DVec3::Y * (height - lift) * 0.5);
        let hits = spatial.shape_intersections(&capsule, centre, frame.rot.as_quat(), &filter);
        if hits.is_empty() {
            None
        } else if hits.iter().any(|h| crates.contains(*h)) {
            Some(Blocker::Crate)
        } else {
            Some(Blocker::Structure)
        }
    };
    let spot = Some(choose_exit(&exit_candidates(helm.seat, helm.stand, helm.forward), blocked).map_err(|b| b.text().to_string()));
    if exit.spot != spot {
        exit.spot = spot;
    }
}

fn add_model(mut commands: Commands, trial: Res<StarterShip>, assets: Res<AssetServer>) {
    let Some(ship) = trial.ship else { return };
    let helm = helm_from(&trial.geo);
    // Blender builds bow +X, so glTF +X; turning +90 deg about y puts it on -z, then onto the helm's forward.
    let rot = seat_rot(&helm) * DQuat::from_rotation_y(std::f64::consts::FRAC_PI_2);
    let at = trial.geo.anchor("seat").at;
    commands.entity(ship).with_children(|c| {
        c.spawn((
            WorldAssetRoot(assets.load(GltfAssetLabel::Scene(0).from_asset(MODEL))),
            Transform::from_translation(at.as_vec3()).with_rotation(rot.as_quat()),
            Visibility::default(),
            HelmModel,
            Name::new("helm model"),
        ));
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    const SEAT: DVec3 = DVec3::new(0.0, 4.12, -11.8);
    const STAND: DVec3 = DVec3::new(0.0, 4.12, -10.6);

    #[test]
    fn the_stand_spot_comes_first_and_all_candidates_are_on_its_deck() {
        let c = exit_candidates(SEAT, STAND, DVec3::NEG_Z);
        assert_eq!(c[0], STAND);
        assert!(c.iter().all(|p| (p.y - STAND.y).abs() < 1e-9));
        // None of them inside the chair.
        let helm = Helm { seat: SEAT, stand: STAND, forward: DVec3::NEG_Z };
        let (cc, cr) = chair_pose(&helm);
        for p in &c {
            assert!(!capsule_hits_box(*p + DVec3::Y * 0.06, 0.35, 1.74, cc, cr, CHAIR_HALF), "candidate {p} in the chair");
        }
    }

    #[test]
    fn a_blocked_stand_spot_falls_back_to_the_next_clear_one() {
        let c = exit_candidates(SEAT, STAND, DVec3::NEG_Z);
        let got = choose_exit(&c, |p| (p == STAND).then_some(Blocker::Crate));
        assert_eq!(got, Ok(c[1]));
    }

    #[test]
    fn all_blocked_refuses_with_the_stand_spots_reason() {
        let c = exit_candidates(SEAT, STAND, DVec3::NEG_Z);
        let got = choose_exit(&c, |p| Some(if p == STAND { Blocker::Crate } else { Blocker::Structure }));
        assert_eq!(got, Err(Blocker::Crate));
        assert!(choose_exit(&[], |_| None).is_err());
    }

    #[test]
    fn capsule_box_overlap() {
        let feet = DVec3::new(0.0, 0.0, 0.0);
        // A 1 m crate right on the spot, next to it, just out of reach and on a shelf above the head.
        assert!(capsule_hits_box(feet, 0.35, 1.8, DVec3::new(0.0, 0.5, 0.0), DQuat::IDENTITY, DVec3::splat(0.5)));
        assert!(capsule_hits_box(feet, 0.35, 1.8, DVec3::new(0.8, 0.5, 0.0), DQuat::IDENTITY, DVec3::splat(0.5)));
        assert!(!capsule_hits_box(feet, 0.35, 1.8, DVec3::new(0.9, 0.5, 0.0), DQuat::IDENTITY, DVec3::splat(0.5)));
        assert!(!capsule_hits_box(feet, 0.35, 1.8, DVec3::new(0.0, 2.4, 0.0), DQuat::IDENTITY, DVec3::splat(0.5)));
        // Turned 45 deg, its corner reaches further.
        let r = DQuat::from_rotation_y(std::f64::consts::FRAC_PI_4);
        assert!(capsule_hits_box(feet, 0.35, 1.8, DVec3::new(1.0, 0.5, 0.0), r, DVec3::splat(0.5)));
    }

    #[test]
    fn the_seated_eye_sits_above_the_seat_and_looks_forward_and_down() {
        let h = HelmView::for_helm(&Helm { seat: SEAT, stand: STAND, forward: DVec3::NEG_Z });
        assert!((h.eye.y - SEAT.y - EYE_ABOVE_DECK).abs() < 1e-9);
        let (_, r) = h.local_pose(DVec2::ZERO, DVec2::ZERO);
        let look = r * DVec3::NEG_Z;
        assert!(look.z < -0.9 && look.y < 0.0, "look {look}");
        assert!(((r * DVec3::Y).dot(DVec3::Y)) > 0.99);
    }
}
