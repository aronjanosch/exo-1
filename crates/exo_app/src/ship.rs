use crate::precision::Wide;
use crate::controls::{Actions, Bindings, ShipMouse, Tap};
use crate::env::PlanetRes;
use crate::Layer;
use avian3d::prelude::*;
use bevy::math::{DMat3, DQuat, DVec2, DVec3};
use bevy::prelude::*;
use flight_core::support::FeetHold;
use flight_core::sc::{ModeCmds, ScShip};
use flight_core::ship_type::{HullKind, ShipModel};
use flight_core::{BodyState, FlightInput, GroundRules, Lag, VirtualStick};

pub fn plugin(app: &mut App) {
    app.init_resource::<CameraEffects>().init_resource::<ThrusterLevels>();
    app.add_systems(FixedUpdate, ship_control.in_set(crate::phases::Fx::Ship));
    app.add_systems(FixedUpdate, camera_fx.in_set(crate::phases::Fx::Effects));
    app.add_systems(FixedUpdate, thruster_fx.in_set(crate::phases::Fx::Effects));
}

pub const SEAT_POS: DVec3 = DVec3::new(0.0, 0.6, -3.0);

#[derive(Component)]
pub struct Ship {
    /// Named type identity; mutable flight state lives in `sc`.
    pub model: ShipModel,
    pub piloted: bool,
    pub parked: bool,
    /// Drive while nobody pilots (scenarios only).
    pub test_input: FlightInput,
    /// Cabin gravity (LAG): off while landed.
    pub lag: Lag,
    /// The mouse as a virtual joystick (bindings `ship_mode: "vjoy"`); centred while nobody pilots.
    pub stick: VirtualStick,
    /// A hull collider touches something (the ground; ships do not touch each other).
    pub grounded: bool,
    pub sc: ScShip,
    pub ground: GroundRules,
    /// Landing gear and drive release; only the starter ship has the keys for them (`starter_ship::gear`).
    pub gear: flight_core::gear::Gear,
    pub drive: flight_core::gear::DriveRelease,
    /// m/s, world: the velocity `ship_control` last gave the body; `None` while it does not fly.
    pub flown: Option<DVec3>,
    /// m/s: a crash the camera has not shown yet.
    pub blow: f64,
}

impl Ship {
    /// Signed thrust share per ship axis (-1..1, x right, y up, z back), for sound and camera.
    pub fn thrust_signal(&self) -> DVec3 {
        self.sc.status.thrust_share
    }

    pub fn boost_active(&self) -> bool {
        self.sc.status.boost_active
    }
}

/// Lift-off is held while set (the starter ship's ramp is not closed): near the ground the ship
/// stays put as if parked. Ships without it fly as before.
#[derive(Component, Clone, Copy, Debug, Default, PartialEq)]
pub struct LaunchHold(pub bool);

/// A ship owned by another player: kinematic proxy driven from snapshots (net module).
#[derive(Component)]
pub struct RemoteShip {
    pub owner: u32,
    /// Cabin gravity (LAG) level from the owner's snapshots, 0..1.
    pub lag: f64,
    /// Parked, thrust and so on from the owner's snapshots.
    pub bits: net_core::snapshot::ShipBits,
}

#[derive(Component, Clone)]
pub struct ShipPart {
    pub size: Vec3,
    pub color: Color,
}

/// The Kackfass-1 cabin box (ship space): ships without a `CabinShape` use it.
pub fn cabin_contains(p: DVec3, margin: f64) -> bool {
    p.x.abs() < 1.95 + margin && p.y > -margin && p.y < 2.9 + margin && p.z.abs() < 4.0 + margin
}

/// One walkable space of a cabin: an axis-aligned box in ship space.
#[derive(Clone, Debug, PartialEq)]
pub struct CabinVolume {
    pub name: String,
    pub min: DVec3,
    pub max: DVec3,
}

impl CabinVolume {
    /// Height of a volume's floor top above its `min.y` (manifest rule: feet enter 0.2 m inside
    /// and leave 0.3 m outside, so the floor top lies this far above the bottom face).
    pub const FLOOR_ABOVE_MIN: f64 = 0.3;

    pub fn contains(&self, p: DVec3, margin: f64) -> bool {
        let m = DVec3::splat(margin);
        p.cmpgt(self.min - m).all() && p.cmplt(self.max + m).all()
    }

    /// Floor top of this volume, ship space y.
    pub fn floor(&self) -> f64 {
        self.min.y + Self::FLOOR_ABOVE_MIN
    }

