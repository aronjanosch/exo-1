//! The Ridge Relay trial job (#354): checked deliveries, the payout rule, receipts.
use std::path::Path;

use gameplay_core::save::{Envelope, KernelState};
use gameplay_core::{ClientId, Content, CrateId, Dedup, Event, File, Flag, LocationId, Progress, WorldEvent};
use jobs_core::trial::{example_manifest, example_receipt_damaged, example_receipt_partial};
use jobs_core::*;

const HOST: ClientId = ClientId(1);
const ANA: ClientId = ClientId(7);
const BO: ClientId = ClientId(8);

fn files(dir: &str) -> Vec<File> {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join(dir);
    let mut out = Vec::new();
    for d in std::fs::read_dir(&root).unwrap() {
        let d = d.unwrap().path();
        for f in std::fs::read_dir(&d).unwrap() {
            let f = f.unwrap().path();
            out.push(File::new(f.strip_prefix(&root).unwrap().to_str().unwrap(), std::fs::read_to_string(&f).unwrap()));
        }
    }
    out
}

fn kernel() -> Content {
    let mut f = files("../gameplay_core/tests/fixtures/valid");
    f.extend(files("tests/trial_fixtures"));
    Content::load(&f, &["small", "medium", "large"]).unwrap()
}

fn job_files() -> Vec<File> {
    let mut f = files("tests/fixtures");
    f.extend(files("tests/trial_fixtures"));
    f
}

fn drip() -> LocationId {
    LocationId::new("drip_rock")
}
fn relay() -> LocationId {
    LocationId::new("ridge_relay")
}

const TRIAL_FLAG: &str = "trial_home_run";

fn raise_trial_flag(k: &Content, progress: &mut Progress) {
    progress.apply(k, &Event::new(HOST, 1, WorldEvent::FlagRaised { flag: Flag::new(TRIAL_FLAG) })).unwrap();
}

struct Host {
    k: Content,
    jc: JobContent,
    progress: Progress,
    jobs: Jobs,
    dedup: Dedup,
    seq: u64,
    next_crate: u64,
    log: Vec<Outcome>,
    /// What the wallet holds before any job pays.
    start_wallet: i64,
}

impl Host {
    fn new() -> Host {
        let k = kernel();
        let jc = JobContent::load(&job_files(), &k).unwrap();
        let mut progress = Progress::new(&k);
        raise_trial_flag(&k, &mut progress);
        let start_wallet = progress.wallet();
        Host { start_wallet, k, jc, progress, jobs: Jobs::default(), dedup: Dedup::default(), seq: 1000, next_crate: 1, log: Vec::new() }
    }

    fn offer(&mut self, template: &str) -> JobId {
        let t = &self.jc.templates[&TemplateId::new(template)].record;
        self.jobs.offer_fixed(t).unwrap()
    }

    /// Offers and accepts the trial; returns (job, instrument crate, bolts crate).
    fn start(&mut self) -> (JobId, CrateId, CrateId) {
        let j = self.offer("relay_instrument");
        self.seq += 1;
        self.job(ANA, self.seq, JobEvent::OfferAccepted { job: j }).unwrap();
        let c = self.crates(j);
        (j, c[0], c[1])
    }

    fn job(&mut self, who: ClientId, seq: u64, e: JobEvent) -> Result<(), Refusal> {
        let ev = Event::new(who, seq, e);
        let out = self.jobs.apply_job(&self.jc, &self.k, &self.progress, &ev)?;
        self.handle(out);
        Ok(())
    }

    fn world(&mut self, who: ClientId, e: WorldEvent) {
        self.seq += 1;
        let ev = Event::new(who, self.seq, e);
        assert!(self.dedup.first_time(ev.id));
        self.progress.apply(&self.k, &ev).unwrap();
        let out = self.jobs.apply_world(&self.jc, &ev);
        self.handle(out);
    }

    fn handle(&mut self, out: Vec<Outcome>) {
        for o in out {
            self.log.push(o.clone());
            match o {
                Outcome::SpawnCrates { job, leg, count, .. } => {
                    let crates = (0..count)
                        .map(|_| {
                            self.next_crate += 1;
                            CrateId(self.next_crate - 1)
                        })
                        .collect();
                    self.seq += 1;
                    self.job(HOST, self.seq, JobEvent::CratesSpawned { job, leg, crates }).unwrap();
                }
                Outcome::Emit(e) => self.world(HOST, e),
                Outcome::ReleaseCrates { .. } | Outcome::Ended { .. } | Outcome::Notice(_) => {}
            }
        }
    }

