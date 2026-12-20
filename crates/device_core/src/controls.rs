//! Pure physical control state machines, without Bevy types, in f64.
//!
//! Covers detented levers, toggle switches, guarded returning push buttons,
//! keyed single-item slots, per-part operator locks, and flow-driven dial needles.

use std::collections::BTreeMap;

/// Identifier of an individual physical control part on a machine.
#[derive(Copy, Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct PartId(pub u32);

/// Identifier of an operator holding a control part lock.
pub type OperatorId = u64;

#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub enum LeverOutcome {
    Moved { from: u8, to: u8 },
    Refused { current: u8, attempted: u8 },
    AtLimit { detent: u8 },
}

/// Mechanical lever with 2 or 3 discrete detents (`0..count`).
///
/// Stepping never skips an intermediate detent, and a refused transition
/// never latches a pending move.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DetentedLever {
    count: u8,
    detent: u8,
}

impl DetentedLever {
    pub fn new(count: u8, initial: u8) -> Self {
        assert!((2..=3).contains(&count), "DetentedLever supports 2 or 3 detents, got {count}");
        Self { count, detent: initial.min(count - 1) }
    }

    pub fn count(&self) -> u8 {
        self.count
    }

    pub fn detent(&self) -> u8 {
        self.detent
    }

    /// Moves at most one detent in the direction of `delta` (`-1`, `0`, or `+1`).
    pub fn step_by(&mut self, delta: i8, accept: impl FnOnce(u8) -> bool) -> LeverOutcome {
        let dir = delta.clamp(-1, 1);
        if dir == 0 {
            return LeverOutcome::AtLimit { detent: self.detent };
        }
        let candidate = if dir > 0 {
            if self.detent + 1 >= self.count {
                return LeverOutcome::AtLimit { detent: self.detent };
            }
            self.detent + 1
        } else {
            if self.detent == 0 {
                return LeverOutcome::AtLimit { detent: self.detent };
            }
            self.detent - 1
        };
        self.try_move(candidate, accept)
    }

    /// Moves at most one detent toward `target` (never skips an intermediate detent).
    pub fn set(&mut self, target: u8, accept: impl FnOnce(u8) -> bool) -> LeverOutcome {
        if target >= self.count || target == self.detent {
            return LeverOutcome::AtLimit { detent: self.detent };
        }
        let dir = if target > self.detent { 1 } else { -1 };
        self.step_by(dir, accept)
    }

    /// Advances to `(detent + 1) % count` when cycling with a single button.
    /// Still refuses cleanly without latching if `accept` returns false.
    pub fn cycle_next(&mut self, accept: impl FnOnce(u8) -> bool) -> LeverOutcome {
        let candidate = (self.detent + 1) % self.count;
        self.try_move(candidate, accept)
    }

    fn try_move(&mut self, candidate: u8, accept: impl FnOnce(u8) -> bool) -> LeverOutcome {
        let from = self.detent;
        if accept(candidate) {
            self.detent = candidate;
            LeverOutcome::Moved { from, to: candidate }
        } else {
            LeverOutcome::Refused { current: from, attempted: candidate }
        }
    }

    /// Restores the lever directly from authoritative state without firing transition hooks.
    pub fn reconstruct(&mut self, authoritative_detent: u8) {
        self.detent = authoritative_detent.min(self.count - 1);
    }

    /// Linearly maps the current detent onto `[min_rad, max_rad]`.
    pub fn angle_rad(&self, min_rad: f64, max_rad: f64) -> f64 {
        let span = (self.count - 1) as f64;
        let t = (self.detent as f64 / span).clamp(0.0, 1.0);
        min_rad + (max_rad - min_rad) * t
    }
}

/// Visual smoother for a lever, including a short non-latching refusal kick.
#[derive(Clone, Debug, PartialEq)]
pub struct LeverVisual {
    angle_rad: f64,
    kick_rad: f64,
}

impl LeverVisual {
    pub fn new(initial_angle_rad: f64) -> Self {
        Self { angle_rad: initial_angle_rad, kick_rad: 0.0 }
    }

    pub fn angle_rad(&self) -> f64 {
        self.angle_rad + self.kick_rad
    }

    /// Adds a brief bounce toward the refused direction without altering authoritative detent.
    pub fn kick(&mut self, dir_rad: f64) {
        self.kick_rad = dir_rad.clamp(-0.18, 0.18);
    }

