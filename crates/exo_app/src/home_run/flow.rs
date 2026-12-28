//! The run of the home-run trial (#356, #357): the dispatch desk accepts the job, two cases appear
//! at the port's pickup spots, the receiver at the relay counts them in, the receipt pays once.
//! The jobs rules live in `jobs_core`; this module only turns a press of F into events for the
//! host's gameplay queue and turns the jobs state into the two screens. Nothing here computes money.
use super::cases::CASE_SIZE;
use crate::restraint::{CaseKind, CaseLook, Secured, ShipRestraint};
use super::port::{PortWorld, DISPATCH_PANEL};
use super::relay::{RelayWorld, RECEIVER_PANEL};
use super::anchors::{PlaceFrame, SitePose};
use super::{PORT_PLACE, RELAY_PLACE};
use crate::cargo::Crate;
use crate::crate_net::RemoteHeld;
use item_core::order_wire::{OnOffer, OrderAsk};
use crate::displays::{DisplayAction, Panels};
use crate::env::PlanetRes;
use crate::gameplay::{Gameplay, Goods, HOST};
use crate::grab::Grab;
use bevy::math::DVec3;
use bevy::prelude::*;
use display_core::home_run as view;
pub use display_core::home_run::{Bay, DeskAction};
use display_core::home_run::{CaseRow, CaseState, DispatchView, ReceiptView, ReceiverView, RejectReason};
use gameplay_core::{CommodityId, CrateId, LocationId, TextKey, WorldEvent};
use grab_core::restraint::RestraintState;
use grab_core::{CrateTable, GrabConfig};
use jobs_core::{CrateMark, DeliveryRefusal, JobEvent, JobId, JobState};
use std::collections::HashMap;

/// Marks a case that belongs to a trial job. Such a case is handed in only at the receiver.
#[derive(Component, Clone, Copy, Debug)]
pub struct TrialCase {
    pub job: JobId,
    /// The first grab was reported to the jobs (once).
    pub picked: bool,
}

/// A find at a wreck, independent of the order. The flag identifies this find across loads.
#[derive(Component)]
pub struct Salvage(pub gameplay_core::Flag);

pub(crate) const RIDGE_FINDS: [&str; 3] = ["salvage:ridge:left", "salvage:ridge:right", "salvage:ridge:beacon"];

fn available_finds(bay: &[BayItem]) -> [bool; 3] {
    RIDGE_FINDS.map(|key| {
        let flag = gameplay_core::Flag::new(key);
        bay.iter().any(|it| it.verdict.is_ok() && it.salvage.as_ref() == Some(&flag))
    })
}

const SALVAGE_PRICE: i64 = 300;

/// A request from F (or from a screen button) for the flow.
#[derive(Message, Clone, Copy, Debug, PartialEq, Eq)]
pub enum FlowRequest {
    /// The dispatch desk's one action.
    Desk,
    /// Hand in what rests in the receiver bay.
    Receiver,
}

/// The asks of crewmates this tick, reach already checked by the host (`starter_ship::order_net`),
/// and the slots whose step was not on offer any more.
#[derive(Resource, Default)]
pub struct CrewAsks {
    pub asks: Vec<(u32, OrderAsk)>,
    pub outdated: Vec<u32>,
}

#[derive(Resource, Default)]
pub struct Flow {
    /// A finished job whose receipt the desk still shows, until NEXT.
    pub paid: Option<JobId>,
    /// Who last caught each case of the order while the ship flew (#398), by player number.
    pub saved: HashMap<CrateId, u32>,
    /// Why the last F refused a case.
    pub refused: HashMap<CrateId, RejectReason>,
    pub desk: DeskAction,
    pub bay: Bay,
    pub finds: [bool; 3],
    pub(crate) sale_until: f64,
    /// Where F works (world space), once the places exist on this planet.
    pub desk_at: Option<DVec3>,
    pub receiver_at: Option<DVec3>,
    /// A desk without the port (#384, the Kackfass delivery's shed): where F works and the
    /// offer's distance is measured from. The port's desk wins when both exist.
    pub desk_spot: Option<DVec3>,
    /// The receipt's "return to" when the trip starts elsewhere than at the order's pickup place.
    pub home_name: Option<String>,
    last_dispatch: Option<DispatchView>,
    last_receiver: Option<ReceiverView>,
}

/// F works within this distance of the desk anchor (m).
pub const DESK_REACH: f64 = 3.0;
/// F works within this distance of the receiver's use spot (m).
pub const RECEIVER_REACH: f64 = 1.6;

