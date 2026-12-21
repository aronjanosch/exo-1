//! Ship-wide restraint and fragility (#353): the restraint on the ship that holds one crate,
//! the impact rule for fragile crates, and the latch model. Cargo code uses this module; it does
//! not know the trial cases. A ship has either the one-case pocket (`ShipRestraint`, Home Run) or
//! deck rails with several spots that lock a case where it rests (`ShipRails`, #382).
use crate::cargo::{Crate, CrateInterp};
use crate::grab::Grab;
use crate::ship::Ship;
use crate::walker::Player;
use bevy::math::DVec3;
use bevy::prelude::*;
use bevy::world_serialization::WorldAssetRoot;
use grab_core::fragility::{apply_loss, ImpactMeter};
use grab_core::rails::{DeckCase, Obstacle, RailBay, RailRefusal, RailRelease, RailSecure, SpotState, UnlatchRefusal};
use grab_core::restraint::{try_release, try_secure, CaseQuery, ReleaseRefusal, Restraint, RestraintState, SecureAction, SecureRefusal};
use grab_core::GrabConfig;

/// How long after an F set-down the first contact counts as a set-down (s).
pub const SETDOWN_WINDOW_S: f64 = 1.0;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CaseKind {
    /// Fragile: loses condition on hard impacts while loose.
    Instrument,
    /// Standard: never loses condition.
    Hardware,
}

#[derive(Component, Clone, Copy, Debug)]
pub struct CaseLook {
    pub kind: CaseKind,
}

/// Whether the actor holds a case that the restraint would take, for the prompt.
pub fn name_of(kind: CaseKind) -> &'static str {
    match kind {
        CaseKind::Instrument => "Instrument case",
        CaseKind::Hardware => "Bolts case",
    }
}

/// Impact meter of a loose fragile case.
#[derive(Component, Debug)]
pub struct Fragile(pub ImpactMeter);

/// A standard case: never loses condition (the generic crate rule does not apply either).
#[derive(Component)]
pub struct Sturdy;

/// The case sits in the ship's restraint: locked in its pose (not on the grid plates, not
/// grabbable until released).
#[derive(Component)]
pub struct Secured;

/// The restraint of a ship: its definition and what it holds.
#[derive(Component, Debug)]
pub struct ShipRestraint {
    pub def: Restraint,
    pub state: RestraintState,
    /// Model (asset path) placed under the ship at the pocket's floor point; it carries the node `latch`.
    pub model: &'static str,
}

impl ShipRestraint {
    pub fn kackfass_1() -> ShipRestraint {
        ShipRestraint { def: Restraint::KACKFASS_1, state: RestraintState::Empty, model: "home_run/cases/restraint.glb" }
    }
}

#[derive(Message, Clone, Copy, Debug, PartialEq, Eq)]
pub enum SecureRequest {
    Secure(Entity),
    Release(Entity),
}

#[derive(Message, Clone, Copy, Debug, PartialEq, Eq)]
pub enum SecureResult {
    Secured(Entity),
    Released(Entity),
    Refused(Entity, SecureRefusal),
    ReleaseRefused(Entity, ReleaseRefusal),
    /// Deck rails (#382).
    RailRefused(Entity, RailRefusal),
    UnlatchRefused(Entity, UnlatchRefusal),
}

/// Short reason for the prompt note.
pub fn refusal_text(r: SecureRefusal) -> &'static str {
    match r {
        SecureRefusal::OutOfReach => "Too far from the restraint",
        SecureRefusal::Occupied => "Restraint taken",
        SecureRefusal::NotInThisShip => "Not in this ship",
        SecureRefusal::CaseHeld => "Held by someone else",
        SecureRefusal::PoseBlocked => "Something is in the way",
        SecureRefusal::WrongSize => "Does not fit",
    }
}

/// Scenario log of fragile impact samples (a step with an impact speed above 0.25 m/s).
#[derive(Resource, Default, Debug)]
pub struct FragileLog {
    pub samples: Vec<FragileSample>,
}

#[derive(Clone, Copy, Debug)]
pub struct FragileSample {
    pub e: Entity,
    pub t: f64,
    pub speed: f64,
    pub loss: f64,
}

