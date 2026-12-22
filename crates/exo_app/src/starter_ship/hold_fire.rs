//! The fire in the hold of the running Rustbucket (#395): it starts when the junction box ignites,
//! burns who stands in it and the box itself, and fills the hold with smoke. The rule is
//! `fire_core::hold`. The host owns it; the guests hear the whole state (`hold_wire`).
use super::hold_spray::HoldSpray;
use super::junction_box::{BoxChanged, BoxEventKind, JunctionBox};
use super::mechanisms::{Mechanism, Mechanisms};
use super::shared::is_guest;
use super::StarterShip;
use crate::dev_area::fire::FireHeat;
use crate::items::{Items, LOCAL};
use crate::items_net::ShipLink;
use crate::net_live::Net;
use crate::phases::Fx;
use crate::walker::Player;
use bevy::math::{DVec2, DVec3};
use bevy::prelude::*;
use fire_core::hold::{HoldFire, HoldPlan};
use item_core::hold_wire::HoldNews;
use item_core::wire::{self, ToClient};

/// The deck that can burn, from the hold's forward port corner (m, x and z): it ends short of the
/// extinguisher and far from the stair.
const PATCH_M: DVec2 = DVec2::new(3.0, 4.0);
/// The box hangs on the bulkhead; its flames stand this far in front of it (m).
const BOX_FRONT_M: f64 = 0.2;
/// Feet this far above the lower deck are out of the flames (m).
const FEET_M: f64 = 1.5;
/// While it burns or the smoke moves the guests hear of it this often (s).
const NEWS_EVERY_S: f64 = 0.25;

/// The fire as this process knows it, the same on host and guest.
#[derive(Resource, Debug)]
pub struct HoldBlaze {
    /// Burning squares: the middle on the deck in the ship frame, and the height 0..1.
    pub flames: Vec<(DVec3, f32)>,
    /// 0 clear .. 1 the hold is full.
    pub smoke: f32,
    deck_y: f64,
    /// The real thing; a guest's stands still and only knows where the squares are.
    sim: HoldFire,
    /// Host: what the guests heard last, and when.
    told: (HoldNews, f64),
}

impl HoldBlaze {
    pub fn burning(&self) -> bool {
        !self.flames.is_empty()
    }

    /// All flames together: 1 is one square at full height.
    pub fn total(&self) -> f32 {
        self.flames.iter().map(|f| f.1).sum()
    }

    fn news(&self) -> HoldNews {
        HoldNews { cells: self.sim.cells().map(|c| (c.index as u8, ((c.intensity * 255.0).round() as u8).max(1))).collect(), smoke: (self.sim.smoke() * 255.0).round() as u8 }
    }

    /// Host and guest draw the same rounded numbers.
    fn show(&mut self, n: &HoldNews) {
        self.smoke = n.smoke as f32 / 255.0;
        self.flames = n.cells.iter().filter_map(|&(i, h)| self.sim.centre(i as usize).map(|c| (DVec3::new(c.x, self.deck_y, c.y), h as f32 / 255.0))).collect();
    }
}

pub fn plugin(app: &mut App) {
    app.init_resource::<FireHeat>();
    app.add_systems(PostStartup, build);
    app.add_systems(
        FixedUpdate,
        (guest_news, step, host_news).chain().run_if(resource_exists::<HoldBlaze>).before(crate::health::health_step).in_set(Fx::Walker),
    );
}

fn build(mut commands: Commands, trial: Res<StarterShip>, tuning: Res<crate::tuning::Tuning>) {
    let Some(hold) = trial.geo.volumes.iter().find(|v| v.name == "cargo_bay") else { return };
    let at = trial.geo.anchor("junction_box_1").at;
    let plan = HoldPlan { min: DVec2::new(hold.min.x, hold.min.z), size: PATCH_M, junction: DVec2::new(at.x, at.z + BOX_FRONT_M), deck_y: at.y };
    // The same seed for every start: a fire in a test is the fire in play.
    let sim = HoldFire::new(tuning.hold_fire, plan, 1);
    commands.insert_resource(HoldBlaze { flames: Vec::new(), smoke: 0.0, deck_y: at.y, sim, told: default() });
}

