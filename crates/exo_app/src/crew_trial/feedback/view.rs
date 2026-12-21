//! The words of the two views (#344), built from a snapshot. Pure, no Bevy. Exact numbers sit at
//! the machine; the pilot gets consequences. Every state has a word or a symbol, never only a
//! colour (`Tone` is the colour hint).

use super::estimate::{stopping_estimate, Stopping, Why};
use crate::crew_trial::{Constraint, Phase, TrialSnapshot};

/// Margin (m) below which the pilot's stop line turns to a warning. TODO(initiator): starting value.
pub const WARN_MARGIN_M: f64 = 25.0;
/// |°C/s| below which the temperature counts as steady. TODO(initiator): starting value.
pub const STEADY_TREND: f64 = 0.1;
/// A pump below this condition is shown as worn (the repair threshold of the reactor).
pub const WORN_BELOW: f64 = 80.0;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Tone {
    #[default]
    Plain,
    Dim,
    Good,
    Warn,
    Bad,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Line {
    pub text: String,
    pub tone: Tone,
}

fn line(text: impl Into<String>, tone: Tone) -> Line {
    Line { text: text.into(), tone }
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct PilotLines {
    pub range: Line,
    pub closing: Line,
    pub stop: Line,
    /// Only while a constraint is on.
    pub reason: Option<Line>,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct EngineerLines {
    pub power: Line,
    pub temperature: Line,
    pub flow: Line,
    pub constraint: Line,
}

fn fin(v: f64) -> Option<f64> {
    v.is_finite().then_some(v)
}

fn metres(v: f64) -> String {
    if v.abs() >= 10_000.0 { format!("{:+.1} km", v / 1000.0) } else { format!("{v:+.0} m") }
}

fn plain_metres(v: f64) -> String {
    if v.abs() >= 10_000.0 { format!("{:.1} km", v / 1000.0) } else { format!("{v:.0} m") }
}

/// Percent of full, 0..=100, whole numbers; `--` when unknown.
fn percent(v: f64) -> String {
    fin(v).map_or("--".to_string(), |v| format!("{:.0}%", (v * 100.0).clamp(0.0, 100.0)))
}

pub fn pilot_lines(s: &TrialSnapshot, indication: Option<Constraint>) -> PilotLines {
    let range = match fin(s.signed_range) {
        Some(r) if r < 0.0 => line(format!("RANGE {} (past the marker)", metres(r)), Tone::Warn),
        Some(r) => line(format!("RANGE {}", metres(r)), Tone::Plain),
        None => line("RANGE --", Tone::Dim),
    };
    let closing = match fin(s.closing_speed) {
        Some(v) if v < -super::estimate::REST_SPEED => line(format!("RECEDING {:.1} m/s", -v), Tone::Dim),
        Some(v) => line(format!("CLOSING {:.1} m/s", v.max(0.0)), Tone::Plain),
        None => line("CLOSING --", Tone::Dim),
    };
    let stop = match stopping_estimate(s.signed_range, s.closing_speed, s.speed, s.braking_accel) {
        Stopping::Estimate { margin, .. } if margin < 0.0 => line(format!("STOP ~{} SHORT (est.)", plain_metres(-margin)), Tone::Bad),
        Stopping::Estimate { margin, .. } if margin < WARN_MARGIN_M => line(format!("STOP ~{} margin, tight (est.)", plain_metres(margin)), Tone::Warn),
        Stopping::Estimate { margin, .. } => line(format!("STOP ~{} margin (est.)", plain_metres(margin)), Tone::Good),
        Stopping::Receding => line("STOP -- moving away", Tone::Dim),
        Stopping::Unavailable(Why::Sideways) => line("STOP -- not on the approach line", Tone::Dim),
        Stopping::Unavailable(Why::NoBraking) => line("STOP -- no braking power", Tone::Bad),
        Stopping::Unavailable(Why::NoSupply) => line("STOP -- power unknown", Tone::Dim),
        Stopping::Unavailable(Why::Unknown) => line("STOP --", Tone::Dim),
    };
    let reason = indication.and_then(|c| match c {
        Constraint::None => None,
        Constraint::Limited => Some(line(format!("POWER LOW: engines at {} thrust", percent(s.power_fraction)), Tone::Warn)),
        Constraint::Cut => Some(line("ENGINES CUT: no thrust", Tone::Bad)),
    });
    PilotLines { range, closing, stop, reason }
}

pub fn trend_word(trend: f64) -> &'static str {
    match fin(trend) {
        None => "unknown",
        Some(t) if t > STEADY_TREND => "rising",
        Some(t) if t < -STEADY_TREND => "falling",
        Some(_) => "steady",
    }
}

pub fn engineer_lines(s: &TrialSnapshot, indication: Option<Constraint>) -> EngineerLines {
    let kw = |v: f64| fin(v).map_or("--".to_string(), |v| format!("{:.0}", v.max(0.0)));
    let share = if fin(s.requested_kw).is_some_and(|r| r > 0.5) && fin(s.delivered_kw).is_some() { percent(s.delivered_kw / s.requested_kw) } else { "idle".to_string() };
    let power_tone = match indication {
        Some(Constraint::Cut) => Tone::Bad,
        Some(Constraint::Limited) => Tone::Warn,
        _ => Tone::Plain,
    };
    let power = line(format!("ENGINES asked {} kW, got {} kW ({share})", kw(s.requested_kw), kw(s.delivered_kw)), power_tone);
    let trend_mark = match trend_word(s.temperature_trend) {
        "rising" => "^",
        "falling" => "v",
        "steady" => "=",
        _ => "?",
    };
    let temperature = match fin(s.temperature) {
        Some(t) => {
            let trend = fin(s.temperature_trend).map_or(String::new(), |d| format!(" {d:+.1}/s"));
            line(format!("CORE {t:.1} C {trend_mark} {}{trend}", trend_word(s.temperature_trend)), Tone::Plain)
        }
        None => line("CORE -- C", Tone::Dim),
    };
    let pump = if !s.pump_functioning {
        ("pump BROKEN", Tone::Bad)
    } else if fin(s.pump_condition).is_some_and(|c| c < WORN_BELOW) {
        ("pump worn", Tone::Warn)
    } else {
        ("pump ok", Tone::Plain)
    };
    let cond = fin(s.pump_condition).map_or("--".to_string(), |c| format!("{c:.0}/100"));
    let flow = line(format!("COOLANT FLOW {} ({} {cond})", percent(s.flow), pump.0), pump.1);
    let constraint = match indication {
        Some(Constraint::Limited) => line("CONSTRAINT: LIMITED, the grid gives the engines less than asked", Tone::Warn),
        Some(Constraint::Cut) => line("CONSTRAINT: CUT, engines disconnected", Tone::Bad),
        _ if s.shed => line("spool-up: engines catching up", Tone::Dim),
        _ => line("CONSTRAINT: none", Tone::Good),
    };
    EngineerLines { power, temperature, flow, constraint }
}

/// What the cue tracker sees in a snapshot: the constraint, minus what is not worth a word.
pub fn observed(s: &TrialSnapshot) -> Constraint {
    if matches!(s.phase, Phase::Done { .. }) {
        return Constraint::None;
    }
    if s.constraint == Constraint::Cut && s.shed {
        return Constraint::None;
    }
    s.constraint
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Show {
    pub pilot: bool,
    pub engineer: bool,
}

/// Extra metres around the pump panel's reach where the engineer view stays on, so it does not
/// flicker at the edge of the station. TODO(initiator): starting value.
pub const ENGINEER_VIEW_EXTRA_M: f64 = 3.0;

/// Which view the local player gets: the pilot's when seated, the engineer's when on foot near
/// the pump panel. `aboard`: ship-local position of the walker, `None` when not aboard the trial
/// ship. `panel`: ship-local position and reach of `StationId::PumpPanel`.
pub fn show_for(seated: bool, aboard: Option<bevy::math::DVec3>, panel: Option<(bevy::math::DVec3, f64)>) -> Show {
    if seated {
        return Show { pilot: true, engineer: false };
    }
    let near = match (aboard, panel) {
        (Some(p), Some((at, reach))) => p.is_finite() && p.distance(at) <= reach + ENGINEER_VIEW_EXTRA_M,
        _ => false,
    };
    Show { pilot: false, engineer: near }
}

/// Reactor hum level 0..1 for a core temperature: a quiet floor, louder with heat (band top 65,
/// alarm 80). TODO(initiator): starting shape.
pub fn hum_level(temperature: f64) -> f32 {
    if !temperature.is_finite() {
        return 0.0;
    }
    (0.35 + 0.65 * ((temperature - 35.0) / 45.0)).clamp(0.35, 1.0) as f32
}
