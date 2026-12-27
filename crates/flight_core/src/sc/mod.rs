//! The SC flight model. Built after the structure of Star Citizen's flight control as far as our research reaches
//! (concept repo `docs/research/flight/flight-feel.md`, `docs/research/flight/flight-controller-notes.md`, the
//! IFCS switches of the local records); own names, code and values. Thrust is a force on the
//! ship's mass, torque turns it against its inertia.
//!
//!
//! Per-type values live in `content/ship/<type>/sc_*.json` (tuned by playtest).
pub mod air;
pub mod angular;
mod budget;
pub mod drive;
pub mod hull;
pub mod knock;
pub mod linear;
pub mod modes;
pub mod tuning;

pub use modes::{Master, ModeCmds, Modes};
pub use tuning::ScTuning;

use crate::limits::{Dirs, Rot, G0, G_SAFE_MAX_G};
use crate::{limit_length, BodyState, FlightInput, PlanetEnv};
use glam::{DQuat, DVec3};

/// What one step sees, computed once before the stages run.
#[derive(Clone, Copy, Debug)]
pub struct StepState {
    pub rot: DQuat,
    pub inv: DQuat,
    pub pos: DVec3,
    pub v: DVec3,
    /// The velocity in ship space (x right, y up, z back).
    pub lv: DVec3,
    /// The angular velocity in ship space (x pitch, y yaw, z roll).
    pub w_local: DVec3,
    /// World gravity at the ship (m/s²).
    pub gravity: DVec3,
    pub up: DVec3,
    /// Air density 0..1 (1 at the surface).
    pub density: f64,
    /// m above the planet's reference sphere.
    pub altitude: f64,
    /// m above the terrain under the ship's centre.
    pub clearance: f64,
    pub dt: f64,
}