impl Flow {
    pub(crate) fn confirm_sale(&mut self, gp: &mut Gameplay, count: usize) {
        if count == 0 { return }
        let at = gp.clock();
        let seconds = 8.;
        self.sale_until = at + seconds;
        // Leave the banner free for an order that finishes on the same tick.
        gp.shown.push(crate::gameplay::ShownLine {
            kind: gameplay_core::notice::NoticeKind::Reward,
            key: "ridge.salvage".into(),
            text: format!("SALVAGE SOLD +{}  |  CREW {}", count as i64 * SALVAGE_PRICE, gp.progress.wallet()),
            banner: false, seconds, money: None, at,
        });
    }

    pub fn salvage_offer(&self) -> i64 {
        self.finds.iter().filter(|&&ready| ready).count() as i64 * SALVAGE_PRICE
    }
}

pub fn plugin(app: &mut App) {
    use crate::gameplay::gameplay_step;
    app.init_resource::<Flow>();
    app.add_systems(Startup, |mut gp: ResMut<Gameplay>| gp.enter_trial());
    app.add_systems(FixedUpdate, flow_requests.before(gameplay_step).in_set(crate::phases::Fx::Cargo));
    app.add_systems(FixedUpdate, (flow_events, flow_views).chain().after(gameplay_step).in_set(crate::phases::Fx::Cargo));
}

/// What the spawn needs from the world.
pub struct SpawnEnv<'a> {
    pub port: &'a PortWorld,
    pub planet: &'a PlanetRes,
    pub cfg: &'a GrabConfig,
}

/// The cases of one leg, at the port's pickup spot of that leg, bound to their crate ids.
#[allow(clippy::too_many_arguments)]
pub fn spawn_leg(commands: &mut Commands, table: &CrateTable, env: &SpawnEnv, job: JobId, leg: usize, commodity: &CommodityId, fragile: bool, ids: &[CrateId]) {
    let Some(frame) = PlaceFrame::of(env.planet, PORT_PLACE) else { return };
    let pose: SitePose = env.port.anchors.pickups[leg.min(1)];
    let kind = if fragile { CaseKind::Instrument } else { CaseKind::Hardware };
    let half = table.get(CASE_SIZE).expect("case size").extents[1] * 0.5;
    let base = env.port.pickups_world[leg.min(1)];
    let up = env.planet.up(base);
    let east = up.any_orthonormal_vector();
    let fwd = frame.world_rot(env.planet, pose) * DVec3::Z;
    for (i, id) in ids.iter().enumerate() {
        let pos = base + up * (half + 0.05) + east * (i as f64 * 0.7);
        let e = super::cases::spawn_case(commands, table, env.cfg, kind, None, pos, fwd);
        commands.entity(e).insert((Goods { id: *id, commodity: commodity.clone(), job, on_pad: None }, TrialCase { job, picked: false }));
    }
}

fn kind_of(k: CaseKind) -> view::CaseKind {
    match k {
        CaseKind::Instrument => view::CaseKind::Instrument,
        CaseKind::Hardware => view::CaseKind::Hardware,
    }
}

fn label_of(k: CaseKind) -> &'static str {
    match k {
        CaseKind::Instrument => "INSTRUMENT",
        CaseKind::Hardware => "BOLTS",
    }
}

fn loc_name(gp: &Gameplay, l: &LocationId) -> String {
    gp.kernel.locations.get(l).map(|r| gp.text(&r.record.name)).unwrap_or_else(|| l.to_string())
}

fn trial_offer(gp: &Gameplay) -> Option<JobId> {
    gp.jobs.all().find(|j| j.state == JobState::Offered && gp.is_trial_job(j.id)).map(|j| j.id)
}

fn trial_active(gp: &Gameplay) -> Option<JobId> {
    gp.jobs.active().find(|j| gp.is_trial_job(j.id)).map(|j| j.id)
}

fn desk_action(gp: &Gameplay, flow: &Flow) -> DeskAction {
    if let Some(j) = trial_active(gp).and_then(|id| gp.jobs.get(id)) {
        return DeskAction::Running { received: j.delivered(), asked: j.legs.iter().map(|l| l.amount).sum() };
    }
    if flow.paid.is_some() {
        return DeskAction::Next;
    }
    trial_offer(gp).map_or(DeskAction::None, |j| DeskAction::Accept(j.0))
}