    fn covers_xz(&self, p: DVec3) -> bool {
        p.x > self.min.x && p.x < self.max.x && p.z > self.min.z && p.z < self.max.z
    }
}

/// Where a ship's inside is, in ship space: a point is in the cabin when it is in any volume.
/// A ship without this component has the Kackfass-1 box (`cabin_contains`).
#[derive(Component, Clone, Debug, PartialEq)]
pub struct CabinShape {
    pub volumes: Vec<CabinVolume>,
}

impl CabinShape {
    /// `margin` < 0 asks for a point that deep inside (entering), > 0 lets it be that far out (leaving).
    pub fn contains(&self, p: DVec3, margin: f64) -> bool {
        self.volumes.iter().any(|v| v.contains(p, margin))
    }

    /// The volume a point is in (first match), e.g. to tell the decks apart.
    pub fn volume_at(&self, p: DVec3, margin: f64) -> Option<&CabinVolume> {
        self.volumes.iter().find(|v| v.contains(p, margin))
    }

    /// The highest deck floor at or below `p` (5 cm tolerance) whose volume covers `p` in x and z:
    /// where something let go at `p` comes to rest, ship space y. None outside every volume.
    /// Furniture and the stair are not volumes: this is the deck, not the collider surface.
    pub fn floor_below(&self, p: DVec3) -> Option<f64> {
        self.volumes.iter().filter(|v| v.covers_xz(p) && v.floor() <= p.y + 0.05).map(CabinVolume::floor).reduce(f64::max)
    }
}

/// Cabin membership for a ship that may or may not carry a `CabinShape`. `p` is ship space; the
/// walker enters at `margin` -0.2 and leaves at +0.3 (hysteresis, so standing on a boundary does
/// not flip the frame every tick).
pub fn in_cabin(shape: Option<&CabinShape>, p: DVec3, margin: f64) -> bool {
    match shape {
        Some(s) => s.contains(p, margin),
        None => cabin_contains(p, margin),
    }
}

/// Kackfass-1 floor top (ship space y): the floor box is 0.3 m thick from the origin.
pub const KACKFASS_1_FLOOR: f64 = 0.3;

/// Deck floor under a ship-space point for a ship that may or may not carry a `CabinShape`.
pub fn cabin_floor_below(shape: Option<&CabinShape>, p: DVec3) -> Option<f64> {
    match shape {
        Some(s) => s.floor_below(p),
        None => cabin_contains(p, 0.0).then_some(KACKFASS_1_FLOOR),
    }
}

/// The pilot seat of a ship, ship space: `seat` is the walker's feet while seated, `stand`
/// where F puts them back on the deck. A ship without it uses `SEAT_POS`.
#[derive(Component, Clone, Copy, Debug, PartialEq)]
pub struct Helm {
    pub seat: DVec3,
    pub stand: DVec3,
    /// Direction the pilot faces, ship space.
    pub forward: DVec3,
}

impl Helm {
    pub const KACKFASS_1: Helm = Helm { seat: DVec3::new(0.0, 0.3, -3.0), stand: DVec3::new(0.0, 0.32, -2.0), forward: DVec3::NEG_Z };
    /// The spot the seat is approached at and its prompt hangs on (the old `SEAT_POS`).
    pub fn seat_point(&self) -> DVec3 {
        self.seat + DVec3::Y * 0.3
    }
}

/// A ship standing on landing feet (the starter-ship trial): hovering with gravity compensation,
/// no input and its support plane this close above the terrain, it sinks onto its feet at the
/// ground rules' settle speed instead of holding the hover. Without it a pilot who lets go of
/// "down" a hand's width above the pad hovers there for good and the ramp foot hangs in the air.
/// Ships without it keep the old behaviour.
#[derive(Component, Clone, Copy, Debug, PartialEq)]
pub struct LandingFeet {
    /// m above the terrain (support plane, measured at the body origin) where the settle starts.
    /// TODO(initiator): a placeholder; a landing aid should come from the flight model one day.
    pub settle_reach: f64,
}

impl LandingFeet {
    pub const STARTER: LandingFeet = LandingFeet { settle_reach: 0.6 };

    /// The vertical part of `v` (world) pulled down to at least the settle speed along `up`.
    pub fn settle(v: DVec3, up: DVec3) -> DVec3 {
        let down = -GroundRules::GROUND_SETTLE_SPEED;
        let vu = v.dot(up);
        if vu > down { v + up * (down - vu) } else { v }
    }
}

pub fn helm_of(h: Option<&Helm>) -> Helm {
    h.copied().unwrap_or(Helm::KACKFASS_1)
}