    pub fn step(&mut self, dt: f64, target_angle_rad: f64) -> f64 {
        let dt = if dt.is_finite() { dt.max(0.0) } else { 0.0 };
        let target = if target_angle_rad.is_finite() { target_angle_rad } else { self.angle_rad };
        let alpha = (1.0 - (-14.0 * dt).exp()).clamp(0.0, 1.0);
        self.angle_rad += (target - self.angle_rad) * alpha;
        let decay = (-18.0 * dt).exp().clamp(0.0, 1.0);
        self.kick_rad *= decay;
        if self.kick_rad.abs() < 1e-4 {
            self.kick_rad = 0.0;
        }
        self.angle_rad()
    }

    pub fn reconstruct(&mut self, target_angle_rad: f64) {
        self.angle_rad = if target_angle_rad.is_finite() { target_angle_rad } else { 0.0 };
        self.kick_rad = 0.0;
    }
}

/// Simple two-state mechanical toggle switch.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ToggleSwitch {
    on: bool,
}

impl ToggleSwitch {
    pub fn new(on: bool) -> Self {
        Self { on }
    }

    pub fn is_on(&self) -> bool {
        self.on
    }

    pub fn flip(&mut self) -> bool {
        self.on = !self.on;
        self.on
    }

    pub fn set(&mut self, on: bool) -> bool {
        let changed = self.on != on;
        self.on = on;
        changed
    }

    pub fn reconstruct(&mut self, authoritative_on: bool) {
        self.on = authoritative_on;
    }
}

#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub enum ButtonOutcome {
    Pressed,
    BlockedByGuard,
}

/// Hinged safety cover over a momentary returning push button.
#[derive(Clone, Debug, PartialEq)]
pub struct GuardedButton {
    cover_open: bool,
    press_depth: f64,
    return_rate: f64,
}

impl GuardedButton {
    pub fn new(cover_open: bool) -> Self {
        Self { cover_open, press_depth: 0.0, return_rate: 4.5 }
    }

    pub fn cover_open(&self) -> bool {
        self.cover_open
    }

    pub fn press_depth(&self) -> f64 {
        self.press_depth
    }

    pub fn open_cover(&mut self) -> bool {
        let changed = !self.cover_open;
        self.cover_open = true;
        changed
    }

    pub fn close_cover(&mut self) -> bool {
        let changed = self.cover_open;
        self.cover_open = false;
        self.press_depth = 0.0;
        changed
    }

    pub fn toggle_cover(&mut self) -> bool {
        if self.cover_open {
            self.close_cover();
        } else {
            self.open_cover();
        }
        self.cover_open
    }

    /// Presses the button. Never activates while the safety guard is shut.
    pub fn press(&mut self) -> ButtonOutcome {
        if !self.cover_open {
            return ButtonOutcome::BlockedByGuard;
        }
        self.press_depth = 1.0;
        ButtonOutcome::Pressed
    }

    /// Springs the plunger back toward released (`0.0`).
    pub fn step(&mut self, dt: f64) {
        let dt = if dt.is_finite() { dt.max(0.0) } else { 0.0 };
        self.press_depth = (self.press_depth - self.return_rate * dt).max(0.0);
    }

    pub fn reconstruct(&mut self, cover_open: bool) {
        self.cover_open = cover_open;
        self.press_depth = 0.0;
    }

    pub fn reset(&mut self) {
        self.cover_open = false;
        self.press_depth = 0.0;
    }
}

/// Item held by a `KeyedSlot`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SlotItem {
    pub kind: String,
    pub id: u64,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum SlotOutcome {
    Inserted,
    RefusedOccupied(SlotItem),
    RefusedWrongKind(SlotItem),
}

/// Single-item mechanical bay that accepts at most one item of `expected_kind`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct KeyedSlot {
    expected_kind: String,
    occupant: Option<SlotItem>,
}

impl KeyedSlot {
    pub fn new(expected_kind: impl Into<String>) -> Self {
        Self { expected_kind: expected_kind.into(), occupant: None }
    }

    pub fn expected_kind(&self) -> &str {
        &self.expected_kind
    }

    pub fn occupant(&self) -> Option<&SlotItem> {
        self.occupant.as_ref()
    }