/// Condition lost to this step's impact. Fragile cases go by their meter (once per impact),
/// standard cases never lose, other crates by the generic rule. A held case takes nothing: the
/// hands absorb what the hold force pushes into the ground, a ramp edge or the hull; only a case
/// that is loose (dropped, thrown, bumped out of the hands) can be hurt.
#[allow(clippy::too_many_arguments)]
pub fn apply_impact(e: Entity, c: &mut Crate, held: bool, fragile: Option<&mut Fragile>, sturdy: bool, cfg: &GrabConfig, dt: f64, t: f64, log: Option<&mut FragileLog>) {
    if held {
        c.body.impact = 0.0;
    }
    let speed = c.body.impact;
    match fragile {
        Some(f) => {
            let loss = f.0.observe(speed, dt).unwrap_or(0.0);
            c.condition = apply_loss(c.condition, loss);
            if let Some(l) = log
                && (speed > 0.25 || loss > 0.0)
            {
                l.samples.push(FragileSample { e, t, speed, loss });
            }
        }
        None if sturdy => {}
        None => c.condition = (c.condition - grab_core::impact_loss(cfg, speed)).max(0.0),
    }
}

/// Cabin crates (and the walker) in the pocket's footprint keep the case from going in.
pub fn pose_clear<'a>(def: &Restraint, case: Entity, ship: Entity, walker_local: Option<DVec3>, others: impl Iterator<Item = (Entity, &'a Crate)>) -> bool {
    let crate_in = others.into_iter().any(|(o, c)| o != case && c.ship == Some(ship) && (c.body.pos - def.pose).abs().max_element() < 0.5);
    let walker_in = walker_local.is_some_and(|w| (w.x - def.pose.x).abs() < 0.55 && (w.z - def.pose.z).abs() < 0.55);
    !crate_in && !walker_in
}

/// What F would do with this case now, by the pure rules.
pub fn secure_verdict(r: &ShipRestraint, ship: Entity, case: Entity, c: &Crate, held_by_actor: bool, actor_local: DVec3, clear: bool) -> Result<SecureAction, SecureRefusal> {
    let q = CaseQuery { key: case.to_bits(), in_ship: c.ship == Some(ship), held_by_other: false, held_by_actor, half: c.body.half, pose_clear: clear };
    try_secure(&r.def, &r.state, q, actor_local)
}

pub fn release_verdict(r: &ShipRestraint, actor_local: DVec3) -> Result<(), ReleaseRefusal> {
    try_release(&r.def, &r.state, actor_local).map(|_| ())
}

pub fn plugin(app: &mut App) {
    app.add_message::<SecureRequest>().add_message::<SecureResult>();
    app.add_systems(FixedUpdate, (restraint_step, rails_step).chain().before(crate::grab::grab_step).in_set(crate::phases::Fx::Cargo));
}

