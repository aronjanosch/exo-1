//! Stage 5 of the SC step: the angular acceleration the flight computer asks for (ship space,
//! rad/s²: x pitch, y yaw, z roll), inside the torque box.
//!
//! All values are TODO(initiator) (`content/ship/<type>/sc_angular.json`).
use super::modes::Modes;
use super::budget::Budget;
use super::StepState;
use crate::limits::{Dirs, Rot, G0, G_SAFE_MAX_G};
use crate::{lerp, smoothstep, Curve, FlightInput, Interp};
use glam::{DVec2, DVec3};
use serde::Deserialize;

/// One number per pitch and yaw.
#[derive(Deserialize, Clone, Copy, Debug, PartialEq)]
#[serde(deny_unknown_fields)]
pub struct PitchYaw {
    pub pitch: f64,
    pub yaw: f64,
}

/// How far the nose may run ahead of the flight path in a coupled turn.
#[derive(Deserialize, Clone, Copy, Debug, PartialEq)]
#[serde(deny_unknown_fields)]
pub struct Lead {
    /// deg between nose and path at which the turn waits for the path.
    pub max_slip_deg: f64,
    /// The same without air: nothing stalls there, the nose may swing round while the ship drifts on.
    pub space_slip_deg: f64,
    /// Turn budget beyond the thrust that bends the path, as a share of that thrust.
    pub share: f64,
}

/// `sc_angular.json`.
#[derive(Deserialize, Clone, Debug, PartialEq)]
#[serde(deny_unknown_fields)]
pub struct AngularTuning {
    /// rad/s at full stick.
    pub rate: Rot,
    pub boost_rate: Rot,
    /// Share of the rates (y) over the speed as a share of the cap (x): a corner speed in the
    /// middle, slower at rest and at the top.
    pub rate_over_speed: Curve,
    /// 1/s: the natural frequency of the pitch and yaw spring.
    pub natural_frequency: PitchYaw,
    pub damping_ratio: PitchYaw,
    /// Share of the box for a reversal (the spin brought to zero at a constant rate).
    pub reversal_share: f64,
    /// The spring is this many times as quick while the spin is taken out: a heavy ship builds a turn up
    /// slowly, but stops where the pilot let go.
    #[serde(default = "one")]
    pub stop_quickness: f64,
    /// 1/s: roll asks for this times its rate error.
    pub roll_decay: f64,
    /// Share of the box for a roll release (target 0): a constant deceleration to zero.
    pub roll_release_share: f64,
    pub landing_rate_share: f64,
    /// m: full landing share at and below this clearance.
    pub landing_full_below: f64,
    /// m: no landing share above this clearance; smooth in between.
    pub landing_off_above: f64,
    /// g per direction of the G-safe turn cap (the centripetal push of a turn plus the gravity hold).
    pub g_limit: Dirs,
    /// m/s: braking below this speed (hovering) also levels the ship against the planet's up.
    pub brake_level_below: f64,
    /// 1/s: the levelling turn rate per radian of tilt (inside the rates).
    pub brake_level_gain: f64,
    /// m: below this clearance the down stick alone levels the ship too. 0: never.
    pub down_level_below: f64,
    /// 1/s: the same as `brake_level_gain` for that, softer: the crew stands in the hold.
    pub down_level_gain: f64,
    /// Without it the nose turns only as fast as the path follows.
    #[serde(default)]
    pub lead: Option<Lead>,
}

fn one() -> f64 {
    1.0
}

