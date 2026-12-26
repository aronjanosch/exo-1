//! Junction box 1 in the hold of the running Rustbucket (#395): the blows of `box_blows` damage it,
//! the engines' load heats it, the engine switch on it takes the load off, the wrench repairs it.
//! The rule is `reactor_core::box_damage`. The host owns the box; a guest asks and shows the host's
//! state (`box_wire`). Nothing here draws, sounds or burns: that hangs on `BoxChanged`.
use super::machines::ShipMachines;
use super::shared::is_guest;
use super::StarterShip;
use crate::controls::{Bindings, Controls, Tap};
use crate::crew_trial::pump::{aim_in_frame, eye_and_look, AimBox};
use crate::crew_trial::TrialPower;
use crate::displays::ActiveDisplay;
use crate::grab::Grab;
use crate::interact::{Interaction, Target, Usable, UseRequest};
use crate::items::{Items, Role};
use crate::items_net::ShipLink;
use crate::net_live::Net;
use crate::phases::Fx;
use crate::repair::{host_tool, tool_of_effect, RepairConfig};
use crate::ship::Ship;
use crate::walker::{cabin_frame, CabinFloor, Player, EYE_HEIGHT};
use avian3d::prelude::*;
use bevy::ecs::system::SystemParam;
use bevy::math::DVec3;
use bevy::prelude::*;
use device_core::operate::{reach_margin, reaches};
use display_core::hud::{PromptKind, PromptView};
pub use item_core::box_wire::BoxEventKind;
use item_core::box_wire::{BoxAsk, BoxNews, BoxState};
use item_core::wire::{self, RepairTool, ToClient, ToHost};
use reactor_core::box_damage::{BoxEvent, JunctionDamage, Reminder};
use walker_core::Frame;

const BOX: &str = "junction_box_1";
/// Reach of the switch from the eye (m), as the reactor's controls.
const SWITCH_REACH: f64 = 2.2;
/// F is a switch's only with the look this close to it (m, half edge): whoever looks at the box
/// to repair it must not take the engines' power in flight.
const SWITCH_AIM_M: f64 = 0.2;
/// While heat or repair moves the guests hear of it this often (s).
const NEWS_EVERY_S: f64 = 0.1;
/// Our own values (`content/tuning/junction_box_repair.json`); the rule's are `BoxTuning`.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct RepairTuning {
    /// Seconds for a whole repair from condition 0.
    pub repair_s: f64,
    /// Share of the engines' power with the box's switch off.
    pub switch_off_share: f64,
}

impl RepairTuning {
    pub fn from_json(text: &str) -> Result<RepairTuning, String> {
        // By hand: the app has no serde of its own.
        let mut v: std::collections::BTreeMap<String, f64> = content_core::parse_strict("junction_box_repair.json", text)?;
        let mut take = |k: &str| v.remove(k).ok_or_else(|| format!("junction_box_repair.json: missing field {k}"));
        let t = RepairTuning { repair_s: take("repair_s")?, switch_off_share: take("switch_off_share")? };
        if let Some(k) = v.keys().next() {
            return Err(format!("junction_box_repair.json: unknown field {k}"));
        }
        if !(t.repair_s > 0.0 && t.repair_s.is_finite() && (0.0..=1.0).contains(&t.switch_off_share)) {
            return Err("junction_box_repair.json: repair_s must be positive, switch_off_share 0..1".into());
        }
        Ok(t)
    }
}

/// What this process knows of the box, the same on host and guest.
#[derive(Resource, Debug)]
pub struct JunctionBox {
    /// 1 whole .. 0.
    pub condition: f64,
    /// 0 cool .. 1 burning.
    pub heat: f64,
    /// It has burned once: the soot stays.
    pub burnt: bool,
    /// The engine switch on the box.
    pub engines_on: bool,
    /// The cabin power's switch beside it. Off, the cabin is dark and the batteries have more for the lift.
    pub cabin_on: bool,
    /// The player who repairs it now.
    pub repairer: Option<u32>,
    pass: f64,
    /// The real thing; a guest's stands still.
    sim: JunctionDamage,
    reminder: Reminder,
    /// Host: what the guests heard last, and when.
    told: Option<(BoxState, f64)>,
}