type CaseData<'a> = (Entity, &'a Crate, Option<&'a Goods>, Option<&'a CaseLook>, Option<&'a TrialCase>, Has<Secured>, Has<RemoteHeld>, Option<&'a Salvage>);

/// One crate resting in the receiver bay.
struct BayItem {
    entity: Entity,
    id: Option<CrateId>,
    kind: CaseKind,
    condition: f64,
    verdict: Result<(), RejectReason>,
    salvage: Option<gameplay_core::Flag>,
}

/// Whether a world point lies inside the receiver's box (its own turned frame, half extents
/// east/north/up in the place frame, so the model frame swaps north and up).
fn in_bay(rw: &RelayWorld, p: DVec3) -> bool {
    let l = rw.receiver.rot.inverse() * (p - rw.receiver.pos);
    let h = rw.anchors.receiver.half;
    l.x.abs() <= h.x && l.y.abs() <= h.z && l.z.abs() <= h.y
}

fn refusal(r: DeliveryRefusal) -> RejectReason {
    match r {
        DeliveryRefusal::AlreadyReceived => RejectReason::AlreadyReceived,
        DeliveryRefusal::WrongDestination { .. } => RejectReason::WrongDestination,
        DeliveryRefusal::UnknownJob | DeliveryRefusal::NotActive | DeliveryRefusal::NotOnManifest | DeliveryRefusal::NotPickedUp | DeliveryRefusal::InvalidCondition => RejectReason::WrongJob,
    }
}

/// Every loose crate resting in the bay, with the verdict the jobs rules give it. The jobs' own
/// check decides; held and secured cases are turned away first (they are not handed in yet).
fn bay_items<'a>(rw: &RelayWorld, gp: &Gameplay, held: Option<Entity>, crates: impl Iterator<Item = (Entity, &'a Crate, Option<&'a Goods>, Option<&'a CaseLook>, Option<&'a TrialCase>, bool, bool, Option<&'a Salvage>)>) -> Vec<BayItem> {
    let dest = LocationId::new(RELAY_PLACE);
    crates
        .filter(|(_, c, ..)| !c.item && c.ship.is_none() && (c.body.asleep || c.body.grounded) && in_bay(rw, c.body.pos))
        .map(|(entity, c, goods, look, case, secured, remote_held, salvage)| {
            let verdict = if held == Some(entity) || remote_held {
                Err(RejectReason::StillHeld)
            } else if secured {
                Err(RejectReason::StillSecured)
            } else if salvage.is_some_and(|s| !gp.progress.has_flag(&s.0)) {
                Ok(())
            } else {
                match (goods, case) {
                    (Some(g), Some(_)) if c.condition.is_finite() => gp.jobs.check_delivery(g.job, g.id, &dest).map_err(refusal),
                    _ => Err(RejectReason::WrongJob),
                }
            };
            BayItem { entity, salvage: salvage.map(|s| s.0.clone()), id: goods.filter(|_| case.is_some()).map(|g| g.id), kind: look.map_or(CaseKind::Hardware, |l| l.kind), condition: c.condition, verdict }
        })
        .collect()
}