impl AngularTuning {
    pub fn validate(&self) -> Result<(), String> {
        self.rate.validate("rate")?;
        self.boost_rate.validate("boost_rate")?;
        self.rate_over_speed.validate().map_err(|e| format!("rate_over_speed: {e}"))?;
        if let Some(p) = self.rate_over_speed.points.iter().find(|p| p.y <= 0.0) {
            return Err(format!("rate_over_speed: share {} must be above 0", p.y));
        }
        for (n, v) in [
            ("natural_frequency.pitch", self.natural_frequency.pitch),
            ("natural_frequency.yaw", self.natural_frequency.yaw),
            ("damping_ratio.pitch", self.damping_ratio.pitch),
            ("damping_ratio.yaw", self.damping_ratio.yaw),
            ("stop_quickness", self.stop_quickness),
            ("roll_decay", self.roll_decay),
        ] {
            if !(v > 0.0 && v.is_finite()) {
                return Err(format!("{n} {v} out of range"));
            }
        }
        for (n, v) in [("reversal_share", self.reversal_share), ("roll_release_share", self.roll_release_share), ("landing_rate_share", self.landing_rate_share)] {
            if !(v > 0.0 && v <= 1.0) {
                return Err(format!("{n} {v} out of range"));
            }
        }
        if !(self.landing_full_below >= 0.0 && self.landing_off_above > self.landing_full_below && self.landing_off_above.is_finite()) {
            return Err(format!("landing band {} to {} out of range", self.landing_full_below, self.landing_off_above));
        }
        if !(self.brake_level_below >= 0.0 && self.brake_level_below.is_finite()) {
            return Err(format!("brake_level_below {} out of range", self.brake_level_below));
        }
        if !(self.brake_level_gain > 0.0 && self.brake_level_gain.is_finite()) {
            return Err(format!("brake_level_gain {} out of range", self.brake_level_gain));
        }
        if !(self.down_level_below >= 0.0 && self.down_level_below.is_finite()) {
            return Err(format!("down_level_below {} out of range", self.down_level_below));
        }
        if !(self.down_level_gain > 0.0 && self.down_level_gain.is_finite()) {
            return Err(format!("down_level_gain {} out of range", self.down_level_gain));
        }
        if let Some(l) = &self.lead
            && !(l.max_slip_deg > 0.0 && l.max_slip_deg < 90.0 && l.space_slip_deg >= l.max_slip_deg && l.space_slip_deg <= 180.0 && l.share >= 0.0 && l.share.is_finite())
        {
            return Err(format!("lead {l:?} out of range"));
        }
        self.g_limit.validate("g_limit")
    }

    /// The turn's thrust box with the lead: more budget towards a side while the nose is not yet far
    /// ahead of the path on it. `lift` is what the air could give there (m/s²).
    pub(super) fn led(&self, b: Dirs, lv: DVec3, lift: &Dirs, density: f64) -> Dirs {
        let Some(l) = &self.lead else { return b };
        let max = lerp(l.space_slip_deg, l.max_slip_deg, density.clamp(0.0, 1.0).sqrt());
        let room = |across: f64| 1.0 - smoothstep(0.5 * max, max, across.max(0.0).atan2(-lv.z).to_degrees());
        // The base is below zero where the air pushes harder than the thrusters: no share of that.
        let more = |base: f64, lift: f64, across: f64| base + (base.max(0.0) * l.share + lift) * room(across);
        // Turning up needs the push up; the nose is ahead of the path when the path lies below it.
        Dirs { up: more(b.up, lift.up, -lv.y), down: more(b.down, lift.down, lv.y), right: more(b.right, lift.right, -lv.x), left: more(b.left, lift.left, lv.x), ..b }
    }
}

impl Default for AngularTuning {
    fn default() -> Self {
        AngularTuning {
            rate: Rot { pitch: 1.4, yaw: 1.1, roll: 2.4 },
            boost_rate: Rot { pitch: 1.2, yaw: 1.2, roll: 1.0 },
            rate_over_speed: Curve { interp: Interp::Linear, points: vec![DVec2::new(0.0, 0.85), DVec2::new(0.5, 1.0), DVec2::new(1.0, 0.8)] },
            natural_frequency: PitchYaw { pitch: 4.0, yaw: 4.0 },
            damping_ratio: PitchYaw { pitch: 0.5, yaw: 0.5 },
            reversal_share: 0.6,
            stop_quickness: 1.0,
            roll_decay: 6.0,
            roll_release_share: 0.5,
            landing_rate_share: 0.5,
            landing_full_below: 5.0,
            landing_off_above: 40.0,
            g_limit: Dirs::splat(G_SAFE_MAX_G),
            brake_level_below: 3.0,
            brake_level_gain: 2.0,
            down_level_below: 200.0,
            down_level_gain: 1.0,
            lead: None,
        }
    }
}

