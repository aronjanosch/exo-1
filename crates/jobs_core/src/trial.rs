//! The trial payout (round #349, "home run"): a fixed guaranteed part for what arrives, plus a
//! bonus that follows the condition of the fragile cases. Kept apart from `grading` so ordinary
//! jobs keep their band rule; a template opts in with a `trial_pay` block.
use gameplay_core::{CommodityId, CrateId, LocationId, TextKey};
use serde::{Deserialize, Serialize};

use crate::id::JobId;
use crate::job::{CrateMark, JobState};

#[derive(Clone, Debug, PartialEq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct TrialPay {
    /// Paid in full when every asked crate arrives; scaled by the delivered share otherwise.
    pub guaranteed: i64,
    /// Added at best: scaled by the condition (0..1) of the delivered fragile crates.
    pub bonus_max: i64,
    /// Commodities whose condition counts for the bonus.
    pub fragile: Vec<CommodityId>,
}

impl TrialPay {
    pub fn max(&self) -> i64 {
        self.guaranteed + self.bonus_max
    }

    pub fn is_fragile(&self, c: &CommodityId) -> bool {
        self.fragile.contains(c)
    }
}

/// What a finished trial job paid. Kept after completion so the screens can show it.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Receipt {
    pub job: JobId,
    pub base: i64,
    pub bonus: i64,
    /// `base + bonus`, rounded once from the exact value; never negative.
    pub total: i64,
    /// Mean condition (0..1) of the delivered fragile crates; 0 when none arrived.
    pub fragile_condition: f64,
    pub delivered: u32,
    pub asked: u32,
}

/// The pay for a delivered count and the condition of the delivered fragile crates.
/// `fragile_asked` is how many fragile crates the job asked for, delivered or not.
/// Pays only when every asked case arrived; a short delivery pays 0 (the receipt still counts
/// what arrived, so the screen can say why).
pub fn trial_receipt(job: JobId, tp: &TrialPay, delivered: u32, asked: u32, fragile_asked: u32, fragile_delivered: u32, fragile_condition_sum: f64) -> Receipt {
    let delivered = delivered.min(asked);
    let fragile_condition = if fragile_delivered == 0 { 0.0 } else { (fragile_condition_sum / fragile_delivered as f64).clamp(0.0, 1.0) };
    if asked == 0 || delivered < asked {
        return Receipt { job, base: 0, bonus: 0, total: 0, fragile_condition, delivered, asked };
    }
    let bonus_f = if fragile_asked == 0 { 0.0 } else { tp.bonus_max as f64 * (fragile_condition_sum / fragile_asked as f64).clamp(0.0, 1.0) };
    let base_f = tp.guaranteed as f64;
    let total = ((base_f + bonus_f).round() as i64).clamp(0, tp.max().max(0));
    let base = (base_f.round() as i64).clamp(0, total);
    Receipt { job, base, bonus: total - base, total, fragile_condition, delivered, asked }
}

/// One case on the manifest.
#[derive(Clone, Debug, PartialEq)]
pub struct ManifestRow {
    pub crate_id: CrateId,
    pub commodity: CommodityId,
    pub fragile: bool,
    pub mark: CrateMark,
    /// Per case, for display: `guaranteed + max_bonus`. The receipt is the exact figure.
    pub max_reward: i64,
    pub guaranteed: i64,
    pub max_bonus: i64,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Manifest {
    pub job: JobId,
    pub state: JobState,
    pub title: TextKey,
    pub destination: LocationId,
    /// One row per spawned crate; empty while the job is only offered.
    pub rows: Vec<ManifestRow>,
}

/// Why a delivery was refused. The job state is unchanged and the cargo stays where it was.
#[derive(Clone, Debug, PartialEq)]
pub enum DeliveryRefusal {
    UnknownJob,
    NotActive,
    /// Not a crate of this job, or one the job has written off as lost.
    NotOnManifest,
    AlreadyReceived,
    WrongDestination { expected: LocationId },
    NotPickedUp,
    /// Not a number in 0..=1. Only `Jobs::deliver` checks it, since `check_delivery` has no value.
    InvalidCondition,
}

fn row(id: u64, commodity: &str, fragile: bool, mark: CrateMark) -> ManifestRow {
    let max_bonus = if fragile { 200 } else { 0 };
    ManifestRow { crate_id: CrateId(id), commodity: CommodityId::new(commodity), fragile, mark, max_reward: 400 + max_bonus, guaranteed: 400, max_bonus }
}

/// Screens fixture: the instrument is received, the bolts are still carried.
#[doc(hidden)]
pub fn example_manifest() -> Manifest {
    Manifest {
        job: JobId(1),
        state: JobState::Active,
        title: TextKey::new("job.relay_instrument.title"),
        destination: LocationId::new("ridge_relay"),
        rows: vec![row(11, "instrument", true, CrateMark::Delivered { condition: 0.35 }), row(12, "bolts", false, CrateMark::Carried)],
    }
}

fn example_pay() -> TrialPay {
    TrialPay { guaranteed: 800, bonus_max: 200, fragile: vec![CommodityId::new("instrument")] }
}

/// Screens fixture: both arrived, the instrument at condition 0.35 -> total 870.
#[doc(hidden)]
pub fn example_receipt_damaged() -> Receipt {
    trial_receipt(JobId(1), &example_pay(), 2, 2, 1, 1, 0.35)
}

/// Screens fixture: one of two cases arrived (the bolts), the instrument is still out -> total 0.
/// The job is still active, so no payout yet; once it ends short it stays at 0.
#[doc(hidden)]
pub fn example_receipt_partial() -> Receipt {
    trial_receipt(JobId(1), &example_pay(), 1, 2, 1, 0, 0.0)
}