    pub fn is_empty(&self) -> bool {
        self.occupant.is_none()
    }

    /// Inserts an item if empty and matching `expected_kind`; returns the item on refusal.
    pub fn insert(&mut self, item: SlotItem) -> SlotOutcome {
        if self.occupant.is_some() {
            return SlotOutcome::RefusedOccupied(item);
        }
        if item.kind != self.expected_kind {
            return SlotOutcome::RefusedWrongKind(item);
        }
        self.occupant = Some(item);
        SlotOutcome::Inserted
    }

    /// Removes and returns the occupant, leaving the bay empty (no duplication).
    pub fn remove(&mut self) -> Option<SlotItem> {
        self.occupant.take()
    }

    /// Restores directly from authoritative state, dropping mismatched kinds defensively.
    pub fn reconstruct(&mut self, authoritative: Option<SlotItem>) {
        self.occupant = authoritative.filter(|item| item.kind == self.expected_kind);
    }
}

#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub enum LockOutcome {
    Acquired,
    AlreadyHeld,
    RefusedBusy { held_by: OperatorId },
}

/// Per-part operator locks: one operator per part, never locking an entire machine.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct PartLocks {
    holders: BTreeMap<PartId, OperatorId>,
}

impl PartLocks {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn try_acquire(&mut self, part: PartId, op: OperatorId) -> LockOutcome {
        match self.holders.get(&part).copied() {
            None => {
                self.holders.insert(part, op);
                LockOutcome::Acquired
            }
            Some(cur) if cur == op => LockOutcome::AlreadyHeld,
            Some(other) => LockOutcome::RefusedBusy { held_by: other },
        }
    }

    pub fn release(&mut self, part: PartId, op: OperatorId) -> bool {
        if self.holders.get(&part).copied() == Some(op) {
            self.holders.remove(&part);
            true
        } else {
            false
        }
    }

    /// Releases every part held by `op` (e.g. interruption, walk-away, disconnect).
    pub fn release_operator(&mut self, op: OperatorId) -> usize {
        let before = self.holders.len();
        self.holders.retain(|_, held_by| *held_by != op);
        before - self.holders.len()
    }

    pub fn holder(&self, part: PartId) -> Option<OperatorId> {
        self.holders.get(&part).copied()
    }

    pub fn len(&self) -> usize {
        self.holders.len()
    }

    pub fn is_empty(&self) -> bool {
        self.holders.is_empty()
    }

    pub fn clear(&mut self) {
        self.holders.clear();
    }
}

/// Mechanical dial needle that strictly follows simulated flow (`0.0..=1.0`).
/// It never takes lever position as input and never invents flow.
#[derive(Clone, Debug, PartialEq)]
pub struct FlowNeedle {
    value: f64,
    rate_hz: f64,
}

impl FlowNeedle {
    pub fn new(initial_flow: f64, rate_hz: f64) -> Self {
        Self {
            value: clamp_flow(initial_flow),
            rate_hz: if rate_hz.is_finite() && rate_hz > 0.0 { rate_hz } else { 5.0 },
        }
    }

    pub fn value(&self) -> f64 {
        self.value
    }

    pub fn step(&mut self, dt: f64, actual_flow: f64) -> f64 {
        let dt = if dt.is_finite() { dt.max(0.0) } else { 0.0 };
        let target = clamp_flow(actual_flow);
        let alpha = (1.0 - (-self.rate_hz * dt).exp()).clamp(0.0, 1.0);
        self.value = (self.value + (target - self.value) * alpha).clamp(0.0, 1.0);
        if (target - self.value).abs() < 1e-5 {
            self.value = target;
        }
        self.value
    }

    pub fn reconstruct(&mut self, actual_flow: f64) {
        self.value = clamp_flow(actual_flow);
    }

    pub fn angle_rad(&self, min_rad: f64, max_rad: f64) -> f64 {
        min_rad + (max_rad - min_rad) * self.value
    }
}

