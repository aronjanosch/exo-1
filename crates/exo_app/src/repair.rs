//! Repair at the machine: the wrench or the screwdriver in hand, a timing ring around the
//! reticle. No repair screen.
//! - Values: `content/gameplay/repair/repair.json` (`device_core::minigame::Tuning`, strict loader).
//!   TODO(initiator): starting values.
use crate::precision::Wide;
use crate::controls::{Actions, Controls, Tap};
use crate::crew_trial::pump::{trial_aim, PumpAim};
use crate::crew_trial::{CrewPoses, CrewTrial, Denied, StationId, TrialStations};
use crate::dev_area::{layout::{walker_place, Place, JUNCTION_BOX, REACTOR}, hull::breach::{BREACH_IDS, BREACH_OUT_IDS}};
use crate::dev_area::DevArea;
use crate::env::PlanetRes;
use crate::dev_area::ship::{route, ReactorCounts, ReactorSim};
use crate::dev_area::DevBox;
use crate::displays::ActiveDisplay;
use crate::health::HealthState;
use crate::items::{Items, NetOut, Role};
use crate::walker::{Player, EYE_HEIGHT};
use avian3d::prelude::{Position, Rotation};
use bevy::math::{DVec2, DVec3};
use bevy::prelude::*;
use device_core::minigame::{hurt_of, may_rise, minigame_on, ray_hits_box, Hurt, Machine, Press, Session, Tuning};
use device_core::pump_trial::{attempt_step, AttemptInput, Stop};
use device_core::{skill_gain, Condition, DeviceEvent, Tool, REPAIR_SKILL_GAIN};
use health_core::skills::{Skill, START_SKILL};
use item_core::wire::{PartNews, ReactorNews, RepairAsk, RepairDevice, RepairTool, HULL_SECTIONS};
use item_core::PlayerId;
use reactor_core::hull::{Side, SECTION_CENTRES};
use reactor_core::{EngineRoom, RoomEvent, Source};
use walker_core::Frame;

pub const REPAIR_PATH: &str = "repair/repair.json";

#[derive(Resource, Clone, Copy, Debug)]
pub struct RepairConfig(pub Tuning);

/// Parses and checks the values file. Every error names the field.
pub fn load_tuning(files: &[content_core::File]) -> Result<Tuning, Vec<String>> {
    let Some(f) = files.iter().find(|f| f.path == REPAIR_PATH) else { return Err(vec![format!("{REPAIR_PATH}: missing")]) };
    let t: Tuning = content_core::parse_strict(REPAIR_PATH, &f.text).map_err(|m| vec![m])?;
    let mut e = Vec::new();
    let mut need = |ok: bool, field: &str, rule: &str| {
        if !ok {
            e.push(format!("{REPAIR_PATH}: {field}: {rule}"));
        }
    };
    need((0.0..=100.0).contains(&t.skill), "skill", "must be 0..100");
    need((0.0..=1.0).contains(&t.hit_share) && (0.0..=1.0).contains(&t.miss_share), "hit_share", "miss_share and hit_share must be 0..1");
    need(t.pointer_deg_s > 0.0 && t.boost > 0.0, "pointer_deg_s", "pointer_deg_s and boost must be > 0");
    need(t.zones_max >= 1, "zones_max", "must be at least 1");
    need(t.zone_deg > 0.0 && t.zone_deg < 360.0, "zone_deg", "must be 0 < zone_deg < 360");
    need(t.zone_life_s > 0.0 && t.respawn_s >= 0.0, "zone_life_s", "zone_life_s must be > 0, respawn_s >= 0");
    need((0.0..180.0).contains(&t.spawn_min_deg), "spawn_min_deg", "must be 0..180");
    need(t.reach_m > 0.0 && t.walk_away_m > 0.0 && t.flash_s >= 0.0, "reach_m", "reach_m and walk_away_m must be > 0, flash_s >= 0");
    need((0.0..=1.0).contains(&t.minigame_below), "minigame_below", "must be 0..1");
    need(t.shock_burn >= 0.0 && t.hot_burn >= 0.0, "shock_burn", "shock_burn and hot_burn must be >= 0");
    need(t.shock_stun_s >= 0.0 && t.knock_stun_s >= 0.0 && t.hurt_flash_s >= 0.0, "shock_stun_s", "the stuns and hurt_flash_s must be >= 0");
    if e.is_empty() { Ok(t) } else { Err(e) }
}

