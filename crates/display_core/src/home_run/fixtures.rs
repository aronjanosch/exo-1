//! Example views mirroring the jobs numbers: at most 1000 credits = 800 base + up to 200 bonus
//! scaled by the fragile case's condition (0.35 gives 70, so 870).
use super::*;

const BASE: i64 = 800;
const BONUS_MAX: i64 = 200;

fn lens(state: CaseState, condition: Option<f64>) -> CaseRow {
    CaseRow { kind: CaseKind::Instrument, label: "Survey lens".into(), state, condition }
}
fn nut(state: CaseState) -> CaseRow {
    CaseRow { kind: CaseKind::Hardware, label: "Mount nuts".into(), state, condition: None }
}

fn receipt(condition: f64) -> ReceiptView {
    let bonus = (BONUS_MAX as f64 * condition).round() as i64;
    ReceiptView { base: BASE, bonus, total: BASE + bonus, fragile_condition: Some(condition), credited_balance: 1450 + BASE + bonus, return_to: "DRIP ROCK".into(), saved: Vec::new() }
}

pub fn offer() -> DispatchView {
    DispatchView::Offer { title: "Ridge relay".into(), destination: "Ridge Station".into(), distance_m: 4200.0, rows: vec![lens(CaseState::Waiting, Some(1.0)), nut(CaseState::Waiting)], base: BASE, bonus_max: BONUS_MAX, total_max: BASE + BONUS_MAX }
}

pub fn active() -> DispatchView {
    DispatchView::Active { title: "Ridge relay".into(), destination: "Ridge Station".into(), rows: vec![lens(CaseState::Carried, Some(0.9)), nut(CaseState::Secured)] }
}

/// One case is carried, the other waits.
pub fn accepted_one_carried() -> DispatchView {
    DispatchView::Active { title: "Ridge relay".into(), destination: "Ridge Station".into(), rows: vec![lens(CaseState::Carried, Some(0.9)), nut(CaseState::Waiting)] }
}

/// Receiver: the lens is in, the nuts are not yet.
pub fn one_received() -> ReceiverView {
    ReceiverView::Preview { accepted: vec![lens(CaseState::Received, Some(0.9))], rejected: vec![], received_count: 1, needed: 2 }
}

/// Receiver: a case from another job is refused next to a good one.
pub fn wrong_case() -> ReceiverView {
    let stray = CaseRow { kind: CaseKind::Hardware, label: "Spare crate".into(), state: CaseState::Rejected(RejectReason::WrongJob), condition: None };
    ReceiverView::Preview { accepted: vec![lens(CaseState::Received, Some(0.9))], rejected: vec![(stray, RejectReason::WrongJob), (nut(CaseState::Carried), RejectReason::StillHeld)], received_count: 1, needed: 2 }
}

/// Receipt with a damaged lens: condition 0.35, bonus 70, total 870.
pub fn damaged_paid() -> ReceiverView {
    ReceiverView::Receipt(receipt(0.35))
}

pub fn damaged_paid_dispatch() -> DispatchView {
    DispatchView::Paid { receipt: receipt(0.35) }
}

pub fn clean_paid_dispatch() -> DispatchView {
    DispatchView::Paid { receipt: receipt(1.0) }
}

/// The longest receipt: damaged, and both cases caught in flight.
pub fn saved_receipt() -> ReceiptView {
    ReceiptView { saved: vec!["INSTRUMENT CASE  caught in flight by PILOT 2".into(), "BOLTS CASE  caught in flight by PILOT 1".into()], ..receipt(0.35) }
}

/// The board after the payout: the next offer.
pub fn new_offer() -> DispatchView {
    DispatchView::Offer { title: "Cold relay".into(), destination: "Drip Rock".into(), distance_m: 850.0, rows: vec![lens(CaseState::Waiting, Some(1.0)), nut(CaseState::Waiting)], base: BASE, bonus_max: BONUS_MAX, total_max: BASE + BONUS_MAX }
}