pub fn basis_for_up(up: DVec3) -> DQuat {
    let mut fwd = DVec3::NEG_Z - up * DVec3::NEG_Z.dot(up);
    if fwd.length_squared() < 1e-12 {
        fwd = DVec3::X - up * up.x;
    }
    let fwd = fwd.normalize();
    DQuat::from_mat3(&DMat3::from_cols(fwd.cross(up), up, -fwd))
}

pub fn spawn_ship(commands: &mut Commands, planet: &PlanetRes, tuning: &crate::tuning::Tuning, up: DVec3, offset_x: f64) -> Entity {
    // Parked 15 m ahead of the walker spawn, floor on the highest ground under the hull.
    let dir = (up * planet.radius + DVec3::new(offset_x, 0.0, -15.0)).normalize();
    spawn_ship_at(commands, planet, tuning, dir, basis_for_up(dir))
}

/// The parked own ship at `dir` with the attitude `rot`, floor on the highest ground under the hull.
pub fn spawn_ship_at(commands: &mut Commands, planet: &PlanetRes, tuning: &crate::tuning::Tuning, dir: DVec3, rot: DQuat) -> Entity {
    let mut ground = f64::MIN;
    for c in [DVec3::ZERO, DVec3::new(2., 0., 4.), DVec3::new(-2., 0., 4.), DVec3::new(2., 0., -4.), DVec3::new(-2., 0., -4.)] {
        let d = (dir * planet.radius + rot * c).normalize();
        ground = ground.max(planet.surface(d) - planet.radius);
    }
    let pos = planet.centre + dir * (planet.radius + ground + 0.05);
    let ship = spawn_ship_body(commands, tuning, pos, rot, Vec3::new(0.0, 1.4, -0.3));
    let definition = &tuning.ship_type;
    add_hull_for(commands, ship, Layer::Ship, definition.model.hull);
    // The cargo restraint is placed for this hull's cabin.
    if definition.model.hull == HullKind::Kackfass1 {
        commands.entity(ship).insert(crate::restraint::ShipRestraint::kackfass_1());
    }
    ship
}

/// The flying body of the own ship without its hull: flight state, explicit mass and inertia from the
/// ship type, parked (static). `com` is the centre of mass in ship space.
pub fn spawn_ship_body(commands: &mut Commands, tuning: &crate::tuning::Tuning, pos: DVec3, rot: DQuat, com: Vec3) -> Entity {
    // Mass properties are f32 in Avian even with f64 positions.
    let definition = &tuning.ship_type;
    let body = &definition.flight.ship;
    let m = body.mass as f32;
    let inertia = body.inertia;
    commands
        .spawn((
            Ship {
                model: definition.model.clone(),
                piloted: false,
                parked: true,
                test_input: FlightInput::default(),
                lag: Lag::default(),
                stick: VirtualStick::default(),
                grounded: false,
                sc: ScShip::new(definition.flight.clone()),
                ground: GroundRules::new(tuning.ground.clone()),
                gear: default(),
                drive: flight_core::gear::DriveRelease { on: true },
                flown: None,
                blow: 0.0,
            },
            Name::new(definition.model.name.clone()),
            RigidBody::Static,
            Position(pos),
            Rotation(rot.as_quat()),
            Transform::default(),
            // Explicit mass: the ramp and the visuals must not add any.
            Mass(m),
            AngularInertia::new(Vec3::new(inertia.pitch as f32, inertia.yaw as f32, inertia.roll as f32)),
            CenterOfMass(com),
            (NoAutoMass, NoAutoAngularInertia, NoAutoCenterOfMass),
            (LinearDamping(0.0), AngularDamping(0.0), SweptCcd::default(), SleepingDisabled),
            Visibility::default(),
        ))
        .id()
}

/// `layer` is `Layer::Ship` for the own ship; remote proxies use `Layer::Remote` (no ship contact).
pub fn add_hull(commands: &mut Commands, ship: Entity, layer: Layer) {
    add_hull_for(commands, ship, layer, HullKind::Kackfass1);
}

pub fn add_hull_for(commands: &mut Commands, ship: Entity, layer: Layer, hull: HullKind) {
    match hull {
        HullKind::Kackfass1 => add_kackfass_1_hull(commands, ship, layer),
    }
}

