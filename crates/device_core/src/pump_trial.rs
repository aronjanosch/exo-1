//! What a crew member sees and is allowed at a worn coolant pump: the held repair attempt, why a
//! repair is not possible now, and the state of the emergency cooling button. Pure decisions on
//! facts the caller reads from the one simulation; nothing here changes a machine.

/// What a repair attempt checks on every tick (the host's per tick, the client's per frame).
#[derive(Copy, Clone, Debug, PartialEq)]
pub struct AttemptInput {
    /// The attempt began in the generation that is current (a retry makes older ones stale).
    pub generation_current: bool,
    /// The actor is aboard and within reach of the machine, as the host sees the pose.
    pub in_reach: bool,
    /// The actor still has the machine's tool in hand.
    pub holds_tool: bool,
    /// The actor still holds the button (the client's view; the host passes true).
    pub holding: bool,
    /// The machine's condition, 0..1.
    pub share: f64,
}

#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub enum Stop {
    /// A retry started: everything of the earlier attempt is stale.
    Stale,
    /// The actor left reach, left the ship or disconnected.
    LeftReach,
    ToolLost,
    Released,
    /// The machine is whole. Reported once: the attempt ends with it.
    Done,
}

/// Whether the attempt goes on (`None`) or ends and why. The order is the order of blame: a stale
/// attempt never completes, an absent actor never completes.
pub fn attempt_step(i: &AttemptInput) -> Option<Stop> {
    if !i.generation_current {
        Some(Stop::Stale)
    } else if !i.in_reach {
        Some(Stop::LeftReach)
    } else if !i.holds_tool {
        Some(Stop::ToolLost)
    } else if !i.holding {
        Some(Stop::Released)
    } else if i.share >= 1.0 {
        Some(Stop::Done)
    } else {
        None
    }
}

/// What the pump looks like to the one who walks up to it.
#[derive(Copy, Clone, Debug, PartialEq)]
pub struct RepairFacts {
    /// The reactor news has arrived; without it nothing is known.
    pub known: bool,
    /// The pump's condition, 0..1.
    pub share: f64,
    /// The viewer holds the wrench.
    pub tool_ok: bool,
    /// The viewer is within reach of the pump.
    pub in_reach: bool,
    /// The viewer's look is on the pump.
    pub aimed: bool,
    /// The viewer's own attempt is running.
    pub repairing: bool,
    /// Someone else works on the pump.
    pub busy: bool,
}

#[derive(Copy, Clone, Debug, PartialEq)]
pub enum RepairState {
    Unknown,
    /// Nothing to repair.
    Whole,
    NeedsWrench,
    TooFar,
    Busy,
    LookAt,
    Ready,
    Repairing { share: f64 },
}

pub fn repair_state(f: &RepairFacts) -> RepairState {
    if !f.known {
        RepairState::Unknown
    } else if f.share >= 1.0 {
        RepairState::Whole
    } else if f.repairing {
        RepairState::Repairing { share: f.share }
    } else if !f.tool_ok {
        RepairState::NeedsWrench
    } else if !f.in_reach {
        RepairState::TooFar
    } else if f.busy {
        RepairState::Busy
    } else if !f.aimed {
        RepairState::LookAt
    } else {
        RepairState::Ready
    }
}

impl RepairState {
    pub fn text(&self) -> String {
        match self {
            RepairState::Unknown => "PUMP: NO READING".into(),
            RepairState::Whole => "PUMP OK".into(),
            RepairState::NeedsWrench => "NEEDS THE WRENCH".into(),
            RepairState::TooFar => "MOVE CLOSER TO THE PUMP".into(),
            RepairState::Busy => "SOMEONE ELSE IS REPAIRING".into(),
            RepairState::LookAt => "LOOK AT THE PUMP".into(),
            RepairState::Ready => "HOLD LMB TO REPAIR".into(),
            RepairState::Repairing { share } => format!("REPAIRING {:.0} %", share.clamp(0.0, 1.0) * 100.0),
        }
    }
}

/// What the emergency cooling's state is, as the simulation reports it.
#[derive(Copy, Clone, Debug, PartialEq)]
pub struct EcoolFacts {
    /// The pump works (`Condition::functioning`).
    pub pump_working: bool,
    pub active: bool,
    /// Seconds of extra cooling left, when the source reports them.
    pub active_left_s: Option<f64>,
    /// Seconds until a press can be taken again, 0 when none are left.
    pub cooldown_s: f64,
    /// The simulation would take a press now (`EngineRoom::ecool_allowed`).
    pub allowed: bool,
}

#[derive(Copy, Clone, Debug, PartialEq)]
pub enum EcoolState {
    Ready,
    Active { left_s: Option<f64> },
    Cooldown { left_s: f64 },
    NoCoolant,
    PumpBroken,
}

pub fn ecool_state(f: &EcoolFacts) -> EcoolState {
    if f.active {
        EcoolState::Active { left_s: f.active_left_s }
    } else if !f.pump_working {
        EcoolState::PumpBroken
    } else if f.cooldown_s > 0.0 {
        EcoolState::Cooldown { left_s: f.cooldown_s }
    } else if f.allowed {
        EcoolState::Ready
    } else {
        // Off the cooldown with a working pump, the one reason left is the tank.
        EcoolState::NoCoolant
    }
}

impl EcoolState {
    /// A press would be taken now.
    pub fn pressable(&self) -> bool {
        matches!(self, EcoolState::Ready)
    }

