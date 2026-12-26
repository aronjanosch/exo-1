//! The reactor aboard the flying ship (#394): five controls at the hull's anchors, the engine room
//! behind them (`reactor_core::aboard`) and its thrust to the flight (`TrialPower`, the tick contract
//! in `crew_trial`). The host owns it; a guest asks and shows the host's state (`machine_wire`).
use super::shared::is_guest;
use super::support::ShipSupport;
use super::StarterShip;
use crate::crew_trial::TrialPower;
use crate::interact::{Usable, UseRequest};
use crate::items_net::ShipLink;
use crate::net_live::Net;
use crate::phases::Fx;
use crate::ship::{RemoteShip, Ship};
use crate::walker::{cabin_frame, CabinFloor, EYE_HEIGHT};
use avian3d::prelude::*;
use bevy::prelude::*;
use device_core::operate::{reach_margin, reaches};
use item_core::machine_wire::{MachineAsk, MachineNews, ReactorReadings, ReactorState};
use item_core::wire::{self, ControlGauge, ToClient, ToHost, GRAPH_POINTS};
pub use reactor_core::aboard::{Control, Mains, View, Want};
use reactor_core::aboard::{AboardTuning, ShipReactor};
use reactor_core::StartStage;

/// Reach of the controls from the eye (m), as the ramp's.
const REACH: f64 = 2.2;
/// The room's seed: nothing random is switched on aboard.
const SEED: u64 = 0x394;
/// While something moves the guests hear of it this often (s).
const NEWS_EVERY_S: f64 = 0.1;
/// And of the screens' numbers this often (s).
const READINGS_EVERY_S: f64 = 0.5;

/// The ship's machines as this process knows them, the same on host and guest.
#[derive(Resource, Debug)]
pub struct ShipMachines {
    /// Main power: lights, screens and sound follow this.
    pub mains: Mains,
    pub reactor: View,
    /// What the reactor's screens show.
    pub readings: ReactorReadings,
    /// The terrain table's jammed corner (#399): 0 free, 1 bow port, 2 bow starboard, 3 stern port,
    /// 4 stern starboard. Not saved.
    pub table_jam: u8,
    /// The real thing; a guest's stands still.
    sim: ShipReactor,
    /// Host: what the guests heard last, and when.
    told: Option<(View, f64)>,
    readings_told: Option<(ReactorReadings, f64)>,
    jam_told: u8,
    /// Another host's ship: its state is only shown here.
    guest: bool,
}

/// A reactor control: F asks for what it offers.
#[derive(Component, Clone, Copy, Debug)]
pub struct MachineControl(pub Control);

/// On a `Usable` at the terrain table's frame: F there frees the jammed corner, for everybody. The
/// host measures a guest's reach at the same `Usable`.
#[derive(Component, Clone, Copy, Debug)]
pub struct TableThump;

fn new_sim(tuning: AboardTuning, cold: bool) -> ShipReactor {
    ShipReactor::new(&reactor_core::Tuning::shipped(), tuning, SEED, cold)
}

/// `--cold-start`: the ship stands dark and the crew starts it by hand.
pub fn plugin(app: &mut App, cold: bool) {
    // The loaded tuning follows with the first tick (`step`).
    let tuning = AboardTuning::from_json(crate::tuning::SHIP_MACHINES).unwrap_or_else(|e| panic!("{e}"));
    let sim = new_sim(tuning, cold);
    let (reactor, readings) = (sim.view(), read(&sim));
    app.insert_resource(ShipMachines { mains: reactor.mains(), reactor, readings, table_jam: 0, sim, told: None, readings_told: None, jam_told: 0, guest: false }).init_resource::<TrialPower>();
    app.add_systems(PostStartup, spawn);
    app.add_systems(FixedUpdate, step.after(crate::items_net::items_net_in).in_set(Fx::Input));
    app.add_systems(
        FixedUpdate,
        (guest_news, use_controls, host_asks, show, host_news).chain().after(super::support::update).after(crate::interact::interaction).before(crate::walker::walker_step).in_set(Fx::Walker),
    );
}

fn spawn(mut commands: Commands, trial: Res<StarterShip>, machines: Res<ShipMachines>) {
    let Some(ship) = trial.ship else { return };
    commands.entity(ship).with_children(|c| {
        for control in Control::ALL {
            let name = match control {
                Control::Switch(i) => format!("toggle_boot_{}", i + 1),
                Control::Lever => "start_lever_grip".into(),
                Control::Stop => "scram_button".into(),
            };
            let at = trial.geo.anchor(&name).at;
            let mut usable = Usable { verb: String::new(), name: String::new(), at, ship: Some(ship), reach: REACH, blocked: None };
            offer(&machines.reactor, control, &mut usable);
            c.spawn((Transform::from_translation(at.as_vec3()), Visibility::default(), usable, MachineControl(control), Name::new(format!("machine:{name}"))));
        }
    });
    println!("starter_ship: reactor aboard, mains {:?}", machines.mains);
}

