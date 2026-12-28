//! The Ridge Relay home-run screens: the dispatch board (offer, active job, payout) and the
//! receiver bay (what the bay accepted, what it refused and why, the receipt). Pure view structs in,
//! `Panel` out; the app fills the views from the authoritative job and receipt state and only
//! forwards the clicks (`ACCEPT`, `NEXT`).
//!
//! Money is whole credits (`i64`). A carried case is never shown as delivered: only the receiver's
//! `Received` state says so.
use crate::canvas::{Ink, Shape, TextFace};
use crate::{button, canvas, column, ctl, font, label, micro, readout, row, space, Item, Panel, Tier, Tone};
use serde::{Deserialize, Serialize};

pub mod fixtures;
pub mod icons;
#[cfg(test)]
mod tests;

pub use icons::{clamp_geom, clamp_icon, icon_shapes, lens_geom, lens_icon, nut_geom, nut_icon, IconGeom};

/// Button action of the dispatch board while an offer is open.
pub const ACCEPT: &str = "accept";
/// Button action of the dispatch board after the payout: ask for the next job.
pub const NEXT: &str = "next";
/// The plate title of the dispatch board.
pub const DISPATCH_TITLE: &str = "RIDGE RELAY";
pub const RECEIVER_TITLE: &str = "RECEIVER";

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum CaseKind {
    /// The fragile one: its condition scales the bonus.
    Instrument,
    Hardware,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum RejectReason {
    WrongJob,
    AlreadyReceived,
    WrongDestination,
    StillHeld,
    StillSecured,
    NotInBay,
}

impl RejectReason {
    /// The problem in two or three words.
    pub fn label(self) -> &'static str {
        match self {
            RejectReason::WrongJob => "WRONG JOB",
            RejectReason::AlreadyReceived => "ALREADY RECEIVED",
            RejectReason::WrongDestination => "WRONG STATION",
            RejectReason::StillHeld => "STILL HELD",
            RejectReason::StillSecured => "STILL SECURED",
            RejectReason::NotInBay => "NOT IN BAY",
        }
    }
    /// What the crew does about it.
    pub fn fix(self) -> &'static str {
        match self {
            RejectReason::WrongJob => "not on this job",
            RejectReason::AlreadyReceived => "already counted, leave it",
            RejectReason::WrongDestination => "take it to the right station",
            RejectReason::StillHeld => "put it down on the pad",
            RejectReason::StillSecured => "unclamp it first",
            RejectReason::NotInBay => "move it onto the pad",
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub enum CaseState {
    Waiting,
    /// In somebody's hands: not delivered.
    Carried,
    /// Clamped down for the trip: not delivered.
    Secured,
    Received,
    Rejected(RejectReason),
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct CaseRow {
    pub kind: CaseKind,
    pub label: String,
    pub state: CaseState,
    /// 0..1, only for the fragile case.
    pub condition: Option<f64>,
}

/// The payout, filled from the authoritative receipt (whole credits).
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct ReceiptView {
    pub base: i64,
    pub bonus: i64,
    pub total: i64,
    /// 0..1 condition of the fragile case at hand-over.
    pub fragile_condition: Option<f64>,
    pub credited_balance: i64,
    /// Where the crew goes next (the home station's name).
    pub return_to: String,
    /// One line per delivered case that somebody caught in flight (#398).
    #[serde(default)]
    pub saved: Vec<String>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub enum DispatchView {
    Offer { title: String, destination: String, distance_m: f64, rows: Vec<CaseRow>, base: i64, bonus_max: i64, total_max: i64 },
    Active { title: String, destination: String, rows: Vec<CaseRow> },
    Paid { receipt: ReceiptView },
    Empty,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub enum ReceiverView {
    Idle,
    Preview { accepted: Vec<CaseRow>, rejected: Vec<(CaseRow, RejectReason)>, received_count: usize, needed: usize },
    Receipt(ReceiptView),
}

/// What F does at the desk right now.
#[derive(Clone, Debug, PartialEq, Default, Serialize, Deserialize)]
pub enum DeskAction {
    #[default]
    None,
    /// Take the offered job with this id.
    Accept(u64),
    /// After a payout: show the next offer.
    Next,
    Running { received: u32, asked: u32 },
}

/// Counts for the receiver's prompt.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct Bay {
    pub valid: usize,
    pub rejected: usize,
    /// A trial job is running.
    pub job: bool,
}

/// Everything a crewmate's screens, prompts and map need of the host's order (#391).
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct OrderState {
    /// The running job, else the one whose receipt is shown.
    pub job: Option<u64>,
    pub desk: DeskAction,
    pub bay: Bay,
    pub finds: [bool; 3],
    pub sold: [bool; 3],
    pub wallet: i64,
    /// The map shows the way to the receiver.
    pub route: bool,
    pub dispatch: DispatchView,
    pub receiver: ReceiverView,
}

/// `870 cr`.
pub fn credits(n: i64) -> String {
    format!("{n} cr")
}

/// `+70 cr`, or `0 cr` for nothing.
pub fn credits_plus(n: i64) -> String {
    if n > 0 { format!("+{n} cr") } else { credits(n) }
}

pub fn distance_text(m: f64) -> String {
    if !m.is_finite() || m < 0.0 {
        "-- m".into()
    } else if m >= 1000.0 {
        format!("{:.1} km", m / 1000.0)
    } else {
        format!("{:.0} m", m)
    }
}

/// The text cut to `max` characters with a trailing `...`, so a long name never leaves its box.
pub fn fit(text: &str, max: usize) -> String {
    if text.chars().count() <= max {
        return text.to_string();
    }
    let keep = max.saturating_sub(3);
    let mut s: String = text.chars().take(keep).collect();
    s.push_str("...");
    s.chars().take(max).collect()
}

fn percent(c: f64) -> String {
    format!("{:.0}%", (if c.is_finite() { c } else { 0.0 }).clamp(0.0, 1.0) * 100.0)
}

fn state_text(s: CaseState) -> (&'static str, Tone) {
    match s {
        CaseState::Waiting => ("WAITING", Tone::Dim),
        CaseState::Carried => ("CARRIED", Tone::Normal),
        CaseState::Secured => ("SECURED", Tone::Normal),
        CaseState::Received => ("RECEIVED", Tone::Good),
        CaseState::Rejected(_) => ("REFUSED", Tone::Bad),
    }
}

fn kind_icon(kind: CaseKind, size: f64) -> Item {
    let shapes = match kind {
        CaseKind::Instrument => lens_icon(size),
        CaseKind::Hardware => nut_icon(size),
    };
    canvas(size, size, shapes, None).fixed(size)
}

/// A boxed handling note; the frame carries it, not a colour.
fn note_box(text: &str, w: f64, h: f64) -> Item {
    let shapes = vec![
        Shape::Rect { x: 1.0, y: 1.0, w: w - 2.0, h: h - 2.0, fill: None, outline: Some((Ink::Fg2, 2.0)) },
        Shape::Text { x: 0.0, y: 0.0, w, h, text: text.to_string(), size: font::SMALL, face: TextFace::DisplayBold, ink: Ink::Fg1, centred: true },
    ];
    canvas(w, h, shapes, None).fixed(w)
}

const ICON: f64 = 52.0;
const ROW_H: f64 = 58.0;

fn dispatch_row(r: &CaseRow) -> Item {
    let (state, tone) = state_text(r.state);
    let note = if r.kind == CaseKind::Instrument { note_box("FRAGILE", 104.0, 28.0) } else { space().fixed(104.0) };
    row(12.0, vec![kind_icon(r.kind, ICON), label(fit(&r.label, 18)).tone(Tone::Normal), note, label(state).tone(tone).fixed(150.0)]).fixed(ROW_H)
}

fn pay_cell(caption: &str, value: String, note: &str) -> Item {
    column(0.0, vec![micro(caption).fixed(20.0), readout(value).fixed(44.0), micro(note).fixed(20.0)])
}

fn receipt_lines(r: &ReceiptView) -> Vec<Item> {
    let line = |name: &str, value: String| row(12.0, vec![label(name), readout(value).text_size(font::TITLE).mono()]).fixed(36.0);
    let mut v = vec![line("BASE", credits(r.base))];
    let bonus_name = match r.fragile_condition {
        Some(c) => format!("CONDITION BONUS ({})", percent(c)),
        None => "CONDITION BONUS".into(),
    };
    v.push(line(&bonus_name, credits_plus(r.bonus)));
    v.push(line("TOTAL CREDITED", credits(r.total)).tone(Tone::Good));
    v
}

fn damaged(r: &ReceiptView) -> bool {
    r.fragile_condition.is_some_and(|c| c < 0.6)
}

fn receipt_body(r: &ReceiptView) -> Vec<Item> {
    let mut v = receipt_lines(r);
    // The lines for caught cases take the bar's room; the bonus line still says the condition.
    if let Some(c) = r.fragile_condition.filter(|_| r.saved.is_empty()) {
        // Hazard only for real damage; a clean delivery stays quiet.
        let mut b = crate::bar(c.clamp(0.0, 1.0), "Fragile condition").fixed(ctl::BAR);
        if damaged(r) {
            b = b.thresholds(Some(0.6), Some(0.3));
        }
        v.push(b);
    }
    if !r.saved.is_empty() {
        v.push(column(0.0, r.saved.iter().take(2).map(|s| label(fit(s, 48)).tone(Tone::Title).fixed(22.0)).collect()));
    }
    v.push(micro(format!("BALANCE {}", credits(r.credited_balance))).fixed(20.0));
    v
}

/// The dispatch board, Tier M: where (destination), what (two cases with pictogram and plain name),
/// why (pay, guaranteed and bonus apart) and one primary button.
pub fn dispatch_panel(v: &DispatchView) -> Panel {
    match v {
        DispatchView::Offer { title, destination, distance_m, rows, base, bonus_max, total_max } => {
            let mut items = vec![label(format!("TO {} - {}", fit(destination, 16), distance_text(*distance_m))).tone(Tone::Title).fixed(28.0)];
            items.extend(rows.iter().take(3).map(dispatch_row));
            items.push(row(24.0, vec![pay_cell("GUARANTEED", credits(*base), "for delivering"), pay_cell("BONUS UP TO", credits_plus(*bonus_max), "by case condition")]).fixed(84.0));
            items.push(space());
            items.push(button("ACCEPT JOB", ACCEPT).fixed(ctl::LG));
            Panel::screen(Tier::M, DISPATCH_TITLE, "RR-01", column(8.0, items)).status(format!("{} / MAX {}", fit(title, 14), credits(*total_max)), Tone::Micro)
        }
        DispatchView::Active { title, destination, rows } => {
            let mut items = vec![label(format!("CARRY TO {}", fit(destination, 18))).tone(Tone::Title).fixed(28.0)];
            items.extend(rows.iter().take(3).map(dispatch_row));
            items.push(micro("Carried is not delivered: use the receiver bay.").fixed(20.0));
            items.push(space());
            items.push(button("JOB RUNNING", ACCEPT).enabled(false).fixed(ctl::LG));
            Panel::screen(Tier::M, DISPATCH_TITLE, "RR-01", column(8.0, items)).status(fit(title, 22), Tone::Micro)
        }
        DispatchView::Paid { receipt } => {
            let mut items = vec![label("JOB PAID").tone(Tone::Good).fixed(28.0)];
            items.extend(receipt_body(receipt));
            items.push(space());
            items.push(button("NEXT JOB", NEXT).fixed(ctl::LG));
            Panel::screen(Tier::M, DISPATCH_TITLE, "RR-01", column(8.0, items)).status("PAID", Tone::Good)
        }
        DispatchView::Empty => Panel::screen(Tier::M, DISPATCH_TITLE, "RR-01", column(8.0, vec![label("NO JOB ON THE BOARD").tone(Tone::Dim).fixed(28.0), space(), button("NO JOB", ACCEPT).enabled(false).fixed(ctl::LG)])).status("IDLE", Tone::Micro),
    }
}

fn receiver_row(r: &CaseRow, problem: Option<RejectReason>) -> Item {
    let text = match problem {
        Some(p) => column(0.0, vec![label(fit(&r.label, 24)).fixed(28.0), label(fit(&format!("{}: {}", p.label(), p.fix()), 40)).tone(Tone::Bad).fixed(28.0)]),
        None => column(0.0, vec![label(fit(&r.label, 24)).fixed(28.0), micro("RECEIVED").fixed(24.0)]),
    };
    row(12.0, vec![kind_icon(r.kind, 48.0), text]).fixed(58.0)
}

/// The receiver bay, Tier M: the count, accepted cases, refused cases with reason and fix, then the
/// receipt.
pub fn receiver_panel(v: &ReceiverView) -> Panel {
    let screen = |root: Item| Panel::screen(Tier::M, RECEIVER_TITLE, "RB-01", root);
    match v {
        ReceiverView::Idle => screen(column(8.0, vec![label("PUT THE CASES ON THE PAD").tone(Tone::Dim).fixed(28.0), space()])).status("IDLE", Tone::Micro),
        ReceiverView::Preview { accepted, rejected, received_count, needed } => {
            let mut items = vec![readout(format!("{received_count} / {needed} RECEIVED")).fixed(48.0)];
            items.extend(accepted.iter().take(3).map(|r| receiver_row(r, None)));
            items.extend(rejected.iter().take(3).map(|(r, why)| receiver_row(r, Some(*why))));
            items.push(space());
            let status = if received_count >= needed { ("COMPLETE", Tone::Good) } else if rejected.is_empty() { ("WAITING", Tone::Micro) } else { ("CHECK CASES", Tone::Bad) };
            screen(column(6.0, items)).status(status.0, status.1)
        }
        ReceiverView::Receipt(r) => {
            let mut items = vec![label("ALL RECEIVED").tone(Tone::Good).fixed(28.0)];
            items.extend(receipt_body(r));
            items.push(space());
            items.push(label(format!("RETURN TO {}", fit(&r.return_to, 22))).tone(Tone::Title).fixed(32.0));
            screen(column(6.0, items)).status("PAID", Tone::Good)
        }
    }
}