    pub fn text(&self) -> String {
        match self {
            EcoolState::Ready => "E-COOL READY".into(),
            EcoolState::Active { left_s: Some(s) } => format!("E-COOL ON  {:.0} s", s.ceil()),
            EcoolState::Active { left_s: None } => "E-COOL ON".into(),
            EcoolState::Cooldown { left_s } => {
                let s = left_s.ceil() as u32;
                format!("E-COOL RECHARGING  {}:{:02}", s / 60, s % 60)
            }
            EcoolState::NoCoolant => "E-COOL: NOT ENOUGH COOLANT".into(),
            EcoolState::PumpBroken => "E-COOL: PUMP BROKEN".into(),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ok() -> AttemptInput {
        AttemptInput { generation_current: true, in_reach: true, holds_tool: true, holding: true, share: 0.25 }
    }

    #[test]
    fn an_attempt_runs_while_everything_holds() {
        assert_eq!(attempt_step(&ok()), None);
    }

    #[test]
    fn every_break_ends_the_attempt_with_its_reason() {
        assert_eq!(attempt_step(&AttemptInput { generation_current: false, ..ok() }), Some(Stop::Stale));
        assert_eq!(attempt_step(&AttemptInput { in_reach: false, ..ok() }), Some(Stop::LeftReach));
        assert_eq!(attempt_step(&AttemptInput { holds_tool: false, ..ok() }), Some(Stop::ToolLost));
        assert_eq!(attempt_step(&AttemptInput { holding: false, ..ok() }), Some(Stop::Released));
        assert_eq!(attempt_step(&AttemptInput { share: 1.0, ..ok() }), Some(Stop::Done));
    }

    #[test]
    fn a_stale_or_absent_actor_never_completes() {
        // The machine is whole at the same tick: the attempt is stale or absent, not done.
        assert_eq!(attempt_step(&AttemptInput { generation_current: false, share: 1.0, ..ok() }), Some(Stop::Stale));
        assert_eq!(attempt_step(&AttemptInput { in_reach: false, share: 1.0, ..ok() }), Some(Stop::LeftReach));
        assert_eq!(attempt_step(&AttemptInput { holds_tool: false, share: 1.0, ..ok() }), Some(Stop::ToolLost));
    }

    fn facts() -> RepairFacts {
        RepairFacts { known: true, share: 0.25, tool_ok: true, in_reach: true, aimed: true, repairing: false, busy: false }
    }

    #[test]
    fn the_pump_says_why_a_repair_is_not_possible() {
        assert_eq!(repair_state(&facts()), RepairState::Ready);
        assert_eq!(repair_state(&RepairFacts { known: false, ..facts() }), RepairState::Unknown);
        assert_eq!(repair_state(&RepairFacts { share: 1.0, ..facts() }), RepairState::Whole);
        assert_eq!(repair_state(&RepairFacts { tool_ok: false, ..facts() }), RepairState::NeedsWrench);
        assert_eq!(repair_state(&RepairFacts { in_reach: false, ..facts() }), RepairState::TooFar);
        assert_eq!(repair_state(&RepairFacts { busy: true, ..facts() }), RepairState::Busy);
        assert_eq!(repair_state(&RepairFacts { aimed: false, ..facts() }), RepairState::LookAt);
        assert_eq!(repair_state(&RepairFacts { repairing: true, ..facts() }), RepairState::Repairing { share: 0.25 });
        // The wrench comes before distance: the first thing to fix is what the hand holds.
        assert_eq!(repair_state(&RepairFacts { tool_ok: false, in_reach: false, ..facts() }), RepairState::NeedsWrench);
    }

    #[test]
    fn a_repaired_pump_reads_whole_even_while_the_attempt_closes() {
        assert_eq!(repair_state(&RepairFacts { share: 1.0, repairing: true, ..facts() }), RepairState::Whole);
    }

    fn cool() -> EcoolFacts {
        EcoolFacts { pump_working: true, active: false, active_left_s: None, cooldown_s: 0.0, allowed: true }
    }

    #[test]
    fn ecool_names_the_one_reason_it_cannot_be_pressed() {
        assert_eq!(ecool_state(&cool()), EcoolState::Ready);
        assert!(ecool_state(&cool()).pressable());
        let active = EcoolFacts { active: true, active_left_s: Some(6.2), allowed: false, cooldown_s: 86.0, ..cool() };
        assert_eq!(ecool_state(&active), EcoolState::Active { left_s: Some(6.2) });
        assert_eq!(ecool_state(&EcoolFacts { cooldown_s: 42.0, allowed: false, ..cool() }), EcoolState::Cooldown { left_s: 42.0 });
        assert_eq!(ecool_state(&EcoolFacts { allowed: false, ..cool() }), EcoolState::NoCoolant);
        assert_eq!(ecool_state(&EcoolFacts { pump_working: false, allowed: false, ..cool() }), EcoolState::PumpBroken);
        for s in [EcoolState::Cooldown { left_s: 1.0 }, EcoolState::NoCoolant, EcoolState::PumpBroken, EcoolState::Active { left_s: None }] {
            assert!(!s.pressable());
        }
    }

    #[test]
    fn a_broken_pump_beats_the_cooldown_in_the_label() {
        let f = EcoolFacts { pump_working: false, cooldown_s: 30.0, allowed: false, ..cool() };
        assert_eq!(ecool_state(&f), EcoolState::PumpBroken);
    }

    #[test]
    fn the_cooldown_reads_as_minutes_and_seconds() {
        assert_eq!(EcoolState::Cooldown { left_s: 89.2 }.text(), "E-COOL RECHARGING  1:30");
        assert_eq!(EcoolState::Active { left_s: Some(9.1) }.text(), "E-COOL ON  10 s");
    }
}