impl Default for JunctionBox {
    fn default() -> Self {
        JunctionBox { condition: 1.0, heat: 0.0, burnt: false, engines_on: true, cabin_on: true, repairer: None, pass: 1.0, sim: JunctionDamage::default(), reminder: Reminder::default(), told: None }
    }
}

impl JunctionBox {
    /// Host and alone: flames at the box take `share` of its condition. The guests hear it with the
    /// next state; on a guest it does nothing lasting.
    pub fn burn(&mut self, share: f64) {
        self.sim.burn(share);
        self.condition = self.sim.condition();
    }

    /// Host and alone, each tick: whether flames stand at the box. They keep it hot.
    pub fn flames(&mut self, on: bool, t: &reactor_core::box_damage::BoxTuning) {
        self.sim.flames(on, t);
        (self.heat, self.burnt) = (self.sim.heat(), self.sim.burnt());
    }

    fn state(&self) -> BoxState {
        BoxState { condition: self.condition, heat: self.heat, burnt: self.burnt, engines_on: self.engines_on, cabin_on: self.cabin_on, repairer: self.repairer, pass: self.pass }
    }
}

/// Share of the engines' power that gets through the box, for the thrust: exactly 1.0 for a whole
/// box with its switch on.
#[derive(Resource, Clone, Copy, Debug, PartialEq)]
pub struct BoxPass(pub f64);

/// Something happened to the box, told once on every side.
#[derive(Message, Clone, Copy, Debug, PartialEq)]
pub struct BoxChanged {
    pub event: BoxEventKind,
    /// Ship frame: where the case struck, else the box.
    pub at: DVec3,
}

/// A switch on the box: F asks for the other state.
#[derive(Component, Clone, Copy, Debug, PartialEq, Eq)]
pub enum BoxSwitch {
    Engines,
    Cabin,
}

impl BoxSwitch {
    const ALL: [BoxSwitch; 2] = [BoxSwitch::Engines, BoxSwitch::Cabin];

    fn anchor(self) -> &'static str {
        match self {
            BoxSwitch::Engines => "junction_box_1_toggle_1",
            BoxSwitch::Cabin => "junction_box_1_toggle_2",
        }
    }

    fn on(self, b: &JunctionBox) -> bool {
        match self {
            BoxSwitch::Engines => b.engines_on,
            BoxSwitch::Cabin => b.cabin_on,
        }
    }
}

/// This player's wrench on the box.
#[derive(Resource, Default)]
struct Hold {
    on: bool,
    /// Host or alone: the own asks, for the same check as a guest's.
    asks: Vec<BoxAsk>,
}

/// The box and this walker, both in the ship frame.
#[derive(SystemParam)]
struct BoxAim<'w, 's> {
    trial: Res<'w, StarterShip>,
    ships: Query<'w, 's, (Entity, &'static Position, &'static Rotation), With<Ship>>,
    floors: Query<'w, 's, (&'static ChildOf, &'static Position, &'static Rotation, &'static ColliderTransform), With<CabinFloor>>,
    players: Query<'w, 's, &'static Player>,
}

impl BoxAim<'_, '_> {
    fn frame(&self) -> Option<(Entity, Frame)> {
        let (e, p, r) = self.ships.iter().next()?;
        Some((e, cabin_frame(e, (p, r), &self.floors)))
    }

    /// Centre and full size.
    fn part(&self) -> Option<(DVec3, DVec3)> {
        self.trial.geo.boxes.iter().find(|b| b.name == BOX).map(|b| (b.centre, b.size))
    }

    /// The hold side of the bulkhead: nothing works through the wall from behind.
    fn in_front(&self, eye: DVec3) -> bool {
        self.part().is_some_and(|(c, _)| (eye - c).dot(self.trial.geo.anchor(BOX).forward) > 0.0)
    }

    /// The own eye.
    fn eye(&self) -> Option<DVec3> {
        let (_, frame) = self.frame()?;
        Some(frame.to_local(eye_and_look(self.players.single().ok()?, frame).0))
    }

    /// The own look rests on the box within `reach`: its centre in the world.
    fn aimed(&self, reach: f64) -> Option<DVec3> {
        let (centre, size) = self.part()?;
        self.rests_on(centre, size, reach)
    }