    fn crates(&self, job: JobId) -> Vec<CrateId> {
        self.jobs.get(job).unwrap().legs.iter().flat_map(|l| l.crates.keys().copied()).collect()
    }

    fn pick(&mut self, who: ClientId, c: CrateId) {
        self.world(who, WorldEvent::CratePickedUp { crate_id: c, at: drip() });
    }

    fn deliver(&mut self, who: ClientId, job: JobId, c: CrateId, at: &LocationId, cond: f64) -> Result<(), DeliveryRefusal> {
        let out = self.jobs.deliver(&self.jc, who, job, c, at, cond)?;
        self.handle(out);
        Ok(())
    }

    fn state(&self, job: JobId) -> JobState {
        self.jobs.get(job).unwrap().state
    }

    /// Money earned by jobs.
    fn wallet(&self) -> i64 {
        self.progress.wallet() - self.start_wallet
    }
}

/// Both cases picked up and handed in at the relay with the given conditions.
fn run(instrument: f64, bolts: f64) -> (Host, JobId) {
    let mut h = Host::new();
    let (j, i, b) = h.start();
    h.pick(ANA, i);
    h.pick(ANA, b);
    h.deliver(ANA, j, i, &relay(), instrument).unwrap();
    h.deliver(ANA, j, b, &relay(), bolts).unwrap();
    (h, j)
}

// ---------- payout ----------

#[test]
fn payout_is_800_plus_200_times_the_instrument_condition_rounded_once() {
    // (instrument condition, bolts condition) -> wallet
    let table = [(1.0, 1.0, 1000), (0.35, 1.0, 870), (0.0, 1.0, 800), (0.5, 0.0, 900), (0.333, 0.2, 867), (0.0025, 1.0, 801)];
    for (ic, bc, want) in table {
        let (h, j) = run(ic, bc);
        assert_eq!(h.state(j), JobState::Completed);
        assert_eq!(h.wallet(), want, "instrument {ic}, bolts {bc}");
        let r = h.jobs.receipt(j).unwrap();
        assert_eq!((r.total, r.base + r.bonus, r.base), (want, want, 800), "{ic}");
    }
}

#[test]
fn the_receipt_reports_what_was_paid_and_stays_after_completion() {
    let (h, j) = run(0.35, 1.0);
    let r = h.jobs.receipt(j).unwrap();
    assert_eq!((r.job, r.base, r.bonus, r.total, r.delivered, r.asked), (j, 800, 70, 870, 2, 2));
    assert_eq!(r.fragile_condition, 0.35);
}

#[test]
fn one_valid_handoff_leaves_the_job_active_and_unpaid() {
    let mut h = Host::new();
    let (j, i, b) = h.start();
    h.pick(ANA, i);
    h.pick(ANA, b);
    h.deliver(ANA, j, b, &relay(), 1.0).unwrap();
    assert_eq!(h.state(j), JobState::Active);
    assert_eq!(h.wallet(), 0);
    assert!(h.jobs.receipt(j).is_none());
    h.deliver(ANA, j, i, &relay(), 1.0).unwrap();
    assert_eq!((h.state(j), h.wallet()), (JobState::Completed, 1000));
}

#[test]
fn a_confirmed_loss_of_one_case_ends_failed_and_pays_nothing() {
    let mut h = Host::new();
    let (j, i, b) = h.start();
    h.pick(ANA, b);
    h.deliver(ANA, j, b, &relay(), 1.0).unwrap();
    h.world(HOST, WorldEvent::CrateLost { crate_id: i });
    assert_eq!(h.state(j), JobState::Failed);
    assert_eq!(h.wallet(), 0, "a short trial pays nothing, not even the delivered half");
    let r = h.jobs.receipt(j).unwrap();
    assert_eq!((r.base, r.bonus, r.total, r.delivered, r.asked, r.fragile_condition), (0, 0, 0, 1, 2, 0.0));
}