/// The prompt of a control now; writes only what changed.
fn offer(view: &View, control: Control, u: &mut Usable) -> bool {
    let o = view.offer(control);
    let blocked = o.want.err();
    if u.verb == o.verb && u.name == o.name && u.blocked.as_deref() == blocked {
        return false;
    }
    u.verb = o.verb.into();
    u.name = o.name.into();
    u.blocked = blocked.map(Into::into);
    true
}

/// Host and solo: one tick of the reactor before the ship flies with its power.
fn step(time: Res<Time>, tuning: Res<crate::tuning::Tuning>, net: Option<Res<Net>>, support: Res<ShipSupport>, (pass, junction): (Option<Res<super::junction_box::BoxPass>>, Option<Res<super::junction_box::JunctionBox>>), mut machines: ResMut<ShipMachines>, mut power: ResMut<TrialPower>, mut ships: Query<&mut Ship, Without<RemoteShip>>) {
    let guest = is_guest(net.as_deref());
    if machines.guest != guest {
        machines.guest = guest;
    }
    if guest {
        return;
    }
    if tuning.is_changed() {
        machines.sim.set_tuning(tuning.ship_machines);
    }
    machines.sim.set_shed(junction.is_some_and(|j| !j.cabin_on));
    machines.sim.step(time.delta_secs_f64(), power.effort, !support.landed());
    machines.refresh();
    // At most what the junction box lets through (#395), 1.0 for a whole one. A limit and no factor:
    // the little the batteries give fits through a burnt box too, else one hit and STOP is a crash.
    power.fraction = machines.reactor.thrust.min(pass.map_or(1.0, |p| p.0));
    for mut ship in &mut ships {
        ship.sc.set_lift_first(true);
        if machines.mains != Mains::On {
            // The boost's capacitor hangs on the mains: no way round the batteries' weak lift.
            ship.sc.drive.boost.charge = 0.0;
        }
    }
}

impl ShipMachines {
    pub fn state(&self) -> ReactorState {
        state_of(&self.reactor)
    }

    /// Scenarios and tests: the control itself, without a player at it.
    pub fn direct(&mut self, want: Want) -> Result<(), &'static str> {
        let done = self.sim.ask(want);
        self.refresh();
        done
    }

    /// Host and solo: a hard landing jams this corner (1..4) of the terrain table, in place of an
    /// older jam. Does nothing on a guest or for any other number.
    pub fn jam(&mut self, corner: u8) {
        if !self.guest && (1..=4).contains(&corner) {
            println!("starter_ship: terrain table jammed at corner {corner}");
            self.table_jam = corner;
        }
    }

    /// Scenarios: a new reactor, running or cold.
    pub fn renew(&mut self, cold: bool) {
        self.sim = new_sim(self.sim.tuning(), cold);
        self.refresh();
    }

    fn refresh(&mut self) {
        self.reactor = self.sim.view();
        self.readings = read(&self.sim);
        self.note_mains();
    }

    fn note_mains(&mut self) {
        let mains = self.reactor.mains();
        if mains != self.mains {
            println!("starter_ship: mains {:?} -> {mains:?} (thrust {:.2}, stops {})", self.mains, self.reactor.thrust, self.reactor.stops);
            self.mains = mains;
        }
    }
}

fn use_controls(mut uses: MessageReader<UseRequest>, controls: Query<&MachineControl>, thumps: Query<(), With<TableThump>>, mut machines: ResMut<ShipMachines>, mut net: Option<ResMut<Net>>) {
    for UseRequest(e) in uses.read() {
        if thumps.contains(*e) && machines.table_jam != 0 {
            if let Some(net) = net.as_deref_mut().filter(|n| is_guest(Some(&**n))) {
                net.send_reliable(None, &wire::encode(&ToHost::Machine(MachineAsk::Thump)));
            } else {
                machines.table_jam = 0;
            }
        }
        let Ok(MachineControl(control)) = controls.get(*e) else { continue };
        let Ok(want) = machines.reactor.offer(*control).want else { continue };
        if is_guest(net.as_deref()) {
            if let Some(net) = net.as_deref_mut() {
                net.send_reliable(None, &wire::encode(&ToHost::Machine(to_wire(want))));
                println!("starter_ship: asked the host for {want:?}");
            }
            continue;
        }
        println!("starter_ship: {want:?} -> {:?}", machines.sim.ask(want));
        machines.refresh();
    }
}