    fn on_switch(&self, switch: BoxSwitch) -> bool {
        self.rests_on(self.trial.geo.anchor(switch.anchor()).at, DVec3::splat(SWITCH_AIM_M * 2.0), SWITCH_REACH).is_some()
    }

    fn rests_on(&self, centre: DVec3, size: DVec3, reach: f64) -> Option<DVec3> {
        let (ship, frame) = self.frame()?;
        let pl = self.players.single().ok()?;
        if pl.seated || pl.fly || pl.ship.is_some_and(|e| e != ship) {
            return None;
        }
        let (eye, look) = eye_and_look(pl, frame);
        let a = aim_in_frame(eye, look, frame, centre, &AimBox { offset: DVec3::ZERO, half: (size * 0.5).to_array() }, reach);
        (a.aimed && self.in_front(a.eye)).then(|| frame.to_world(centre))
    }
}

pub fn plugin(app: &mut App) {
    app.init_resource::<JunctionBox>().init_resource::<Hold>().insert_resource(BoxPass(1.0));
    app.add_message::<BoxChanged>();
    app.add_systems(PostStartup, spawn);
    app.add_systems(
        FixedUpdate,
        (guest_news, step, wrench, host_asks)
            .chain()
            .after(crate::scenario::run_script)
            .after(crate::items_net::items_net_in)
            .before(crate::health::use_input)
            .before(crate::displays::use_display)
            .in_set(Fx::Input),
    );
    app.add_systems(FixedUpdate, (use_switch, show_switch, prompt, tell).chain().after(crate::interact::interaction).before(crate::walker::walker_step).in_set(Fx::Walker));
}

fn spawn(mut commands: Commands, trial: Res<StarterShip>) {
    let Some(ship) = trial.ship else { return };
    commands.entity(ship).with_children(|c| {
        for switch in BoxSwitch::ALL {
            let at = trial.geo.anchor(switch.anchor()).at;
            // `show_switch` writes the words.
            let usable = Usable { verb: String::new(), name: String::new(), at, ship: Some(ship), reach: 0.0, blocked: None };
            c.spawn((Transform::from_translation(at.as_vec3()), Visibility::default(), usable, switch, Name::new(format!("junction_box:{switch:?}"))));
        }
    });
}

/// Guest: the host's state replaces its own.
fn guest_news(net: Option<Res<Net>>, link: Option<ResMut<ShipLink>>, mut state: ResMut<JunctionBox>, mut hold: ResMut<Hold>, mut changed: MessageWriter<BoxChanged>, mut gp: ResMut<crate::gameplay::Gameplay>) {
    if !is_guest(net.as_deref()) {
        return;
    }
    let Some(mut link) = link else { return };
    for news in std::mem::take(&mut link.box_news) {
        match news {
            BoxNews::State(s) => {
                (state.condition, state.heat, state.burnt) = (s.condition, s.heat, s.burnt);
                (state.engines_on, state.cabin_on, state.repairer, state.pass) = (s.engines_on, s.cabin_on, s.repairer, s.pass);
            }
            BoxNews::Happened { what, at } => {
                changed.write(BoxChanged { event: what, at: DVec3::from_array(at) });
            }
            BoxNews::Refused => {
                hold.on = false;
                super::mechanisms::toast(&mut gp, "starter_ship.junction_box", "Junction box: the host refused".into());
            }
        }
    }
}