#[test]
fn losing_both_cases_ends_failed_and_never_charges() {
    let mut h = Host::new();
    let (j, i, b) = h.start();
    h.world(HOST, WorldEvent::CrateLost { crate_id: i });
    h.world(HOST, WorldEvent::CrateLost { crate_id: b });
    assert_eq!(h.state(j), JobState::Failed);
    assert_eq!(h.wallet(), 0);
    let r = h.jobs.receipt(j).unwrap();
    assert_eq!((r.total, r.delivered, r.asked), (0, 0, 2));
}

#[test]
fn after_a_short_end_the_desk_offers_the_trial_again_for_a_fresh_attempt() {
    let mut h = Host::new();
    let (j, i, b) = h.start();
    h.pick(ANA, b);
    h.deliver(ANA, j, b, &relay(), 1.0).unwrap();
    h.world(HOST, WorldEvent::CrateLost { crate_id: i });
    assert_eq!(h.state(j), JobState::Failed);
    let ids = h.jobs.generate_board_at(&h.jc, &h.k, &h.progress, "drip_rock", 7);
    assert!(ids.iter().any(|id| h.jobs.get(*id).unwrap().template.as_str() == "relay_instrument"), "{ids:?}");
}

// ---------- refusals ----------

#[test]
fn two_actors_deliver_the_two_cases_and_the_crew_is_paid_once() {
    let mut h = Host::new();
    let (j, i, b) = h.start();
    h.pick(ANA, i);
    h.pick(BO, b);
    h.deliver(BO, j, b, &relay(), 1.0).unwrap();
    h.deliver(ANA, j, i, &relay(), 0.5).unwrap();
    assert_eq!((h.state(j), h.wallet()), (JobState::Completed, 900));
    let p = &h.jobs.get(j).unwrap().participants;
    assert!(p.contains(&ANA) && p.contains(&BO));
}

#[test]
fn a_duplicate_handoff_is_refused_and_pays_nothing_extra() {
    let mut h = Host::new();
    let (j, i, b) = h.start();
    h.pick(ANA, i);
    h.pick(ANA, b);
    h.deliver(ANA, j, i, &relay(), 1.0).unwrap();
    assert_eq!(h.deliver(BO, j, i, &relay(), 0.1), Err(DeliveryRefusal::AlreadyReceived));
    h.deliver(ANA, j, b, &relay(), 1.0).unwrap();
    assert_eq!(h.wallet(), 1000);
    assert_eq!(h.jobs.receipt(j).unwrap().fragile_condition, 1.0, "the refused retry did not change the condition");
}

#[test]
fn replaying_events_after_completion_pays_nothing() {
    let (mut h, j) = run(1.0, 1.0);
    let (i, b) = (h.crates(j)[0], h.crates(j)[1]);
    assert_eq!(h.deliver(ANA, j, i, &relay(), 1.0), Err(DeliveryRefusal::NotActive));
    assert_eq!(h.deliver(ANA, j, b, &relay(), 1.0), Err(DeliveryRefusal::NotActive));
    h.world(ANA, WorldEvent::CrateDelivered { crate_id: i, at: relay(), condition: 1.0 });
    h.world(ANA, WorldEvent::CratePickedUp { crate_id: i, at: drip() });
    h.world(HOST, WorldEvent::CrateLost { crate_id: b });
    assert_eq!(h.wallet(), 1000);
    assert_eq!(h.jobs.receipt(j).unwrap().total, 1000);
}

#[test]
fn the_wrong_site_is_refused_and_the_case_stays_carried() {
    let mut h = Host::new();
    let (j, i, b) = h.start();
    h.pick(ANA, i);
    h.pick(ANA, b);
    assert_eq!(h.deliver(ANA, j, i, &drip(), 1.0), Err(DeliveryRefusal::WrongDestination { expected: relay() }));
    // The event path of the app must not reset or accept it either.
    h.world(ANA, WorldEvent::CrateDelivered { crate_id: i, at: drip(), condition: 1.0 });
    let mark = h.jobs.get(j).unwrap().legs[0].crates[&i];
    assert_eq!(mark, CrateMark::Carried);
    h.deliver(ANA, j, i, &relay(), 1.0).unwrap();
}