/// Host: decide the guests' asks by where the host itself sees them.
#[allow(clippy::type_complexity, clippy::too_many_arguments)]
fn host_asks(
    tuning: Res<crate::tuning::Tuning>,
    net: Option<ResMut<Net>>,
    link: Option<ResMut<ShipLink>>,
    mut machines: ResMut<ShipMachines>,
    controls: Query<(&MachineControl, &Usable)>,
    thumps: Query<&Usable, With<TableThump>>,
    ships: Query<(Entity, &Position, &Rotation), With<Ship>>,
    floors: Query<(&ChildOf, &Position, &Rotation, &ColliderTransform), With<CabinFloor>>,
) {
    let (Some(mut net), Some(mut link)) = (net.filter(|n| n.cfg.host), link) else { return };
    let Some((ship_e, sp, sr)) = ships.iter().next() else { return };
    let frame = cabin_frame(ship_e, (sp, sr), &floors);
    for (slot, ask) in std::mem::take(&mut link.machine_asks) {
        let pose = net.walker_pose_of(slot);
        let eye = pose.map(|p| {
            let at = p.pos + p.up * EYE_HEIGHT;
            (if p.aboard { at } else { frame.to_local(at) }).to_array()
        });
        let age_s = pose.map_or(f64::INFINITY, |p| p.age_s);
        let near = |u: &Usable| reaches(eye, age_s, u.at.to_array(), u.reach + reach_margin(age_s, tuning.walker.walk_speed)).is_ok();
        let refusal = match from_wire(ask) {
            Some(want) if controls.iter().any(|(c, u)| c.0 == want.control() && near(u)) => machines.sim.ask(want).err().map(|_| MachineNews::NotNow),
            None if thumps.iter().any(near) => {
                machines.table_jam = 0;
                None
            }
            _ => Some(MachineNews::OutOfReach),
        };
        println!("starter_ship: slot {slot}: {ask:?} -> {}", refusal.map_or("done".to_string(), |r| format!("{r:?}")));
        if let Some(r) = refusal {
            net.send_reliable(Some(slot), &wire::encode(&ToClient::Machine(r)));
        }
        machines.refresh();
    }
}

/// Guest: the host's state replaces its own.
fn guest_news(net: Option<Res<Net>>, link: Option<ResMut<ShipLink>>, mut machines: ResMut<ShipMachines>, mut gp: ResMut<crate::gameplay::Gameplay>) {
    if !is_guest(net.as_deref()) {
        return;
    }
    let Some(mut link) = link else { return };
    for news in std::mem::take(&mut link.machine_news) {
        match news {
            MachineNews::Reactor(s) => {
                machines.reactor = view_of(&s);
                machines.note_mains();
            }
            MachineNews::Readings(r) => machines.readings = r,
            MachineNews::TableJam(corner) => machines.table_jam = corner,
            MachineNews::OutOfReach => super::mechanisms::toast(&mut gp, "starter_ship.machine", "Out of reach".into()),
            // Somebody else was faster; the state says so by itself.
            MachineNews::NotNow => {}
        }
    }
}

fn show(machines: Res<ShipMachines>, mut controls: Query<(&MachineControl, &mut Usable)>) {
    for (c, mut u) in &mut controls {
        let now = u.bypass_change_detection();
        if offer(&machines.reactor, c.0, now) {
            u.set_changed();
        }
    }
}

/// Host: after the asks, tell what changed, and everything to a new peer.
fn host_news(time: Res<Time>, net: Option<ResMut<Net>>, link: Option<Res<ShipLink>>, mut machines: ResMut<ShipMachines>) {
    let (Some(mut net), Some(link)) = (net.filter(|n| n.cfg.host), link) else { return };
    let now = time.elapsed_secs_f64();
    let v = machines.reactor;
    let changed = machines.told.is_none_or(|(was, at)| {
        let still = View { trap: v.trap, thrust: v.thrust, glow: v.glow, ..was };
        // The end of a movement is told at once: nothing follows that would correct it.
        let ended = |a: f64, b: f64| a != b && (b == 0.0 || b >= 1.0);
        still != v || ended(was.trap, v.trap) || ended(was.glow, v.glow) || (was != v && now - at >= NEWS_EVERY_S)
    });
    let news = wire::encode(&ToClient::Machine(MachineNews::Reactor(state_of(&v))));
    let r = machines.readings;
    let moved = machines.readings_told.is_none_or(|(was, at)| was != r && now - at >= READINGS_EVERY_S);
    let readings = wire::encode(&ToClient::Machine(MachineNews::Readings(r)));
    let jammed = machines.table_jam != machines.jam_told;
    let jam = wire::encode(&ToClient::Machine(MachineNews::TableJam(machines.table_jam)));
    for slot in net.peer_slots() {
        let new = link.new_peers.contains(&slot);
        if changed || new {
            net.send_reliable(Some(slot), &news);
        }
        if moved || new {
            net.send_reliable(Some(slot), &readings);
        }
        if jammed || new {
            net.send_reliable(Some(slot), &jam);
        }
    }
    if jammed {
        machines.jam_told = machines.table_jam;
    }
    if changed {
        machines.told = Some((v, now));
    }
    if moved {
        machines.readings_told = Some((r, now));
    }
}