fn add_kackfass_1_hull(commands: &mut Commands, ship: Entity, layer: Layer) {
    let hull = Color::srgb(0.95, 0.5, 0.15);
    let inner = Color::srgb(0.55, 0.55, 0.6);
    let glass = Color::srgba(0.3, 0.8, 0.9, 0.12);
    // [size, position, colour, collides, drawn] in ship space; origin at the floor bottom.
    // The front wall collides as one block; it is drawn as four pieces around the window opening
    // (3.6 x 1.0 m at 1.5 to 2.5 m), which has the glass in it.
    let parts: [(Vec3, Vec3, Color, bool, bool); 12] = [
        (Vec3::new(4.0, 0.3, 8.0), Vec3::new(0.0, 0.15, 0.0), inner, true, true),
        (Vec3::new(0.3, 2.6, 8.0), Vec3::new(-2.15, 1.6, 0.0), hull, true, true),
        (Vec3::new(0.3, 2.6, 8.0), Vec3::new(2.15, 1.6, 0.0), hull, true, true),
        (Vec3::new(4.6, 0.3, 8.0), Vec3::new(0.0, 3.05, 0.0), hull, true, true),
        (Vec3::new(4.6, 2.6, 0.3), Vec3::new(0.0, 1.6, -4.15), hull, true, false),
        (Vec3::new(4.6, 1.2, 0.3), Vec3::new(0.0, 0.9, -4.15), hull, false, true),
        (Vec3::new(4.6, 0.4, 0.3), Vec3::new(0.0, 2.7, -4.15), hull, false, true),
        (Vec3::new(0.5, 1.0, 0.3), Vec3::new(-2.05, 2.0, -4.15), hull, false, true),
        (Vec3::new(0.5, 1.0, 0.3), Vec3::new(2.05, 2.0, -4.15), hull, false, true),
        (Vec3::new(3.6, 1.0, 0.05), Vec3::new(0.0, 2.0, -4.15), glass, false, true),
        (Vec3::new(1.0, 0.5, 0.8), Vec3::new(0.0, 0.55, -3.3), inner, false, true),
        (Vec3::new(9.0, 0.25, 2.0), Vec3::new(0.0, 1.2, 1.0), hull, false, true),
    ];
    commands.entity(ship).with_children(|c| {
        for (i, (size, p, color, collides, drawn)) in parts.into_iter().enumerate() {
            let mut e = c.spawn((Transform::from_translation(p), Visibility::default()));
            if drawn {
                e.insert(ShipPart { size, color });
            }
            if i == 0 {
                e.insert(crate::walker::CabinFloor);
            }
            if collides {
                e.insert((
                    Collider::cuboid(size.x, size.y, size.z),
                    // Crate bodies hit the hull too (walls, roof, front, underside); only the ramp is out of their contact.
                    CollisionLayers::new(layer, [Layer::World, Layer::Ship, Layer::Crate]),
                ));
            }
        }
        // Ramp from the floor edge down to 1.5 m below the hull: walker-only solid wedge.
        let mut pts = Vec::new();
        for x in [-1.5, 1.5] {
            pts.extend([DVec3::new(x, 0.3, 4.0), DVec3::new(x, -0.5, 6.6), DVec3::new(x, -1.5, 6.6), DVec3::new(x, -1.5, 4.0)]);
        }
        c.spawn((
            Transform::default(),
            Collider::convex_hull(&pts).expect("ramp hull"),
            CollisionLayers::new(Layer::Ramp, LayerMask::NONE),
        ));
        c.spawn((
            Transform::from_xyz(0.0, -0.148, 5.285).with_rotation(Quat::from_rotation_x(17.1f32.to_radians())),
            ShipPart { size: Vec3::new(3.0, 0.1, 2.72), color: inner },
            Visibility::default(),
        ));
    });
}