pub fn tool_for(device: RepairDevice) -> RepairTool {
    match device {
        RepairDevice::Reactor | RepairDevice::CoolantPump | RepairDevice::OxygenGenerator | RepairDevice::HullBreach => RepairTool::Wrench,
        RepairDevice::JunctionBox(_) => RepairTool::Screwdriver,
    }
}

pub fn machine_of(device: RepairDevice) -> Machine {
    match device {
        RepairDevice::JunctionBox(_) => Machine::Electrical,
        RepairDevice::Reactor => Machine::Hot,
        RepairDevice::CoolantPump | RepairDevice::OxygenGenerator | RepairDevice::HullBreach => Machine::Mechanical,
    }
}

pub(crate) fn tool_of_effect(effect: &str) -> Option<RepairTool> {
    match effect {
        "repair_mechanical" => Some(RepairTool::Wrench),
        "repair_electrical" => Some(RepairTool::Screwdriver),
        _ => None,
    }
}

fn device_of(id: &str) -> Option<RepairDevice> {
    match id {
        REACTOR => Some(RepairDevice::Reactor),
        id if JUNCTION_BOX.contains(&id) => JUNCTION_BOX.iter().position(|b| *b == id).map(RepairDevice::JunctionBox),
        id if BREACH_IDS.contains(&id) || BREACH_OUT_IDS.contains(&id) => Some(RepairDevice::HullBreach),
        _ => None,
    }
}

/// A machine's condition. The breach has none: its damage is `Breach` (see `fraction_of`), and
/// the minigame and the hurt rules never see it (its hold is not a press).
fn condition(room: &EngineRoom, d: RepairDevice) -> Option<&Condition> {
    match d {
        RepairDevice::Reactor => Some(room.reactor().condition()),
        RepairDevice::CoolantPump => Some(room.pump().condition()),
        RepairDevice::JunctionBox(i) => Some(room.junction(i).condition()),
        RepairDevice::OxygenGenerator => Some(room.oxygen_generator().condition()),
        RepairDevice::HullBreach => None,
    }
}

fn condition_mut(room: &mut EngineRoom, d: RepairDevice) -> Option<&mut Condition> {
    match d {
        RepairDevice::Reactor => Some(room.reactor_mut().condition_mut()),
        RepairDevice::CoolantPump => Some(room.pump_mut().condition_mut()),
        RepairDevice::JunctionBox(i) => Some(room.junction_mut(i).condition_mut()),
        RepairDevice::OxygenGenerator => Some(room.oxygen_generator_mut().condition_mut()),
        RepairDevice::HullBreach => None,
    }
}

/// The breach's share from the sections' damages (r40): 1 when every section is sound, else 1 minus
/// the most damaged one. The session ends when the walls are whole.
pub fn breach_share(damages: &[f64]) -> f64 {
    1.0 - damages.iter().fold(0.0_f64, |m, &d| m.max(d))
}

/// The share of full (1 sound, 0 broken or the breach's whole damage) of any repairable device.
fn fraction_of(room: &EngineRoom, d: RepairDevice) -> f64 {
    match d {
        RepairDevice::HullBreach => {
            let damages: [f64; HULL_SECTIONS] = std::array::from_fn(|i| room.hull().damage(i));
            breach_share(&damages)
        }
        _ => condition(room, d).map_or(1.0, |c| c.fraction()),
    }
}

fn source_of(d: RepairDevice) -> Option<Source> {
    match d {
        RepairDevice::Reactor => Some(Source::Reactor),
        RepairDevice::CoolantPump => Some(Source::Pump),
        RepairDevice::JunctionBox(i) => Some(Source::Junction(i)),
        RepairDevice::OxygenGenerator => Some(Source::OxygenGenerator),
        RepairDevice::HullBreach => None,
    }
}

fn tool_speed(t: RepairTool) -> Tool {
    match t {
        RepairTool::Wrench => Tool::WRENCH,
        RepairTool::Screwdriver => Tool::SCREWDRIVER,
    }
}

/// The box is blown (#328): a repair is refused until a fuse is fitted.
fn blown(r: Option<&ReactorNews>, d: RepairDevice) -> bool {
    matches!(d, RepairDevice::JunctionBox(i) if r.is_some_and(|r| r.junction_blown[i]))
}