#[derive(Clone, Copy, Debug)]
pub struct Env {
    /// rad/s² per axis the torque gives.
    pub accel_box: Rot,
    /// Boost strength 0..1.
    pub boost: f64,
    /// m/s: the linear speed cap in force.
    pub cap: f64,
    /// m/s² available after translation's G-safe and strafe taper.
    pub thrust_box: Dirs,
    /// `LinearTuning::per_axis`.
    pub per_axis: bool,
    /// m/s², ship space: feasible compensation for gravity and air.
    pub linear_hold: DVec3,
    /// Already allocated correction thrust. Turning replaces its ongoing curve share,
    /// rather than reserving the same curve a second time.
    pub priority: Option<DVec3>,
    /// rad/s², ship space: what the air turns that the flight computer holds against
    /// (`AirOut::angular_hold`).
    pub air_hold: DVec3,
    /// 1/s: levels the ship against the planet's up at this rate per radian of tilt.
    pub level: Option<f64>,
}

/// The angular stage's memory: per pitch and yaw the acceleration the spring asked last step (the
/// spring is second order on the rate, so its acceleration is the state that carries over), and per
/// pitch and yaw the spin's sign when a reversal started (0 = no reversal).
#[derive(Clone, Debug, Default, PartialEq)]
pub struct AngularState {
    accel: DVec2,
    reversing: DVec2,
}

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct AngularOut {
    /// rad/s², ship space.
    pub accel: DVec3,
    pub rate_capped: bool,
    /// rad/s, ship space: target rate after the shared thrust budget, before torque response.
    pub rate: DVec3,
}

/// The product of target and spin (rad²/s²) that counts as a reversal: float noise around zero spin
/// must not start one.
const REVERSAL_EPS: f64 = 1e-9;

/// One pitch or yaw axis: the reversal in front of the spring. `reversing` is the spin's sign when a
/// reversal started (0 = none); `accel` is the spring's acceleration last step. Returns this step's
/// `a' = wn² (target - spin) - 2 zeta wn a` integrated over `dt` (the rate overshoots and settles).
fn pitch_yaw_axis(reversing: &mut f64, accel: &mut f64, spin: f64, target: f64, dt: f64, p: (f64, f64, f64, f64)) -> f64 {
    let (wn, zeta, box_, share) = p;
    if *reversing != 0.0 && spin * *reversing > 0.0 {
        *accel = -*reversing * share * box_;
    } else if target * spin < -REVERSAL_EPS {
        *reversing = spin.signum();
        *accel = -*reversing * share * box_;
    } else {
        // A reversal that just crossed zero hands over to the spring from rest: its constant
        // deceleration is not the spring's state, and kept, it shoots a small target several
        // times over.
        if *reversing != 0.0 {
            *accel = 0.0;
        }
        *reversing = 0.0;
        let a = *accel + dt * (wn * wn * (target - spin) - 2.0 * zeta * wn * *accel);
        *accel = a.clamp(-box_, box_);
    }
    *accel
}

/// Roll: first order towards the target; release (target 0) brings the spin to zero at a constant
/// deceleration, never past zero.
fn roll_axis(spin: f64, target: f64, dt: f64, decay: f64, release_share: f64, box_: f64) -> f64 {
    if target == 0.0 {
        if spin == 0.0 {
            return 0.0;
        }
        -spin.signum() * (release_share * box_).min(spin.abs() / dt)
    } else {
        (decay * (target - spin)).clamp(-box_, box_)
    }
}

fn landing_share(t: &AngularTuning, clearance: f64) -> f64 {
    1.0 - smoothstep(t.landing_full_below, t.landing_off_above, clearance)
}