pub fn ship_control(
    time: Res<Time>,
    planet: Res<PlanetRes>,
    mut actions: ResMut<Actions>,
    controls: Res<crate::controls::Controls>,
    bindings: Res<Bindings>,
    warp: Res<crate::warp::WarpDrive>,
    mut q: Query<(Entity, &mut Ship, &Position, &Rotation, &mut LinearVelocity, &mut AngularVelocity, &mut Mass, &mut AngularInertia, (Option<&LandingFeet>, Option<&LaunchHold>)), Without<RemoteShip>>,
    mut theirs: Query<(&mut Ship, &RemoteShip)>,
    collisions: Collisions,
    colliders: Query<(Entity, &ColliderOf)>,
    crates: Query<&crate::cargo::Crate>,
    table: Res<crate::cargo::Crates>,
    mut trial_power: Option<ResMut<crate::crew_trial::TrialPower>>,
    trial_stations: Option<Res<crate::crew_trial::TrialStations>>,
    (support, mut feet_hold): (Option<Res<crate::starter_ship::support::ShipSupport>>, Local<FeetHold>),
) {
    let dt = time.delta_secs_f64();
    // A ship somebody else flies is not simulated here: sound, HUD and effects read what its
    // owner sent.
    for (mut ship, remote) in &mut theirs {
        let b = remote.bits;
        ship.piloted = false;
        ship.parked = b.parked;
        ship.grounded = b.grounded;
        ship.gear.down = !b.gear_up;
        ship.drive.on = !b.drive_off;
        ship.lag.level = remote.lag;
        ship.sc.status.thrust_share = b.thrust;
        ship.sc.status.boost_active = b.boost;
    }
    // Crew trial (#345): only the trial ship draws on the reactor; every other ship keeps full
    // authority. The rig names the ship; until it does, the first local ship is it.
    let trial_ship = trial_power.as_ref().and(trial_stations.as_ref().and_then(|s| s.ship).or_else(|| q.iter().next().map(|r| r.0)));
    for (e, mut ship, pos, rot, mut lv, mut av, mut mass, mut inertia, (feet, hold)) in &mut q {
        let linked = trial_ship == Some(e);
        if let Some(p) = trial_power.as_deref()
            && linked
        {
            ship.sc.set_power(if p.linked { p.fraction } else { 1.0 });
        }
        // Contact physics uses the same type/cargo mass as the flight model, also after reloads.
        let cargo: f64 = crates.iter().filter(|c| c.locked && c.ship == Some(e)).map(|c| table.0.sizes[c.size].mass).sum();
        ship.sc.set_cargo_mass(cargo);
        let kg = ship.sc.mass() as f32;
        if mass.0 != kg {
            mass.0 = kg;
        }
        let i = ship.sc.inertia();
        let tensor = AngularInertia::new(Vec3::new(i.pitch as f32, i.yaw as f32, i.roll as f32));
        if *inertia != tensor {
            *inertia = tensor;
        }
        // A crate body leaning on the hull is not the ground.
        ship.grounded = colliders.iter().any(|(c, of)| of.body == e && collisions.collisions_with(c).any(|p| !crates.contains(p.collider1) && !crates.contains(p.collider2)));
        let clearance = ship.ground.clearance_at(planet.as_ref(), pos.0);
        // A parked ship is static: no contacts with the static terrain, but it stands on it.
        let grounded = ship.grounded || ship.parked;
        ship.lag.step(grounded, clearance, lv.0.wide().length(), dt);
        // Nobody flying, or the game does not have the mouse (menu, free cursor): the stick centres.
        if !ship.piloted || controls.released {
            ship.stick = VirtualStick::default();
        }
        // The trial's ramp interlock (#368): an unsecured ramp keeps the ship where it stands.
        let launch_hold = hold.is_some_and(|h| h.0) && !ship.parked;
        if launch_hold {
            lv.0 = Vec3::ZERO;
            av.0 = Vec3::ZERO;
        }
        if ship.parked || launch_hold || warp.drive.phase.holds_ship() {
            if ship.piloted {
                // Mouse movement during the hold is dropped, not applied at once afterwards
                // the stick starts centred.
                actions.look = Vec2::ZERO;
                ship.stick = VirtualStick::default();
            }
            ship.sc.skip_step(dt);
            ship.flown = None;
            if let Some(p) = trial_power.as_deref_mut()
                && linked
            {
                p.effort = 0.0;
            }
            continue;
        }
        // Gravity and thrust are in the velocity this system writes, so whatever changed it since is a
        // contact.
        let struck = ship.flown.take().map_or(0.0, |v| (lv.0.wide() - v).length());
        if ship.grounded && ship.sc.strike(struck) {
            ship.blow = ship.blow.max(struck);
        }
        let mut cmds = ModeCmds::default();
        let input = if ship.piloted {
            // The SC model's switches; H, C, F8 and K keep their keys with the SC meaning.
            cmds = ModeCmds {
                grav_comp: actions.take_tap(Tap::HoverAssist),
                decoupled: actions.take_tap(Tap::Decoupled),
                g_safe: actions.take_tap(Tap::TurnCap),
                landing: actions.take_tap(Tap::LandingMode),
                master: actions.take_tap(Tap::MasterMode),
                comstab: actions.take_tap(Tap::Comstab),
                proximity: actions.take_tap(Tap::ProximityAssist),
                wind_comp: actions.take_tap(Tap::WindComp),
                limiter_steps: actions.take_tap(Tap::LimiterUp) as i32 - actions.take_tap(Tap::LimiterDown) as i32,
            };
            let mb = &bindings.mouse;
            let m = std::mem::take(&mut actions.look);
            let m = DVec2::new(m.x as f64, m.y as f64) * mb.ship_sensitivity;
            let (mouse, turn) = match mb.ship_mode {
                ShipMouse::Direct => (m, actions.turn),
                ShipMouse::Vjoy => {
                    ship.stick.push(m, mb.vjoy_max_angle);
                    (DVec2::ZERO, actions.turn + ship.stick.deflection(mb.vjoy_deadzone, mb.vjoy_max_angle, Some(&mb.vjoy_curve)))
                }
            };
            FlightInput { thrust: actions.move_dir, roll: actions.roll, boost: actions.boost, brake: actions.brake, mouse, turn: turn.clamp(DVec2::NEG_ONE, DVec2::ONE), piloted: true, grounded: ship.grounded }
        } else {
            FlightInput { piloted: false, grounded: ship.grounded, ..ship.test_input }
        };
        // The feet as of the last tick (`support::update` runs after this).
        let input = match support.as_deref().filter(|_| feet.is_some()) {
            Some(s) => FlightInput { thrust: feet_hold.step(s.feet.iter().any(|f| f.contact), input.thrust, dt), ..input },
            None => input,
        };
        let body = BodyState { pos: pos.0, rot: rot.0.wide(), lin_vel: lv.0.wide(), ang_vel: av.0.wide() };
        let ship = &mut *ship;
        // The SC model has no landing gear yet: resting on the ground with gravity
        // compensation on and no thrust but down, the ground rules (settle, hold on a slope,
        // turning on the ground) keep the ship in place.
        let still = input.thrust.x.abs() < 1e-5 && input.thrust.z.abs() < 1e-5 && input.thrust.y <= 1e-5;
        let ground = input.grounded && still && lv.0.wide().length() < GroundRules::GROUND_HOLD_SPEED && ship.sc.modes.grav_comp && !ship.sc.knocked();
        // Cargo locked on this ship's plates is part of the ship: its mass and inertia
        // count in the SC model. The locks of the last step (the crates step after the ship).
        let (v, w) = if ground {
            ship.sc.modes.update(&cmds, &ship.sc.tuning.modes, dt);
            ship.sc.skip_step(dt);
            ship.ground.step(&body, &input, planet.as_ref(), dt)
        } else {
            // Thrust, gravity compensation off or speed ends the ground state. A one-step loss of
            // contact while still does not (the ground rules let it through).
            if !still || !ship.sc.modes.grav_comp || lv.0.wide().length() >= GroundRules::GROUND_HOLD_SPEED {
                ship.ground.release();
            }
            let out = ship.sc.step(&body, &input, &cmds, planet.as_ref(), dt);
            let settling = feet.is_some_and(|f| clearance < f.settle_reach) && still && !input.grounded && ship.sc.modes.grav_comp && lv.0.wide().length() < GroundRules::GROUND_HOLD_SPEED;
            let v = if settling { LandingFeet::settle(out.lin_vel, planet.up(pos.0)) } else { out.lin_vel };
            (v, out.ang_vel)
        };
        lv.0 = v.as_vec3();
        av.0 = w.as_vec3();
        ship.flown = Some(lv.0.wide());
        if let Some(p) = trial_power.as_deref_mut()
            && linked
        {
            p.effort = ship.sc.status.effort;
        }
    }
}