fn part_of(r: &ReactorNews, d: RepairDevice) -> PartNews {
    match d {
        RepairDevice::Reactor => r.reactor,
        RepairDevice::CoolantPump => r.pump,
        RepairDevice::JunctionBox(i) => r.junctions[i],
        RepairDevice::OxygenGenerator => r.oxygen_generator,
        RepairDevice::HullBreach => PartNews { share: breach_share(&r.breaches), working: true },
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct HostSession {
    pub player: PlayerId,
    pub device: RepairDevice,
    pub tool: RepairTool,
    pub hits: u32,
    /// The session began on a broken machine: no rise before its hits.
    pub gated: bool,
    /// The breach's hold is on (`RepairAsk::Hold`): the wall mends while it is.
    pub holding: bool,
    /// The wall section the wrench is aimed at (`RepairAsk::Aim`, r40): the hold mends the damaged
    /// section nearest it.
    pub section: usize,
    /// The machine needed repair when the session began: its finish gives the mechanical skill (#254).
    pub gains: bool,
    /// The hold is from outside the wall (`RepairAsk::Outside`, r43): it mends to 0; from inside it
    /// stops at the patch line.
    pub outside: bool,
}

#[derive(Resource, Default, Debug)]
pub struct RepairSessions {
    pub sessions: Vec<HostSession>,
    pub hits: u32,
    pub misses: u32,
    /// Repairs taken to full so far: one per finished session, never two for one.
    pub completed: u32,
    /// The crew trial's generation each session began in (only while the trial runs).
    pub generations: Vec<(PlayerId, u32)>,
}

impl RepairSessions {
    pub fn of_mut(&mut self, player: PlayerId) -> Option<&mut HostSession> {
        self.sessions.iter_mut().find(|h| h.player == player)
    }

    /// The player left: their session ends (a disconnect, `health` and `fire` do the same for
    /// their body and spray).
    pub fn forget(&mut self, player: PlayerId) {
        self.sessions.retain(|h| h.player != player);
        self.generations.retain(|g| g.0 != player);
    }
}

/// The screen's edge flash and the sound read it (`repair_hud`, `audio_slice`).
#[derive(Resource, Default, Clone, Copy, Debug, PartialEq)]
pub struct RepairHurt {
    pub machine: Option<Machine>,
    pub at: Option<f64>,
}

/// The crew trial's resources, read together. The trial runs when `CrewTrial` exists; outside it
/// every repair rule is the one of the dev area.
#[derive(bevy::ecs::system::SystemParam)]
pub struct TrialRes<'w> {
    trial: Option<Res<'w, CrewTrial>>,
    stations: Option<Res<'w, TrialStations>>,
    poses: Option<Res<'w, CrewPoses>>,
}

impl TrialRes<'_> {
    pub fn running(&self) -> bool {
        self.trial.is_some()
    }

    pub fn generation(&self) -> u32 {
        self.trial.as_ref().map_or(0, |t| t.generation)
    }

    pub fn ship(&self) -> Option<Entity> {
        self.stations.as_ref().and_then(|s| s.ship)
    }

    pub fn pump(&self) -> Option<(DVec3, f64)> {
        self.stations.as_ref().and_then(|s| s.station(StationId::Pump))
    }

    /// The host's check for one actor at the pump: aboard, within reach, from the host's own poses.
    /// A trial without stations or poses refuses everyone.
    pub fn authorize_pump(&self, slot: PlayerId) -> Result<(), Denied> {
        match (&self.stations, &self.poses) {
            (Some(s), Some(p)) => s.authorize(p, slot, StationId::Pump),
            _ => Err(Denied::NotAboard),
        }
    }
}

/// The tool in the hand of `player` as the host has it (the client's view is only a prediction).
pub(crate) fn host_tool(items: &Items, player: PlayerId) -> Option<RepairTool> {
    let inv = items.host.inventory(player);
    inv.slot(inv.selected).and_then(|s| items.defs.of(s)).and_then(|d| d.use_effect.as_deref()).and_then(tool_of_effect)
}

pub struct Play {
    pub device: RepairDevice,
    pub slot: usize,
    pub start: DVec3,
    pub session: Session,
    /// The session began on a broken machine: the pips show the hits it needs.
    pub gated: bool,
    pub flash: Option<(Press, f64)>,
    /// Seconds left of the stun after a miss: the controls are frozen, the ring keeps running.
    pub stun: f64,
    /// The aimed wall section as sent (`RepairAsk::Aim`), so only a change is sent.
    pub aim: Option<u8>,
    /// The breach's hold as sent (`RepairAsk::Hold`), so only a change is sent.
    pub holding: bool,
    /// The side as sent (`RepairAsk::Outside`), so only a change is sent.
    pub outside: bool,
}