fn clamp_flow(v: f64) -> f64 {
    if v.is_finite() { v.clamp(0.0, 1.0) } else { 0.0 }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn lever_never_skips_detent() {
        let mut lever = DetentedLever::new(3, 0);
        // Asking to jump 0 -> 2 moves only to 1.
        assert_eq!(lever.set(2, |_| true), LeverOutcome::Moved { from: 0, to: 1 });
        assert_eq!(lever.detent(), 1);
        assert_eq!(lever.set(2, |_| true), LeverOutcome::Moved { from: 1, to: 2 });
        assert_eq!(lever.detent(), 2);
        // Already at top.
        assert_eq!(lever.step_by(1, |_| true), LeverOutcome::AtLimit { detent: 2 });
        // Asking to jump 2 -> 0 moves only to 1.
        assert_eq!(lever.set(0, |_| true), LeverOutcome::Moved { from: 2, to: 1 });
        assert_eq!(lever.detent(), 1);
        assert_eq!(lever.step_by(-1, |_| true), LeverOutcome::Moved { from: 1, to: 0 });
        assert_eq!(lever.detent(), 0);
    }

    #[test]
    fn lever_blocked_refusal_does_not_latch() {
        let mut lever = DetentedLever::new(3, 0);
        let mut calls = 0;
        let out = lever.step_by(1, |candidate| {
            calls += 1;
            assert_eq!(candidate, 1);
            false
        });
        assert_eq!(out, LeverOutcome::Refused { current: 0, attempted: 1 });
        assert_eq!(calls, 1);
        assert_eq!(lever.detent(), 0);
        // A later accepted move succeeds cleanly from 0 (nothing latched).
        assert_eq!(lever.cycle_next(|_| true), LeverOutcome::Moved { from: 0, to: 1 });
        assert_eq!(lever.detent(), 1);
        // Cycle wraps 1 -> 2 -> 0.
        assert_eq!(lever.cycle_next(|_| true), LeverOutcome::Moved { from: 1, to: 2 });
        assert_eq!(lever.cycle_next(|_| false), LeverOutcome::Refused { current: 2, attempted: 0 });
        assert_eq!(lever.detent(), 2);
        assert_eq!(lever.cycle_next(|_| true), LeverOutcome::Moved { from: 2, to: 0 });
    }

    #[test]
    fn lever_reconstruct_and_visual_kick() {
        let mut lever = DetentedLever::new(3, 0);
        lever.reconstruct(2);
        assert_eq!(lever.detent(), 2);
        lever.reconstruct(99);
        assert_eq!(lever.detent(), 2);

        let mut vis = LeverVisual::new(lever.angle_rad(-0.6, 0.6));
        vis.kick(0.15);
        assert!(vis.angle_rad() > 0.6);
        for _ in 0..120 {
            vis.step(1.0 / 60.0, lever.angle_rad(-0.6, 0.6));
        }
        assert!((vis.angle_rad() - 0.6).abs() < 1e-3);
        assert!(vis.angle_rad().is_finite());
    }

    #[test]
    fn toggle_switch_flip_and_reconstruct() {
        let mut t = ToggleSwitch::new(false);
        assert!(!t.is_on());
        assert!(t.flip());
        assert!(t.is_on());
        assert!(!t.set(true));
        assert!(t.set(false));
        assert!(!t.is_on());
        t.reconstruct(true);
        assert!(t.is_on());
    }

    #[test]
    fn guarded_button_blocks_while_shut_and_springs_back() {
        let mut btn = GuardedButton::new(false);
        assert_eq!(btn.press(), ButtonOutcome::BlockedByGuard);
        assert_eq!(btn.press_depth(), 0.0);

        assert!(btn.open_cover());
        assert!(!btn.open_cover());
        assert_eq!(btn.press(), ButtonOutcome::Pressed);
        assert_eq!(btn.press_depth(), 1.0);

        btn.step(0.1);
        assert!(btn.press_depth() > 0.0 && btn.press_depth() < 1.0);
        for _ in 0..60 {
            btn.step(1.0 / 60.0);
        }
        assert_eq!(btn.press_depth(), 0.0);

        // Closing the cover blocks pressing again.
        assert!(btn.close_cover());
        assert_eq!(btn.press(), ButtonOutcome::BlockedByGuard);

        // Reconstruct and reset.
        btn.reconstruct(true);
        assert!(btn.cover_open());
        assert_eq!(btn.press(), ButtonOutcome::Pressed);
        btn.reset();
        assert!(!btn.cover_open());
        assert_eq!(btn.press_depth(), 0.0);
    }

    #[test]
    fn keyed_slot_max_one_and_no_duplication() {
        let mut slot = KeyedSlot::new("reactor_key");
        let wrong = SlotItem { kind: "wrench".into(), id: 7 };
        assert_eq!(slot.insert(wrong.clone()), SlotOutcome::RefusedWrongKind(wrong));
        assert!(slot.is_empty());

        let key1 = SlotItem { kind: "reactor_key".into(), id: 101 };
        let key2 = SlotItem { kind: "reactor_key".into(), id: 102 };
        assert_eq!(slot.insert(key1.clone()), SlotOutcome::Inserted);
        assert_eq!(slot.occupant(), Some(&key1));

        // Occupied slot returns the second item instead of overwriting or duplicating.
        assert_eq!(slot.insert(key2.clone()), SlotOutcome::RefusedOccupied(key2));
        assert_eq!(slot.occupant(), Some(&key1));

        // Removal returns exactly the inserted item and empties the slot.
        assert_eq!(slot.remove(), Some(key1));
        assert!(slot.is_empty());
        assert_eq!(slot.remove(), None);

        // Reconstruct rejects mismatched kind and restores matching kind.
        slot.reconstruct(Some(SlotItem { kind: "bad".into(), id: 1 }));
        assert!(slot.is_empty());
        let key3 = SlotItem { kind: "reactor_key".into(), id: 303 };
        slot.reconstruct(Some(key3.clone()));
        assert_eq!(slot.occupant(), Some(&key3));
    }

    #[test]
    fn part_locks_allow_simultaneous_parts_and_refuse_contested_part() {
        let mut locks = PartLocks::new();
        let lever = PartId(1);
        let guard = PartId(2);
        let alice: OperatorId = 10;
        let bob: OperatorId = 20;

        // Simultaneous operators on two different parts of the same machine succeed.
        assert_eq!(locks.try_acquire(lever, alice), LockOutcome::Acquired);
        assert_eq!(locks.try_acquire(guard, bob), LockOutcome::Acquired);
        assert_eq!(locks.holder(lever), Some(alice));
        assert_eq!(locks.holder(guard), Some(bob));

        // Contested same part is refused.
        assert_eq!(locks.try_acquire(lever, bob), LockOutcome::RefusedBusy { held_by: alice });
        assert_eq!(locks.try_acquire(lever, alice), LockOutcome::AlreadyHeld);

        // Wrong operator cannot release another's lock.
        assert!(!locks.release(lever, bob));
        assert_eq!(locks.holder(lever), Some(alice));

        // Interruption releases all locks held by alice without touching bob's lock.
        assert_eq!(locks.release_operator(alice), 1);
        assert_eq!(locks.holder(lever), None);
        assert_eq!(locks.holder(guard), Some(bob));

        // Now bob can acquire the lever, and reset clears everything.
        assert_eq!(locks.try_acquire(lever, bob), LockOutcome::Acquired);
        assert_eq!(locks.len(), 2);
        locks.clear();
        assert!(locks.is_empty());
    }

    #[test]
    fn flow_needle_follows_real_flow_only() {
        let mut needle = FlowNeedle::new(0.0, 5.0);
        // Lever could be HIGH, but if pump is unpowered/damaged/empty tank (actual_flow == 0.0),
        // the needle stays at 0.0.
        for _ in 0..60 {
            needle.step(1.0 / 60.0, 0.0);
        }
        assert_eq!(needle.value(), 0.0);

        // Running flow climbs smoothly.
        for _ in 0..180 {
            needle.step(1.0 / 60.0, 0.72);
        }
        assert!((needle.value() - 0.72).abs() < 1e-3);

        // Coast-down: intermediate steps lie strictly between 0.72 and 0.25.
        let mid = needle.step(0.05, 0.25);
        assert!(mid < 0.72 && mid > 0.25);

        // Empty tank / damaged pump / power loss drops all the way to 0.0.
        for _ in 0..180 {
            needle.step(1.0 / 60.0, 0.0);
        }
        assert_eq!(needle.value(), 0.0);

        // Non-finite input sanitizes cleanly to 0.0.
        needle.reconstruct(0.8);
        assert!((needle.value() - 0.8).abs() < 1e-9);
        needle.step(0.1, f64::NAN);
        assert!(needle.value().is_finite() && needle.value() < 0.8);
    }
}