#[derive(Resource, Default)]
pub struct CameraEffects(pub flight_core::camera::CameraFx);

/// F9 switches the camera effects. The felt acceleration is the change of velocity in
/// ship space (no gravity term: a hover thrust that holds the ship feels nothing), zero on the
/// ground; the walker in a flying cabin gets the cabin's share.
pub fn camera_fx(
    time: Res<Time>,
    planet: Res<PlanetRes>,
    tuning: Res<crate::tuning::Tuning>,
    settings: Res<crate::settings::Settings>,
    mut actions: ResMut<Actions>,
    mut fx: ResMut<CameraEffects>,
    mut prev_vel: Local<Option<DVec3>>,
    players: Query<&crate::walker::Player>,
    mut q: Query<(&mut Ship, &Position, &Rotation, &LinearVelocity, &AngularVelocity, Has<crate::starter_ship::helm::HelmView>)>,
    view: Option<Res<crate::view::ViewState>>,
) {
    if actions.take_tap(Tap::CameraFx) {
        fx.0.enabled = !fx.0.enabled;
    }
    let Ok((mut ship, pos, rot, lv, av, helm_view)) = q.single_mut() else { return };
    let dt = time.delta_secs_f64();
    let up = planet.up(pos.0);
    let local = rot.0.inverse() * av.0;
    let accel = match *prev_vel {
        Some(p) if dt > 0.0 && !ship.grounded => rot.0.wide().inverse() * ((lv.0.wide() - p) / dt),
        _ => DVec3::ZERO,
    };
    *prev_vel = Some(lv.0.wide());
    let cabin = players.single().is_ok_and(|p| p.ship.is_some() && !p.seated);
    let input = flight_core::camera::FxInput {
        speed: lv.0.wide().length(),
        turn: DVec2::new(local.x.wide(), local.y.wide()),
        approach: -lv.0.wide().dot(up),
        grounded: ship.grounded,
        accel,
        thrust: ship.thrust_signal().length().min(1.0),
        boost: ship.boost_active(),
        turbulence: ship.sc.status.turbulence,
        blow: std::mem::take(&mut ship.blow),
        cabin,
        cockpit: helm_view && !view.is_some_and(|v| v.exterior.on),
        shake_scale: settings.camera_shake,
        dt,
    };
    fx.0.step_with(&tuning.camera, &input);
}