#[derive(Resource, Default)]
pub struct RepairPlay(pub Option<Play>);

pub fn plugin(app: &mut App) {
    let files = crate::content_files("gameplay");
    let tuning = load_tuning(&files).unwrap_or_else(|e| panic!("repair: {e:?}"));
    app.insert_resource(RepairConfig(tuning)).init_resource::<RepairSessions>().init_resource::<RepairPlay>().init_resource::<RepairHurt>();
    app.add_systems(
        FixedUpdate,
        (repair_client, repair_host)
            .chain()
            .after(crate::scenario::run_script)
            .after(crate::items_net::items_net_in)
            .before(crate::health::use_input)
            .before(crate::displays::use_display)
            .in_set(crate::phases::Fx::Input),
    );
}

/// The wall section whose patch the wrench is aimed at (r40), if any.
fn aimed_section(eye: DVec3, look: DVec3, machines: &Query<(&DevBox, &Position, &Rotation)>, reach: f64) -> Option<usize> {
    let dir = look.normalize_or_zero();
    machines.iter().find_map(|(b, p, r)| {
        let id: &str = &b.id;
        let i = BREACH_IDS.iter().position(|&x| x == id).or_else(|| BREACH_OUT_IDS.iter().position(|&x| x == id))?;
        let inv = r.0.wide().inverse();
        let o = inv * (eye - p.0);
        let v = inv * dir;
        ray_hits_box(o.to_array(), v.to_array(), (b.size * 0.5).to_array(), reach).then_some(i)
    })
}

pub(crate) fn aimed(eye: DVec3, look: DVec3, machines: &Query<(&DevBox, &Position, &Rotation)>, reach: f64) -> Option<RepairDevice> {
    let dir = look.normalize_or_zero();
    machines.iter().find_map(|(b, p, r)| {
        let d = device_of(&b.id)?;
        let inv = r.0.wide().inverse();
        let o = inv * (eye - p.0);
        let v = inv * dir;
        ray_hits_box(o.to_array(), v.to_array(), (b.size * 0.5).to_array(), reach).then_some(d)
    })
}

