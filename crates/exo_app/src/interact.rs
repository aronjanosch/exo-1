use crate::cargo::{crate_world, Crate, Crates};
use crate::dev_area::{hull::doors::{BridgeDoor, BridgeSlab, EngineDoor, EquipDoor, EquipSlab, Slab}, layout::DOOR_REACH};
use crate::dev_area::DevBox;
use crate::dev_area::engineering::{canisters::holds_canister, fuses, reactor_room};
use crate::controls::{Actions, Bindings, Input, Tap};
use crate::displays::{Aboard, ActiveDisplay, DisplayPanel, USE_RANGE};
use crate::grab::Grab;
use crate::restraint::{self, CaseLook, SecureRequest, Secured, ShipRails, ShipRestraint};
use crate::home_run::flow::{DeskAction, Flow, FlowRequest, DESK_REACH, RECEIVER_REACH};
use crate::items::{Items, LooseItem};
use crate::ship::{helm_of, Helm, Ship};
use crate::starter_ship::helm::HelmExit;
use crate::walker::{cabin_frame, CabinFloor, Player, EYE_HEIGHT};
use avian3d::prelude::*;
use bevy::math::{DQuat, DVec2, DVec3};
use bevy::prelude::*;
use display_core::hud::{PromptKind, PromptView};
use display_core::Tone;
use grab_core::restraint::SecureRefusal;
use grab_core::{in_cone, Reach};
use walker_core::Frame;

pub fn plugin(app: &mut App) {
    app.init_resource::<Interaction>();
    app.add_message::<UseRequest>();
    // Registered here, not in the trial plugin: a normal start has the writer too.
    app.add_message::<FlowRequest>();
    app.add_systems(FixedUpdate, interaction.before(crate::walker::walker_step).in_set(crate::phases::Fx::Walker));
}

/// Something F uses on foot: a lever, a button, a door handle. Its owner places it and reads
/// `UseRequest`; the interaction only aims, prompts and sends.
#[derive(Component, Clone, Debug, PartialEq)]
pub struct Usable {
    /// Prompt verb ("Lower").
    pub verb: String,
    /// Prompt name ("Cargo ramp").
    pub name: String,
    /// Ship space when `ship` is set, else world space.
    pub at: DVec3,
    pub ship: Option<Entity>,
    /// From the eye, m.
    pub reach: f64,
    /// Why F does nothing now; the prompt is drawn blocked with this note.
    pub blocked: Option<String>,
}

/// F on a `Usable` (not sent while it is blocked).
#[derive(Message, Clone, Copy, Debug, PartialEq, Eq)]
pub struct UseRequest(pub Entity);

/// The walker sits down when its feet are this close to the seat (m).
pub const SEAT_RANGE: f64 = 1.8;

const SEAT_TAKEN: &str = "The host flies this ship";

#[derive(Clone, Debug, PartialEq)]
pub enum Target {
    Seat,
    /// The seat, but the player has no flight licence: the prompt says where to get one.
    SeatLocked,
    /// The seat of a ship somebody else flies.
    SeatTaken,
    StandUp,
    Crate(Entity, Reach),
    Drop(Entity),
    Counter(jobs_core::GiverId),
    Accept(jobs_core::JobId),
    Panel(Entity),
    LeavePanel(Entity),
    Item(Entity),
    /// The engine room's door: a request to slide it to the other state (`open` is the current state).
    Door { open: bool },
    /// The bridge door (r44): the same request for the bridge's door, a request to the room's bridge door.
    BridgeDoor { open: bool },
    /// The equipment room's door to the corridor (#309): the same request.
    EquipDoor { open: bool },
    /// The airlock's inner door (#309): an ordinary door from the ship while the airlock rests inside.
    AirlockDoor { open: bool },
    /// The same door while it is locked (the airlock rests outside, or a cycle runs): F shows LOCKED and does nothing.
    AirlockLocked,
    Rack(item_core::RackId),
    /// A physical part of the reactor (#316): the index into `reactor_room::PARTS` (SCRAM, core eject, canister slots).
    ReactorPart(usize),
    /// The fabricator's push button (#326).
    FabButton,
    /// The dispatch chute's SEND lever (#334).
    DispatchLever,
    /// A toggle of a junction box (#322): the box and the toggle on it.
    JunctionToggle(usize, usize),
    /// A blown junction box (#328): F fits a fuse from the hand; without one the prompt says a fuse is needed.
    JunctionFuse(usize),
    /// A locker, box or crate: F opens its window (or closes it while open). `by` is the player
    /// who has it open, if it is not the walker itself: the prompt greys out and F does nothing.
    Container { rack: item_core::RackId, by: Option<item_core::PlayerId> },
    /// F with a case in the hands next to the free restraint: put it in.
    Secure(Entity),
    /// F on the secured case: take it out.
    Release(Entity),
    /// The home-run desk's one action (accept, or next after a payout).
    Desk(DeskAction),
    /// F at the receiver's use spot: hand in what rests in the bay.
    Receiver,
    /// A `Usable` (lever, button, handle).
    Use(Entity),
}

#[derive(Resource, Default, Debug)]
pub struct Interaction {
    pub target: Option<Target>,
    /// What the HUD shows, e.g. "[F] sit". Empty when there is nothing to do.
    pub prompt: String,
    /// What F does there, for the prompt's look (blocked is drawn dashed with an amber line).
    pub kind: display_core::hud::PromptKind,
    pub view: PromptView,
    /// The target's place in the world, if it has one: the prompt hangs 16 px above it on screen.
    pub at: Option<DVec3>,
    /// A display's two bottom corners in the world, if the target is one: its prompt goes under them.
    pub edge: Option<[DVec3; 2]>,
    pub used: Vec<Target>,
}

/// Short label of the first keyboard key bound to a tap ("F").
pub fn key_label(bindings: &Bindings, t: Tap) -> String {
    bindings
        .taps
        .iter()
        .filter(|(x, _)| *x == t)
        .flat_map(|(_, ks)| ks.iter())
        .find_map(|i| if let Input::Key(k) = i { Some(format!("{k:?}")) } else { None })
        .map(|k| match k.as_str() {
            // Punctuation keys print as their symbol, not their KeyCode name ("[Equal]" in the map footer).
            "Equal" => "=".into(),
            "Minus" => "-".into(),
            "Period" => ".".into(),
            "Comma" => ",".into(),
            "Slash" => "/".into(),
            "Semicolon" => ";".into(),
            "Quote" => "'".into(),
            "BracketLeft" => "[".into(),
            "BracketRight" => "]".into(),
            "Backslash" => "\\".into(),
            "Backquote" => "`".into(),
            _ => k.trim_start_matches("Key").trim_start_matches("Digit").to_string(),
        })
        .unwrap_or_else(|| "?".into())
}

pub fn key_cap(bindings: &Bindings, t: Tap) -> String {
    match key_label(bindings, t).as_str() {
        "Escape" => "ESC".into(),
        k => k.to_uppercase(),
    }
}