pub fn step(s: &mut AngularState, f: &StepState, input: &FlightInput, m: &Modes, e: &Env, t: &AngularTuning) -> AngularOut {
    let dt = f.dt;
    let w = f.w_local;

    let speed_share = if e.cap > 0.0 { f.v.length() / e.cap } else { 0.0 };
    let over_speed = t.rate_over_speed.eval(speed_share);
    let landing = if m.landing { lerp(1.0, t.landing_rate_share, landing_share(t, f.clearance)) } else { 1.0 };
    let rate = |base: f64, boost: f64| base * lerp(1.0, boost, e.boost) * over_speed * landing;
    let r = &t.rate;
    let rates = DVec3::new(rate(r.pitch, t.boost_rate.pitch), rate(r.yaw, t.boost_rate.yaw), rate(r.roll, t.boost_rate.roll));

    let mut req = DVec3::new(-input.mouse.y / dt + input.turn.x * rates.x, -input.mouse.x / dt + input.turn.y * rates.y, input.roll * rates.z);
    let norm = (req / rates).length();
    if norm > 1.0 {
        req /= norm;
    }

    if let Some(gain) = e.level {
        let up = f.inv * f.up;
        let axis = DVec3::new(up.z, 0.0, -up.x);
        let n = axis.length();
        if n > 1e-9 {
            let angle = up.y.clamp(-1.0, 1.0).acos();
            let turn = axis / n * (gain * angle);
            if input.turn.x == 0.0 && input.mouse.y == 0.0 {
                req.x = turn.x.clamp(-rates.x, rates.x);
            }
            if input.roll == 0.0 {
                req.z = turn.z.clamp(-rates.z, rates.z);
            }
        }
    }

    // rate x velocity is the acceleration needed to turn that velocity with the body.
    // First retain the absolute physical turn limits. Then replace the ongoing
    // curve's share in the feasible correction budget; do not add it a second time.
    let mut rate_capped = false;
    if m.coupling > 0.0 {
        // With a lead the box has the G limits in it already, and what it holds beyond them only swings
        // the nose: the thrust that bends the path is limited where it is given.
        let g_safe = m.g_safe && t.lead.is_none();
        let g = if g_safe { e.thrust_box.min(&t.g_limit.scaled(G0)) } else { e.thrust_box };
        let budget = Budget { axes: g, g_safe, per_axis: e.per_axis };
        let hold = budget.limit(e.linear_hold);
        let wanted = DVec3::new(req.x, req.y, 0.0);
        let mut allowed = wanted * budget.share(hold, wanted.cross(f.lv));
        if let Some(priority) = e.priority {
            let current = DVec3::new(w.x, w.y, 0.0);
            let current = current * budget.share(hold, current.cross(f.lv));
            let delta = allowed - current;
            // Slowing the current turn frees thrust, it never needs any: with the climb at full vertical
            // thrust the share came out 0 and the lift-off pitch rate was never damped (the ship hovered
            // tilted and slid on descent, #386).
            let slows = allowed.length_squared() <= current.length_squared() && allowed.dot(current) >= 0.0;
            if !slows {
                allowed = current + delta * budget.share(budget.limit(priority), delta.cross(f.lv));
            }
        }
        let allowed = wanted.lerp(allowed, m.coupling);
        rate_capped = (allowed - wanted).length_squared() > 1e-18;
        req.x = allowed.x;
        req.y = allowed.y;
    }

    let b = &e.accel_box;
    let quick = |wn: f64, spin: f64, target: f64| if target * spin >= 0.0 && target.abs() < spin.abs() { wn * t.stop_quickness } else { wn };
    let (mut rev, mut acc) = (s.reversing, s.accel);
    let mut pitch = pitch_yaw_axis(&mut rev.x, &mut acc.x, w.x, req.x, dt, (quick(t.natural_frequency.pitch, w.x, req.x), t.damping_ratio.pitch, b.pitch, t.reversal_share));
    let mut yaw = pitch_yaw_axis(&mut rev.y, &mut acc.y, w.y, req.y, dt, (quick(t.natural_frequency.yaw, w.y, req.y), t.damping_ratio.yaw, b.yaw, t.reversal_share));
    if rate_capped {
        // Ordinary stick targets may overshoot; sustainable turn limits must not.
        // Brake through torque, without snapping the body's angular velocity.
        let limit = |a: f64, spin: f64, target: f64, box_: f64| {
            let stop = ((target - spin) / dt).clamp(-box_, box_);
            if target > 0.0 { a.min(stop) } else if target < 0.0 { a.max(stop) } else { stop }
        };
        pitch = limit(pitch, w.x, req.x, b.pitch);
        yaw = limit(yaw, w.y, req.y, b.yaw);
        acc = DVec2::new(pitch, yaw);
    }
    s.reversing = rev;
    s.accel = acc;
    let roll = roll_axis(w.z, req.z, dt, t.roll_decay, t.roll_release_share, b.roll);

    let held = DVec3::new(pitch, yaw, roll) - e.air_hold;
    let held = held.clamp(DVec3::new(-b.pitch, -b.yaw, -b.roll), DVec3::new(b.pitch, b.yaw, b.roll));
    AngularOut { accel: held, rate_capped, rate: req }
}