#[test]
fn a_case_not_picked_up_cannot_be_handed_in() {
    let mut h = Host::new();
    let (j, i, _) = h.start();
    assert_eq!(h.jobs.check_delivery(j, i, &relay()), Err(DeliveryRefusal::NotPickedUp));
    assert_eq!(h.deliver(ANA, j, i, &relay(), 1.0), Err(DeliveryRefusal::NotPickedUp));
    h.world(ANA, WorldEvent::CrateDelivered { crate_id: i, at: relay(), condition: 1.0 });
    assert_eq!(h.jobs.get(j).unwrap().legs[0].crates[&i], CrateMark::Waiting);
    assert_eq!(h.jobs.get(j).unwrap().delivered(), 0);
}

#[test]
fn unknown_jobs_and_foreign_crates_are_refused() {
    let mut h = Host::new();
    let (j, i, _) = h.start();
    assert_eq!(h.jobs.check_delivery(JobId(999), i, &relay()), Err(DeliveryRefusal::UnknownJob));
    assert_eq!(h.jobs.check_delivery(j, CrateId(4242), &relay()), Err(DeliveryRefusal::NotOnManifest));
    let offered = h.offer("relay_instrument");
    assert_eq!(h.jobs.check_delivery(offered, i, &relay()), Err(DeliveryRefusal::NotActive));
}

#[test]
fn a_condition_outside_0_to_1_is_refused_and_changes_nothing() {
    let mut h = Host::new();
    let (j, i, b) = h.start();
    h.pick(ANA, i);
    h.pick(ANA, b);
    for bad in [f64::NAN, f64::INFINITY, f64::NEG_INFINITY, -0.01, 1.01] {
        assert_eq!(h.deliver(ANA, j, i, &relay(), bad), Err(DeliveryRefusal::InvalidCondition), "{bad}");
        // The event path ignores it the same way.
        h.world(ANA, WorldEvent::CrateDelivered { crate_id: i, at: relay(), condition: bad });
        assert_eq!(h.jobs.get(j).unwrap().legs[0].crates[&i], CrateMark::Carried, "{bad}");
    }
    h.deliver(ANA, j, i, &relay(), 0.6).unwrap();
    h.deliver(ANA, j, b, &relay(), 1.0).unwrap();
    assert_eq!(h.wallet(), 920);
}

// ---------- abandon and retry ----------

#[test]
fn abandoning_pays_nothing_and_old_case_ids_never_count_again() {
    let mut h = Host::new();
    let (j, i, b) = h.start();
    h.pick(ANA, i);
    h.pick(ANA, b);
    h.deliver(ANA, j, b, &relay(), 1.0).unwrap();
    h.seq += 1;
    h.job(BO, h.seq, JobEvent::JobAbandoned { job: j }).unwrap();
    assert_eq!((h.state(j), h.wallet()), (JobState::Abandoned, 0));
    assert!(h.jobs.receipt(j).is_none());
    assert_eq!(h.deliver(ANA, j, i, &relay(), 1.0), Err(DeliveryRefusal::NotActive));
    h.world(ANA, WorldEvent::CrateDelivered { crate_id: i, at: relay(), condition: 1.0 });
    assert_eq!(h.wallet(), 0);

    // A fresh offer starts clean with new ids; the old ids cannot be sneaked into it.
    let (j2, i2, b2) = h.start();
    assert!(![i2, b2].contains(&i) && ![i2, b2].contains(&b));
    assert_eq!(h.jobs.check_delivery(j2, i, &relay()), Err(DeliveryRefusal::NotOnManifest));
    h.pick(ANA, i2);
    h.pick(ANA, b2);
    h.deliver(ANA, j2, i2, &relay(), 1.0).unwrap();
    h.deliver(ANA, j2, b2, &relay(), 1.0).unwrap();
    assert_eq!(h.wallet(), 1000);
}