#[allow(clippy::too_many_arguments, clippy::type_complexity)]
pub(crate) fn flow_requests(
    mut commands: Commands,
    mut requests: MessageReader<FlowRequest>,
    mut clicks: MessageReader<DisplayAction>,
    mut gp: ResMut<Gameplay>,
    mut flow: ResMut<Flow>,
    grab: Res<Grab>,
    relay: Option<Res<RelayWorld>>,
    crates: Query<CaseData>,
    mut crew: Option<ResMut<CrewAsks>>,
) {
    let mut own: Vec<FlowRequest> = requests.read().copied().collect();
    // The screen's buttons do what F does.
    own.extend(clicks.read().filter(|c| c.panel == DISPATCH_PANEL && (c.action == view::ACCEPT || c.action == view::NEXT)).map(|_| FlowRequest::Desk));
    let own_sale = own.contains(&FlowRequest::Receiver);
    let selling = own_sale
        || crew.as_ref().is_some_and(|c| c.asks.iter().any(|(_, a)| matches!(a, OrderAsk::Sell { .. })));
    let bay = relay.as_deref().filter(|_| selling)
        .map(|rw| bay_items(rw, &gp, grab.held.map(|h| h.crate_e), crates.iter())).unwrap_or_default();
    let desk = desk_action(&gp, &flow);
    let paid = flow.paid.map(|j| j.0);
    let running = trial_active(&gp).map(|j| j.0);
    let mut offer = OnOffer {
        accept: match desk {
            DeskAction::Accept(job) => Some(job),
            _ => None,
        },
        next: paid.filter(|_| desk == DeskAction::Next),
        hand_in: running,
        finds: available_finds(&bay),
    };
    // This process's own presses come first, then the crewmates'.
    let mut asks: Vec<(Option<u32>, OrderAsk)> = own
        .into_iter()
        .filter_map(|r| match r {
            FlowRequest::Desk => offer.accept.map(|job| OrderAsk::Accept { job }).or(offer.next.map(|job| OrderAsk::Next { job })),
            FlowRequest::Receiver => running.map(|job| OrderAsk::HandIn { job }),
        })
        .map(|a| (None, a))
        .collect();
    if own_sale && offer.finds.contains(&true) {
        asks.push((None, OrderAsk::Sell { finds: offer.finds }));
    }
    if let Some(c) = crew.as_mut() {
        asks.extend(std::mem::take(&mut c.asks).into_iter().map(|(slot, a)| (Some(slot), a)));
    }
    for (slot, ask) in asks {
        if !offer.admit(ask) {
            if let (Some(slot), Some(c)) = (slot, crew.as_mut()) {
                c.outdated.push(slot);
            }
            continue;
        }
        match ask {
            OrderAsk::Accept { job } => {
                flow.saved.clear();
                gp.push_job(HOST, JobEvent::OfferAccepted { job: JobId(job) });
            }
            OrderAsk::Next { .. } => flow.paid = None,
            OrderAsk::Sell { .. } => {
                let gp = &mut *gp;
                let mut sold = 0;
                for it in &bay {
                    if let (Ok(()), Some(flag)) = (&it.verdict, &it.salvage)
                        && gp.progress.sell_salvage(&gp.kernel, flag, SALVAGE_PRICE)
                    {
                        gp.save_wanted = true;
                        sold += 1;
                        commands.entity(it.entity).despawn();
                    }
                }
                flow.confirm_sale(gp, sold);
            }
            OrderAsk::HandIn { .. } => {
                let Some(rw) = relay.as_deref() else { continue };
                let held = grab.held.map(|h| h.crate_e);
                flow.refused.clear();
                for it in bay_items(rw, &gp, held, crates.iter()) {
                    match (it.verdict, it.id) {
                        (Ok(()), Some(id)) => {
                            // The host counts it through its event queue; the case is consumed.
                            gp.push_world(HOST, WorldEvent::CrateDelivered { crate_id: id, at: LocationId::new(RELAY_PLACE), condition: it.condition });
                            commands.entity(it.entity).despawn();
                        }
                        (Err(why), Some(id)) => {
                            flow.refused.insert(id, why);
                        }
                        (Err(_), None) | (Ok(()), None) => {}
                    }
                }
            }
        }
    }
}

#[allow(clippy::too_many_arguments)]
pub(crate) fn flow_events(
    mut commands: Commands,
    mut gp: ResMut<Gameplay>,
    mut flow: ResMut<Flow>,
    grab: Res<Grab>,
    mut cases: Query<(Entity, Option<&Goods>, &mut TrialCase, Has<RemoteHeld>)>,
    goods: Query<&Goods>,
    mut restraints: Query<&mut ShipRestraint>,
) {
    // The first grab of a case is the pickup, in this player's hands or a crewmate's.
    let own = grab.held.map(|h| h.crate_e);
    for (e, g, mut tc, remote_held) in &mut cases {
        let Some(g) = g.filter(|_| !tc.picked && (remote_held || own == Some(e))) else { continue };
        tc.picked = true;
        let at = gp.jobs.get(g.job).and_then(|j| j.legs.first()).map_or_else(|| LocationId::new(PORT_PLACE), |l| l.from.clone());
        gp.push_world(HOST, WorldEvent::CratePickedUp { crate_id: g.id, at });
    }
    // A job that ended takes its outstanding cases and the restraint's hold with it; a finished
    // one leaves its receipt on the desk.
    for (job, state) in std::mem::take(&mut gp.trial_ended) {
        let gone: Vec<u64> = cases.iter().filter(|(_, _, c, _)| c.job == job).map(|(e, ..)| e.to_bits()).collect();
        for e in &gone {
            commands.entity(Entity::from_bits(*e)).despawn();
        }
        for mut r in &mut restraints {
            if let RestraintState::Secured(k) = r.state
                && gone.contains(&k)
            {
                r.state = RestraintState::Empty;
            }
        }
        flow.refused.clear();
        if state != JobState::Completed {
            flow.saved.clear();
        }
        if matches!(state, JobState::Completed | JobState::Failed) && gp.jobs.receipt(job).is_some() {
            flow.paid = Some(job);
        }
    }
    // A case that is gone without a hand-in is lost to the job (streaming never removes one).
    let lost: Vec<CrateId> = gp
        .jobs
        .active()
        .filter(|j| gp.is_trial_job(j.id))
        .flat_map(|j| j.legs.iter().flat_map(|l| l.crates.iter()))
        .filter(|(id, m)| matches!(m, CrateMark::Waiting | CrateMark::Carried) && !goods.iter().any(|g| g.id == **id))
        .map(|(id, _)| *id)
        .collect();
    for crate_id in lost {
        flow.saved.remove(&crate_id);
        gp.push_world(HOST, WorldEvent::CrateLost { crate_id });
    }
}