#[derive(Resource, Default)]
pub struct ThrusterLevels(pub flight_core::audio::ThrusterAudio);

pub fn thruster_fx(time: Res<Time>, mut fx: ResMut<ThrusterLevels>, q: Query<&Ship>) {
    let Ok(ship) = q.single() else { return };
    let t = ship.thrust_signal();
    let signal = flight_core::audio::ThrusterSignal { thrust: [t.x, t.y, t.z], boost: ship.boost_active(), parked: ship.parked };
    fx.0.step(signal, time.delta_secs_f64());
}

#[cfg(test)]
mod tests {
    use super::*;
    use walker_core::Frame;

    /// Two decks like the trial's: a lower deck aft, a main deck above and forward, a double-height
    /// bay over the stair; the space under the main deck forward of the lower deck is outside.
    fn two_decks() -> CabinShape {
        let v = |name: &str, min: [f64; 3], max: [f64; 3]| CabinVolume { name: name.into(), min: DVec3::from(min), max: DVec3::from(max) };
        CabinShape {
            volumes: vec![
                v("lower_deck", [-3.6, 0.9, -2.0], [3.6, 3.85, 14.25]),
                v("cargo_bay", [-3.6, 0.9, 4.1], [3.6, 6.9, 14.25]),
                v("main_deck", [-3.6, 3.8, -14.0], [3.6, 6.9, 4.6]),
            ],
        }
    }

    /// A ship turned and moved in the world, as the walker sees it (`Frame::to_local`).
    fn frames() -> Vec<Frame> {
        let r = DQuat::from_euler(bevy::math::EulerRot::YXZ, 2.356, 0.4, -0.7);
        vec![
            Frame::IDENTITY,
            Frame { origin: DVec3::new(1.0e5, -3.0e4, 6.4e6), rot: DQuat::from_rotation_y(2.356) },
            Frame { origin: DVec3::new(-250.0, 1.0e6, 42.0), rot: r },
        ]
    }

    #[test]
    fn membership_follows_the_ship_frame() {
        let shape = two_decks();
        for f in frames() {
            let local = |p: DVec3| f.to_local(f.to_world(p));
            // Bridge, mess, bay floor, mid-stair: inside; the void under the main deck forward of the
            // lower deck, above the roof and beside the hull: outside.
            for p in [DVec3::new(0.0, 4.15, -10.6), DVec3::new(-2.0, 4.15, -3.5), DVec3::new(0.0, 1.25, 9.0), DVec3::new(2.4, 2.65, 7.5)] {
                assert!(in_cabin(Some(&shape), local(p), -0.2), "{p:?} inside in {f:?}");
            }
            for p in [DVec3::new(0.0, 2.0, -6.0), DVec3::new(0.0, 0.5, -8.0), DVec3::new(0.0, 7.5, 0.0), DVec3::new(4.2, 4.15, 0.0)] {
                assert!(!in_cabin(Some(&shape), local(p), 0.3), "{p:?} outside in {f:?}");
            }
            // The world point of a cabin spot is not the cabin spot: a caller that forgets to_local fails.
            if f.origin.length() > 1.0 {
                assert!(!in_cabin(Some(&shape), f.to_world(DVec3::new(0.0, 4.15, -10.6)), 0.3));
            }
        }
    }