#[allow(clippy::too_many_arguments)]
fn repair_client(time: Res<Time>, mut controls: ResMut<Controls>, mut actions: ResMut<Actions>, mut items: ResMut<Items>, cfg: Res<RepairConfig>, active: Res<ActiveDisplay>, mut play: ResMut<RepairPlay>, mut hurt: ResMut<RepairHurt>, players: Query<&Player>, machines: Query<(&DevBox, &Position, &Rotation)>, area: Option<Res<DevArea>>, planet: Res<PlanetRes>, trial: TrialRes, frames: Query<(&Position, &Rotation)>, aim_out: Option<ResMut<PumpAim>>) {
    let t = cfg.0;
    let dt = time.delta_secs_f64();
    let Ok(pl) = players.single() else {
        play.0 = None;
        return;
    };
    let host_done = std::mem::take(&mut items.repair_done);
    // In the trial the pump is a ship-local station of the trial ship: the aim and the distances
    // are taken in that ship's frame, so they hold while it moves and turns. Otherwise the dev
    // area's boxes in the world frame, as before.
    let eye = pl.w.pos + pl.up * EYE_HEIGHT;
    let (device, here, aboard) = if trial.running() {
        let frame = trial.ship().and_then(|e| frames.get(e).ok()).map_or(Frame::IDENTITY, |(p, r)| crate::walker::ship_frame(p, r));
        let a = trial.pump().map(|(at, _)| trial_aim(pl, frame, at, t.reach_m)).unwrap_or_default();
        if let Some(mut out) = aim_out {
            *out = a;
        }
        (a.aimed.then_some(RepairDevice::CoolantPump), a.eye, pl.ship.is_none() || pl.ship == trial.ship())
    } else {
        (aimed(eye, pl.world_look(Frame::IDENTITY), &machines, t.reach_m), pl.w.pos, pl.ship.is_none())
    };
    let slot = items.client.view.selected;
    let tool = items.client.view.slot(slot).and_then(|s| items.defs.of(s)).and_then(|d| d.use_effect.as_deref()).and_then(tool_of_effect);
    // The snapshot is the client's view of the condition; without one, nothing can be repaired.
    let part = |d: RepairDevice| items.reactor.as_ref().map(|r| part_of(r, d));
    let on_foot = aboard && !pl.seated && !pl.fly && active.using().is_none() && !controls.free_cursor;
    match play.0.take() {
        None => {
            let Some(d) = device else { return };
            // A blown box waits for its fuse (#328): the repair does not start.
            let usable = tool == Some(tool_for(d)) && part(d).is_some_and(|p| p.share < 1.0) && !blown(items.reactor.as_ref(), d);
            if !controls.click || !on_foot || !usable {
                return;
            }
            // The LMB is the repair's: the bandage hold and the use do not see it.
            controls.click = false;
            let gated = part(d).is_some_and(|p| !p.working);
            items.repair_done = false;
            items.ask_repair(RepairAsk::Start { device: d, tool: tool_for(d) });
            let seed = (time.elapsed_secs_f64() * 1e6) as u64 ^ 0x299;
            play.0 = Some(Play { device: d, slot, start: here, session: Session::new(t, seed), gated, flash: None, stun: 0.0, holding: false, aim: None, outside: false });
        }
        Some(mut p) => {
            // The key is taken here so that F ends the session and does nothing else.
            let key = actions.take_tap(Tap::Interact);
            let done = part(p.device).is_none_or(|x| x.share >= 1.0);
            if host_done {
                return;
            }
            // The trial's repair is a hold: letting go of the button ends the attempt.
            let released = trial.running() && !controls.primary_held;
            let ended = key || done || released || blown(items.reactor.as_ref(), p.device) || !on_foot || slot != p.slot || device != Some(p.device) || here.distance(p.start) > t.walk_away_m;
            if ended {
                items.ask_repair(RepairAsk::Stop);
                return;
            }
            let fraction = part(p.device).map_or(1.0, |x| x.share);
            // Stunned: the controls are frozen (no LMB, no walk, no look); the ring still turns.
            let stunned = p.stun > 0.0;
            p.stun = (p.stun - dt).max(0.0);
            if stunned {
                controls.click = false;
                actions.move_dir = DVec3::ZERO;
                actions.look = Vec2::ZERO;
                actions.turn = DVec2::ZERO;
                actions.roll = 0.0;
                actions.jump = false;
            }
            if p.device == RepairDevice::HullBreach {
                // The breach has no ring and no hurt: the wrench is held on it while LMB is. The aim is
                // sent before the hold when the hold starts, and again whenever it moves to another section.
                // The side (r43) is the engine room (inside) or the outside room; a hold from the corridor
                // or the airlock mends nothing.
                controls.click = false;
                let side = area.as_deref().and_then(|a| walker_place(a, &planet, pl.w.pos)).and_then(|place| match place {
                    Place::Engine => Some(false),
                    Place::Outside => Some(true),
                    Place::Corridor | Place::Equipment | Place::Airlock | Place::Bridge => None,
                });
                let on = controls.primary_held && side.is_some();
                let section = aimed_section(eye, pl.world_look(Frame::IDENTITY), &machines, t.reach_m).map(|i| i as u8);
                if let Some(i) = section
                    && on
                    && section != p.aim
                {
                    p.aim = Some(i);
                    items.ask_repair(RepairAsk::Aim(i));
                }
                if let Some(outside) = side
                    && on
                    && outside != p.outside
                {
                    p.outside = outside;
                    items.ask_repair(RepairAsk::Outside(outside));
                }
                if on != p.holding {
                    p.holding = on;
                    items.ask_repair(RepairAsk::Hold(on));
                }
            } else if controls.click {
                controls.click = false;
                // With the minigame off (half or more condition) LMB does nothing here.
                if let Some(press) = p.session.press(fraction) {
                    items.ask_repair(match press {
                        Press::Hit => RepairAsk::Hit,
                        Press::Miss => RepairAsk::Miss,
                    });
                    p.flash = Some((press, 0.0));
                    // The miss hurts here at once (the feel needs no latency); the host burns the body.
                    let h = hurt_of(machine_of(p.device), press, &t);
                    if h != Hurt::default() {
                        p.stun = p.stun.max(h.stun_s);
                        hurt.machine = Some(machine_of(p.device));
                        hurt.at = Some(time.elapsed_secs_f64());
                    }
                }
            }
            p.session.step(dt, controls.secondary_held, fraction);
            p.flash = p.flash.and_then(|(k, age)| (age + dt < t.flash_s).then_some((k, age + dt)));
            play.0 = Some(p);
        }
    }
}

