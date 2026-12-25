//! Stage 4 of the SC step: the thrust the flight computer asks for (ship space, m/s²), inside the
//! thrust box.
use super::modes::{Master, Modes};
use super::budget::Budget;
use super::StepState;
use crate::limits::{Dirs, G0, G_SAFE_MAX_G};
use crate::{lerp, limit_length, smoothstep, Curve, FlightInput, Interp};
use glam::{DQuat, DVec2, DVec3};
use serde::Deserialize;

/// Speed caps of one master mode (m/s).
#[derive(Deserialize, Clone, Copy, Debug, PartialEq)]
#[serde(deny_unknown_fields)]
pub struct Caps {
    /// Coupled speed for full stick in any direction.
    pub cruise: f64,
    pub boost_forward: f64,
    pub boost_backward: f64,
}

impl Caps {
    fn validate(&self, what: &str) -> Result<(), String> {
        if !(self.cruise > 0.0 && self.cruise.is_finite()) {
            return Err(format!("{what}.cruise {} out of range", self.cruise));
        }
        if self.boost_forward < self.cruise || self.boost_backward < self.cruise || !self.boost_forward.is_finite() || !self.boost_backward.is_finite() {
            return Err(format!("{what}: boost caps {} and {} below cruise {}", self.boost_forward, self.boost_backward, self.cruise));
        }
        Ok(())
    }
}

#[derive(Deserialize, Clone, Copy, Debug, PartialEq)]
#[serde(deny_unknown_fields)]
pub struct LandingBand {
    /// m: full precision at and below this clearance.
    pub full_below: f64,
    /// m: off above this clearance; smooth in between.
    pub off_above: f64,
    /// m/s: speed cap along the ground at full precision.
    pub speed: f64,
    /// Share of `speed` for the descent (the touchdown speed).
    pub landing_share: f64,
}

/// `sc_linear.json`.
#[derive(Deserialize, Clone, Debug, PartialEq)]
#[serde(deny_unknown_fields)]
pub struct LinearTuning {
    pub scm: Caps,
    pub nav: Caps,
    /// 1/s: coupled asks for this times the velocity error.
    pub decay: f64,
    /// Refuse outward thrust at the speed cap (coupled: total speed; decoupled: local axes).
    pub refuse_thrust: bool,
    /// Anti-drift: serve cross-goal correction before additional along-goal acceleration.
    pub anti_drift: bool,
    /// Each thruster direction serves its own part of a push. Off, one direction at its limit holds the
    /// whole push back: a heavy ship in a steep bank, its side thrusters full with the weight, could not turn.
    #[serde(default)]
    pub per_axis: bool,
    /// Share of the lateral and vertical thrust over forward speed / cruise cap, unboosted.
    pub strafe_taper: Curve,
    /// The same, boosted (tapers across the run up to the boost cap).
    pub strafe_taper_boost: Curve,
    /// g per direction of the thrust while G-safe is on.
    pub g_limit: Dirs,
    pub boost_disables_g_safe: bool,
    /// m/s: below this the brake's rate is proportional to the speed.
    pub brake_ease_speed: f64,
    /// m/s²: with the stick held on, a speed above the cap (after a boost or a dive) goes this gently.
    /// Without it the computer brakes with all it has.
    #[serde(default)]
    pub overspeed_brake: Option<f64>,
    /// Share the forward cap grows by in a dive straight down through the thickest air.
    #[serde(default)]
    pub dive_gain: f64,
    /// s: time constant with which the goal follows the nose with comstab off.
    pub comstab_off_lag: f64,
    /// Share of the upward thrust the descent limit counts on.
    pub descent_reserve: f64,
    /// s: the goal's downward part is cut when the time to the ground is below this.
    pub proximity_time: f64,
    pub landing: LandingBand,
}