fn receipt_view(gp: &Gameplay, flow: &Flow, job: JobId) -> Option<ReceiptView> {
    let r = gp.jobs.receipt(job)?;
    let home = flow.home_name.clone().unwrap_or_else(|| gp.jobs.get(job).and_then(|j| j.legs.first()).map(|l| loc_name(gp, &l.from)).unwrap_or_default()).to_uppercase();
    let saved = gp.jobs.get(job).map_or_else(Vec::new, |j| {
        j.legs
            .iter()
            .flat_map(|l| l.crates.iter().filter_map(|(id, mark)| {
                let by = flow.saved.get(id).filter(|_| matches!(mark, CrateMark::Delivered { .. }))?;
                let fragile = gp.trial_pay(job).is_some_and(|tp| tp.is_fragile(&l.commodity));
                let case = label_of(if fragile { CaseKind::Instrument } else { CaseKind::Hardware });
                Some(gp.text(&TextKey::new("delivery.receipt.saved")).replace("{case}", case).replace("{who}", &crate::view::crew_name(*by).to_uppercase()))
            }))
            .collect()
    });
    Some(ReceiptView { saved, base: r.base, bonus: r.bonus, total: r.total, fragile_condition: (r.delivered > 0).then_some(r.fragile_condition), credited_balance: gp.progress.wallet(), return_to: home })
}