fn refuse(items: &mut Items, player: PlayerId) {
    if player == items.me() {
        items.repair_done = true;
    } else {
        items.net_out.push(NetOut::RepairRefused { to: player });
    }
}

fn repair_host(time: Res<Time>, mut items: ResMut<Items>, cfg: Res<RepairConfig>, sim: Option<ResMut<ReactorSim>>, mut sessions: ResMut<RepairSessions>, counts: Option<ResMut<ReactorCounts>>, mut health: Option<ResMut<HealthState>>, trial: TrialRes) {
    let asks = std::mem::take(&mut items.repair_asks);
    if items.role == Role::Client {
        return;
    }
    let Some(mut sim) = sim else { return };
    let Some(mut counts) = counts else { return };
    let t = cfg.0;
    for (player, a) in asks {
        match a {
            RepairAsk::Start { device, tool } => {
                // The tool must be the machine's, the machine must need it, and no one else may work on it.
                let busy = sessions.sessions.iter().any(|h| h.device == device && h.player != player);
                let needs_fuse = matches!(device, RepairDevice::JunctionBox(i) if sim.room.junction(i).repair_allowed().is_err());
                // In the trial only the pump is repaired, by someone aboard and within reach who has
                // the wrench in hand on the host's books (the ask's own claim of a tool is not enough).
                let trial_ok = !trial.running() || (device == RepairDevice::CoolantPump && trial.authorize_pump(player).is_ok() && host_tool(&items, player) == Some(RepairTool::Wrench));
                if tool != tool_for(device) || busy || needs_fuse || !trial_ok || fraction_of(&sim.room, device) >= 1.0 {
                    refuse(&mut items, player);
                    continue;
                }
                sessions.generations.retain(|g| g.0 != player);
                if trial.running() {
                    sessions.generations.push((player, trial.generation()));
                }
                let gated = condition(&sim.room, device).is_some_and(|c| !c.functioning());
                let gains = condition(&sim.room, device).is_some_and(|c| c.needs_repair());
                sessions.sessions.retain(|h| h.player != player);
                sessions.sessions.push(HostSession { player, device, tool, hits: 0, gated, holding: false, section: 0, gains, outside: false });
            }
            RepairAsk::Hit => {
                let Some(h) = sessions.of_mut(player) else { continue };
                let d = h.device;
                let Some(c) = condition_mut(&mut sim.room, d) else { continue };
                if !minigame_on(c.fraction(), &t) {
                    continue;
                }
                let e = c.restore(t.hit_share * c.tuning().max);
                h.hits += 1;
                sessions.hits += 1;
                emit(&mut counts, d, e);
            }
            RepairAsk::Miss => {
                let Some(h) = sessions.of_mut(player) else { continue };
                let d = h.device;
                let Some(c) = condition_mut(&mut sim.room, d) else { continue };
                if !minigame_on(c.fraction(), &t) {
                    continue;
                }
                let e = c.damage(t.miss_share * c.tuning().max);
                sessions.misses += 1;
                emit(&mut counts, d, e);
                // The miss burns the repairer's body by what the machine does (the host's part).
                let burn = hurt_of(machine_of(d), Press::Miss, &t).burn;
                if let Some(st) = health.as_deref_mut()
                    && let Some(b) = st.bodies.get_mut(&player)
                {
                    b.health.add(&st.tuning, "burn", burn);
                }
            }
            RepairAsk::Stop => sessions.forget(player),
            RepairAsk::Hold(on) => {
                if let Some(h) = sessions.of_mut(player)
                    && h.device == RepairDevice::HullBreach
                {
                    h.holding = on;
                }
            }
            RepairAsk::Aim(i) => {
                if let Some(h) = sessions.of_mut(player)
                    && h.device == RepairDevice::HullBreach
                {
                    h.section = (i as usize).min(SECTION_CENTRES.len() - 1);
                }
            }
            RepairAsk::Outside(outside) => {
                if let Some(h) = sessions.of_mut(player)
                    && h.device == RepairDevice::HullBreach
                {
                    h.outside = outside;
                }
            }
        }
    }
    let dt = time.delta_secs_f64();
    if trial.running() {
        // Throughout the attempt, not only at its start: a retry, a step out of reach, a lost
        // wrench or a disconnect ends it, and the actor is told so (their hold ends).
        let mut ended = Vec::new();
        for h in &sessions.sessions {
            let generation = sessions.generations.iter().find(|g| g.0 == h.player).map(|g| g.1);
            let input = AttemptInput {
                generation_current: generation == Some(trial.generation()),
                in_reach: h.device == RepairDevice::CoolantPump && trial.authorize_pump(h.player).is_ok(),
                holds_tool: host_tool(&items, h.player) == Some(h.tool),
                holding: true,
                share: fraction_of(&sim.room, h.device),
            };
            if let Some(stop) = attempt_step(&input)
                && stop != Stop::Done
            {
                ended.push(h.player);
            }
        }
        for player in ended {
            sessions.forget(player);
            refuse(&mut items, player);
        }
    }
    let mut full: Vec<HostSession> = Vec::new();
    for h in sessions.sessions.clone() {
        if h.device == RepairDevice::HullBreach {
            // The hold mends the damaged section nearest the one aimed at, at the pump's fix speed
            // (`EngineRoom::mend_section`), from the side the player holds on (r43).
            if h.holding
                && let Some(i) = sim.room.hull().nearest_damaged(SECTION_CENTRES[h.section])
            {
                sim.room.mend_section(i, dt, if h.outside { Side::Outside } else { Side::Inside });
            }
        } else {
            // A broken machine waits for its hits; otherwise the rise runs at the session's tool's repair time.
            // A box that broke during the session is blown again: no rise until the fuse is in (#328).
            let blown = matches!(h.device, RepairDevice::JunctionBox(i) if sim.room.junction(i).blown());
            if !blown
                && may_rise(h.gated, h.hits, fraction_of(&sim.room, h.device), &t)
                && let Some(c) = condition_mut(&mut sim.room, h.device)
            {
                // The repairer's mechanical skill sets the rise (#254); the start level before any record.
                let skill = health.as_deref().map_or(START_SKILL, |st| st.skills.of(h.player).mechanical);
                let e = c.repair_rise(dt, skill, tool_speed(h.tool));
                emit(&mut counts, h.device, e);
            }
        }
        if fraction_of(&sim.room, h.device) >= 1.0 {
            full.push(h);
        }
    }
    sessions.sessions.retain(|h| !full.iter().any(|f| f.player == h.player));
    sessions.generations.retain(|g| !full.iter().any(|f| f.player == g.0));
    sessions.completed += full.len() as u32;
    for h in full {
        let player = h.player;
        if h.gains
            && let Some(st) = health.as_deref_mut()
        {
            let gain = skill_gain(REPAIR_SKILL_GAIN, st.skills.of(player).mechanical);
            st.skills.gain(player, Skill::Mechanical, gain);
        }
        if player == items.me() {
            items.repair_done = true;
        } else {
            items.net_out.push(NetOut::RepairDone { to: player });
        }
    }
}

