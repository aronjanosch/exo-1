//! The delivery order in co-op (#391). The host runs the flow as it does alone
//! (`home_run::flow`) and holds the jobs, the payment and the wallet. A crewmate's F or screen
//! button is an ask; the host checks reach from its own picture of the asker. What the screens,
//! prompts and map show goes to the crewmate whenever it changes, and in full to one who joins.
use crate::precision::Wide;
use super::delivery::Delivery;
use super::mechanisms::toast;
use crate::displays::{DisplayAction, Panels, USE_RANGE};
use crate::gameplay::{gameplay_step, Gameplay};
use crate::home_run::flow::{self, CrewAsks, DeskAction, Flow, FlowRequest, DESK_REACH, RECEIVER_REACH};
use crate::home_run::port::DISPATCH_PANEL;
use crate::items_net::ShipLink;
use crate::map::MapRoute;
use crate::net_live::Net;
use crate::ship::{RemoteShip, Ship};
use crate::walker::EYE_HEIGHT;
use avian3d::prelude::*;
use bevy::math::DVec3;
use bevy::prelude::*;
use device_core::operate::{reach_margin, reaches, Denial};
use display_core::home_run as view;
use display_core::home_run::{DispatchView, OrderState};
use item_core::order_wire::{OrderAsk, OrderNews, OrderNo};
use item_core::wire::{self, ToClient, ToHost};

/// This process is a guest in somebody's session: the order is the host's.
pub(super) fn crewmate(net: Option<Res<Net>>) -> bool {
    net.is_some_and(|n| !n.cfg.host)
}

/// Guest: the host's last word (the job its asks name). Host: what was last told.
#[derive(Resource, Default)]
struct Order(Option<OrderState>);

pub(super) fn plugin(app: &mut App) {
    use crate::phases::Fx;
    app.init_resource::<Order>().init_resource::<CrewAsks>();
    app.add_systems(FixedUpdate, host_asks.run_if(resource_exists::<Net>).before(flow::flow_requests).in_set(Fx::Cargo));
    app.add_systems(FixedUpdate, host_tell.run_if(resource_exists::<Net>).after(flow::flow_views).after(super::delivery::route).in_set(Fx::Cargo));
    app.add_systems(FixedUpdate, guest.run_if(crewmate).after(gameplay_step).in_set(Fx::Cargo));
}

fn refuse(net: &mut Net, slot: u32, why: OrderNo) {
    net.send_reliable(Some(slot), &wire::encode(&ToClient::Order(OrderNews::Refused(why))));
}

/// Host: the reach of each ask, by the rule and margin the ramp's controls use.
#[allow(clippy::too_many_arguments)]
fn host_asks(
    tuning: Res<crate::tuning::Tuning>,
    net: Option<ResMut<Net>>,
    link: Option<ResMut<ShipLink>>,
    flow: Res<Flow>,
    d: Option<Res<Delivery>>,
    mut crew: ResMut<CrewAsks>,
    ships: Query<(&Position, &Rotation), (With<Ship>, Without<RemoteShip>)>,
) {
    let (Some(mut net), Some(mut link)) = (net.filter(|n| n.cfg.host), link) else { return };
    for (slot, ask) in std::mem::take(&mut link.order_asks) {
        let pose = net.walker_pose_of(slot);
        let feet = pose.and_then(|p| if p.aboard { ships.iter().next().map(|(sp, sr)| sp.0 + sr.0.wide() * p.pos) } else { Some(p.pos) });
        let age = pose.map_or(f64::INFINITY, |p| p.age_s);
        let margin = reach_margin(age, tuning.walker.walk_speed);
        let near = |from: Option<DVec3>, to: Option<DVec3>, reach: f64| reaches(from.map(|p| p.to_array()), age, to.map_or([f64::NAN; 3], |p| p.to_array()), reach + margin);
        let result = match ask {
            OrderAsk::HandIn { .. } | OrderAsk::Sell { .. } => near(feet, flow.receiver_at, RECEIVER_REACH),
            // At the counter, or close enough to the screen to have pressed its button.
            OrderAsk::Accept { .. } | OrderAsk::Next { .. } => near(feet, flow.desk_at, DESK_REACH)
                .or_else(|_| near(feet.zip(pose).map(|(f, p)| f + p.up * EYE_HEIGHT), d.as_deref().map(|d| d.screen.pos), USE_RANGE)),
        };
        println!("delivery: slot {slot} asks {ask:?}: {result:?}");
        match result {
            Ok(()) => crew.asks.push((slot, ask)),
            Err(Denial::OutOfReach) => refuse(&mut net, slot, OrderNo::OutOfReach),
            Err(_) => refuse(&mut net, slot, OrderNo::Unknown),
        }
    }
}