fn guest_news(net: Option<Res<Net>>, link: Option<ResMut<ShipLink>>, mut fire: ResMut<HoldBlaze>) {
    if !is_guest(net.as_deref()) {
        return;
    }
    if let Some(n) = link.and_then(|mut l| l.hold_news.take()) {
        fire.show(&n);
    }
}

/// Host and alone: one tick of the fire.
#[allow(clippy::too_many_arguments)]
fn step(
    time: Res<Time>,
    tuning: Res<crate::tuning::Tuning>,
    net: Option<Res<Net>>,
    trial: Res<StarterShip>,
    players: Query<&Player>,
    (mechanisms, leaves): (Res<Mechanisms>, Query<&Mechanism>),
    items: Res<Items>,
    mut events: MessageReader<BoxChanged>,
    mut sprays: MessageReader<HoldSpray>,
    mut junction: ResMut<JunctionBox>,
    mut heat: ResMut<FireHeat>,
    mut fire: ResMut<HoldBlaze>,
) {
    if is_guest(net.as_deref()) {
        events.clear();
        sprays.clear();
        return;
    }
    if tuning.is_changed() {
        fire.sim.set_tuning(tuning.hold_fire);
    }
    if events.read().any(|e| e.event == BoxEventKind::Ignited) {
        println!("starter_ship: fire in the hold");
        fire.sim.ignite();
    }
    let dt = time.delta_secs_f64();
    for s in sprays.read() {
        fire.sim.spray(s.eye, s.look, dt);
    }

    let mut people: Vec<(u64, DVec2)> = Vec::new();
    if fire.sim.burning() {
        let deck = fire.deck_y;
        let mut stands = |id: u32, p: DVec3| {
            if (-0.5..FEET_M).contains(&(p.y - deck)) {
                people.push((id as u64, DVec2::new(p.x, p.z)));
            }
        };
        if let Ok(p) = players.single()
            && p.ship.is_some()
            && p.ship == trial.ship
            && !p.seated
            && !p.fly
        {
            stands(LOCAL, p.w.pos);
        }
        if let Some(net) = net.as_deref() {
            for slot in net.peer_slots() {
                if let Some(p) = net.walker_pose_of(slot).filter(|p| p.aboard) {
                    stands(slot, p.pos);
                }
            }
        }
    }
    let ramp = mechanisms.ramp.and_then(|e| leaves.get(e).ok()).map_or(0.0, |m| m.leaf.pos());
    let burned = fire.sim.step(dt, ramp, &people);
    if items.role != crate::items::Role::Client {
        heat.0 = burned.people.iter().map(|&(id, per_s)| (id as u32, per_s)).collect();
    }
    if burned.junction > 0.0 {
        junction.burn(burned.junction);
    }
    junction.flames(fire.sim.at_box(), &tuning.junction_box);
    if burned.out {
        println!("starter_ship: the fire in the hold is out (smoke {:.2})", fire.sim.smoke());
    }
    let news = fire.news();
    fire.show(&news);
}

fn host_news(time: Res<Time>, net: Option<ResMut<Net>>, link: Option<Res<ShipLink>>, mut fire: ResMut<HoldBlaze>) {
    let (Some(mut net), Some(link)) = (net.filter(|n| n.cfg.host), link) else { return };
    let (now, news) = (time.elapsed_secs_f64(), fire.news());
    // A flame that starts or goes out is told at once.
    let count = news.cells.len() != fire.told.0.cells.len();
    let changed = news != fire.told.0 && (count || now - fire.told.1 >= NEWS_EVERY_S);
    let bytes = wire::encode(&ToClient::Hold(news.clone()));
    for slot in net.peer_slots() {
        if changed || link.new_peers.contains(&slot) {
            net.send_reliable(Some(slot), &bytes);
        }
    }
    if changed {
        fire.told = (news, now);
    }
}