fn emit(counts: &mut ReactorCounts, d: RepairDevice, e: Option<DeviceEvent>) {
    if let (Some(event), Some(source)) = (e, source_of(d)) {
        route(RoomEvent::Device { source, event }, counts);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn unknown_fields_and_bad_values_are_named() {
        let good = include_str!("../../../content/gameplay/repair/repair.json");
        let typo = good.replacen("\"zones_max\"", "\"zone_max\"", 1);
        let e = load_tuning(&[content_core::File { path: REPAIR_PATH.into(), text: typo }]).unwrap_err();
        assert!(e[0].contains(REPAIR_PATH) && e[0].contains("zone_max"), "{e:?}");
        let bad = good.replacen("\"zones_max\": 2", "\"zones_max\": 0", 1);
        let e = load_tuning(&[content_core::File { path: REPAIR_PATH.into(), text: bad }]).unwrap_err();
        assert!(e.iter().any(|m| m.contains("zones_max")), "{e:?}");
        assert!(load_tuning(&[]).unwrap_err()[0].contains("missing"));
    }

    #[test]
    fn a_player_who_left_loses_only_their_session() {
        let h = |player| HostSession { player, device: RepairDevice::Reactor, tool: RepairTool::Wrench, hits: 0, gated: false, holding: false, section: 0, gains: false, outside: false };
        let mut s = RepairSessions { sessions: vec![h(2), h(3)], ..Default::default() };
        s.forget(2);
        assert_eq!(s.sessions.iter().map(|h| h.player).collect::<Vec<_>>(), vec![3]);
    }
}