    #[test]
    fn entering_and_leaving_have_hysteresis() {
        let shape = two_decks();
        // Starboard wall face of the main deck at x 3.6.
        let at = |x: f64| DVec3::new(x, 4.15, -5.0);
        assert!(!shape.contains(at(3.45), -0.2), "15 cm inside: not entered yet");
        assert!(shape.contains(at(3.35), -0.2), "25 cm inside: entered");
        assert!(shape.contains(at(3.85), 0.3), "25 cm outside: still in");
        assert!(!shape.contains(at(3.95), 0.3), "35 cm outside: left");
        // Feet on a deck are in with either margin (min.y is 0.3 m below the floor top).
        for y in [1.2, 4.1] {
            let p = DVec3::new(0.0, y + 0.02, if y < 2.0 { 9.0 } else { -5.0 });
            assert!(shape.contains(p, -0.2) && shape.contains(p, 0.3), "feet on the deck at {y}");
        }
    }

    #[test]
    fn the_stair_links_the_decks_without_a_gap() {
        // Feet along the stair (28 degrees from the bay floor at z 10.8 up to the gallery at z 4.6)
        // stay in the cabin with the entering margin: no frame change halfway up.
        let shape = two_decks();
        for i in 0..=40 {
            let s = i as f64 / 40.0;
            let p = DVec3::new(2.4, 1.2 + 2.9 * s + 0.02, 10.8 - 6.2 * s);
            assert!(shape.contains(p, -0.2), "stair point {p:?}");
        }
    }

    #[test]
    fn the_ramp_threshold_is_the_hinge_line() {
        let shape = two_decks();
        // Hinge at z 14.25, lower-deck floor top 1.2. Inside the door: in; on the lowered leaf
        // (sloping down aft): out once 0.3 m past the line, not entered until 0.2 m inside.
        assert!(shape.contains(DVec3::new(0.0, 1.22, 13.9), -0.2));
        assert!(!shape.contains(DVec3::new(0.0, 1.22, 14.15), -0.2));
        assert!(shape.contains(DVec3::new(0.0, 1.10, 14.45), 0.3));
        assert!(!shape.contains(DVec3::new(0.0, 0.9, 14.7), 0.3));
        assert!(!shape.contains(DVec3::new(0.0, 0.2, 16.5), 0.3), "ramp foot is outside");
    }

    #[test]
    fn deck_floors_under_points() {
        let shape = two_decks();
        let near = |a: Option<f64>, b: f64| a.is_some_and(|a| (a - b).abs() < 1e-9);
        assert!(near(shape.floor_below(DVec3::new(0.0, 4.5, -5.0)), 4.1));
        assert!(near(shape.floor_below(DVec3::new(0.0, 1.5, 9.0)), 1.2));
        // Over the bay at main-deck height: the lower deck, not an invisible floor.
        assert!(near(shape.floor_below(DVec3::new(0.0, 4.5, 9.0)), 1.2));
        assert_eq!(shape.floor_below(DVec3::new(0.0, 2.0, -8.0)), None, "void under the main deck");
        assert_eq!(cabin_floor_below(None, DVec3::new(0.0, 1.0, 0.0)), Some(KACKFASS_1_FLOOR));
        assert_eq!(cabin_floor_below(None, DVec3::new(0.0, 1.0, 9.0)), None);
    }

    #[test]
    fn landing_feet_settle_only_pulls_down() {
        let up = DVec3::Y;
        assert_eq!(LandingFeet::settle(DVec3::new(1.0, 0.0, 0.0), up), DVec3::new(1.0, -GroundRules::GROUND_SETTLE_SPEED, 0.0));
        assert_eq!(LandingFeet::settle(DVec3::new(0.0, -2.0, 0.0), up), DVec3::new(0.0, -2.0, 0.0), "faster down stays");
        let tilted = DVec3::new(0.0, 1.0, 1.0).normalize();
        assert!((LandingFeet::settle(DVec3::ZERO, tilted).dot(tilted) + GroundRules::GROUND_SETTLE_SPEED).abs() < 1e-12);
    }

    #[test]
    fn ships_without_a_shape_keep_the_kackfass_box() {
        for p in [DVec3::new(0.0, 0.32, 0.0), DVec3::new(1.8, 2.0, -3.8), DVec3::new(-1.0, 0.5, 3.9)] {
            assert_eq!(in_cabin(None, p, 0.0), cabin_contains(p, 0.0));
            assert!(in_cabin(None, p, 0.0));
        }
        assert!(!in_cabin(None, DVec3::new(0.0, 4.15, -10.6), 0.3), "the trial's bridge is outside the old box");
    }
}