#[allow(clippy::type_complexity, clippy::too_many_arguments)]
pub fn restraint_step(
    mut commands: Commands,
    mut requests: MessageReader<SecureRequest>,
    mut results: MessageWriter<SecureResult>,
    mut grab: ResMut<Grab>,
    players: Query<&Player>,
    mut ships: Query<(Entity, &mut ShipRestraint), With<Ship>>,
    mut crates: Query<(Entity, &mut Crate, &mut CrateInterp, Option<&mut Fragile>)>,
) {
    for e in std::mem::take(&mut grab.set_down) {
        if let Ok((.., Some(mut f))) = crates.get_mut(e) {
            f.0.arm_setdown(SETDOWN_WINDOW_S);
        }
    }
    let Some((ship_e, mut rest)) = ships.iter_mut().next() else { return };
    let Ok(pl) = players.single() else { return };
    let actor = if pl.ship == Some(ship_e) { pl.w.pos } else { DVec3::splat(f64::INFINITY) };
    let walker = (pl.ship == Some(ship_e)).then_some(pl.w.pos);
    for req in requests.read().copied().collect::<Vec<_>>() {
        match req {
            SecureRequest::Secure(e) => {
                let clear = pose_clear(&rest.def, e, ship_e, walker, crates.iter().map(|(o, c, ..)| (o, &*c)));
                let Ok((_, mut c, mut interp, frag)) = crates.get_mut(e) else { continue };
                let held = grab.held.is_some_and(|h| h.crate_e == e);
                match secure_verdict(&rest, ship_e, e, &c, held, actor, clear) {
                    Err(r) => {
                        results.write(SecureResult::Refused(e, r));
                    }
                    Ok(a) => {
                        if a.release_hold {
                            grab.release();
                        }
                        c.body.pos = a.pose;
                        c.body.forward = a.forward;
                        c.body.up = DVec3::Y;
                        c.body.vel = a.vel_local;
                        c.body.impact = 0.0;
                        c.body.asleep = true;
                        c.push = DVec3::ZERO;
                        c.turn = 0.0;
                        c.locked = true;
                        let pose = (c.body.pos, c.body.rot());
                        interp.prev = pose;
                        interp.curr = pose;
                        if let Some(mut f) = frag {
                            f.0.note_frame_change();
                        }
                        rest.state = a.state;
                        commands.entity(e).insert(Secured);
                        results.write(SecureResult::Secured(e));
                    }
                }
            }
            SecureRequest::Release(e) => match try_release(&rest.def, &rest.state, actor) {
                Err(r) => {
                    results.write(SecureResult::ReleaseRefused(e, r));
                }
                Ok(a) => {
                    if a.key != e.to_bits() {
                        continue;
                    }
                    let Ok((_, mut c, mut interp, frag)) = crates.get_mut(e) else { continue };
                    c.body.pos = a.pose;
                    c.body.vel = a.vel_local;
                    c.body.asleep = true;
                    c.locked = false;
                    let pose = (c.body.pos, c.body.rot());
                    interp.prev = pose;
                    interp.curr = pose;
                    if let Some(mut f) = frag {
                        f.0.note_frame_change();
                    }
                    rest.state = a.state;
                    commands.entity(e).remove::<Secured>();
                    results.write(SecureResult::Released(e));
                }
            },
        }
    }
}


// ---- Deck rails (#382) ----

/// Deck rails of a ship: several spots, each locking one case where it rests. F at a set-down
/// case in a free spot secures it, F at a secured case releases it.
#[derive(Component, Debug)]
pub struct ShipRails {
    pub bay: RailBay,
    /// Model (asset path) placed at every spot's floor point; it carries the node `latch`.
    pub model: &'static str,
}

/// On a case locked by the rails: which spot holds it (index into `ShipRails::bay.spots`, and its
/// id). Comes and goes with `Secured`. Delivery and reports read "case X secured at spot Y" here.
#[derive(Component, Clone, Debug, PartialEq, Eq)]
pub struct SecuredAt {
    pub spot: usize,
    pub id: String,
}

/// Half size of the walker as a box for the rails' overlap test (capsule radius 0.35, 1.8 m tall).
const WALKER_HALF: f64 = 0.35;
const WALKER_HEIGHT: f64 = 1.8;

/// Everything the squared-up case must not touch: the other cabin crates of this ship and the walker.
pub fn rail_obstacles<'a>(ship: Entity, case: Entity, walker_local: Option<DVec3>, others: impl Iterator<Item = (Entity, &'a Crate)>) -> Vec<Obstacle> {
    let mut v: Vec<Obstacle> = others.filter(|(o, c)| *o != case && c.ship == Some(ship) && !c.item).map(|(_, c)| Obstacle::of_box(c.body.pos, c.body.forward, c.body.up, c.body.half)).collect();
    if let Some(w) = walker_local {
        v.push(Obstacle { min: w - DVec3::new(WALKER_HALF, 0.0, WALKER_HALF), max: w + DVec3::new(WALKER_HALF, WALKER_HEIGHT, WALKER_HALF) });
    }
    v
}

/// What F at this (not held) case would do with the rails now.
#[allow(clippy::too_many_arguments)]
pub fn rail_verdict<'a>(r: &ShipRails, ship: Entity, e: Entity, c: &Crate, held: bool, actor_local: DVec3, walker_local: Option<DVec3>, others: impl Iterator<Item = (Entity, &'a Crate)>) -> Result<RailSecure, RailRefusal> {
    let case = DeckCase { key: e.to_bits(), in_ship: c.ship == Some(ship), held, pos: c.body.pos, forward: c.body.forward, up: c.body.up, half: c.body.half, vel: c.body.vel };
    r.bay.try_secure(case, actor_local, &rail_obstacles(ship, e, walker_local, others))
}