impl StepState {
    pub fn new(body: &BodyState, env: &impl PlanetEnv, dt: f64) -> StepState {
        let inv = body.rot.inverse();
        let p = env.to_planet(body.pos);
        let up = p.normalize_or_zero();
        let altitude = p.length() - env.radius();
        StepState {
            rot: body.rot,
            inv,
            pos: body.pos,
            v: body.lin_vel,
            lv: inv * body.lin_vel,
            w_local: inv * body.ang_vel,
            gravity: env.gravity_at(body.pos),
            up,
            density: env.density_at(body.pos),
            altitude,
            clearance: altitude - env.ground_under(env.to_planet(body.pos)),
            dt,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ScStatus {
    pub coupled: bool,
    pub coupling: f64,
    pub grav_comp: bool,
    pub g_safe: bool,
    pub comstab: bool,
    pub proximity: bool,
    pub landing: bool,
    pub wind_comp: bool,
    pub master: Master,
    /// Share of the speed cap; also scales manual translation thrust while decoupled.
    pub limiter: f64,
    /// m/s: the speed cap that holds right now (master mode, boost, limiter, air, landing).
    pub cap: f64,
    pub speed: f64,
    /// The felt acceleration (the thrust over the mass), g.
    pub felt_g: f64,
    pub saturated: bool,
    pub braking: bool,
    pub boost_charge: f64,
    pub boost_active: bool,
    pub boost_ready: bool,
    /// Signed share of the full thrust per ship axis (x right, y up, z back), -1..1.
    pub thrust_share: DVec3,
    /// m/s, world: the wind at the ship.
    pub wind: DVec3,
    /// 0..1: how hard the air shakes the ship (camera trauma source).
    pub turbulence: f64,
    pub rate_capped: bool,
    /// 0..1: the requested translational effort `u` of the last step, before the electrical limit
    /// (`ScShip::set_power`): the largest per-axis share of the commanded powered acceleration
    /// (automatic braking, assist, hover, boost, gravity compensation) over what the thrust box
    /// gives that way at the current mode. Zero for an axis with no capacity, and for a skipped
    /// step. Gravity, drag and stick input refused at the speed cap do not count.
    pub effort: f64,
}

/// Share of the G limits up to which the flight computer plans with the hull's air.
const MAX_CARRIED: f64 = 0.9;

impl Default for ScStatus {
    fn default() -> Self {
        ScStatus {
            coupled: true,
            coupling: 1.0,
            grav_comp: true,
            g_safe: true,
            comstab: true,
            proximity: true,
            landing: false,
            wind_comp: true,
            master: Master::Scm,
            limiter: 1.0,
            cap: 0.0,
            speed: 0.0,
            felt_g: 0.0,
            saturated: false,
            braking: false,
            boost_charge: 1.0,
            boost_active: false,
            boost_ready: true,
            thrust_share: DVec3::ZERO,
            wind: DVec3::ZERO,
            turbulence: 0.0,
            rate_capped: false,
            effort: 0.0,
        }
    }
}

/// One step's result. The velocities are what the caller writes to the body; force and torque are
/// the same step as forces (world, N and N m), for a caller that lets the physics integrate.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ScOut {
    pub lin_vel: DVec3,
    pub ang_vel: DVec3,
    pub force: DVec3,
    pub torque: DVec3,
}

#[derive(Clone, Debug)]
pub struct ScShip {
    pub tuning: ScTuning,
    pub modes: Modes,
    pub linear: linear::LinearState,
    pub angular: angular::AngularState,
    pub drive: drive::DriveState,
    pub air: air::AirState,
    pub status: ScStatus,
    /// kg of cargo locked on the cabin's plates, on top of `tuning.ship.mass`.
    pub cargo_mass: f64,
    /// kg m² the cargo adds about the ship's axes (a point mass at `ShipBody::cargo_point`).
    pub cargo_inertia: Rot,
    /// 0..1: share of the commanded powered linear acceleration the electrical supply delivers.
    power: f64,
    /// Whether a short supply serves the lift before everything else (`set_lift_first`).
    lift_first: bool,
    knock: knock::Knock,
}

impl Default for ScShip {
    fn default() -> Self {
        ScShip::new(ScTuning::default())
    }
}

impl ScShip {
    pub fn new(tuning: ScTuning) -> ScShip {
        ScShip {
            tuning,
            modes: Modes::default(),
            linear: Default::default(),
            angular: Default::default(),
            drive: Default::default(),
            air: Default::default(),
            status: ScStatus::default(),
            cargo_mass: 0.0,
            cargo_inertia: Rot { pitch: 0.0, yaw: 0.0, roll: 0.0 },
            power: 1.0,
            lift_first: false,
            knock: Default::default(),
        }
    }

    /// The available power fraction for the next steps (0..1, default 1 = full authority).
    /// Non-finite counts as 0. It scales the commanded powered linear acceleration once, brake
    /// paths included, after the drive's spool and jerk state: that state keeps following the
    /// request, so a returning supply gives the requested thrust at once, with no jump. Velocity,
    /// gravity, air, collisions and angular motion are never scaled.
    pub fn set_power(&mut self, fraction: f64) {
        self.power = if fraction.is_finite() { fraction.clamp(0.0, 1.0) } else { 0.0 };
    }

    /// With a short supply the thrust against gravity comes first: up to `power` of what the
    /// thrusters give upwards goes where the pilot or the hover asks for it, and only the rest of
    /// the request is scaled. Without it a moving ship on batteries brakes with its lift and drops.
    pub fn set_lift_first(&mut self, on: bool) {
        self.lift_first = on;
    }

    pub fn power(&self) -> f64 {
        self.power
    }

    /// Cargo locked on the plates, kg: the mass and the inertia of the cargo, as a
    /// point at the cabin floor's centre, count from the next step on.
    pub fn set_cargo_mass(&mut self, kg: f64) {
        let m = kg.max(0.0);
        let [x, y, z] = self.tuning.ship.cargo_point;
        self.cargo_mass = m;
        self.cargo_inertia = Rot { pitch: m * (y * y + z * z), yaw: m * (x * x + z * z), roll: m * (x * x + y * y) };
    }

    /// The ship's mass with its cargo, kg.
    pub fn mass(&self) -> f64 {
        self.tuning.ship.mass + self.cargo_mass
    }

    /// The ship's inertia with its cargo, kg m².
    pub fn inertia(&self) -> Rot {
        let (i, c) = (self.tuning.ship.inertia, self.cargo_inertia);
        Rot { pitch: i.pitch + c.pitch, yaw: i.yaw + c.yaw, roll: i.roll + c.roll }
    }

    /// The ship struck something that changed its speed by `dv` (m/s): a hard blow takes the engines and
    /// the attitude control away for a while. Returns whether it was one.
    pub fn strike(&mut self, dv: f64) -> bool {
        self.tuning.ship.knock.is_some_and(|t| self.knock.hit(dv, &t))
    }

    /// The engines are out, or not whole again, after a crash.
    pub fn knocked(&self) -> bool {
        self.knock.out()
    }

    pub fn reset_state(&mut self) {
        let t = self.tuning.clone();
        *self = ScShip::new(t);
    }

    /// A step the caller does not fly (parked, the quantum drive holds the ship): the boost is
    /// released and its meter runs on.
    pub fn skip_step(&mut self, dt: f64) {
        self.knock.step(dt);
        drive::begin(&mut self.drive, false, false, &self.tuning.drive, dt);
        self.status.boost_active = false;
        self.status.boost_charge = self.drive.boost.charge;
        // Nothing is thrust or turned in a skipped step: the sound and the HUD read zero, not the
        // last flown step.
        self.status.thrust_share = DVec3::ZERO;
        self.status.felt_g = 0.0;
        self.status.saturated = false;
        self.status.braking = false;
        self.status.rate_capped = false;
        self.status.effort = 0.0;
    }

    /// The thrust box per direction (m/s²): the thrusters' force over the mass, times what the air
    /// leaves and the boost adds.
    pub fn thrust_box(&self, thrust_scale: f64, boost: f64) -> Dirs {
        let t = &self.tuning;
        drive::boosted(&t.ship.thrust.scaled(thrust_scale / self.mass()), &t.drive, boost)
    }

    /// The angular acceleration box per axis (rad/s²): the torque over the inertia.
    pub fn torque_box(&self) -> Rot {
        let (s, i) = (&self.tuning.ship, self.inertia());
        Rot { pitch: s.torque.pitch / i.pitch, yaw: s.torque.yaw / i.yaw, roll: s.torque.roll / i.roll }
    }

    /// Share of the upward thrust the supply gives: `power`, with lift first the ship's own share more.
    fn lift_power(&self) -> f64 {
        if self.lift_first { (self.power * self.tuning.ship.weak_lift_gain).min(1.0) } else { self.power }
    }

    /// With weak power little is left over the weight, and less of it near the ground, where the
    /// air is thick and the pull strongest: a descent planned with the brake of up here hits hard.
    /// At full power there is plenty, and the plan stays as it always was.
    fn weak_lift(&self, f: &StepState, thrust_box: &Dirs, thrust_scale: f64, env: &impl PlanetEnv) -> Option<linear::WeakLift> {
        if self.power >= 1.0 {
            return None;
        }
        let at_ground = self.tuning.air.thrust_share.min(thrust_scale) / thrust_scale.max(1e-6);
        Some(linear::WeakLift {
            lift: thrust_box.support(f.inv * f.up) * at_ground * self.lift_power(),
            given: if self.lift_first { 1.0 } else { self.power },
            gravity: env.gravity_at(f.pos - f.up * f.clearance.max(0.0)).length().max(f.gravity.length()),
        })
    }

    pub fn step(&mut self, body: &BodyState, input: &FlightInput, cmds: &ModeCmds, env: &impl PlanetEnv, dt: f64) -> ScOut {
        let f = StepState::new(body, env, dt);
        self.modes.update(cmds, &self.tuning.modes, dt);
        let braking = input.piloted && input.brake;
        let boost = drive::begin(&mut self.drive, input.boost, braking, &self.tuning.drive, dt);
        let mut air = air::step(&mut self.air, &f, &self.modes, &self.tuning.air);
        let thrust_box = self.thrust_box(air.thrust_scale, if braking { 1.0 } else { boost });
        let hull = self.tuning.air.hull.as_ref().map(|h| hull::step(h, &f, air.wind, self.modes.wind_comp, self.mass(), &self.inertia()));
        // What the hull's air adds to the thrusters (ship space): the coupled flight computer plans with
        // both, so lift that bends the path is used, not cancelled.
        let mut carried = DVec3::ZERO;
        let mut lift_room = Dirs::splat(0.0);
        if let (Some(o), Some(h)) = (hull, &self.tuning.air.hull) {
            // Inside the G limits, so the box the computer plans with never turns inside out.
            carried = self.tuning.linear.g_limit.scaled(MAX_CARRIED * G0).clamp(o.known) * if braking { 1.0 } else { self.modes.coupling };
            let world = f.rot * o.known;
            air.accel += world;
            // Decoupled, the air slows the ship; only its part along gravity counts as carried.
            air.passive_drag += world - f.up * world.dot(f.up);
            air.push += f.rot * o.push;
            // Coupled, the computer holds the attitude against the air: it steers rates, so a torque left
            // over tipped the ship over slowly on a straight climb.
            air.angular += o.turn_felt * (1.0 - self.modes.coupling);
            air.angular_hold += o.turn_hold + o.turn_felt * self.modes.coupling;
            air.turbulence = air.turbulence.max(o.buffet);
            lift_room = h.best_lift(f.inv * (f.v - air.wind), f.density, self.mass());
        }
        let plan_box = Dirs {
            right: thrust_box.right + carried.x, left: thrust_box.left - carried.x,
            up: thrust_box.up + carried.y, down: thrust_box.down - carried.y,
            backward: thrust_box.backward + carried.z, forward: thrust_box.forward - carried.z,
        };
        let linear_env = linear::Env { thrust_box: plan_box, weak: self.weak_lift(&f, &thrust_box, air.thrust_scale, env), boost, braking, air_accel: air.accel - f.rot * carried, passive_drag: air.passive_drag, cap_scale: air.cap_scale, drift: if self.modes.wind_comp { DVec3::ZERO } else { air.wind } };
        let mut lin = linear::step(&mut self.linear, &f, input, &self.modes, &linear_env, &self.tuning.linear);
        let turn_box = linear::motion_box(&f, &self.modes, &linear_env, &self.tuning.linear);
        let torque_box = self.torque_box();
        // "Hold down and it lands" (#388): down is the ship's own, so a tilted ship slides away with
        // the part of it along the ground. Any other steering but yaw keeps the attitude the
        // pilot's, and on the ground it is the slope's.
        let steers = input.thrust.x != 0.0 || input.thrust.z != 0.0 || input.roll != 0.0 || input.turn.x != 0.0 || input.mouse.y != 0.0;
        let lands = input.piloted && input.thrust.y < 0.0 && !steers && !input.grounded && f.clearance < self.tuning.angular.down_level_below;
        let t = &self.tuning.angular;
        let level = if braking && f.v.length() < t.brake_level_below { Some(t.brake_level_gain) } else { lands.then_some(t.down_level_gain) };
        let level = level.filter(|_| f.gravity.length_squared() > 1e-6);
        let mut angular_modes = self.modes;
        if self.tuning.linear.boost_disables_g_safe && boost > 0.0 {
            angular_modes.g_safe = false;
        }
        let shared = self.modes.coupled && !braking;
        let ang = angular::step(&mut self.angular, &f, input, &angular_modes, &angular::Env { accel_box: torque_box, boost, cap: lin.cap, thrust_box: self.tuning.angular.led(turn_box, f.lv, &lift_room, f.density), per_axis: self.tuning.linear.per_axis, linear_hold: lin.hold,
            priority: shared.then_some(lin.priority), air_hold: air.angular_hold, level }, &self.tuning.angular);
        let shaped_angular = drive::shape_angular(&mut self.drive, ang.accel, &self.tuning.drive, dt);
        if shared {
            let budget = budget::Budget { axes: turn_box, g_safe: angular_modes.g_safe, per_axis: self.tuning.linear.per_axis };
            let current = DVec3::new(f.w_local.x, f.w_local.y, 0.0);
            // Budget the turn this tick's torque can actually deliver, not an
            // instantaneous jump to the pilot's target rate.
            let next = f.w_local + (shaped_angular + air.angular + air.angular_hold) * dt;
            let next = DVec3::new(next.x, next.y, 0.0);
            let requested = lin.priority + (next - current).cross(f.lv) * self.modes.coupling;
            let priority = budget.limit(requested);
            lin.accel = budget.add(priority, lin.secondary);
            // The turn's push goes along the nose's side: with the nose ahead of the path a part of it
            // points along the path, and a flat turn flew faster than the cap.
            if let Some(caps) = lin.caps.filter(|_| self.tuning.angular.lead.is_some()) {
                lin.accel = linear::refuse_past(&caps, self.tuning.linear.overspeed_brake.unwrap_or(0.0), lin.accel, lin.hold, &f, &self.tuning.linear);
            }
            lin.saturated |= (requested + lin.secondary - lin.accel).length() > 1e-6;
        }
        if carried != DVec3::ZERO {
            lin.accel = thrust_box.clamp(lin.accel - carried);
            lin.hold -= carried;
        }
        let stick = if braking { DVec3::ZERO } else { limit_length(input.thrust, 1.0) };
        let linear = drive::shape_linear(&mut self.drive, &drive::Asked { linear: lin.accel, angular: ang.accel, boost, thrust_box, velocity: f.lv, stick }, &self.tuning.drive, dt);
        let mut shaped = drive::Given { linear, angular: shaped_angular };
        if self.modes.g_safe && !(self.tuning.linear.boost_disables_g_safe && boost > 0.0 && !braking) {
            // A safety toggle must also constrain residual spool/jerk output immediately.
            shaped.linear = limit_length(shaped.linear, G_SAFE_MAX_G * G0);
        }

        // The request, before the electrical limit: the drive's own output measured against what
        // the thrust box gives that way (full power at this mode). Max over axes, so a diagonal
        // at the rated per-axis thrust is 1, not more.
        let effort = effort_of(shaped.linear, &thrust_box);
        // The one place the supply acts. `shaped.linear` becomes the powered thrust; the drive
        // state above was advanced with the unscaled request.
        let asked = shaped.linear;
        shaped.linear *= self.power;
        if self.lift_first {
            let up = f.inv * f.up;
            let mut lift = asked.dot(up);
            // "Up" waits for its spool and, at speed, behind the braking that fills the G limit.
            // The weak lift never wins back what falls meanwhile: on batteries the hold carries on
            // unless the pilot pushes down, and "up" gets all the lift there is, to its speed cap.
            let up_stick = stick.dot(up);
            if self.power < 1.0 && up_stick > -0.5 {
                let hold = lin.hold.dot(up);
                let climb = self.tuning.linear.decay * (up_stick * lin.cap - f.v.dot(f.up));
                // Let go in a climb the weight has to end it: a hold kept up would carry it on for ever.
                let push = if up_stick > 0.0 { climb.min(up_stick * thrust_box.support(up) - hold).max(0.0) } else { climb.min(0.0) };
                lift = lift.max(hold + push);
            }
            if lift > 0.0 {
                shaped.linear += up * (lift.min(thrust_box.support(up) * self.lift_power()) - asked.dot(up) * self.power).max(0.0);
            }
        }

        // Down here everything the engines and the attitude control do is known, the supply's share included.
        self.knock.step(dt);
        if let Some(t) = &self.tuning.ship.knock {
            let authority = self.knock.authority(t);
            shaped.linear *= authority;
            shaped.angular *= authority;
        }

        let (mass, inertia) = (self.mass(), self.inertia());
        let linear_world = f.rot * shaped.linear;
        let mut v = f.v + (linear_world + f.gravity + air.accel + air.push) * dt;
        // Finish the brake at real rest rather than preserving sub-display velocity forever.
        // Reset the heading on this step too, before the pilot can launch again.
        if braking && v.length_squared() < linear::STOP_SPEED * linear::STOP_SPEED {
            v = DVec3::ZERO;
            self.linear.aim = f.rot;
        }
        let angular_world = f.rot * (shaped.angular + air.angular + air.angular_hold);
        let w = body.ang_vel + angular_world * dt;
        let torque_local = DVec3::new(shaped.angular.x * inertia.pitch, shaped.angular.y * inertia.yaw, shaped.angular.z * inertia.roll);

        let share = |a: f64, pos: f64, neg: f64| if a >= 0.0 { a / pos } else { a / neg };
        let full = self.thrust_box(1.0, 0.0);
        let m = &self.modes;
        self.status = ScStatus {
            coupled: m.coupled,
            coupling: m.coupling,
            grav_comp: m.grav_comp,
            g_safe: m.g_safe,
            comstab: m.comstab,
            proximity: m.proximity,
            landing: m.landing,
            wind_comp: m.wind_comp,
            master: m.master,
            limiter: m.limiter,
            cap: lin.cap,
            speed: v.length(),
            felt_g: shaped.linear.length() / G0,
            saturated: lin.saturated,
            braking,
            boost_charge: self.drive.boost.charge,
            boost_active: self.drive.boost.active,
            boost_ready: self.drive.boost.ready(&self.tuning.drive.boost_capacitor),
            thrust_share: DVec3::new(
                share(shaped.linear.x, full.right, full.left),
                share(shaped.linear.y, full.up, full.down),
                share(shaped.linear.z, full.backward, full.forward),
            )
            .clamp(DVec3::NEG_ONE, DVec3::ONE),
            wind: air.wind,
            turbulence: air.turbulence,
            rate_capped: ang.rate_capped,
            effort,
        };
        ScOut { lin_vel: v, ang_vel: w, force: linear_world * mass, torque: f.rot * torque_local }
    }
}

/// 0..1: the largest per-axis share of `accel` (ship space) over the box capacity in that
/// direction; an axis with no (or non-finite) capacity gives 0.
fn effort_of(accel: DVec3, b: &Dirs) -> f64 {
    let share = |a: f64, pos: f64, neg: f64| {
        let cap = if a >= 0.0 { pos } else { neg };
        if cap > 0.0 && cap.is_finite() && a.is_finite() {
            (a.abs() / cap).min(1.0)
        } else {
            0.0
        }
    };
    share(accel.x, b.right, b.left).max(share(accel.y, b.up, b.down)).max(share(accel.z, b.backward, b.forward))
}