impl LinearTuning {
    pub fn validate(&self) -> Result<(), String> {
        self.scm.validate("scm")?;
        self.nav.validate("nav")?;
        if !(self.decay > 0.0 && self.decay.is_finite()) {
            return Err(format!("decay {} out of range", self.decay));
        }
        for (what, c) in [("strafe_taper", &self.strafe_taper), ("strafe_taper_boost", &self.strafe_taper_boost)] {
            c.validate().map_err(|e| format!("{what}: {e}"))?;
            if let Some(p) = c.points.iter().find(|p| p.y < 0.0) {
                return Err(format!("{what}: share {} below 0", p.y));
            }
        }
        self.g_limit.validate("g_limit")?;
        if !(self.brake_ease_speed > 0.0 && self.brake_ease_speed.is_finite()) {
            return Err(format!("brake_ease_speed {} out of range", self.brake_ease_speed));
        }
        if let Some(b) = self.overspeed_brake.filter(|b| !(*b > 0.0 && b.is_finite())) {
            return Err(format!("overspeed_brake {b} out of range"));
        }
        if !(self.dive_gain >= 0.0 && self.dive_gain.is_finite()) {
            return Err(format!("dive_gain {} out of range", self.dive_gain));
        }
        if !(self.comstab_off_lag >= 0.0 && self.comstab_off_lag.is_finite()) {
            return Err(format!("comstab_off_lag {} out of range", self.comstab_off_lag));
        }
        if !(self.descent_reserve > 0.0 && self.descent_reserve.is_finite()) {
            return Err(format!("descent_reserve {} out of range", self.descent_reserve));
        }
        if !(self.proximity_time >= 0.0 && self.proximity_time.is_finite()) {
            return Err(format!("proximity_time {} out of range", self.proximity_time));
        }
        let l = &self.landing;
        if !(l.full_below >= 0.0 && l.off_above > l.full_below && l.off_above.is_finite()) {
            return Err(format!("landing: band {} to {} m out of range", l.full_below, l.off_above));
        }
        if !(l.speed > 0.0 && l.speed.is_finite()) {
            return Err(format!("landing: speed {} out of range", l.speed));
        }
        if !(l.landing_share > 0.0 && l.landing_share <= 1.0) {
            return Err(format!("landing: landing_share {} out of range", l.landing_share));
        }
        Ok(())
    }

    pub fn caps(&self, m: Master) -> &Caps {
        match m {
            Master::Scm => &self.scm,
            Master::Nav => &self.nav,
        }
    }
}

impl Default for LinearTuning {
    fn default() -> Self {
        let curve = |points: &[(f64, f64)]| Curve { interp: Interp::Linear, points: points.iter().map(|&(x, y)| DVec2::new(x, y)).collect() };
        LinearTuning {
            scm: Caps { cruise: 150.0, boost_forward: 250.0, boost_backward: 200.0 },
            nav: Caps { cruise: 400.0, boost_forward: 700.0, boost_backward: 400.0 },
            decay: 3.0,
            refuse_thrust: true,
            anti_drift: true,
            per_axis: false,
            strafe_taper: curve(&[(0.0, 1.0), (1.0, 1.0), (1.5, 0.5)]),
            strafe_taper_boost: curve(&[(0.0, 1.0), (1.0, 0.6), (1.7, 0.35)]),
            g_limit: Dirs::splat(G_SAFE_MAX_G),
            boost_disables_g_safe: false,
            brake_ease_speed: 3.0,
            overspeed_brake: None,
            dive_gain: 0.0,
            comstab_off_lag: 3.0,
            descent_reserve: 0.6,
            proximity_time: 3.0,
            landing: LandingBand { full_below: 5.0, off_above: 40.0, speed: 15.0, landing_share: 0.2 },
        }
    }
}

#[derive(Clone, Copy, Debug)]
pub struct WeakLift {
    /// m/s²: the upward thrust the supply gives at the ground.
    pub lift: f64,
    /// Share of the asked (G-limited) thrust that is given.
    pub given: f64,
    /// m/s²: the weight at the ground.
    pub gravity: f64,
}