#[test]
fn a_new_job_cannot_reuse_the_ids_of_an_abandoned_one() {
    let mut h = Host::new();
    let (j, i, b) = h.start();
    h.seq += 1;
    h.job(ANA, h.seq, JobEvent::JobAbandoned { job: j }).unwrap();
    let j2 = h.offer("relay_instrument");
    h.seq += 1;
    let ev = Event::new(ANA, h.seq, JobEvent::OfferAccepted { job: j2 });
    let out = h.jobs.apply_job(&h.jc, &h.k, &h.progress, &ev).unwrap();
    assert!(matches!(out[0], Outcome::Notice(_)) && out.iter().any(|o| matches!(o, Outcome::SpawnCrates { .. })));
    let reuse = Event::new(HOST, 5000, JobEvent::CratesSpawned { job: j2, leg: 0, crates: vec![i] });
    assert_eq!(h.jobs.apply_job(&h.jc, &h.k, &h.progress, &reuse), Err(Refusal::BadSpawn));
    let reuse = Event::new(HOST, 5001, JobEvent::CratesSpawned { job: j2, leg: 1, crates: vec![b] });
    assert_eq!(h.jobs.apply_job(&h.jc, &h.k, &h.progress, &reuse), Err(Refusal::BadSpawn));
}

#[test]
fn the_desk_offers_the_trial_again_after_it_is_completed() {
    let (mut h, j) = run(1.0, 1.0);
    assert_eq!(h.state(j), JobState::Completed);
    let ids = h.jobs.generate_board_at(&h.jc, &h.k, &h.progress, "drip_rock", 7);
    assert!(ids.iter().any(|id| h.jobs.get(*id).unwrap().template.as_str() == "relay_instrument"), "{ids:?}");
}

// ---------- manifest ----------

#[test]
fn the_manifest_lists_each_case_with_its_marks_and_rewards() {
    let mut h = Host::new();
    let (j, i, b) = h.start();
    h.pick(ANA, i);
    let m = h.jobs.manifest(&h.jc, j).unwrap();
    assert_eq!((m.destination.clone(), m.title.as_str().to_string()), (relay(), "job.relay_instrument.title".to_string()));
    let rows: Vec<_> = m.rows.iter().map(|r| (r.crate_id, r.commodity.as_str(), r.fragile, r.mark, r.guaranteed, r.max_bonus, r.max_reward)).collect();
    assert_eq!(rows, vec![(i, "instrument", true, CrateMark::Carried, 400, 200, 600), (b, "bolts", false, CrateMark::Waiting, 400, 0, 400)]);
    assert_eq!(m.rows.iter().map(|r| r.max_reward).sum::<i64>(), 1000);
    let ordinary = h.offer("first_haul");
    assert!(h.jobs.manifest(&h.jc, ordinary).is_none());
    assert!(h.jobs.manifest(&h.jc, JobId(999)).is_none());
}

#[test]
fn screens_examples_match_the_rule() {
    let m = example_manifest();
    assert_eq!(m.rows.iter().map(|r| r.mark).collect::<Vec<_>>(), vec![CrateMark::Delivered { condition: 0.35 }, CrateMark::Carried]);
    let d = example_receipt_damaged();
    assert_eq!((d.base, d.bonus, d.total, d.fragile_condition, d.delivered, d.asked), (800, 70, 870, 0.35, 2, 2));
    let p = example_receipt_partial();
    assert_eq!((p.base, p.bonus, p.total, p.delivered, p.asked), (0, 0, 0, 1, 2));
}

// ---------- save ----------

#[test]
fn an_active_trial_job_survives_a_save_and_pays_once_after_loading() {
    let mut h = Host::new();
    let (j, i, b) = h.start();
    h.pick(ANA, i);
    h.pick(ANA, b);
    h.deliver(ANA, j, b, &relay(), 1.0).unwrap();

    let mut env = Envelope::new();
    KernelState { progress: h.progress.clone(), dedup: h.dedup.clone() }.save(&mut env);
    h.jobs.save(&mut env);
    let env = Envelope::from_json(&env.to_json()).unwrap();
    let mut g = Host::new();
    let k = KernelState::load(&env).unwrap().unwrap();
    g.progress = k.progress;
    g.dedup = k.dedup;
    g.jobs = Jobs::load(&env).unwrap().unwrap();
    assert_eq!(g.jobs, h.jobs);
    g.seq = 5000;
    assert_eq!(g.deliver(ANA, j, b, &relay(), 1.0), Err(DeliveryRefusal::AlreadyReceived));
    g.deliver(ANA, j, i, &relay(), 0.35).unwrap();
    assert_eq!((g.wallet(), g.jobs.receipt(j).unwrap().total), (870, 870));

    // The receipt itself is part of the save.
    let mut env = Envelope::new();
    g.jobs.save(&mut env);
    let loaded = Jobs::load(&Envelope::from_json(&env.to_json()).unwrap()).unwrap().unwrap();
    assert_eq!(loaded.receipt(j), g.jobs.receipt(j));
}

