use crate::controls::{Actions, Bindings, ShipMouse, Tap};
use crate::env::PlanetRes;
use crate::Layer;
use avian3d::prelude::*;
use bevy::math::{DMat3, DQuat, DVec2, DVec3};
use bevy::prelude::*;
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
    pub fn contains(&self, p: DVec3, margin: f64) -> bool {
        let m = DVec3::splat(margin);
        p.cmpgt(self.min - m).all() && p.cmplt(self.max + m).all()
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
}

/// Cabin membership for a ship that may or may not carry a `CabinShape`.
pub fn in_cabin(shape: Option<&CabinShape>, p: DVec3, margin: f64) -> bool {
    match shape {
        Some(s) => s.contains(p, margin),
        None => cabin_contains(p, margin),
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
    let rot = basis_for_up(dir);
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
            },
            Name::new(definition.model.name.clone()),
            RigidBody::Static,
            Position(pos),
            Rotation(rot),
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
                    Collider::cuboid(size.x as f64, size.y as f64, size.z as f64),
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
            Collider::convex_hull(pts).expect("ramp hull"),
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
    mut q: Query<(Entity, &mut Ship, &Position, &Rotation, &mut LinearVelocity, &mut AngularVelocity, &mut Mass, &mut AngularInertia, Option<&LaunchHold>)>,
    collisions: Collisions,
    colliders: Query<(Entity, &ColliderOf)>,
    crates: Query<&crate::cargo::Crate>,
    table: Res<crate::cargo::Crates>,
) {
    let dt = time.delta_secs_f64();
    for (e, mut ship, pos, rot, mut lv, mut av, mut mass, mut inertia, hold) in &mut q {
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
        ship.lag.step(grounded, clearance, lv.0.length(), dt);
        // Nobody flying, or the game does not have the mouse (menu, free cursor): the stick centres.
        if !ship.piloted || controls.released {
            ship.stick = VirtualStick::default();
        }
        // The trial's ramp interlock (#368): an unsecured ramp keeps the ship where it stands.
        let launch_hold = hold.is_some_and(|h| h.0) && !ship.parked;
        if launch_hold {
            lv.0 = DVec3::ZERO;
            av.0 = DVec3::ZERO;
        }
        if ship.parked || launch_hold || warp.drive.phase.holds_ship() {
            if ship.piloted {
                // Mouse movement during the hold is dropped, not applied at once afterwards
                // the stick starts centred.
                actions.look = Vec2::ZERO;
                ship.stick = VirtualStick::default();
            }
            ship.sc.skip_step(dt);
            continue;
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
        let body = BodyState { pos: pos.0, rot: rot.0, lin_vel: lv.0, ang_vel: av.0 };
        let ship = &mut *ship;
        // The SC model has no landing gear yet: resting on the ground with gravity
        // compensation on and no thrust but down, the ground rules (settle, hold on a slope,
        // turning on the ground) keep the ship in place.
        let still = input.thrust.x.abs() < 1e-5 && input.thrust.z.abs() < 1e-5 && input.thrust.y <= 1e-5;
        let ground = input.grounded && still && lv.0.length() < GroundRules::GROUND_HOLD_SPEED && ship.sc.modes.grav_comp;
        // Cargo locked on this ship's plates is part of the ship: its mass and inertia
        // count in the SC model. The locks of the last step (the crates step after the ship).
        let (v, w) = if ground {
            ship.sc.modes.update(&cmds, &ship.sc.tuning.modes, dt);
            ship.sc.skip_step(dt);
            ship.ground.step(&body, &input, planet.as_ref(), dt)
        } else {
            // Thrust, gravity compensation off or speed ends the ground state. A one-step loss of
            // contact while still does not (the ground rules let it through).
            if !still || !ship.sc.modes.grav_comp || lv.0.length() >= GroundRules::GROUND_HOLD_SPEED {
                ship.ground.release();
            }
            let out = ship.sc.step(&body, &input, &cmds, planet.as_ref(), dt);
            (out.lin_vel, out.ang_vel)
        };
        lv.0 = v;
        av.0 = w;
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
    q: Query<(&Ship, &Position, &Rotation, &LinearVelocity, &AngularVelocity)>,
) {
    if actions.take_tap(Tap::CameraFx) {
        fx.0.enabled = !fx.0.enabled;
    }
    let Ok((ship, pos, rot, lv, av)) = q.single() else { return };
    let dt = time.delta_secs_f64();
    let up = planet.up(pos.0);
    let local = rot.0.inverse() * av.0;
    let accel = match *prev_vel {
        Some(p) if dt > 0.0 && !ship.grounded => rot.0.inverse() * ((lv.0 - p) / dt),
        _ => DVec3::ZERO,
    };
    *prev_vel = Some(lv.0);
    let cabin = players.single().is_ok_and(|p| p.ship.is_some() && !p.seated);
    let input = flight_core::camera::FxInput {
        speed: lv.0.length(),
        turn: DVec2::new(local.x, local.y),
        approach: -lv.0.dot(up),
        grounded: ship.grounded,
        accel,
        thrust: ship.thrust_signal().length().min(1.0),
        boost: ship.boost_active(),
        turbulence: ship.sc.status.turbulence,
        cabin,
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