/// "  [key] verb" for a tap, or nothing when the tap has no key (`Tap::KEYLESS`).
pub fn key_hint(bindings: &Bindings, t: Tap, verb: &str) -> String {
    match key_label(bindings, t).as_str() {
        "?" => String::new(),
        k => format!("  [{k}] {verb}"),
    }
}

/// Whether a loose item's kind is the suit (worn in its own place, never collected into the bar).
fn is_suit_def(items: &Items, def: &str) -> bool {
    items.defs.get(def).is_some_and(|d| d.tags.iter().any(|t| t == item_core::SUIT_TAG))
}

fn hands_free(items: &Items, crates: &Query<(Entity, &Crate), Without<LooseItem>>, table: &Crates, e: Entity) -> bool {
    crates.get(e).is_ok_and(|(_, c)| items.client.view.may_carry(&items.defs, table.0.sizes[c.size].hands))
}

fn verb(t: &Target, size: &str, case: Option<&str>) -> String {
    let thing = |s: &str| case.map_or_else(|| format!("the {s} crate"), |c| format!("the {}", c.to_lowercase()));
    match t {
        Target::Seat => "sit".into(),
        Target::SeatLocked | Target::SeatTaken => "sit".into(),
        Target::StandUp => "stand up".into(),
        Target::Crate(_, Reach::Hands) => format!("pick up {}", thing(size)),
        Target::Crate(_, Reach::Tool) => format!("pull {} (grab tool)", thing(size)),
        Target::Drop(_) => format!("set {} down", thing(size)),
        Target::Counter(_) => "talk to ".into(),
        Target::Accept(_) => "take the job: ".into(),
        Target::Panel(_) => "use ".into(),
        Target::LeavePanel(_) => "leave ".into(),
        Target::Item(_) => "pick up ".into(),
        Target::Rack(_) => "swap at the rack".into(),
        Target::ReactorPart(_) => "use the reactor part".into(),
        Target::JunctionToggle(..) => "switch ".into(),
        Target::FabButton => "push ".into(),
        Target::DispatchLever => "pull ".into(),
        Target::JunctionFuse(_) => "fit fuse ".into(),
        Target::Container { .. } => "open ".into(),
        Target::AirlockLocked => "locked".into(),
        Target::Secure(_) => "secure the case".into(),
        Target::Release(_) => "release the case".into(),
        Target::Desk(DeskAction::Next) => "Next job".into(),
        Target::Desk(_) => "Accept".into(),
        Target::Receiver => "hand in the cases".into(),
        Target::Use(_) => "use".into(),
        Target::Door { open } | Target::BridgeDoor { open } | Target::EquipDoor { open } | Target::AirlockDoor { open } => if *open { "close ".into() } else { "open ".into() },
    }
}

/// True when ship or ground geometry hides the whole crate from the eye: the straight lines to its
/// centre (short of its nearest extent) and to its eight corners (pulled a fifth towards the
/// centre, stopping 5 cm short) are all blocked. The centre line alone refused a case whose upper
/// half showed plainly over the stair rail: no prompt, F did nothing (#380).
fn hidden_behind_hull(spatial: &SpatialQuery, eye: DVec3, centre: DVec3, rot: DQuat, half: DVec3) -> bool {
    let filter = SpatialQueryFilter::from_mask([crate::Layer::World, crate::Layer::Ship]);
    let blocked = |to: DVec3, clear: f64| {
        let Ok(dir) = Dir3::new((to - eye).as_vec3()) else { return false };
        clear > 0.0 && spatial.cast_ray(eye, dir, clear as f32, false, &filter).is_some()
    };
    if !blocked(centre, eye.distance(centre) - half.max_element()) {
        return false;
    }
    let corner = |i: u32| DVec3::new(if i & 1 == 0 { -1.0 } else { 1.0 }, if i & 2 == 0 { -1.0 } else { 1.0 }, if i & 4 == 0 { -1.0 } else { 1.0 });
    (0..8).map(|i| centre + rot * (corner(i) * half * 0.8)).all(|p| blocked(p, eye.distance(p) - 0.05))
}