pub fn rail_release_verdict(r: &ShipRails, e: Entity, c: &Crate, actor_local: DVec3) -> Result<RailRelease, UnlatchRefusal> {
    r.bay.try_release(e.to_bits(), c.body.pos, actor_local)
}

/// Short reason for the prompt note.
pub fn rail_refusal_text(r: RailRefusal) -> &'static str {
    match r {
        RailRefusal::NotInThisShip => "Not in this ship",
        RailRefusal::InHands => "Set it down on a rail spot first",
        RailRefusal::AlreadySecured => "Already secured",
        RailRefusal::Moving => "Still moving",
        RailRefusal::NotOnDeck => "Stand it upright on the deck",
        RailRefusal::NoSpot => "Not on a rail spot",
        RailRefusal::Occupied => "Spot taken",
        RailRefusal::JustReleased => "Just released",
        RailRefusal::TooBig => "Too big for the spot",
        RailRefusal::TooFarOff => "Push it further onto the spot",
        RailRefusal::OutOfReach => "Too far away",
        RailRefusal::Blocked => "Something is in the way",
    }
}

/// Refusals that mean "the case stands in a spot, but not like this": worth a note on the prompt.
pub fn rail_refusal_in_spot(r: RailRefusal) -> bool {
    matches!(r, RailRefusal::Occupied | RailRefusal::TooBig | RailRefusal::TooFarOff | RailRefusal::Blocked | RailRefusal::NotOnDeck)
}

#[allow(clippy::type_complexity)]
pub fn rails_step(
    mut commands: Commands,
    mut requests: MessageReader<SecureRequest>,
    mut results: MessageWriter<SecureResult>,
    grab: Res<Grab>,
    players: Query<&Player>,
    mut ships: Query<(Entity, &mut ShipRails), With<Ship>>,
    mut crates: Query<(Entity, &mut Crate, &mut CrateInterp, Option<&mut Fragile>)>,
) {
    let Some((ship_e, mut rails)) = ships.iter_mut().next() else { return };
    let Ok(pl) = players.single() else { return };
    let walker = (pl.ship == Some(ship_e)).then_some(pl.w.pos);
    let actor = walker.unwrap_or(DVec3::splat(f64::INFINITY));
    let held = grab.held.map(|h| h.crate_e);
    for req in requests.read().copied().collect::<Vec<_>>() {
        match req {
            SecureRequest::Secure(e) => {
                let verdict = {
                    let Ok((_, c, ..)) = crates.get(e) else { continue };
                    rail_verdict(&rails, ship_e, e, c, held == Some(e), actor, walker, crates.iter().map(|(o, c, ..)| (o, c)))
                };
                let a = match verdict {
                    Err(r) => {
                        results.write(SecureResult::RailRefused(e, r));
                        continue;
                    }
                    Ok(a) => a,
                };
                if !rails.bay.apply_secure(&a) {
                    continue;
                }
                let Ok((_, mut c, mut interp, frag)) = crates.get_mut(e) else { continue };
                c.body.pos = a.pos;
                c.body.forward = a.forward;
                c.body.up = DVec3::Y;
                c.body.vel = a.vel_local;
                c.body.impact = 0.0;
                c.body.asleep = true;
                c.push = DVec3::ZERO;
                c.turn = 0.0;
                c.locked = true;
                // The squaring-up is a small, deliberate move: no interpolation across it.
                let pose = (c.body.pos, c.body.rot());
                interp.prev = pose;
                interp.curr = pose;
                if let Some(mut f) = frag {
                    f.0.note_frame_change();
                }
                let id = rails.bay.spots[a.spot].id.clone();
                commands.entity(e).insert((Secured, SecuredAt { spot: a.spot, id }));
                results.write(SecureResult::Secured(e));
            }
            SecureRequest::Release(e) => {
                let verdict = {
                    let Ok((_, c, ..)) = crates.get(e) else { continue };
                    rail_release_verdict(&rails, e, c, actor)
                };
                let r = match verdict {
                    Err(r) => {
                        results.write(SecureResult::UnlatchRefused(e, r));
                        continue;
                    }
                    Ok(r) => r,
                };
                if !rails.bay.apply_release(&r) {
                    continue;
                }
                let Ok((_, mut c, _, frag)) = crates.get_mut(e) else { continue };
                c.body.vel = r.vel_local;
                c.body.asleep = true;
                c.locked = false;
                if let Some(mut f) = frag {
                    f.0.note_frame_change();
                }
                commands.entity(e).remove::<(Secured, SecuredAt)>();
                results.write(SecureResult::Released(e));
            }
        }
    }
    // Housekeeping: a just-released case that was lifted or left its spot frees the spot for F
    // again; a secured case that is gone (or not in this ship any more) frees its spot.
    for i in 0..rails.bay.state.len() {
        match rails.bay.state[i] {
            SpotState::Released(k) => {
                let e = Entity::from_bits(k);
                let moved = held == Some(e) || crates.get(e).map_or(true, |(_, c, ..)| c.ship != Some(ship_e) || !rails.bay.spots[i].contains(c.body.pos));
                if moved {
                    rails.bay.note_moved(k);
                }
            }
            SpotState::Secured(k) => {
                let e = Entity::from_bits(k);
                if crates.get(e).map_or(true, |(_, c, ..)| c.ship != Some(ship_e)) {
                    rails.bay.forget(k);
                    if let Ok(mut ec) = commands.get_entity(e) {
                        ec.remove::<(Secured, SecuredAt)>();
                    }
                }
            }
            SpotState::Free => {}
        }
    }
}