#[derive(Clone, Copy, Debug)]
pub struct Env {
    /// m/s² per direction the thrusters can give this step (air and boost included).
    pub thrust_box: Dirs,
    /// With weak power: what there is at the ground to end a descent with. `None` at full power.
    pub weak: Option<WeakLift>,
    /// Boost strength 0..1.
    pub boost: f64,
    pub braking: bool,
    /// m/s², world: what the air does to the ship (drag, lift, wind).
    pub air_accel: DVec3,
    /// m/s², world: own-motion drag, left unopposed when decoupled.
    pub passive_drag: DVec3,
    /// Share of the caps the air leaves (1 in space).
    pub cap_scale: f64,
    /// m/s, world: the velocity the coupled goal moves with: the wind while wind compensation is
    /// off (the ship drifts with the air mass), else zero.
    pub drift: DVec3,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct LinearState {
    /// m/s, world: the fall gravity adds while gravity compensation is off. The goal moves with it,
    /// so the assist does not fight the fall. Dropped when compensation comes back on.
    pub fall: DVec3,
    pub aim: DQuat,
}

/// m/s: below this the precise HUD rounds to 0.00. At rest the goal has no old heading;
pub(super) const STOP_SPEED: f64 = 0.005;

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct LinearOut {
    /// m/s², ship space: the thrust asked of the thrusters, inside `Env::thrust_box`.
    pub accel: DVec3,
    /// m/s: the forward speed cap in force (master mode, boost, limiter, air, landing band).
    pub cap: f64,
    /// m/s per ship axis: the caps the thrust refusal works with.
    pub caps: Option<Dirs>,
    pub saturated: bool,
    /// Feasible ship-space compensation thrust, not an unmet correction request.
    pub hold: DVec3,
    /// Feasible higher-priority thrust, including holds and safety/cross-goal correction.
    pub priority: DVec3,
    /// Along-goal speed change, including automatic braking, served after turning.
    pub secondary: DVec3,
}

/// The largest k that keeps `hold + u * k` inside the box: the weakest axis in that direction
/// (the brake along the velocity).
fn brake_ceiling(b: &Dirs, hold: DVec3, u: DVec3) -> f64 {
    let mut k = f64::INFINITY;
    for (h, c, lo, hi) in [(hold.x, u.x, -b.left, b.right), (hold.y, u.y, -b.down, b.up), (hold.z, u.z, -b.forward, b.backward)] {
        if c > 1e-12 {
            k = k.min((hi - h) / c);
        } else if c < -1e-12 {
            k = k.min((lo - h) / c);
        }
    }
    k
}

/// m/s: anti-drift acts only on an across speed above this.
const ANTI_DRIFT_MIN: f64 = 0.5;

fn safe_thrust_box(m: &Modes, e: &Env, t: &LinearTuning) -> Dirs {
    let mut b = e.thrust_box;
    if m.g_safe && !(t.boost_disables_g_safe && e.boost > 0.0) {
        b = b.min(&t.g_limit.scaled(G0));
    }
    b
}

pub(super) fn motion_box(f: &StepState, m: &Modes, e: &Env, t: &LinearTuning) -> Dirs {
    let b = safe_thrust_box(m, e, t);
    let cruise = t.caps(m.master).cruise * e.cap_scale * m.limiter;
    let x = (-f.lv.z).max(0.0) / cruise;
    let tap = lerp(t.strafe_taper.eval(x), t.strafe_taper_boost.eval(x), e.boost);
    Dirs { left: b.left * tap, right: b.right * tap, up: b.up * tap, down: b.down * tap, ..b }
}

/// Only refuse the pilot's outward push; rotating or lowering the limiter must never
/// brake existing drift. Holds against gravity and air are not manual thrust.
fn decoupled_push(b: &Dirs, stick: DVec3, f: &StepState, m: &Modes, t: &LinearTuning, caps: Dirs) -> DVec3 {
    let mut push = (b.along(stick) * m.limiter).to_array();
    if t.refuse_thrust {
        let velocity = f.lv.to_array();
        let caps = [caps.right, caps.up, if push[2] < 0.0 { caps.forward } else { caps.backward }];
        for i in 0..3 {
            if push[i] != 0.0 {
                let direction = push[i].signum();
                let allowed = ((caps[i] - velocity[i] * direction) / f.dt).max(0.0);
                push[i] = direction * push[i].abs().min(allowed);
            }
        }
    }
    DVec3::from_array(push)
}

/// Limit the combined thrust without sacrificing a feasible gravity/air hold.
fn limit_g_load(thrust: DVec3, hold: DVec3) -> DVec3 {
    let limit = G_SAFE_MAX_G * G0;
    if thrust.length_squared() <= limit * limit {
        return thrust;
    }
    let base = limit_length(hold, limit);
    let delta = thrust - base;
    let a = delta.length_squared();
    if a < 1e-18 {
        return base;
    }
    let b = 2.0 * base.dot(delta);
    let c = base.length_squared() - limit * limit;
    let scale = ((-b + (b * b - 4.0 * a * c).max(0.0).sqrt()) / (2.0 * a)).clamp(0.0, 1.0);
    base + delta * scale
}

/// Above the cap only the thrust along the velocity is refused (steering across it works).
/// The limit is the larger of the cap in that direction and the speed before the step, so a
/// speed above the cap bleeds by the goal instead of being cut. The hold is not refused.
/// The step's speed after the push is the limit at most: the outward push allowed is what
/// reaches it, given the part of the push across the velocity (that part adds speed too).
/// `bleed` (m/s²): how fast a speed above the cap has to go at least.
pub(super) fn refuse_past(caps: &Dirs, bleed: f64, thrust: DVec3, hold: DVec3, f: &StepState, t: &LinearTuning) -> DVec3 {
    let speed = f.lv.length();
    if !t.refuse_thrust || speed <= 1e-9 {
        return thrust;
    }
    let d = f.lv / speed;
    let cz = if d.z < 0.0 { caps.forward } else { caps.backward };
    let r = 1.0 / ((d.x / caps.right).powi(2) + (d.y / caps.up).powi(2) + (d.z / cz).powi(2)).sqrt();
    let limit = r.max(speed - bleed * f.dt);
    let push = thrust - hold;
    let out = push.dot(d);
    let across2 = (push.length_squared() - out * out).max(0.0) * f.dt * f.dt;
    let reach = (limit * limit - across2).max(0.0).sqrt();
    let allowed = (reach - speed) / f.dt;
    if out > allowed { thrust - d * (out - allowed) } else { thrust }
}

pub fn step(s: &mut LinearState, f: &StepState, input: &FlightInput, m: &Modes, e: &Env, t: &LinearTuning) -> LinearOut {
    let stick = if e.braking { DVec3::ZERO } else { limit_length(input.thrust, 1.0) };
    let c = t.caps(m.master);
    let scale = e.cap_scale * m.limiter;
    let cruise = c.cruise * scale;
    let dive = (-f.v.dot(f.up) / f.v.length().max(1.0)).max(0.0) * f.density;
    let forward = lerp(c.cruise, c.boost_forward, e.boost) * scale * (1.0 + t.dive_gain * dive);
    let backward = lerp(c.cruise, c.boost_backward, e.boost) * scale;
    let axis_caps = Dirs { forward, backward, ..Dirs::splat(cruise) };

    // Comstab: only a moving ship remembers its old heading. Update every resting step so a
    // turn on the spot, including the first thrust afterwards, uses the current nose.
    s.aim = if m.comstab || f.v.length_squared() < STOP_SPEED * STOP_SPEED || t.comstab_off_lag <= 0.0 { f.rot } else { s.aim.slerp(f.rot, 1.0 - (-f.dt / t.comstab_off_lag).exp()) };
    let goal_loc = DVec3::new(stick.x * cruise, stick.y * cruise, stick.z * if stick.z < 0.0 { forward } else { backward });
    let goal_stick = s.aim * goal_loc;

    // Gravity compensation is independent of coupling. Air lift and compensated wind
    // are opposed in either mode, within thrust limits. Decoupled leaves passive drag
    // unopposed; coupled progressively holds it as velocity control blends back in.
    let held_air = e.air_accel - e.passive_drag * (1.0 - m.coupling);
    let hold = if m.grav_comp { -f.gravity } else { DVec3::ZERO } - held_air;
    // The goal uses the fall of the start of the step: the velocity then follows it with no lag.
    let fall = s.fall;
    if m.grav_comp || e.braking {
        s.fall = DVec3::ZERO;
    } else {
        s.fall += f.gravity * f.dt;
    }

    // Decoupled manual thrust and its brake do not use the coupled strafe taper:
    // changing the limiter must not change the emergency brake's available thrust.
    let b = if m.coupled { motion_box(f, m, e, t) } else { safe_thrust_box(m, e, t) };

    let sink = (-f.v.dot(f.up)).max(0.0);
    let up_box = b.support(f.inv * f.up);
    let brake_up = match e.weak {
        None => (up_box - f.gravity.length()).max(1.0),
        // Nothing left over the weight: the descent stays near the touchdown speed. A floor as high
        // as the full power's would promise a brake that is not there.
        Some(w) => (w.lift.min(up_box * w.given) - w.gravity).max(0.02),
    };

    if e.braking {
        // B2: one deceleration along the velocity, the weakest axis as the ceiling, gravity and air
        let hold_l = b.clamp(f.inv * -(f.gravity + e.air_accel));
        let speed = f.lv.length();
        let thrust = if speed > 1e-9 {
            let u = -f.lv / speed;
            let rate = brake_ceiling(&b, hold_l, u).max(0.0) * (speed / t.brake_ease_speed).min(1.0);
            hold_l + u * rate
        } else {
            hold_l
        };
        let accel = b.clamp(thrust);
        let accel = if m.g_safe { limit_g_load(accel, hold_l) } else { accel };
        return LinearOut { accel, cap: forward, caps: None, saturated: (thrust - accel).length() > 1e-6, hold: hold_l, priority: accel, secondary: DVec3::ZERO };
    }

    if !m.coupled {
        let hold_l = f.inv * hold;
        let asked = decoupled_push(&b, stick, f, m, t, axis_caps) + hold_l;
        let accel = b.clamp(asked);
        let accel = if m.g_safe && !(t.boost_disables_g_safe && e.boost > 0.0) { limit_g_load(accel, b.clamp(hold_l)) } else { accel };
        return LinearOut { accel, cap: forward, caps: None, saturated: (asked - accel).length() > 1e-6, hold: hold_l, priority: accel, secondary: DVec3::ZERO };
    }

    let flown = goal_stick + fall + e.drift;
    let mut goal = flown;
    let mut forward_cap = forward;
    let mut descent = DVec3::ZERO;
    if m.landing {
        let p = 1.0 - smoothstep(t.landing.full_below, t.landing.off_above, f.clearance - sink * sink / (2.0 * brake_up));
        let vertical = goal.dot(f.up);
        let horizontal = goal - f.up * vertical;
        let l = horizontal.length();
        let horizontal = if l > 1e-9 { horizontal * (lerp(l, l.min(t.landing.speed), p) / l) } else { horizontal };
        let descent_cap = t.landing.speed * t.landing.landing_share;
        let vertical = if vertical < 0.0 { -lerp(-vertical, (-vertical).min(descent_cap), p) } else { vertical };
        goal = horizontal + f.up * vertical;
        forward_cap = lerp(forward, forward.min(t.landing.speed), p);
    }
    if m.proximity {
        // No descent faster than the upward thrust can stop above the ground (with a reserve),
        // ending at the touchdown speed; the limit also brakes the sink.
        let touch = t.landing.speed * t.landing.landing_share;
        let a = t.descent_reserve * brake_up;
        let safe = (touch * touch + 2.0 * a * f.clearance.max(0.0)).sqrt();
        let vertical = goal.dot(f.up);
        if vertical < -safe {
            goal -= f.up * (vertical + safe);
            descent = f.up * (a * sink / safe);
        }
        if sink > 1e-9 && f.clearance / sink < t.proximity_time {
            let vertical = goal.dot(f.up);
            if vertical < 0.0 {
                goal -= f.up * vertical;
            }
        }
    }

    let mut motion = (goal - f.v) * t.decay + descent;
    if let Some(gentle) = t.overspeed_brake {
        let (speed, d) = (f.v.length(), f.v.normalize_or_zero());
        let along = motion.dot(d);
        // Whole while the pilot pushes on along the path, below the boost's cap (coming out of NAV is
        // above it). Faded, so the brake never jumps in.
        let pushes = if goal_loc.z < 0.0 { smoothstep(0.3, 0.7, goal.normalize_or_zero().dot(d)) } else { 0.0 };
        let near = smoothstep(1.2, 1.0, speed / (c.boost_forward * scale * (1.0 + t.dive_gain * dive)));
        // What the ground asks for keeps the whole brake: the landing band, the proximity assist, and a
        // sink that needs more than half of the room below.
        let free = smoothstep(0.2, 0.0, (goal - flown).length() / flown.length().max(1.0));
        let needs = sink * sink / (2.0 * t.descent_reserve * brake_up) + sink * t.proximity_time;
        let room = if sink > 0.0 { smoothstep(1.0, 0.5, needs / f.clearance.max(1e-3)) } else { 1.0 };
        motion += d * (along.max(-gentle) - along) * (pushes * near * free * room);
    }
    let motion_l = f.inv * motion;
    let hold_l = f.inv * hold;
    let budget = Budget { axes: b, g_safe: m.g_safe && !(t.boost_disables_g_safe && e.boost > 0.0), per_axis: t.per_axis };
    let hold_l = budget.limit(hold_l);
    let automatic_braking = stick.length_squared() < 1e-18;
    // Releasing translation requests zero speed, not zero direction authority.
    // Keep the same heading reference for curve correction while slowing down.
    // The heading is the goal the computer commands (proximity and landing limits applied), not the
    // raw stick: a descent clipped by proximity assist is then along the goal, not drift, and does
    // not win the up axis against the down key (the pre-#386 reference; a strafe-down near the
    // ground climbed at about 1.3 g with the raw stick).
    let heading = if automatic_braking { s.aim * DVec3::NEG_Z } else { (goal - fall - e.drift).normalize_or_zero() };
    let direction = f.inv * heading;
    let across = f.lv - direction * f.lv.dot(direction);
    let turning = input.turn.length_squared() > 1e-18 || input.mouse.length_squared() > 1e-18 || f.w_local.truncate().length_squared() > 1e-18;
    let secondary = if t.anti_drift && (across.length() >= ANTI_DRIFT_MIN || turning) {
        let along = motion_l.dot(direction);
        direction * if automatic_braking { along } else { along.max(0.0) }
    } else {
        DVec3::ZERO
    };
    // Anti-drift kills the velocity across the goal first, but never by pushing an axis against the
    // velocity error: with W held and Space pressed the forward speed lies across the diagonal goal,
    // and braking it is what neither key asks (it lost about 2.3 g forward per tap, #386).
    let correction = motion_l - secondary;
    let correction = DVec3::from_array(std::array::from_fn(|i| {
        let (c, m) = (correction[i], motion_l[i]);
        if c * m > 0.0 { c.signum() * c.abs().min(m.abs()) } else { 0.0 }
    }));
    let secondary = motion_l - correction;
    // Feed the ongoing curve into the *delivered* translation request. It is not
    // enough to reserve this thrust for rotation while spending it on forward speed.
    let current_turn = DVec3::new(f.w_local.x, f.w_local.y, 0.0).cross(f.lv) * m.coupling;
    let priority = budget.add(hold_l, motion_l - secondary + current_turn);
    let mut asked = budget.add(priority, secondary);
    let before_cap = asked;
    let saturated = (motion_l + hold_l + current_turn - asked).length() > 1e-6;

    asked = refuse_past(&axis_caps, 0.0, asked, hold_l, f, t);

    // Speed refusal is a real braking request, not an unbounded drift reservation.
    let priority = budget.limit(priority + asked - before_cap);
    let secondary = asked - priority;

    // Limit each mode before blending back to coupled, so its total-speed refusal
    // cannot brake the decoupled share of a sideways push during the transition.
    let full_box = safe_thrust_box(m, e, t);
    let decoupled = full_box.clamp(decoupled_push(&full_box, stick, f, m, t, axis_caps) + hold_l);
    let requested = asked;
    let asked = b.clamp(asked) * m.coupling + decoupled * (1.0 - m.coupling);
    let accel = full_box.clamp(asked);
    let accel = if m.g_safe && !(t.boost_disables_g_safe && e.boost > 0.0) { limit_g_load(accel, b.clamp(hold_l)) } else { accel };
    LinearOut { accel, cap: forward_cap, caps: Some(axis_caps), saturated: saturated || (requested - b.clamp(requested)).length() > 1e-6 || (asked - accel).length() > 1e-6,
        hold: hold_l, priority: priority * m.coupling + decoupled * (1.0 - m.coupling), secondary: secondary * m.coupling }
}