/// Host and alone: one tick of the box under what the engines draw through it.
#[allow(clippy::too_many_arguments)]
fn step(time: Res<Time>, tuning: Res<crate::tuning::Tuning>, net: Option<Res<Net>>, power: Res<TrialPower>, machines: Res<ShipMachines>, trial: Res<StarterShip>, mut blows: MessageReader<super::box_blows::BoxBlow>, mut state: ResMut<JunctionBox>, mut changed: MessageWriter<BoxChanged>) {
    if is_guest(net.as_deref()) {
        blows.clear();
        return;
    }
    let t = &tuning.junction_box;
    let here = trial.geo.anchor(BOX).at;
    let centre = trial.geo.boxes.iter().find(|b| b.name == BOX).map_or(here, |b| b.centre);
    let mut happened = |e: BoxEvent, at: DVec3, sim: &JunctionDamage| {
        let event = match e {
            BoxEvent::Damaged => BoxEventKind::Damaged,
            BoxEvent::Smoking => BoxEventKind::Smoking,
            BoxEvent::Ignite => BoxEventKind::Ignited,
        };
        println!("starter_ship: junction box {event:?} (condition {:.2}, heat {:.2}, passes {:.2})", sim.condition(), sim.heat(), sim.passes(t));
        changed.write(BoxChanged { event, at });
    };
    for b in blows.read() {
        if let Some(e) = state.sim.take(b.blow, t) {
            happened(e, b.at, &state.sim);
        }
    }
    // The box's own share is left out: a damaged box must not slow its own heating.
    let load = if state.engines_on { power.effort * machines.reactor.thrust } else { 0.0 };
    if let Some(e) = state.sim.step(time.delta_secs_f64(), load, t) {
        happened(e, centre, &state.sim);
    }
    let sim = state.sim;
    if state.reminder.step(time.delta_secs_f64(), &sim, crate::effects::noise(time.elapsed().as_nanos() as u64), t) {
        changed.write(BoxChanged { event: BoxEventKind::Sparked, at: centre });
    }
    (state.condition, state.heat, state.burnt) = (state.sim.condition(), state.sim.heat(), state.sim.burnt());
}

/// The own left button on the box: a hold with the wrench, asked like any crewmate's.
#[allow(clippy::too_many_arguments)]
fn wrench(mut controls: ResMut<Controls>, items: Res<Items>, cfg: Res<RepairConfig>, active: Res<ActiveDisplay>, grab: Res<Grab>, aim: BoxAim, state: Res<JunctionBox>, mut hold: ResMut<Hold>, mut net: Option<ResMut<Net>>) {
    let can = state.condition < 1.0
        && state.repairer.is_none_or(|r| r == items.me())
        && holds_wrench(&items)
        && !controls.free_cursor
        && active.using().is_none()
        && grab.held.is_none()
        && aim.aimed(cfg.0.reach_m).is_some();
    let ask = if !hold.on {
        if !(can && controls.click) {
            return;
        }
        BoxAsk::Start
    } else if can && controls.primary_held {
        controls.click = false;
        return;
    } else {
        BoxAsk::Stop
    };
    // The button is the repair's: nothing else sees the click.
    controls.click = false;
    hold.on = ask == BoxAsk::Start;
    send(&mut net, &mut hold, ask);
}

fn send(net: &mut Option<ResMut<Net>>, hold: &mut Hold, ask: BoxAsk) {
    match net.as_deref_mut().filter(|n| is_guest(Some(n))) {
        Some(net) => {
            net.send_reliable(None, &wire::encode(&ToHost::Box(ask)));
        }
        None => hold.asks.push(ask),
    }
}

fn holds_wrench(items: &Items) -> bool {
    let v = &items.client.view;
    v.slot(v.selected).and_then(|s| items.defs.of(s)).and_then(|d| d.use_effect.as_deref()).and_then(tool_of_effect) == Some(RepairTool::Wrench)
}