#[allow(clippy::too_many_arguments, clippy::type_complexity)]
pub(crate) fn flow_views(
    gp: Res<Gameplay>,
    mut flow: ResMut<Flow>,
    mut panels: ResMut<Panels>,
    grab: Res<Grab>,
    port: Option<Res<PortWorld>>,
    relay: Option<Res<RelayWorld>>,
    crates: Query<CaseData>,
) {
    flow.desk = desk_action(&gp, &flow);
    flow.desk_at = port.as_ref().map(|p| p.desk_world).or(flow.desk_spot);
    flow.receiver_at = relay.as_ref().map(|r| r.receiver_use.pos);
    let held = grab.held.map(|h| h.crate_e);
    let bay = relay.as_deref().map(|rw| bay_items(rw, &gp, held, crates.iter())).unwrap_or_default();
    let active = trial_active(&gp);
    flow.finds = available_finds(&bay);
    flow.bay = Bay { valid: bay.iter().filter(|b| b.verdict.is_ok()).count(), rejected: bay.iter().filter(|b| b.verdict.is_err()).count(), job: active.is_some() || flow.salvage_offer() > 0 };

    // The physical state of one manifest row.
    let row = |id: CrateId, commodity: &CommodityId, fragile: bool, mark: CrateMark| -> CaseRow {
        let kind = if fragile { CaseKind::Instrument } else { CaseKind::Hardware };
        let found = crates.iter().find(|(_, _, g, _, case, ..)| case.is_some() && g.is_some_and(|g| g.id == id));
        let condition = match (mark, found) {
            (CrateMark::Delivered { condition }, _) => Some(condition),
            (_, Some((_, c, ..))) => Some(c.condition),
            _ => None,
        };
        let state = match (mark, found) {
            (CrateMark::Delivered { .. }, _) => CaseState::Received,
            (_, Some((e, .., secured, remote_held, _))) => {
                if held == Some(e) || remote_held {
                    CaseState::Carried
                } else if secured {
                    CaseState::Secured
                } else if let Some(why) = flow.refused.get(&id) {
                    CaseState::Rejected(*why)
                } else {
                    CaseState::Waiting
                }
            }
            _ => CaseState::Waiting,
        };
        let _ = commodity;
        CaseRow { kind: kind_of(kind), label: label_of(kind).into(), state, condition: condition.filter(|_| fragile) }
    };

    let dispatch = if let Some(job) = active {
        let m = gp.jobs.manifest(&gp.jobs_content, job);
        let rows = m.as_ref().map(|m| m.rows.iter().map(|r| row(r.crate_id, &r.commodity, r.fragile, r.mark)).collect()).unwrap_or_default();
        match m {
            Some(m) => DispatchView::Active { title: gp.text(&m.title), destination: loc_name(&gp, &m.destination), rows },
            None => DispatchView::Empty,
        }
    } else if let Some(paid) = flow.paid.and_then(|j| receipt_view(&gp, &flow, j)) {
        DispatchView::Paid { receipt: paid }
    } else if let Some(job) = trial_offer(&gp)
        && let Some(j) = gp.jobs.get(job)
        && let Some(tp) = gp.trial_pay(job)
        && let Some(leg) = j.legs.first()
    {
        let rows = j.legs.iter().map(|l| CaseRow { kind: kind_of(if tp.is_fragile(&l.commodity) { CaseKind::Instrument } else { CaseKind::Hardware }), label: l.commodity.to_string().to_uppercase(), state: CaseState::Waiting, condition: tp.is_fragile(&l.commodity).then_some(1.0) }).collect();
        let dist = match (gp.pad_of(&leg.to), flow.desk_at) {
            (Some(pad), Some(desk)) => pad.centre.distance(desk),
            _ => f64::NAN,
        };
        let title = gp.jobs_content.templates.get(&j.template).map(|t| gp.text(&j.title_key(&t.record))).unwrap_or_default();
        DispatchView::Offer { title, destination: loc_name(&gp, &leg.to), distance_m: dist, rows, base: tp.guaranteed, bonus_max: tp.bonus_max, total_max: tp.max() }
    } else {
        DispatchView::Empty
    };

    let receiver = if let Some(paid) = flow.paid.and_then(|j| receipt_view(&gp, &flow, j)) {
        ReceiverView::Receipt(paid)
    } else if let Some(job) = active {
        let m = gp.jobs.manifest(&gp.jobs_content, job);
        let received: Vec<CaseRow> = m.iter().flat_map(|m| m.rows.iter()).filter(|r| matches!(r.mark, CrateMark::Delivered { .. })).map(|r| row(r.crate_id, &r.commodity, r.fragile, r.mark)).collect();
        let rejected = bay
            .iter()
            .filter_map(|b| b.verdict.err().map(|why| (CaseRow { kind: kind_of(b.kind), label: if b.id.is_some() { label_of(b.kind).into() } else { "CRATE".into() }, state: CaseState::Rejected(why), condition: None }, why)))
            .collect();
        let needed = gp.jobs.get(job).map_or(0, |j| j.asked() as usize);
        ReceiverView::Preview { received_count: received.len(), accepted: received, rejected, needed }
    } else {
        ReceiverView::Idle
    };

    flow.show(&mut panels, dispatch, receiver);
}

/// The two views, for the scenario's checks and for the crewmates' copies.
impl Flow {
    /// Puts the views on the screens; an unchanged one is not drawn again.
    pub fn show(&mut self, panels: &mut Panels, dispatch: DispatchView, receiver: ReceiverView) {
        if self.last_dispatch.as_ref() != Some(&dispatch) {
            panels.set(DISPATCH_PANEL, view::dispatch_panel(&dispatch));
            self.last_dispatch = Some(dispatch);
        }
        if self.last_receiver.as_ref() != Some(&receiver) {
            panels.set(RECEIVER_PANEL, view::receiver_panel(&receiver));
            self.last_receiver = Some(receiver);
        }
    }
    pub fn dispatch(&self) -> Option<&DispatchView> {
        self.last_dispatch.as_ref()
    }
    pub fn receiver(&self) -> Option<&ReceiverView> {
        self.last_receiver.as_ref()
    }
}

/// The job the screens are about: the running one, else the one whose receipt is shown.
pub fn order_job(gp: &Gameplay, flow: &Flow) -> Option<u64> {
    trial_active(gp).or(flow.paid).map(|j| j.0)
}

/// The restraint's key of a case entity, for checks.
pub fn key_of(e: Entity) -> u64 {
    e.to_bits()
}
