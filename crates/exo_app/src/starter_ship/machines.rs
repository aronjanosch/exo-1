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
use item_core::machine_wire::{MachineAsk, MachineNews, ReactorState};
use item_core::wire::{self, ToClient, ToHost};
pub use reactor_core::aboard::{Control, Mains, View, Want};
use reactor_core::aboard::{AboardTuning, ShipReactor};
use reactor_core::StartStage;

/// Reach of the controls from the eye (m), as the ramp's.
const REACH: f64 = 2.2;
/// The room's seed: nothing random is switched on aboard.
const SEED: u64 = 0x394;
/// While something moves the guests hear of it this often (s).
const NEWS_EVERY_S: f64 = 0.1;

/// The ship's machines as this process knows them, the same on host and guest.
#[derive(Resource, Debug)]
pub struct ShipMachines {
    /// Main power: lights, screens and sound follow this.
    pub mains: Mains,
    pub reactor: View,
    /// The real thing; a guest's stands still.
    sim: ShipReactor,
    /// Host: what the guests heard last, and when.
    told: Option<(View, f64)>,
}

/// A reactor control: F asks for what it offers.
#[derive(Component, Clone, Copy, Debug)]
pub struct MachineControl(pub Control);

fn new_sim(tuning: AboardTuning, cold: bool) -> ShipReactor {
    ShipReactor::new(&reactor_core::Tuning::shipped(), tuning, SEED, cold)
}

/// `--cold-start`: the ship stands dark and the crew starts it by hand.
pub fn plugin(app: &mut App, cold: bool) {
    // The loaded tuning follows with the first tick (`step`).
    let tuning = AboardTuning::from_json(crate::tuning::SHIP_MACHINES).unwrap_or_else(|e| panic!("{e}"));
    let sim = new_sim(tuning, cold);
    let reactor = sim.view();
    app.insert_resource(ShipMachines { mains: reactor.mains(), reactor, sim, told: None }).init_resource::<TrialPower>();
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
fn step(time: Res<Time>, tuning: Res<crate::tuning::Tuning>, net: Option<Res<Net>>, support: Res<ShipSupport>, mut machines: ResMut<ShipMachines>, mut power: ResMut<TrialPower>, mut ships: Query<&mut Ship, Without<RemoteShip>>) {
    if is_guest(net.as_deref()) {
        return;
    }
    if tuning.is_changed() {
        machines.sim.set_tuning(tuning.ship_machines);
    }
    machines.sim.step(time.delta_secs_f64(), power.effort, !support.landed());
    machines.refresh();
    power.fraction = machines.reactor.thrust;
    for mut ship in &mut ships {
        ship.sc.set_lift_first(true);
        if machines.mains != Mains::On {
            // The boost's capacitor hangs on the mains: no way round the batteries' weak lift.
            ship.sc.drive.boost.charge = 0.0;
        }
    }
}

impl ShipMachines {
    /// Scenarios and tests: the control itself, without a player at it.
    pub fn direct(&mut self, want: Want) -> Result<(), &'static str> {
        let done = self.sim.ask(want);
        self.refresh();
        done
    }

    /// Scenarios: a new reactor, running or cold.
    pub fn renew(&mut self, cold: bool) {
        self.sim = new_sim(self.sim.tuning(), cold);
        self.refresh();
    }

    fn refresh(&mut self) {
        self.reactor = self.sim.view();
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

fn use_controls(mut uses: MessageReader<UseRequest>, controls: Query<&MachineControl>, mut machines: ResMut<ShipMachines>, mut net: Option<ResMut<Net>>) {
    for UseRequest(e) in uses.read() {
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
#[allow(clippy::type_complexity)]
fn host_asks(
    tuning: Res<crate::tuning::Tuning>,
    net: Option<ResMut<Net>>,
    link: Option<ResMut<ShipLink>>,
    mut machines: ResMut<ShipMachines>,
    controls: Query<(&MachineControl, &Usable)>,
    ships: Query<(Entity, &Position, &Rotation), With<Ship>>,
    floors: Query<(&ChildOf, &Position, &Rotation, &ColliderTransform), With<CabinFloor>>,
) {
    let (Some(mut net), Some(mut link)) = (net.filter(|n| n.cfg.host), link) else { return };
    let Some((ship_e, sp, sr)) = ships.iter().next() else { return };
    let frame = cabin_frame(ship_e, (sp, sr), &floors);
    for (slot, ask) in std::mem::take(&mut link.machine_asks) {
        let want = from_wire(ask);
        let pose = net.walker_pose_of(slot);
        let eye = pose.map(|p| {
            let at = p.pos + p.up * EYE_HEIGHT;
            (if p.aboard { at } else { frame.to_local(at) }).to_array()
        });
        let age_s = pose.map_or(f64::INFINITY, |p| p.age_s);
        let near = controls.iter().find(|(c, _)| c.0 == want.control()).is_some_and(|(_, u)| reaches(eye, age_s, u.at.to_array(), u.reach + reach_margin(age_s, tuning.walker.walk_speed)).is_ok());
        let refusal = if !near { Some(MachineNews::OutOfReach) } else { machines.sim.ask(want).err().map(|_| MachineNews::NotNow) };
        println!("starter_ship: slot {slot}: {want:?} -> {}", refusal.map_or("done".to_string(), |r| format!("{r:?}")));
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
            MachineNews::OutOfReach => super::mechanisms::toast(&mut gp, "starter_ship.machine", "Reactor: out of reach".into()),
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
    for slot in net.peer_slots() {
        if changed || link.new_peers.contains(&slot) {
            net.send_reliable(Some(slot), &news);
        }
    }
    if changed {
        machines.told = Some((v, now));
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

fn from_wire(a: MachineAsk) -> Want {
    match a {
        MachineAsk::Switch { i, on } => Want::Switch(i, on),
        MachineAsk::Lever(d) => Want::Lever(d),
        MachineAsk::LiftCover => Want::LiftCover,
        MachineAsk::Stop => Want::Stop,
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