// ---------- loader ----------

#[test]
fn the_trial_pay_must_add_up_to_the_reward() {
    let text = std::fs::read_to_string(Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/trial_fixtures/job_template/relay_instrument.json")).unwrap();
    let bad = text.replace("\"reward\": 1000", "\"reward\": 900");
    let mut f: Vec<File> = job_files().into_iter().filter(|f| f.path != "job_template/relay_instrument.json").collect();
    f.push(File::new("job_template/relay_instrument.json", bad));
    let e = JobContent::load(&f, &kernel()).unwrap_err();
    assert_eq!(e.len(), 1, "{e:?}");
    assert!(e[0].contains("trial_pay"), "{e:?}");
}

// ---------- ordinary jobs ----------

#[test]
fn ordinary_jobs_keep_their_rules() {
    let mut h = Host::new();
    let j = h.offer("slow_mud");
    h.seq += 1;
    h.job(ANA, h.seq, JobEvent::OfferAccepted { job: j }).unwrap();
    let c = h.crates(j);
    assert!(h.jobs.manifest(&h.jc, j).is_none());
    h.pick(ANA, c[0]);
    // Set down elsewhere: waits there, as before.
    h.world(ANA, WorldEvent::CrateDelivered { crate_id: c[0], at: LocationId::new("wholesale_yard"), condition: 1.0 });
    assert_eq!(h.jobs.get(j).unwrap().legs[0].crates[&c[0]], CrateMark::Waiting);
    // A condition that is no number is ignored: the crate stays carried.
    h.pick(ANA, c[0]);
    h.world(ANA, WorldEvent::CrateDelivered { crate_id: c[0], at: drip(), condition: f64::NAN });
    assert_eq!(h.jobs.get(j).unwrap().legs[0].crates[&c[0]], CrateMark::Carried);
    // Out of range but finite is clamped, as before.
    h.world(ANA, WorldEvent::CrateDelivered { crate_id: c[0], at: drip(), condition: 3.0 });
    assert_eq!(h.jobs.get(j).unwrap().legs[0].crates[&c[0]], CrateMark::Delivered { condition: 1.0 });
}

#[test]
fn a_normal_start_never_offers_the_trial() {
    let k = kernel();
    let jc = JobContent::load(&job_files(), &k).unwrap();
    let progress = Progress::new(&k);
    let at_drip: Vec<_> = board::templates_for_location(&jc, &k, &progress, "drip_rock").iter().map(|t| t.id.as_str().to_string()).collect();
    assert!(!at_drip.contains(&"relay_instrument".to_string()), "{at_drip:?}");
    // A job that was offered anyway cannot be accepted.
    let mut jobs = Jobs::default();
    let j = jobs.offer_fixed(&jc.templates[&TemplateId::new("relay_instrument")].record).unwrap();
    let r = jobs.apply_job(&jc, &k, &progress, &Event::new(ANA, 5, JobEvent::OfferAccepted { job: j }));
    assert_eq!(r.err(), Some(Refusal::NotAvailable));
}

#[test]
fn the_trial_flag_opens_the_desk_and_the_template() {
    let k = kernel();
    let jc = JobContent::load(&job_files(), &k).unwrap();
    let mut progress = Progress::new(&k);
    raise_trial_flag(&k, &mut progress);
    let at_drip: Vec<_> = board::templates_for_location(&jc, &k, &progress, "drip_rock").iter().map(|t| t.id.as_str().to_string()).collect();
    assert!(at_drip.contains(&"relay_instrument".to_string()), "{at_drip:?}");
    let mut jobs = Jobs::default();
    let j = jobs.offer_fixed(&jc.templates[&TemplateId::new("relay_instrument")].record).unwrap();
    assert!(jobs.apply_job(&jc, &k, &progress, &Event::new(ANA, 5, JobEvent::OfferAccepted { job: j })).is_ok());
}