/// Host and alone: decide the asks by where the host itself sees the asker and what is in their
/// hand on its books, and run the repair.
#[allow(clippy::too_many_arguments)]
fn host_asks(time: Res<Time>, tuning: Res<crate::tuning::Tuning>, cfg: Res<RepairConfig>, items: Res<Items>, aim: BoxAim, net: Option<ResMut<Net>>, link: Option<ResMut<ShipLink>>, mut state: ResMut<JunctionBox>, mut hold: ResMut<Hold>, mut changed: MessageWriter<BoxChanged>) {
    if items.role == Role::Client || is_guest(net.as_deref()) {
        return;
    }
    let mut net = net.filter(|n| n.cfg.host);
    let me = items.me();
    let mut asks: Vec<(u32, BoxAsk)> = hold.asks.drain(..).map(|a| (me, a)).collect();
    if let Some(mut link) = link {
        asks.append(&mut link.box_asks);
    }
    let Some(((_, frame), (centre, size))) = aim.frame().zip(aim.part()) else { return };
    let switch_at = |s: BoxSwitch| aim.trial.geo.anchor(s.anchor()).at;
    // The asker's eye in the ship frame and how old that is.
    let eye_of = |slot: u32, net: Option<&Net>| {
        if slot == me {
            return (aim.eye(), 0.0);
        }
        let pose = net.and_then(|n| n.walker_pose_of(slot));
        let eye = pose.map(|p| {
            let at = p.pos + p.up * EYE_HEIGHT;
            if p.aboard { at } else { frame.to_local(at) }
        });
        (eye, pose.map_or(f64::INFINITY, |p| p.age_s))
    };
    let near = |slot: u32, at: DVec3, reach: f64, net: Option<&Net>| {
        let (eye, age_s) = eye_of(slot, net);
        eye.is_some_and(|e| aim.in_front(e)) && reaches(eye.map(|e| e.to_array()), age_s, at.to_array(), reach + reach_margin(age_s, tuning.walker.walk_speed)).is_ok()
    };
    // From the eye to the centre of a box whose side is within reach.
    let box_reach = cfg.0.reach_m + size.length() * 0.5;
    let may_repair = |slot: u32, net: Option<&Net>| host_tool(&items, slot) == Some(RepairTool::Wrench) && near(slot, centre, box_reach, net);
    let mut refused = Vec::new();
    for (slot, ask) in asks {
        match ask {
            BoxAsk::Start => {
                if state.sim.condition() < 1.0 && state.repairer.is_none_or(|r| r == slot) && may_repair(slot, net.as_deref()) {
                    state.repairer = Some(slot);
                } else {
                    refused.push(slot);
                }
            }
            BoxAsk::Stop => {
                if state.repairer == Some(slot) {
                    state.repairer = None;
                }
            }
            BoxAsk::Switch { on } => {
                if near(slot, switch_at(BoxSwitch::Engines), SWITCH_REACH, net.as_deref()) {
                    if state.engines_on != on {
                        println!("starter_ship: slot {slot}: engines {} at the junction box", if on { "on" } else { "off" });
                        state.engines_on = on;
                    }
                } else {
                    refused.push(slot);
                }
            }
            BoxAsk::Cabin { on } => {
                if near(slot, switch_at(BoxSwitch::Cabin), SWITCH_REACH, net.as_deref()) {
                    if state.cabin_on != on {
                        println!("starter_ship: slot {slot}: cabin power {} at the junction box", if on { "on" } else { "off" });
                        state.cabin_on = on;
                    }
                } else {
                    refused.push(slot);
                }
            }
        }
    }
    if let Some(slot) = state.repairer {
        if !may_repair(slot, net.as_deref()) {
            state.repairer = None;
            refused.push(slot);
        } else {
            state.sim.repair(time.delta_secs_f64() / tuning.junction_box_repair.repair_s);
            state.condition = state.sim.condition();
            if state.condition >= 1.0 {
                state.repairer = None;
                println!("starter_ship: junction box repaired by slot {slot}");
                changed.write(BoxChanged { event: BoxEventKind::Repaired, at: centre });
            }
        }
    }
    for slot in refused {
        if slot == me {
            hold.on = false;
        } else if let Some(net) = net.as_deref_mut() {
            net.send_reliable(Some(slot), &wire::encode(&ToClient::Box(BoxNews::Refused)));
        }
    }
}

fn use_switch(mut uses: MessageReader<UseRequest>, switches: Query<&BoxSwitch>, state: Res<JunctionBox>, mut hold: ResMut<Hold>, mut net: Option<ResMut<Net>>) {
    for UseRequest(e) in uses.read() {
        let ask = match switches.get(*e) {
            Ok(BoxSwitch::Engines) => BoxAsk::Switch { on: !state.engines_on },
            Ok(BoxSwitch::Cabin) => BoxAsk::Cabin { on: !state.cabin_on },
            Err(_) => continue,
        };
        send(&mut net, &mut hold, ask);
    }
}

/// The switches' words, and F on one only with the look on it, never through the wall. The host's own ask is decided in
/// `host_asks` of the next tick.
fn show_switch(state: Res<JunctionBox>, machines: Res<ShipMachines>, aim: BoxAim, mut switches: Query<(&BoxSwitch, &mut Usable)>) {
    for (switch, mut u) in &mut switches {
        let reach = if aim.on_switch(*switch) { SWITCH_REACH } else { 0.0 };
        let verb = if switch.on(&state) { "Switch off" } else { "Switch on" };
        let name = match switch {
            BoxSwitch::Engines => "Engines",
            // What it is good for, when it is.
            BoxSwitch::Cabin if machines.mains == super::machines::Mains::Off && state.cabin_on => "Cabin power: more lift",
            BoxSwitch::Cabin => "Cabin power",
        };
        if u.verb != verb || u.name != name || u.reach != reach {
            u.verb = verb.into();
            u.name = name.into();
            u.reach = reach;
        }
    }
}