#[allow(clippy::too_many_arguments)]
pub fn interaction(
    mut commands: Commands,
    mut actions: ResMut<Actions>,
    bindings: Res<Bindings>,
    tuning: Res<crate::tuning::Tuning>,
    table: Res<Crates>,
    mut inter: ResMut<Interaction>,
    mut grab: ResMut<Grab>,
    mut players: Query<&mut Player>,
    mut ships: Query<(Entity, &mut Ship, &Position, &Rotation, Option<&Helm>, Option<&HelmExit>)>,
    floors: Query<(&ChildOf, &Position, &Rotation, &ColliderTransform), With<CabinFloor>>,
    remotes: Query<(&Position, &Rotation), With<crate::ship::RemoteShip>>,
    crates: Query<(Entity, &Crate), Without<LooseItem>>,
    mut gp: ResMut<crate::gameplay::Gameplay>,
    (mut active, displays, spatial, restraints, case_q, salvage, mut secure_out, flow, mut flow_out, usables, mut use_out): (ResMut<ActiveDisplay>, Query<(Entity, &DisplayPanel, Option<&Aboard>), Without<crate::displays::ReadOnly>>, SpatialQuery, Query<&ShipRestraint>, Query<(Option<&CaseLook>, Has<Secured>, Has<crate::crate_net::RemoteHeld>)>, Query<(), With<crate::home_run::flow::Salvage>>, MessageWriter<SecureRequest>, Option<Res<Flow>>, MessageWriter<FlowRequest>, Query<(Entity, &Usable)>, MessageWriter<UseRequest>),
    (time, mut items, loose, door, doors, bridge_door, bridge_doors, rails): (Res<Time>, ResMut<Items>, Query<(Entity, &Crate, &LooseItem)>, Option<Res<EngineDoor>>, Query<&Position, With<Slab>>, Option<Res<BridgeDoor>>, Query<&BridgeSlab>, Query<&ShipRails>),
    (boxes, supply, airlock_doors, equip_door, equip_doors, mut cw, mut ui, specs, reactor_rooms, junction_rooms, fab_machines, tubs, dispatch_machines): (Query<(&DevBox, &Position)>, Option<Res<crate::dev_area::fire::extinguisher::Supply>>, Query<(&crate::dev_area::hull::airlock::AirlockSlab, &Position)>, Option<Res<EquipDoor>>, Query<&Position, With<EquipSlab>>, ResMut<crate::container_window::ContainerWindow>, ResMut<crate::items::InventoryUi>, Res<crate::container_window::ContainerSpecs>, Query<(&crate::dev_area::engineering::reactor_room::ReactorRoom, &crate::controls_kit::Machine)>, Query<&crate::dev_area::engineering::junction_boxes::JunctionRoom>, Query<&crate::dev_area::fabricator::FabMachine>, Res<crate::ore_tub::TubSpots>, Query<&crate::dev_area::dispatch::DispatchMachine>),
) {
    let Ok(mut pl) = players.single_mut() else { return };
    let Some((ship_e, sp, sr, helm)) = ships.iter().next().map(|(e, _, p, r, h, _)| (e, *p, *r, helm_of(h))) else { return };
    // #369: the trial helm checks a clear stand spot every tick while seated; None keeps `helm.stand`.
    let exit = ships.get(ship_e).ok().and_then(|(.., x)| x.cloned());
    let exit_refused = exit.as_ref().and_then(|x| x.spot.clone()).and_then(|r| r.err());
    let frame = cabin_frame(ship_e, (&sp, &sr), &floors);
    let cfg = &tuning.grab;
    if grab.held.is_some_and(|h| crates.get(h.crate_e).is_err()) {
        grab.held = None;
    }
    let size_of = |e: Entity| crates.get(e).map(|(_, c)| table.0.sizes[c.size].name.clone()).unwrap_or_default();

    // In another player's cabin only loose items are offered yet; the cabin is that ship's.
    let own_frame = match pl.ship {
        None => true,
        Some(e) => e == ship_e,
    };
    let cabin = match pl.ship {
        Some(e) if e != ship_e => remotes.get(e).map_or(frame, |(p, r)| cabin_frame(e, (p, r), &floors)),
        _ => frame,
    };
    let frame_of = |c: &Crate| match c.ship {
        Some(e) if e != ship_e => remotes.get(e).map_or(frame, |(p, r)| cabin_frame(e, (p, r), &floors)),
        _ => frame,
    };
    let on_foot = pl.ship.is_none() && !pl.seated && !pl.fly;
    let here = pl.world_pos(Frame::IDENTITY);
    if gp.panel.as_ref().is_some_and(|p| !on_foot || gp.counter_at(here).as_ref() != Some(&p.giver)) {
        gp.close_counter();
    }
    if on_foot && gp.panel.is_some() {
        if actions.take_tap(Tap::Decline) {
            gp.close_counter();
        } else if actions.take_tap(Tap::NextOffer) {
            if let Some(p) = gp.panel.as_mut() {
                p.page += 1;
            }
        }
    }
    // The restraint: where the actor stands (ship-local) and what F would do with a held case.
    let in_own_cabin = pl.ship == Some(ship_e);
    let actor_local = if in_own_cabin { pl.w.pos } else { DVec3::splat(f64::INFINITY) };
    let verdict_held = grab.held.and_then(|h| {
        let r = restraints.iter().next()?;
        case_q.get(h.crate_e).ok()?.0?;
        let (_, c) = crates.get(h.crate_e).ok()?;
        let clear = restraint::pose_clear(&r.def, h.crate_e, ship_e, in_own_cabin.then_some(pl.w.pos), crates.iter());
        Some(restraint::secure_verdict(r, ship_e, h.crate_e, c, true, actor_local, clear))
    });
    let release_err = restraints.iter().next().and_then(|r| restraint::release_verdict(r, actor_local).err());
    let is_secured = |e: Entity| case_q.get(e).is_ok_and(|(_, s, _)| s);
    // Deck rails (#382): what F would do with a set-down case (secure where it rests) or a secured
    // one (release), by the pure rules.
    let rails = rails.get(ship_e).ok();
    let walker_local = in_own_cabin.then_some(pl.w.pos);
    let rail_secure = |e: Entity| {
        let r = rails?;
        case_q.get(e).ok()?.0?;
        let (_, c) = crates.get(e).ok()?;
        Some(restraint::rail_verdict(r, ship_e, e, c, grab.held.is_some_and(|h| h.crate_e == e) || case_q.get(e).is_ok_and(|(.., remote)| remote), actor_local, walker_local, crates.iter()))
    };
    let rail_release_err = |e: Entity| rails.zip(crates.get(e).ok()).and_then(|(r, (_, c))| restraint::rail_release_verdict(r, e, c, actor_local).err());
    let crate_or_release = |e: Entity, r: Reach| {
        if is_secured(e) {
            Target::Release(e)
        } else if matches!(rail_secure(e), Some(Ok(_))) {
            Target::Secure(e)
        } else {
            Target::Crate(e, r)
        }
    };
    let panel_offer = if on_foot && grab.held.is_none() { gp.panel_offer() } else { None };
    // A container stands in a box, or is an ore tub that stands (#327): a carried one has no place to open at.
    let container_pos = |rack: item_core::RackId| specs.get(rack).and_then(|s| boxes.iter().find(|(b, _)| b.id == s.box_id)).map(|(_, p)| p.0).or_else(|| tubs.standing(rack));
    // The home-run desk and receiver: one F where the crew stands at them, ahead of whatever
    // the view happens to rest on.
    // A case on the ground that the crew looks at within reach of the hands wins over the receiver, so a case left near the intake can be taken up again.
    let aiming_at_case = on_foot && grab.held.is_none() && own_frame && {
        let eye = pl.world_pos(Frame::IDENTITY) + pl.world_up(Frame::IDENTITY) * EYE_HEIGHT;
        let look = pl.world_look(Frame::IDENTITY);
        let half = cfg.cone_half_angle_deg.to_radians();
        crates.iter().any(|(e, c)| case_q.get(e).is_ok_and(|(l, ..)| l.is_some()) && in_cone(eye, look, crate_world(c, &frame).0, half, cfg.hand_range + c.body.half.max_element()).is_some())
    };
    let flow_target = flow.as_deref().filter(|_| on_foot && grab.held.is_none()).and_then(|f| {
        let just_sold = gp.clock() < f.sale_until && !f.bay.job && matches!(f.receiver(), Some(display_core::home_run::ReceiverView::Idle));
        if !just_sold && !aiming_at_case && f.receiver_at.is_some_and(|r| here.distance(r) <= RECEIVER_REACH) {
            Some(Target::Receiver)
        } else {
            f.desk_at.filter(|d| here.distance(*d) <= DESK_REACH).map(|_| Target::Desk(f.desk.clone()))
        }
    });
    let target = if let Some(rack) = cw.rack {
        // The window is open: F closes it, wherever the walker looks.
        Some(Target::Container { rack, by: None })
    } else if let Some(e) = active.using() {
        Some(Target::LeavePanel(e))
    } else if let Some(job) = panel_offer {
        Some(Target::Accept(job))
    } else if let Some(t) = flow_target {
        Some(t)
    } else if pl.seated {
        Some(Target::StandUp)
    } else if let Some(h) = grab.held {
        Some(if matches!(verdict_held, Some(Ok(_))) { Target::Secure(h.crate_e) } else { Target::Drop(h.crate_e) })
    } else if pl.fly {
        None
    } else {
        let f = if pl.ship.is_some() { cabin } else { Frame::IDENTITY };
        let eye = pl.world_pos(f) + pl.world_up(f) * EYE_HEIGHT;
        let look = pl.world_look(f);
        let half = cfg.cone_half_angle_deg.to_radians();
        let mut best: Option<(f64, Entity, Reach)> = None;
        let mut panel_pick = None;
        let mut item_target = None;
        let mut item_angle = None;
        // An ore tub is opened with F and carried with its own key: it is no crate target here.
        for (e, c) in crates.iter().filter(|(e, _)| own_frame && !tubs.is_tub(*e)) {
            let (centre, rot) = crate_world(c, &frame);
            let Some(dist) = in_cone(eye, look, centre, half, cfg.tool_max_range) else { continue };
            // Neither hands nor the tool reach through a wall or a closed door (#372 finding).
            if hidden_behind_hull(&spatial, eye, centre, rot, c.body.half) {
                continue;
            }
            let angle = (centre - eye).angle_between(look);
            let reach = if dist - c.body.half.max_element() <= cfg.hand_range { Reach::Hands } else { Reach::Tool };
            // The grab tool is parked (#307): beyond the hands a crate is not offered for a pull. A
            // secured case's release and a rail lock are no pull: they keep their own reach rules.
            if reach == Reach::Tool && !cfg.tool_enabled && matches!(crate_or_release(e, reach), Target::Crate(..)) {
                continue;
            }
            if best.is_none_or(|(a, ..)| angle < a) {
                best = Some((angle, e, reach));
            }
        }
        // A loose item in reach of the hands, nearest the view's centre; it wins over a crate
        // nearer the edge of the view.
        let item_pick = loose
            .iter()
            .filter(|(_, _, li)| crate::items::visible(&items, li))
            .filter_map(|(e, c, _)| {
                let (centre, rot) = crate_world(c, &frame_of(c));
                in_cone(eye, look, centre, half, cfg.hand_range).filter(|_| !hidden_behind_hull(&spatial, eye, centre, rot, c.body.half)).map(|_| ((centre - eye).angle_between(look), e))
            })
            .min_by(|a, b| a.0.total_cmp(&b.0));
        if let Some((a, e)) = item_pick
            && best.is_none_or(|(c, ..)| a <= c)
        {
            best = None;
            item_target = Some(e);
            item_angle = Some(a);
        }
        let at_seat = pl.ship == Some(ship_e) && pl.w.pos.distance(helm.seat_point()) < SEAT_RANGE;
        // A display: looked at straight (the view ray meets its quad) or inside the cone, in reach,
        // from the front. The nearer to the view's centre wins against a crate.
        let panel = own_frame.then(|| {
            displays
                .iter()
                .filter_map(|(e, d, aboard)| crate::displays::eye_for(&pl, aboard).map(|(eye, look)| (e, d, eye, look)))
                .filter(|(_, d, eye, _)| (*eye - d.centre).dot(d.rot * DVec3::Z) > 0.0)
                .filter_map(|(e, d, eye, look)| match display_core::ray_to_panel(eye, look, d.centre, d.rot, d.size_m) {
                    Some(h) if h.distance <= USE_RANGE => Some((0.0, e)),
                    _ => in_cone(eye, look, d.centre, half, USE_RANGE).map(|_| ((d.centre - eye).angle_between(look), e)),
                })
                .min_by(|a, b| a.0.total_cmp(&b.0))
        }).flatten();
        if let Some((a, e)) = panel
            && best.is_none_or(|(c, ..)| a <= c)
            && item_angle.is_none_or(|i| a < i)
        {
            best = None;
            item_target = None;
            panel_pick = Some(e);
        }
        // A usable control in the view cone, nearest the view's centre.
        let usable_at = |u: &Usable| match u.ship {
            Some(e) if e == ship_e => frame.to_world(u.at),
            Some(e) => remotes.get(e).map_or(frame.to_world(u.at), |(p, r)| cabin_frame(e, (p, r), &floors).to_world(u.at)),
            None => u.at,
        };
        let use_pick = usables
            .iter()
            .filter_map(|(e, u)| {
                let at = usable_at(u);
                in_cone(eye, look, at, half, u.reach).map(|_| ((at - eye).angle_between(look), e))
            })
            .min_by(|a, b| a.0.total_cmp(&b.0));
        // Beside a cabin's screen too the one nearer the view's centre is meant.
        let screen_angle = panel.filter(|_| panel_pick.is_some() && pl.ship.is_some()).map(|(a, _)| a);
        let use_pick = use_pick.filter(|(a, _)| screen_angle.is_none_or(|p| *a <= p));
        // An item nearer the view's centre than the control is what is meant (the wrench over the
        // door's manual release). Not at the seat: there F without a control sits down.
        let use_pick = use_pick.filter(|(a, _)| at_seat || item_target.and(item_angle).is_none_or(|i| *a <= i));
        let door_pick = (pl.ship.is_none() && doors.iter().any(|p| in_cone(eye, look, p.0, half, DOOR_REACH).is_some())).then_some(Target::Door { open: door.is_some_and(|d| d.open) });
        // The bridge door is picked at its doorway (the slab's shut centre): its slab sinks 3.2 m when open, and with BD-01 gone F is the only way to shut it.
        let bridge_pick = (pl.ship.is_none() && bridge_doors.iter().any(|s| in_cone(eye, look, s.shut, half, DOOR_REACH).is_some())).then_some(Target::BridgeDoor { open: bridge_door.is_some_and(|d| d.open) });
        let equip_pick = (pl.ship.is_none() && equip_doors.iter().any(|p| in_cone(eye, look, p.0, half, DOOR_REACH).is_some())).then_some(Target::EquipDoor { open: equip_door.is_some_and(|d| d.open) });
        // The airlock's inner door is the ship's door while the airlock rests inside and no cycle runs; else it is locked.
        let airlock_pick = items.reactor.and_then(|r| {
            let near = airlock_doors.iter().any(|(s, p)| s.door == reactor_core::Door::Inner && in_cone(eye, look, p.0, half, DOOR_REACH).is_some());
            let usable = r.airlock.inside && r.airlock.cycling == item_core::wire::AirlockCycle::Idle;
            (pl.ship.is_none() && near).then_some(if usable { Target::AirlockDoor { open: r.airlock.inner_open } } else { Target::AirlockLocked })
        });
        // A part of the reactor the view points at (#316): its own ray test, nearer than a display's cone.
        let reactor_pick = (pl.ship.is_none() && own_frame).then(|| reactor_rooms.iter().find_map(|(room, m)| room.pick(m, eye, look, USE_RANGE).map(Target::ReactorPart))).flatten();
        // A toggle of a junction box the view points at (#322): its own ray test, nearer than a display's cone.
        let junction_pick = (pl.ship.is_none() && own_frame).then(|| junction_rooms.iter().find_map(|r| r.pick(eye, look, USE_RANGE).map(|k| Target::JunctionToggle(r.index, k)))).flatten();
        // The fabricator's button (#326): its own ray test, nearer than the housing's cone (which opens the hatch).
        let fab_pick = (pl.ship.is_none() && own_frame && fab_machines.iter().any(|m| m.pick_button(eye, look, USE_RANGE))).then_some(Target::FabButton);
        // The dispatch chute's lever (#334): the same, nearer than the housing's cone (which opens the hatch).
        let dispatch_pick = (pl.ship.is_none() && own_frame && dispatch_machines.iter().any(|m| m.pick_lever(eye, look, USE_RANGE))).then_some(Target::DispatchLever);
        // The body of a blown box (#328): the fuse goes in there; without a fuse the prompt tells what is missing.
        let fuse_pick = (pl.ship.is_none() && own_frame)
            .then(|| junction_rooms.iter().find(|r| r.aims(eye, look, USE_RANGE) && items.reactor.as_ref().is_some_and(|n| fuses::hint(n, r.index, fuses::holds_fuse(&items)).is_some())).map(|r| Target::JunctionFuse(r.index)))
            .flatten();
        match best {
            // A crate in reach of the hands wins over the seat; the tool's reach does not.
            Some((_, e, Reach::Hands)) => Some(crate_or_release(e, Reach::Hands)),
            _ if use_pick.is_some() => use_pick.map(|(_, e)| Target::Use(e)),
            _ if at_seat && remotes.contains(ship_e) => Some(Target::SeatTaken),
            _ if at_seat => Some(if gp.may_pilot(crate::gameplay::HOST) { Target::Seat } else { Target::SeatLocked }),
            Some((_, e, r)) => Some(crate_or_release(e, r)),
            None => {
                let rack_pick = pl.ship.is_none().then(|| supply.as_ref().and_then(|sup| boxes.iter().find_map(|(b, p)| sup.0.rack_in(&b.id).filter(|_| in_cone(eye, look, p.0, half, USE_RANGE).is_some()).map(Target::Rack)))).flatten();
                // Lockers stand side by side (#311): of the containers in the cone the one nearest the view's centre wins.
                let container_pick = pl.ship.is_none().then(|| specs.0.iter().filter_map(|s| container_pos(s.rack).filter(|p| in_cone(eye, look, *p, half, USE_RANGE).is_some()).map(|p| ((p - eye).angle_between(look), s))).min_by(|a, b| a.0.total_cmp(&b.0)).map(|(_, s)| Target::Container { rack: s.rack, by: items.client.holder(s.rack).filter(|p| *p != items.me()) })).flatten();
                reactor_pick.or(junction_pick).or(fab_pick).or(dispatch_pick).or(fuse_pick).or(item_target.map(Target::Item)).or(panel_pick.map(Target::Panel)).or(door_pick).or(bridge_pick).or(equip_pick).or(airlock_pick).or(rack_pick).or(container_pick)
            }
        }
    };
    let target = target.or_else(|| {
        let giver = (on_foot && grab.held.is_none()).then(|| gp.counter_at(here)).flatten()?;
        (!gp.offers_of(&giver).is_empty()).then_some(Target::Counter(giver))
    });
    inter.target = target.clone();
    inter.kind = match &target {
        // A suit lying about is put on; while one is worn the prompt greys out (F does nothing).
        Some(Target::Item(e)) if loose.get(*e).is_ok_and(|(_, _, li)| is_suit_def(&items, &li.def)) && items.client.view.worn.is_some() => PromptKind::Blocked,
        Some(Target::Item(_)) => PromptKind::Collect,
        Some(Target::StandUp) if exit_refused.is_some() => PromptKind::Blocked,
        Some(Target::StandUp | Target::LeavePanel(_)) => PromptKind::Leave,
        Some(Target::SeatLocked | Target::SeatTaken | Target::AirlockLocked | Target::Container { by: Some(_), .. }) => PromptKind::Blocked,
        Some(Target::JunctionFuse(_)) if !fuses::holds_fuse(&items) => PromptKind::Blocked,
        Some(Target::ReactorPart(i)) if reactor_rooms.iter().any(|(_, m)| reactor_room::describe(*i, m, holds_canister(&items)).blocked.is_some()) => PromptKind::Blocked,
        Some(Target::Release(e)) if release_err.is_some() || rail_release_err(*e).is_some() => PromptKind::Blocked,
        Some(Target::Desk(DeskAction::Running { .. } | DeskAction::None)) => PromptKind::Blocked,
        Some(Target::Receiver) if flow.as_deref().is_some_and(|f| !f.bay.job || (f.bay.valid == 0 && f.bay.rejected == 0)) => PromptKind::Blocked,
        Some(Target::Use(e)) if usables.get(*e).is_ok_and(|(_, u)| u.blocked.is_some()) => PromptKind::Blocked,
        Some(Target::Crate(e, Reach::Hands)) if !hands_free(&items, &crates, &table, *e) => PromptKind::Blocked,
        _ => PromptKind::Use,
    };
    // The dispatch and receiver screens are targets of their own (desk, bay): their prompt goes under the screen too.
    let corners = |d: &DisplayPanel| {
        let corner = |u: f64| display_core::panel_point(d.centre, d.rot, d.size_m, DVec2::new(u, 1.0));
        [corner(0.0), corner(1.0)]
    };
    let screen_of = |id| displays.iter().find(|(_, d, _)| d.id == id).map(|(_, d, _)| corners(d));
    inter.edge = match &target {
        Some(Target::Panel(e)) => displays.get(*e).ok().map(|(_, d, _)| corners(d)),
        Some(Target::Desk(_)) => screen_of(crate::home_run::port::DISPATCH_PANEL),
        Some(Target::Receiver) => screen_of(crate::home_run::relay::RECEIVER_PANEL),
        _ => None,
    };
    inter.at = match &target {
        Some(Target::Crate(e, _) | Target::Secure(e) | Target::Release(e)) => crates.get(*e).ok().map(|(_, c)| crate_world(c, &frame).0),
        Some(Target::Item(e)) => loose.get(*e).ok().map(|(_, c, _)| crate_world(c, &frame).0),
        Some(Target::Panel(e)) => displays.get(*e).ok().map(|(_, d, _)| d.centre),
        Some(Target::Seat | Target::SeatLocked | Target::SeatTaken) => Some(frame.to_world(helm.seat_point())),
        Some(Target::Use(e)) => usables.get(*e).ok().map(|(_, u)| match u.ship {
            Some(_) => frame.to_world(u.at),
            None => u.at,
        }),
        Some(Target::Door { .. }) => doors.iter().next().map(|p| p.0),
        Some(Target::BridgeDoor { .. }) => bridge_doors.iter().next().map(|s| s.shut),
        Some(Target::EquipDoor { .. }) => equip_doors.iter().next().map(|p| p.0),
        Some(Target::AirlockDoor { .. } | Target::AirlockLocked) => airlock_doors.iter().find(|(s, _)| s.door == reactor_core::Door::Inner).map(|(_, p)| p.0),
        Some(Target::ReactorPart(i)) => reactor_rooms.iter().next().map(|(room, m)| room.part_at(*i, m)),
        Some(Target::JunctionToggle(i, k)) => junction_rooms.iter().find(|r| r.index == *i).map(|r| r.toggle_at(*k)),
        Some(Target::FabButton) => fab_machines.iter().next().map(|m| m.button_at),
        Some(Target::DispatchLever) => dispatch_machines.iter().next().map(|m| m.lever_at),
        Some(Target::JunctionFuse(i)) => junction_rooms.iter().find(|r| r.index == *i).map(|r| r.toggle_at(0)),
        Some(Target::Rack(r)) => supply.as_ref().and_then(|sup| boxes.iter().find(|(b, _)| sup.0.rack_in(&b.id) == Some(*r)).map(|(_, p)| p.0)),
        Some(Target::Container { rack, .. }) => container_pos(*rack),
        _ => None,
    };
    let case_label = |e: Entity| {
        if salvage.contains(e) {
            Some("Salvage · sell at Ridge Relay")
        } else {
            case_q.get(e).ok().and_then(|(l, ..)| l).map(|l| restraint::name_of(l.kind))
        }
    };
    inter.prompt = match &target {
        None => String::new(),
        Some(t) => {
            let size = match t {
                Target::Crate(e, _) | Target::Drop(e) => size_of(*e),
                _ => String::new(),
            };
            let case = match t {
                Target::Crate(e, _) | Target::Drop(e) => case_label(*e),
                _ => None,
            };
            let mut p = format!("[{}] {}", key_label(&bindings, Tap::Interact), verb(t, &size, case));
            if let Target::Use(e) = t
                && let Ok((_, u)) = usables.get(*e)
            {
                p = format!("[{}] {} {}", key_label(&bindings, Tap::Interact), u.verb.to_lowercase(), u.name.to_lowercase());
                if let Some(b) = &u.blocked {
                    p.push_str(&format!(" ({b})"));
                }
            }
            match t {
                Target::SeatLocked => p.push_str(&format!(" ({})", gp.licence_hint())),
                Target::SeatTaken => p.push_str(&format!(" ({SEAT_TAKEN})")),
                Target::StandUp if exit_refused.is_some() => p.push_str(&format!(" ({})", exit_refused.as_deref().unwrap_or_default())),
                Target::Counter(g) => p.push_str(&gp.jobs_content.givers.get(g).map(|g| gp.text(&g.record.name)).unwrap_or_default()),
                Target::Panel(e) => p.push_str(&displays.get(*e).map(|(_, d, _)| d.name.clone()).unwrap_or_default()),
                Target::JunctionToggle(i, k) => p.push_str(&crate::dev_area::engineering::junction_boxes::describe(*i, *k, &items).name),
                Target::FabButton => p.push_str("Fabricator start"),
                Target::DispatchLever => p.push_str("Dispatch SEND lever"),
                Target::JunctionFuse(i) => p.push_str(&format!("JB-{}{}", i + 1, if fuses::holds_fuse(&items) { "" } else { "  (needs a fuse)" })),
                Target::Item(e) => {
                    if let Ok((_, _, li)) = loose.get(*e) {
                        p.push_str(&items.defs.get(&li.def).map_or(li.def.clone(), |d| d.name.clone()));
                        if li.count > 1 {
                            p.push_str(&format!(" ({})", li.count));
                        }
                        if is_suit_def(&items, &li.def) && items.client.view.worn.is_some() {
                            p.push_str("  (wearing a suit)");
                        }
                    }
                }
                Target::Crate(e, Reach::Hands) if !hands_free(&items, &crates, &table, *e) => p.push_str(" (hands full: put the item away, 1 to 8)"),
                Target::Container { rack, by } => {
                    p.push_str(&specs.get(*rack).map(|s| s.name.clone()).unwrap_or_default());
                    if let Some(by) = by {
                        p.push_str(&format!("  (in use: player {by})"));
                    }
                    if crate::ore_tub::TUB_RACKS.contains(rack) {
                        p.push_str(&key_hint(&bindings, Tap::Carry, "carry"));
                    }
                }
                Target::LeavePanel(e) => {
                    p.push_str(&displays.get(*e).map(|(_, d, _)| d.name.clone()).unwrap_or_default());
                    p.push_str(&format!("  [{}] leave", key_label(&bindings, Tap::DisplayLeave)));
                }
                Target::Accept(j) => {
                    p.push_str(&gp.offer_label(*j));
                    p.push_str(&format!(" {}{}", key_hint(&bindings, Tap::NextOffer, "next"), key_hint(&bindings, Tap::Decline, "decline")));
                }
                Target::Desk(DeskAction::Running { received, asked }) => p.push_str(&format!(" — {} (job running: {received}/{asked} received)", display_core::home_run::DISPATCH_TITLE)),
                Target::Desk(DeskAction::Next) => {}
                Target::Desk(_) => p.push_str(&format!(" — {}", display_core::home_run::DISPATCH_TITLE)),
                _ => {}
            }
            if matches!(t, Target::Drop(_)) || matches!(t, Target::Secure(_)) && grab.held.is_some() {
                p.push_str(&format!("  [{}] throw", key_label(&bindings, Tap::Throw)));
            }
            p
        }
    };

    inter.view = match &target {
        None => PromptView::default(),
        Some(t) => {
            let size = match t {
                Target::Crate(e, _) | Target::Drop(e) => size_of(*e),
                _ => String::new(),
            };
            let (drop_key, throw_key) = (key_cap(&bindings, Tap::Drop), key_cap(&bindings, Tap::Throw));
            let mut v = PromptView::default();
            let mut set = |verb: &str, name: String| {
                v.verb = verb.into();
                v.name = name;
            };
            let case_name = |e: Entity| case_label(e).unwrap_or("case").to_string();
            let mut note = (String::new(), Tone::Normal);
            match t {
                Target::Seat => set("Sit", "Pilot seat".into()),
                Target::SeatLocked => {
                    set("Sit", "Pilot seat".into());
                    note = (format!("▲ {}", gp.licence_hint()), Tone::Warn);
                }
                Target::SeatTaken => {
                    set("Sit", "Pilot seat".into());
                    note = (format!("▲ {SEAT_TAKEN}"), Tone::Warn);
                }
                Target::StandUp => {
                    set("Leave", "Pilot seat".into());
                    if let Some(r) = &exit_refused {
                        note = (format!("▲ {r}"), Tone::Warn);
                    }
                }
                Target::Crate(e, Reach::Hands) => {
                    set("Pick up", if case_q.get(*e).is_ok_and(|(l, ..)| l.is_some()) { case_name(*e) } else { format!("{size} crate") });
                    if !hands_free(&items, &crates, &table, *e) {
                        note = (format!("▲ Hands full · {drop_key} drop"), Tone::Warn);
                    } else if let Some(Err(r)) = rail_secure(*e)
                        && restraint::rail_refusal_in_spot(r)
                    {
                        // On a rail spot that cannot lock it: say why (F still picks it up).
                        note = (format!("▲ {}", restraint::rail_refusal_text(r)), Tone::Warn);
                    }
                }
                Target::Crate(e, Reach::Tool) => {
                    set("Pull", if case_q.get(*e).is_ok_and(|(l, ..)| l.is_some()) { case_name(*e) } else { format!("{size} crate") });
                    note = ("Grab tool".into(), Tone::Normal);
                }
                Target::Drop(e) => {
                    set("Set down", if case_q.get(*e).is_ok_and(|(l, ..)| l.is_some()) { case_name(*e) } else { format!("{size} crate") });
                    note = (format!("{throw_key} throw"), Tone::Normal);
                    // Held case, restraint not usable: say why (F still sets it down).
                    if let Some(Err(r)) = verdict_held
                        && !matches!(r, SecureRefusal::OutOfReach | SecureRefusal::NotInThisShip)
                    {
                        note = (format!("▲ {} · {throw_key} throw", restraint::refusal_text(r)), Tone::Warn);
                    }
                }
                Target::Secure(e) => {
                    set("Secure", case_name(*e));
                    if grab.held.is_some() {
                        note = (format!("{throw_key} throw"), Tone::Normal);
                    } else if let Some(r) = rails {
                        let spot = rail_secure(*e).and_then(|v| v.ok()).map(|a| r.bay.spots[a.spot].id.clone()).unwrap_or_default();
                        note = (format!("Rail spot {spot}"), Tone::Normal);
                    }
                }
                Target::Release(e) => {
                    set("Release", case_name(*e));
                    // A rail-secured case answers to its rail spot only; the old single clamp's
                    // reach (#371) is measured to the clamp and refused a case standing at hand.
                    let on_rail = rails.is_some_and(|r| r.bay.spot_of(e.to_bits()).is_some());
                    if if on_rail { rail_release_err(*e).is_some() } else { release_err.is_some() } {
                        // The case is in sight but the latch is out of reach: say what to do, not
                        // only why (the review shot read "Release" next to a bare refusal).
                        note = ("▲ Step closer to release".into(), Tone::Warn);
                    }
                }
                Target::FabButton => set("Push", "Fabricator start".into()),
                Target::DispatchLever => set("Pull", "Dispatch SEND lever".into()),
                Target::JunctionToggle(i, k) => {
                    let d = crate::dev_area::engineering::junction_boxes::describe(*i, *k, &items);
                    set(d.verb, d.name);
                }
                Target::JunctionFuse(i) => {
                    set("Fit fuse", format!("JB-{}", i + 1));
                    if !fuses::holds_fuse(&items) {
                        note = ("▲ Blown: needs a fuse".into(), Tone::Warn);
                    }
                }
                Target::Door { open } => set(if *open { "Close" } else { "Open" }, "Engine room door".into()),
                Target::BridgeDoor { open } => set(if *open { "Close" } else { "Open" }, "Bridge door".into()),
                Target::EquipDoor { open } => set(if *open { "Close" } else { "Open" }, "Equipment room door".into()),
                Target::AirlockDoor { open } => set(if *open { "Close" } else { "Open" }, "Airlock door".into()),
                Target::AirlockLocked => {
                    set("Locked", "Airlock door".into());
                    note = ("▲ LOCKED".into(), Tone::Warn);
                }
                Target::ReactorPart(i) => {
                    if let Some((_, m)) = reactor_rooms.iter().next() {
                        let d = reactor_room::describe(*i, m, holds_canister(&items));
                        set(d.verb, d.name.into());
                        if let Some(why) = d.blocked {
                            note = (format!("▲ {why}"), Tone::Warn);
                        }
                    }
                }
                Target::Rack(r) => {
                    // The rack's own name (r41, "Suit rack" for the airlock's), else the extinguishers'.
                    let name = supply.as_ref().and_then(|sup| sup.0.racks.iter().find(|x| x.id == *r)).and_then(|x| x.name.clone());
                    set("Swap", name.unwrap_or_else(|| "Extinguisher rack".into()))
                }
                Target::Container { rack, by } => {
                    set("Open", specs.get(*rack).map(|s| s.name.clone()).unwrap_or_default());
                    if let Some(by) = by {
                        note = (format!("IN USE · PLAYER {by}"), Tone::Warn);
                    } else if crate::ore_tub::TUB_RACKS.contains(rack) {
                        note = (format!("{} carry", key_cap(&bindings, Tap::Carry)), Tone::Normal);
                    }
                }
                Target::Use(e) => {
                    if let Ok((_, u)) = usables.get(*e) {
                        set(&u.verb, u.name.clone());
                        if let Some(b) = &u.blocked {
                            note = (format!("▲ {b}"), Tone::Warn);
                        }
                    }
                }
                Target::Desk(DeskAction::Next) => set("Next job", display_core::home_run::DISPATCH_TITLE.into()),
                Target::Desk(a) => {
                    set("Accept", display_core::home_run::DISPATCH_TITLE.into());
                    match a {
                        DeskAction::Running { received, asked } => note = (format!("▲ Job running: {received}/{asked} received"), Tone::Warn),
                        DeskAction::None => note = ("▲ No job on the board".into(), Tone::Warn),
                        _ => {}
                    }
                }
                Target::Receiver => {
                    set("Hand in", display_core::home_run::RECEIVER_TITLE.into());
                    if let Some(f) = flow.as_deref() {
                        note = if f.salvage_offer() > 0 {
                            (format!("{} ready · salvage +{}", f.bay.valid, f.salvage_offer()), Tone::Normal)
                        } else if let Some(display_core::home_run::ReceiverView::Receipt(rv)) = f.receiver().filter(|_| !f.bay.job) {
                            // The paid receipt is still on the screen: say where to go next, not that nothing runs.
                            (format!("Return to {}", rv.return_to), Tone::Normal)
                        } else if !f.bay.job {
                            ("▲ No job running".into(), Tone::Warn)
                        } else if f.bay.valid == 0 && f.bay.rejected == 0 {
                            ("▲ Nothing in the bay".into(), Tone::Warn)
                        } else if f.bay.rejected > 0 {
                            (format!("{} ready, {} refused: see the screen", f.bay.valid, f.bay.rejected), Tone::Normal)
                        } else {
                            (format!("{} ready in the bay", f.bay.valid), Tone::Normal)
                        };
                    }
                }
                Target::Counter(g) => set("Talk to", gp.jobs_content.givers.get(g).map(|g| gp.text(&g.record.name)).unwrap_or_default()),
                Target::Accept(j) => {
                    set("Take job", gp.offer_label(*j));
                    let hints: Vec<String> = [(Tap::NextOffer, "next"), (Tap::Decline, "decline")]
                        .into_iter()
                        .filter(|(t, _)| key_label(&bindings, *t) != "?")
                        .map(|(t, verb)| format!("{} {verb}", key_cap(&bindings, t)))
                        .collect();
                    note = (hints.join(" · "), Tone::Normal);
                }
                Target::Panel(e) => set("Use", displays.get(*e).map(|(_, d, _)| d.name.clone()).unwrap_or_default()),
                Target::LeavePanel(e) => {
                    set("Leave", displays.get(*e).map(|(_, d, _)| d.name.clone()).unwrap_or_default());
                    note = (format!("or {}", key_cap(&bindings, Tap::DisplayLeave)), Tone::Normal);
                }
                Target::Item(e) => {
                    if let Ok((_, _, li)) = loose.get(*e) {
                        let name = items.defs.get(&li.def).map_or(li.def.clone(), |d| d.name.clone());
                        if is_suit_def(&items, &li.def) {
                            set("Put on", name);
                            if items.client.view.worn.is_some() {
                                note = ("WEARING A SUIT".into(), Tone::Warn);
                            }
                        } else {
                            set("Collect", if li.count > 1 { format!("{name} ×{}", li.count) } else { name });
                        }
                    }
                }
            }
            v.note = note.0;
            v.note_tone = note.1;
            v
        }
    };

    // The carry key takes the ore tub in view in both hands (F opens it, #327).
    if actions.take_tap(Tap::Carry) {
        if on_foot && own_frame && grab.held.is_none() && cw.rack.is_none() {
            let f = if pl.ship.is_some() { cabin } else { Frame::IDENTITY };
            let eye = pl.world_pos(f) + pl.world_up(f) * EYE_HEIGHT;
            let look = pl.world_look(f);
            let half = cfg.cone_half_angle_deg.to_radians();
            let pick = crates
                .iter()
                .filter(|(e, _)| tubs.is_tub(*e))
                .filter_map(|(e, c)| {
                    let (centre, _) = crate_world(c, &frame);
                    let dist = in_cone(eye, look, centre, half, cfg.tool_max_range)?;
                    (dist - c.body.half.max_element() <= cfg.hand_range).then(|| ((centre - eye).angle_between(look), e))
                })
                .min_by(|a, b| a.0.total_cmp(&b.0));
            if let Some((_, e)) = pick.filter(|(_, e)| hands_free(&items, &crates, &table, *e)) {
                if let Ok((_, c)) = crates.get(e) {
                    let f = if pl.ship.is_some() { frame } else { Frame::IDENTITY };
                    let eye = pl.world_pos(f) + pl.world_up(f) * EYE_HEIGHT;
                    let fwd = f.rot * pl.w.forward;
                    grab.start(cfg, e, c, &table.0.sizes[c.size], Reach::Hands, eye, fwd, &frame);
                }
            }
        }
        return;
    }
    if !actions.take_tap(Tap::Interact) {
        return;
    }
    let Some(t) = target else { return };
    inter.used.push(t.clone());
    let (_, mut ship, ..) = ships.get_mut(ship_e).unwrap();
    match t {
        // #369: with a `HelmExit` (trial helm) the pilot stands on a checked clear spot, faces
        // the bow and no flight input is left behind; a blocked exit keeps them seated.
        Target::StandUp if exit.is_some() => match HelmExit::resolve(exit.as_ref(), &helm) {
            Ok(spot) => {
                pl.seated = false;
                ship.piloted = false; // the unpiloted ship keeps its mode and assists (hover holds it)
                ship.stick = flight_core::VirtualStick::default();
                actions.look = Vec2::ZERO;
                pl.w.pos = spot;
                let up = pl.cabin_up;
                let fwd = helm.forward - up * helm.forward.dot(up);
                if fwd.length_squared() > 1e-6 {
                    pl.w.forward = fwd.normalize();
                }
                pl.pitch = crate::starter_ship::helm::PITCH_DEG.to_radians();
                pl.w.halt();
            }
            Err(_) => {}
        },
        Target::StandUp => {
            pl.seated = false;
            ship.piloted = false; // hover assist now holds the ship
            pl.w.pos = helm.stand;
            pl.w.halt();
        }
        Target::Seat => {
            pl.seated = true;
            ship.piloted = true;
            if ship.parked {
                ship.parked = false;
                commands.entity(ship_e).insert(RigidBody::Dynamic);
            }
            if exit.is_some() {
                // #369: mouse movement from the walk does not reach the stick.
                actions.look = Vec2::ZERO;
                ship.stick = flight_core::VirtualStick::default();
            }
            pl.w.pos = helm.seat;
            pl.w.halt();
        }
        Target::Crate(e, _) if is_secured(e) => {}
        Target::Desk(_) => {
            flow_out.write(FlowRequest::Desk);
        }
        Target::Receiver => {
            flow_out.write(FlowRequest::Receiver);
        }
        Target::Use(e) => {
            if usables.get(e).is_ok_and(|(_, u)| u.blocked.is_none()) {
                use_out.write(UseRequest(e));
            }
        }
        Target::Secure(e) => {
            secure_out.write(SecureRequest::Secure(e));
        }
        Target::Release(e) => {
            secure_out.write(SecureRequest::Release(e));
        }
        Target::Crate(e, Reach::Hands) if !hands_free(&items, &crates, &table, e) => {}
        Target::Crate(e, reach) => {
            if let Ok((_, c)) = crates.get(e) {
                let f = if pl.ship.is_some() { frame } else { Frame::IDENTITY };
                let eye = pl.world_pos(f) + pl.world_up(f) * EYE_HEIGHT;
                let fwd = f.rot * pl.w.forward;
                grab.start(cfg, e, c, &table.0.sizes[c.size], reach, eye, fwd, &frame);
            }
        }
        Target::Drop(e) => {
            grab.set_down.push(e);
            grab.release();
        }
        Target::AirlockLocked => {}
        // The prompt says why; F does nothing.
        Target::SeatTaken => {}
        Target::SeatLocked => gp.notify(gameplay_core::notice::Notice::new(gameplay_core::notice::NoticeKind::Warning, "notice.licence.needed")),
        Target::Counter(g) => gp.open_counter(g),
        Target::Accept(j) => {
            gp.push_job(crate::gameplay::HOST, jobs_core::JobEvent::OfferAccepted { job: j });
            gp.close_counter();
        }
        Target::Panel(e) => *active = ActiveDisplay::Using(e),
        Target::Item(e) => {
            if let Ok((_, _, li)) = loose.get(e)
                && let Some(item) = li.id
            {
                // A suit goes on (not into the bar); while one is worn F does nothing.
                let req = if is_suit_def(&items, &li.def) { item_core::Request::CollectWear { item } } else { item_core::Request::Collect { item } };
                let _ = items.request(time.elapsed_secs_f64(), req);
            }
        }
        Target::LeavePanel(_) => *active = ActiveDisplay::Idle,
        Target::Door { .. } => items.ask_room(item_core::wire::RoomAsk::ToggleDoor),
        Target::BridgeDoor { .. } => items.ask_room(item_core::wire::RoomAsk::ToggleBridgeDoor),
        Target::EquipDoor { .. } => items.ask_room(item_core::wire::RoomAsk::ToggleEquipDoor),
        Target::AirlockDoor { .. } => items.ask_reactor(item_core::wire::ReactorAsk::Airlock(item_core::wire::AirlockAsk::ToggleInner)),
        Target::Container { rack, by: None } => {
            let now = time.elapsed_secs_f64();
            if cw.rack == Some(rack) {
                cw.close(now, &mut items, &mut ui);
            } else {
                cw.open(now, rack, &mut items, &mut ui);
            }
        }
        Target::Container { by: Some(_), .. } => {}
        Target::ReactorPart(i) => reactor_room::press(i, &mut items, time.elapsed_secs_f64()),
        Target::JunctionToggle(i, k) => crate::dev_area::engineering::junction_boxes::press(i, k, &mut items),
        Target::FabButton => items.ask_fab(item_core::wire::FabAsk::Push),
        Target::DispatchLever => items.ask_dispatch(item_core::wire::DispatchAsk::Send),
        Target::JunctionFuse(i) => fuses::press(i, &mut items, time.elapsed_secs_f64()),
        Target::Rack(rack) => {
            let slot = items.client.view.selected;
            let _ = items.request(time.elapsed_secs_f64(), item_core::Request::Swap { slot, rack });
        }
    }
}