// ---- Visuals (window only) ----

/// The restraint model on the ship, latch included.
#[derive(Component, Default)]
pub struct RestraintVisual {
    /// Latch angle about +Y: 0 closed, -pi/2 open.
    pub angle: f32,
}

/// Latch swing speed (rad/s): about 0.4 s from open to closed.
const LATCH_SPEED: f32 = 4.0;
const LATCH_OPEN: f32 = -std::f32::consts::FRAC_PI_2;

pub fn window_plugin(app: &mut App) {
    app.add_systems(Update, (mount_restraint, drive_latch).chain().in_set(crate::phases::Frame::Sync));
}

fn mount_restraint(mut commands: Commands, assets: Res<AssetServer>, ships: Query<(Entity, &ShipRestraint), Added<ShipRestraint>>) {
    for (ship, r) in &ships {
        // The model's origin is the floor point under the case centre; its back plate is on +Z
        // and the case faces -Z, which turns to the restraint's forward.
        let rot = Quat::from_rotation_arc(Vec3::NEG_Z, r.def.forward.as_vec3());
        let at = r.def.floor().as_vec3();
        commands.entity(ship).with_children(|c| {
            c.spawn((RestraintVisual { angle: LATCH_OPEN }, WorldAssetRoot(assets.load(GltfAssetLabel::Scene(0).from_asset(r.model))), Transform { translation: at, rotation: rot, scale: Vec3::ONE }, Visibility::default()));
        });
    }
}

fn drive_latch(
    time: Res<Time>,
    ships: Query<&ShipRestraint>,
    parents: Query<&ChildOf>,
    mut visuals: Query<&mut RestraintVisual>,
    mut latches: Query<(Entity, &Name, &mut Transform)>,
) {
    let Some(r) = ships.iter().next() else { return };
    let want = if r.state == RestraintState::Empty { LATCH_OPEN } else { 0.0 };
    for (e, name, mut t) in &mut latches {
        if name.as_str() != "latch" {
            continue;
        }
        let Some(root) = parents.iter_ancestors(e).find(|a| visuals.contains(*a)) else { continue };
        let Ok(mut v) = visuals.get_mut(root) else { continue };
        let step = LATCH_SPEED * time.delta_secs();
        v.angle += (want - v.angle).clamp(-step, step);
        t.rotation = Quat::from_rotation_y(v.angle);
    }
}