fn to_wire(w: Want) -> MachineAsk {
    match w {
        Want::Switch(i, on) => MachineAsk::Switch { i, on },
        Want::Lever(d) => MachineAsk::Lever(d),
        Want::LiftCover => MachineAsk::LiftCover,
        Want::Stop => MachineAsk::Stop,
    }
}

/// The reactor's part of the asks; None: the table's thump.
fn from_wire(a: MachineAsk) -> Option<Want> {
    Some(match a {
        MachineAsk::Switch { i, on } => Want::Switch(i, on),
        MachineAsk::Lever(d) => Want::Lever(d),
        MachineAsk::LiftCover => Want::LiftCover,
        MachineAsk::Stop => Want::Stop,
        MachineAsk::Thump => return None,
    })
}

/// The screens' numbers off the sim, rounded to what a screen can show.
fn read(sim: &ShipReactor) -> ReactorReadings {
    let room = sim.room();
    let (r, b, battery) = (room.reactor(), room.reactor().bands(), room.battery());
    let (injection, converter) = r.targets();
    let near = |v: f64, step: f64| (v / step).round() * step;
    let pair = |lo: f64, hi: f64| [near(lo, 0.5), near(hi, 0.5)];
    let kw = |row: &[f64]| std::array::from_fn(|i| row.get(i).map_or(0, |v| v.round().clamp(0.0, f64::from(u16::MAX)) as u16));
    let mut cells = r.canister_lives().into_iter().map(|v| near(v, 1.0) as f32);
    ReactorReadings {
        heat: near(r.heat(), 0.1) as f32,
        injection: ControlGauge { setting: near(injection, 0.5), actual: near(r.injection(), 0.5), optimal: pair(b.injection_optimal.lo, b.injection_optimal.hi), allowed: pair(b.injection_allowed.lo, b.injection_allowed.hi) },
        converter: ControlGauge { setting: near(converter, 0.5), actual: near(r.converter(), 0.5), optimal: pair(b.converter_optimal.lo, b.converter_optimal.hi), allowed: pair(b.converter_allowed.lo, b.converter_allowed.hi) },
        output_kw: r.output_kw().round() as f32,
        demand_kw: room.main_load_kw().round() as f32,
        battery: near(battery.fraction(), 0.01) as f32,
        battery_kw: (battery.output_kw() - battery.input_kw()).round() as f32,
        prime_need: near(room.prime_need_fraction(), 0.01) as f32,
        coolant: near(room.pump().tank(), 1.0) as f32,
        flow: near(room.flow(), 0.01) as f32,
        cells: [cells.next(), cells.next()],
        lamps: crate::dev_area::ship::lamps_of(&room.warnings()),
        graph_points: room.history().size().min(GRAPH_POINTS) as u8,
        graph_output: kw(&room.history().output),
        graph_load: kw(&room.history().load),
    }
}

fn state_of(v: &View) -> ReactorState {
    ReactorState { stage: crate::dev_area::ship::wire_start(v.stage), switches: v.switches, lever: v.lever, cover: v.cover, trap: v.trap as f32, thrust: v.thrust as f32, glow: v.glow as f32, stops: v.stops }
}

fn view_of(s: &ReactorState) -> View {
    use item_core::wire::StartStage as W;
    let stage = match s.stage {
        W::Cold => StartStage::Cold,
        W::Boot => StartStage::Boot,
        W::Prime => StartStage::Prime,
        W::RunUp => StartStage::RunUp,
        W::Running => StartStage::Running,
        W::ShutDown => StartStage::ShutDown,
    };
    View { stage, switches: s.switches, lever: s.lever, cover: s.cover, trap: s.trap.into(), thrust: s.thrust.into(), glow: s.glow.into(), stops: s.stops }
}