/// Looking at a damaged box: what the left button does, or what is missing. Beside the switch's
/// prompt when F would hit that.
#[allow(clippy::too_many_arguments)]
fn prompt(mut inter: ResMut<Interaction>, items: Res<Items>, cfg: Res<RepairConfig>, bindings: Res<Bindings>, active: Res<ActiveDisplay>, grab: Res<Grab>, state: Res<JunctionBox>, aim: BoxAim, switches: Query<&BoxSwitch>) {
    if state.condition >= 1.0 || active.using().is_some() || grab.held.is_some() {
        return;
    }
    let at_switch = match inter.target {
        Some(Target::Use(e)) => switches.get(e).ok(),
        _ => None,
    };
    if !(at_switch.is_some() || inter.target.is_none()) {
        return;
    }
    let Some(at) = aim.aimed(cfg.0.reach_m) else { return };
    let (text, blocked) = if !holds_wrench(&items) {
        ("repair needs a wrench", true)
    } else if state.repairer.is_some_and(|r| r != items.me()) {
        ("somebody else repairs it", true)
    } else {
        ("hold left mouse: repair", false)
    };
    let note = if blocked { format!("▲ {text}") } else { text.to_string() };
    let tone = if blocked { display_core::Tone::Warn } else { display_core::Tone::Normal };
    if let Some(switch) = at_switch {
        let what = if *switch == BoxSwitch::Engines { "engines" } else { "cabin power" };
        inter.prompt = format!("[{}] {} {what}, {text}", crate::interact::key_label(&bindings, Tap::Interact), if switch.on(&state) { "switch off" } else { "switch on" });
        (inter.view.note, inter.view.note_tone) = (note, tone);
        return;
    }
    inter.prompt = format!("[LMB] {text}");
    inter.kind = if blocked { PromptKind::Blocked } else { PromptKind::Use };
    inter.view = PromptView { verb: "Repair".into(), name: "Junction box".into(), sub: format!("{:.0} %", state.condition * 100.0), note, note_tone: tone, ..default() };
    inter.edge = None;
    inter.at = Some(at);
}

/// The end of the tick: the share for the thrust, and on the host what the guests have to hear.
#[allow(clippy::too_many_arguments)]
fn tell(time: Res<Time>, tuning: Res<crate::tuning::Tuning>, net: Option<ResMut<Net>>, link: Option<Res<ShipLink>>, mut changed: MessageReader<BoxChanged>, mut state: ResMut<JunctionBox>, mut pass: ResMut<BoxPass>) {
    if !is_guest(net.as_deref()) {
        let through = if state.condition >= 1.0 { 1.0 } else { state.sim.passes(&tuning.junction_box) };
        state.pass = if state.engines_on { through } else { through.min(tuning.junction_box_repair.switch_off_share) };
    }
    pass.set_if_neq(BoxPass(state.pass));
    let events: Vec<BoxChanged> = changed.read().copied().collect();
    let (Some(mut net), Some(link)) = (net.filter(|n| n.cfg.host), link) else { return };
    let now = time.elapsed_secs_f64();
    let s = state.state();
    let due = state.told.is_none_or(|(was, at)| {
        let still = BoxState { condition: s.condition, heat: s.heat, ..was };
        // The end of a movement is told at once: nothing follows that would correct it.
        let ended = |a: f64, b: f64| a != b && (b <= 0.0 || b >= 1.0);
        still != s || !events.is_empty() || ended(was.heat, s.heat) || ended(was.condition, s.condition) || (was != s && now - at >= NEWS_EVERY_S)
    });
    let news = wire::encode(&ToClient::Box(BoxNews::State(s)));
    for slot in net.peer_slots() {
        if due || link.new_peers.contains(&slot) {
            net.send_reliable(Some(slot), &news);
        }
        for e in &events {
            net.send_reliable(Some(slot), &wire::encode(&ToClient::Box(BoxNews::Happened { what: e.event, at: e.at.to_array() })));
        }
    }
    if due {
        state.told = Some((s, now));
    }
}