/// Host: tell the crew what changed, and everything to a new peer.
fn host_tell(net: Option<ResMut<Net>>, link: Option<Res<ShipLink>>, mut crew: ResMut<CrewAsks>, mut told: ResMut<Order>, gp: Res<Gameplay>, flow: Res<Flow>, route: Res<MapRoute>) {
    let (Some(mut net), Some(link)) = (net.filter(|n| n.cfg.host), link) else { return };
    for slot in std::mem::take(&mut crew.outdated) {
        refuse(&mut net, slot, OrderNo::Outdated);
    }
    let (Some(dispatch), Some(receiver)) = (flow.dispatch(), flow.receiver()) else { return };
    let mut dispatch = dispatch.clone();
    // An unknown distance is NaN here, which the wire cannot carry; below zero reads the same.
    if let DispatchView::Offer { distance_m, .. } = &mut dispatch
        && !distance_m.is_finite()
    {
        *distance_m = -1.0;
    }
    let sold = flow::RIDGE_FINDS.map(|key| gp.progress.has_flag(&gameplay_core::Flag::new(key)));
    let state = OrderState { finds: flow.finds, sold, wallet: gp.progress.wallet(), job: flow::order_job(&gp, &flow), desk: flow.desk.clone(), bay: flow.bay, route: route.destination.is_some(), dispatch, receiver: receiver.clone() };
    let changed = told.0.as_ref() != Some(&state);
    let slots: Vec<u32> = net.peer_slots().into_iter().filter(|s| changed || link.new_peers.contains(s)).collect();
    if !slots.is_empty() {
        let Ok(value) = serde_json::to_value(&state) else { return };
        let bytes = wire::encode(&ToClient::Order(OrderNews::State(value)));
        for slot in slots {
            net.send_reliable(Some(slot), &bytes);
        }
    }
    told.0 = Some(state);
}

/// Guest: the host's word onto the screens, prompts and map, and this player's presses to the host.
#[allow(clippy::too_many_arguments)]
fn guest(
    net: Option<ResMut<Net>>,
    link: Option<ResMut<ShipLink>>,
    mut requests: MessageReader<FlowRequest>,
    mut clicks: MessageReader<DisplayAction>,
    mut order: ResMut<Order>,
    mut flow: ResMut<Flow>,
    mut panels: ResMut<Panels>,
    mut route: ResMut<MapRoute>,
    mut gp: ResMut<Gameplay>,
    d: Option<Res<Delivery>>,
    relay: Option<Res<crate::home_run::relay::RelayWorld>>,
) {
    let (Some(mut net), Some(mut link)) = (net, link) else { return };
    flow.desk_at = flow.desk_spot;
    flow.receiver_at = relay.as_ref().map(|r| r.receiver_use.pos);
    for news in std::mem::take(&mut link.order_news) {
        match news {
            OrderNews::State(value) => match serde_json::from_value::<OrderState>(value) {
                Ok(s) => {
                    flow.desk = s.desk.clone();
                    flow.bay = s.bay;
                    flow.finds = s.finds;
                    gp.progress.mirror_sale(s.wallet, flow::RIDGE_FINDS.map(gameplay_core::Flag::new).into_iter().zip(s.sold));
                    // The first snapshot describes the save, including any finds sold before joining.
                    if let Some(previous) = &order.0 {
                        let sold = s.sold.into_iter().zip(previous.sold).filter(|&(now, was)| now && !was).count();
                        flow.confirm_sale(&mut gp, sold);
                    }
                    flow.show(&mut panels, s.dispatch.clone(), s.receiver.clone());
                    order.0 = Some(s);
                }
                Err(e) => println!("delivery: the host's order is not readable: {e}"),
            },
            OrderNews::Refused(why) => {
                let text = match why {
                    OrderNo::Outdated => "already done",
                    OrderNo::OutOfReach => "out of reach",
                    OrderNo::Unknown => "the host does not see you there",
                };
                toast(&mut gp, "delivery.refused", format!("Ridge Relay: {text}"));
            }
        }
    }
    let want = d.filter(|_| order.0.as_ref().is_some_and(|s| s.route)).map(|d| d.route.clone());
    if route.destination != want {
        route.destination = want;
    }

    let presses: Vec<FlowRequest> = requests.read().copied().collect();
    let buttons: Vec<bool> = clicks.read().filter(|c| c.panel == DISPATCH_PANEL && (c.action == view::ACCEPT || c.action == view::NEXT)).map(|c| c.action == view::ACCEPT).collect();
    let Some(s) = order.0.as_ref() else { return };
    let desk = |accept: Option<bool>| match s.desk {
        DeskAction::Accept(job) if accept != Some(false) => Some(OrderAsk::Accept { job }),
        DeskAction::Next if accept != Some(true) => s.job.map(|job| OrderAsk::Next { job }),
        _ => None,
    };
    if presses.contains(&FlowRequest::Receiver) && s.finds.contains(&true) {
        net.send_reliable(None, &wire::encode(&ToHost::Order(OrderAsk::Sell { finds: s.finds })));
    }
    let asks = presses
        .into_iter()
        .filter_map(|r| match r {
            FlowRequest::Desk => desk(None),
            FlowRequest::Receiver => s.job.filter(|_| s.bay.job && s.desk != DeskAction::Next).map(|job| OrderAsk::HandIn { job }),
        })
        .chain(buttons.into_iter().filter_map(|accept| desk(Some(accept))));
    for ask in asks {
        net.send_reliable(None, &wire::encode(&ToHost::Order(ask)));
    }
}
