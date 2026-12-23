//! The starter ship's voices (#396): this player's `sound_core` mixer. `watch` reads each fixed
//! tick what sounds and where, from what the game shows here (host and guest alike); `speak` hears
//! it from where this player is and turns: each frame in a window, each tick without one.
//! It only reads the game; every cue is also a log line.
mod coffee;
mod cues;
mod mix;
mod output;
mod takes;
pub use mix::mix_from_json;

use crate::precision::Wide;
use reactor_core::StartStage;
use super::helm::HelmView;
use super::machines::ShipMachines;
use super::mechanisms::{Mechanism, Which};
use super::support::ShipSupport;
use super::StarterShip;
use crate::cargo::Crate;
use crate::cargo_motion::{CaseCaught, CaseSetDown};
use crate::crate_net::{CrateId, CrateNet};
use crate::env::PlanetRes;
use crate::interact::UseRequest;
use crate::items::Items;
use crate::origin::{BodyInterp, WorldPose};
use crate::grab::Grab;
use crate::net_live::Net;
use crate::restraint::{CaseImpact, SecureResult, Secured, SecuredAt, ShipRails};
use crate::scenario::Script;
use crate::settings::Settings;
use crate::tuning::Tuning;
use crate::ship::{CabinShape, RemoteShip, Ship};
use crate::view::MainCamera;
use crate::walker::{cabin_frame, CabinFloor, Player, EYE_HEIGHT};
use avian3d::prelude::*;
use bevy::ecs::system::SystemParam;
use bevy::math::{DQuat, DVec3};
use bevy::prelude::*;
use cues::{HullLoad, CaseMotion, Contact, PutDown, Steady, Touchdown};
use item_core::FrameRef;
use sound_core::{Barrier, Click, Engines, Event, Hear, Hull, Latch, Motor, Room, ShipSound, ShipState, ShotId, Slide, SAMPLE_RATE};
use std::collections::{HashMap, VecDeque};
use std::sync::{Arc, Mutex, PoisonError};

/// Where the drive is heard from: under the stern, ship space.
const DRIVE_AT: DVec3 = DVec3::new(0.0, 0.8, 13.0);
/// A touchdown is heard from the gear under the hold.
const GEAR_AT: DVec3 = DVec3::new(0.0, 0.0, 3.0);
/// A rail spot's latch, above the spot's floor point; the doorway, above the door's.
const LATCH_UP: f64 = 0.4;
const DOORWAY_UP: f64 = 1.1;
/// The softest touchdown the mixer still voices (m/s).
const SOFTEST_LANDING: f64 = 0.35;
/// Softer hits are silent in the mixer (m/s).
const SILENT_IMPACT: f64 = 0.3;
/// The engines stay on through gaps this long (ticks).
const ENGINE_HOLD: u32 = 45;
const MOTOR_HOLD: u32 = 6;
/// `sound_core`'s hull voice starts to creak at this stress; below the second the episode is over.
const CREAK_FROM: f64 = 0.15;
const CREAK_END: f64 = 0.08;
/// The hull's side walls, from the centre line (m).
const HULL_SIDE: f64 = 3.5;
/// A case listed again this soon (ticks) does not knock again (`sound_core`'s slide memory).
const SAME_SLIDE: u64 = 36;
/// After a catch the case's contacts are part of the grab for this long (ticks).
const CATCH_QUIET: u64 = 36;
/// A late guest is told of every latched case at once; it stays quiet this long (ticks).
const JOIN_QUIET: u64 = 90;
const FRAMES_PER_TICK: usize = SAMPLE_RATE as usize / 60;
/// Longest recording (interleaved samples) and most cue lines kept.
const WAV_MAX: usize = SAMPLE_RATE as usize * 2 * 60 * 30;
const LINES_MAX: usize = 4000;

/// The mixer this player hears.
#[derive(Resource)]
pub struct ShipAudio {
    mixer: output::Mixer,
}

/// A window run: the audio thread renders, nothing is recorded.
#[derive(Resource)]
struct Live;

/// What has sounded, one line each, for the log, the recording and scenarios.
#[derive(Resource, Default)]
pub struct CueLog {
    pub lines: VecDeque<String>,
}

impl CueLog {
    /// Lines that contain `what`.
    pub fn count(&self, what: &str) -> usize {
        self.lines.iter().filter(|l| l.contains(what)).count()
    }
}

pub fn plugin(app: &mut App) {
    app.insert_resource(ShipAudio { mixer: Arc::new(Mutex::new(ShipSound::new(0x396))) });
    app.init_resource::<CueLog>().init_resource::<Heard>().init_resource::<Recording>();
    app.init_resource::<takes::TakeLine>();
    app.add_message::<CaseCaught>().add_message::<CaseSetDown>();
    app.add_systems(Update, coffee::place);
    app.add_systems(FixedUpdate, takes::switch.in_set(crate::phases::Fx::Effects));
    app.add_systems(FixedLast, (watch, speak.run_if(not(resource_exists::<Live>))).chain());
    app.add_systems(Last, save_recording.run_if(resource_exists::<Script>));
}

pub fn window_plugin(app: &mut App) {
    app.insert_resource(Live);
    output::register(app);
    app.add_systems(Update, takes::banner);
    app.add_systems(Update, speak.in_set(crate::phases::Frame::Camera).after(crate::view::update_camera));
}

/// Where a source is, for what stands between it and the listener.
#[derive(Clone, Copy, PartialEq)]
enum Place {
    Hold,
    Upper,
    Outside,
    /// The stern ramp: part of the hold to whoever is aboard, in the open to whoever is not.
    Ramp,
    /// Below the hold's floor: loud there, carried by the frame to the decks above.
    Drive,
}

/// Something that sounds at a point of the ship.
#[derive(Clone, Copy)]
struct Spot {
    at: DVec3,
    place: Place,
}

/// A line for the log and, if it makes a noise of its own, the event.
struct Cue {
    text: String,
    time: f64,
    from: Option<Spot>,
    sound: Option<Noise>,
}

/// What of the reactor is heard by its changes.
#[derive(Clone, Copy)]
struct Stand {
    lamps: u8,
    running: bool,
    switches: [bool; 3],
    lever: u8,
    cover: bool,
}

/// The terrain table's frame beside the chair, seat space (m).
const TABLE_FRAME: DVec3 = DVec3::new(0.0, 0.62, -0.84);

enum Noise {
    Impact { speed: f32, mass: f32 },
    Latch(Latch),
    SetDown { mass: f32 },
    Catch { speed: f32, mass: f32 },
    Landing { sink: f32 },
    Coffee,
    Stop,
    Thump,
    Lamp(u8),
    Start,
    Click(Click),
}

/// What sounds now: written by `watch`, sent to the mixer by `speak`.
#[derive(Resource, Default)]
struct Heard {
    engines: Engines,
    /// The reactor runs, its load, the ship is dark without it, and the trap's charge while priming.
    reactor: (bool, f32, bool, f32),
    slides: Vec<(u32, f32, f32, Spot)>,
    ramp: bool,
    door: bool,
    ramp_open: f32,
    door_open: f32,
    cues: Vec<Cue>,
    /// How hard the hull is loaded, 0..1, and the side that takes it (-1 port, 1 starboard).
    stress: f32,
    side: f64,
    /// One-shots that are sounding, to turn with the head.
    shots: Vec<(ShotId, Spot)>,
}

/// This player's head in ship space: where it is, what it looks at, and on which side of the walls.
struct Ears {
    body: DVec3,
    zone: Place,
    eye: DVec3,
    look: DQuat,
    door: f32,
    ramp: f32,
    /// The mess volume, ship space: its own room within the upper deck.
    mess: (DVec3, DVec3),
}

impl Ears {
    fn hear(&self, from: Spot) -> Hear {
        let zone = match from.place {
            Place::Ramp if self.zone == Place::Outside => Place::Outside,
            Place::Ramp => Place::Hold,
            p => p,
        };
        let room = match zone {
            Place::Outside => Room::Outside,
            Place::Upper if from.at.cmpge(self.mess.0).all() && from.at.cmple(self.mess.1).all() => Room::Mess,
            Place::Upper => Room::Corridor,
            _ => Room::Hold,
        };
        let through = |open: f32| if open < 0.01 { Barrier::Hull } else { Barrier::Door { open } };
        let barrier = match (self.zone, zone) {
            (Place::Upper, Place::Drive) => Barrier::Hull,
            (_, Place::Drive) => Barrier::Clear,
            (a, b) if a == b => Barrier::Clear,
            // Outside, the hold is behind the stern opening and the upper deck behind the hull.
            (Place::Outside, Place::Hold) | (Place::Hold, Place::Outside) => Barrier::Door { open: self.ramp },
            (Place::Outside, Place::Upper) | (Place::Upper, Place::Outside) => Barrier::Hull,
            _ => through(self.door),
        };
        // Direction from the camera that renders, distance from the player's head.
        let dir = self.look.inverse() * (from.at - self.eye);
        Hear::new(self.body.distance(from.at) as f32, barrier).toward(dir.as_vec3().to_array()).in_room(room)
    }

    /// "20 deg left, 3.1 m" for the log.
    fn bearing(&self, at: DVec3) -> String {
        let d = self.look.inverse() * (at - self.eye);
        let turn = d.x.atan2(-d.z).to_degrees();
        let below = if d.y < -0.7 * d.x.hypot(d.z) { ", below" } else { "" };
        format!("{:.0} deg {}{below}, {:.1} m", turn.abs(), if turn < 0.0 { "left" } else { "right" }, self.body.distance(at))
    }
}

#[derive(Default)]
struct Track {
    motion: CaseMotion,
    ended: Option<u64>,
    since: u64,
    top: f64,
    put_down: Option<PutDown>,
    /// The tick it was caught.
    caught: Option<u64>,
}

#[derive(Default)]
struct Memory {
    tick: u64,
    cases: HashMap<Entity, Track>,
    touchdown: Touchdown,
    engines: Steady,
    effort: f32,
    jets: f32,
    spin: Option<DVec3>,
    ramp: Steady,
    door: Steady,
    joined: Option<u64>,
    /// STOPs seen; a rise is the moment one worked.
    stops: Option<u32>,
    /// The start stand as last seen.
    stand: Option<Stand>,
    /// The terrain table's jammed corner as last seen.
    table_jam: u8,
    hull: HullLoad,
    /// Since which tick the hull creaks, and its worst stress.
    creaking: Option<(u64, f64)>,
}

#[derive(SystemParam)]
struct Game<'w, 's> {
    ships: Query<'w, 's, (&'static Ship, &'static Position, &'static Rotation, &'static AngularVelocity, &'static LinearVelocity, Option<&'static RemoteShip>, Option<&'static CabinShape>, Option<&'static ShipRails>)>,
    floors: Query<'w, 's, (&'static ChildOf, &'static Position, &'static Rotation, &'static ColliderTransform), With<CabinFloor>>,
    crates: Query<'w, 's, (Entity, &'static Crate, Option<&'static CrateId>, Has<Secured>, Option<&'static SecuredAt>)>,
    mechs: Query<'w, 's, &'static Mechanism>,
    support: Res<'w, ShipSupport>,
    planet: Res<'w, PlanetRes>,
    grab: Res<'w, Grab>,
    items: Res<'w, Items>,
    net: Option<Res<'w, Net>>,
    machines: Option<Res<'w, ShipMachines>>,
    cargo_net: Option<Res<'w, CrateNet>>,
    buttons: Query<'w, 's, (), With<coffee::CoffeeButton>>,
}

/// One tick: what lasts, and what has happened.
fn watch(
    time: Res<Time>,
    w: Game,
    trial: Res<StarterShip>,
    mut latches: MessageReader<SecureResult>,
    mut impacts: MessageReader<CaseImpact>,
    mut uses: MessageReader<UseRequest>,
    mut set_downs: MessageReader<CaseSetDown>,
    mut catches: MessageReader<CaseCaught>,
    mut m: Local<Memory>,
    mut heard: ResMut<Heard>,
) {
    let dt = time.delta_secs_f64();
    let tick = m.tick;
    m.tick += 1;
    let now = tick as f64 * dt;
    let Some(ship_e) = trial.ship else { return };
    let Ok((ship, pos, rot, spin, vel, remote, shape, rails)) = w.ships.get(ship_e) else { return };
    let guest = w.net.as_deref().is_some_and(|n| !n.cfg.host);
    let frame = cabin_frame(ship_e, (pos, rot), &w.floors);
    // Between the decks: the stair's upper half belongs to the upper deck.
    let split = (trial.geo.lower_deck + trial.geo.main_deck) * 0.5;
    let inside = |p: DVec3, aboard: bool| Spot { at: p, place: if !aboard { Place::Outside } else if p.y < split { Place::Hold } else { Place::Upper } };
    let say = |heard: &mut Heard, text: String, from: Option<Spot>, sound: Option<Noise>| heard.cues.push(Cue { text, time: now, from, sound });
    let heard = &mut *heard;

    // Engines.
    let bits = remote.map(|r| r.bits);
    let (parked, piloted, grounded) = bits.map_or((ship.parked, ship.piloted, ship.grounded), |b| (b.parked, b.piloted, b.grounded));
    let on = !parked && (piloted || !w.support.landed());
    let drive = Spot { at: DRIVE_AT, place: Place::Drive };
    if m.engines.step(on, ENGINE_HOLD) {
        say(heard, format!("engines {}", if m.engines.on { "on" } else { "off" }), Some(drive), None);
    }
    let thrust = ship.thrust_signal();
    let turning = m.spin.map_or(0.0, |s| (spin.0.wide() - s).length() / dt);
    m.spin = Some(spin.0.wide());
    let effort = if ship.boost_active() { 1.0 } else { thrust.y.abs().max(thrust.z.abs()) as f32 };
    let jets = (thrust.x.abs().max((turning - 0.05).max(0.0))) as f32;
    let glide = |from: &mut f32, to: f32, up_s: f64, down_s: f64| {
        let tau = if to > *from { up_s } else { down_s };
        let to = if to.is_finite() { to.clamp(0.0, 1.0) } else { 0.0 };
        *from += (to - *from) * (1.0 - (-dt / tau).exp()) as f32;
    };
    glide(&mut m.effort, effort, 0.1, 0.15);
    glide(&mut m.jets, jets, 0.08, 0.3);
    let starve = w.machines.as_deref().map_or(0.0, |s| (1.0 - s.reactor.thrust) as f32);
    heard.engines = Engines { on: m.engines.on, effort: m.effort, jets: m.jets, starve, hear: Hear::HERE };

    // The reactor. A guest that has only just joined is hearing how it is, not what happens.
    if guest && w.net.as_deref().is_some_and(Net::connected) {
        m.joined.get_or_insert(tick);
    }
    let joining = |t: u64| tick - t < JOIN_QUIET;
    if let Some(s) = w.machines.as_deref() {
        let v = s.reactor;
        // `glow` is gone at once with STOP and rises as it catches.
        let running = v.glow > 0.0;
        let priming = v.stage == StartStage::Prime;
        heard.reactor = (running, 0.3 + 0.5 * m.effort, !running, if priming { v.trap as f32 } else { 0.0 });
        let joined = !(guest && m.joined.is_none_or(joining));
        let stopped = m.stops.is_some_and(|seen| v.stops > seen);
        if stopped && joined {
            let from = inside(trial.geo.anchor("scram_button").at, true);
            say(heard, "reactor STOP".into(), Some(from), Some(Noise::Stop));
        }
        m.stops = Some(v.stops);
        // A lamp lights as its fifth of the charge is full, by the rule of the lamps on the stand.
        let lamps = if priming { (v.trap * 5.0 + 0.02) as u8 } else { 0 };
        let now = Stand { lamps, running, switches: v.switches, lever: v.lever, cover: v.cover };
        if let Some(was) = m.stand.replace(now).filter(|_| joined) {
            let at = |name: &str| Some(inside(trial.geo.anchor(name).at, true));
            if now.lamps > was.lamps {
                say(heard, format!("start lamp {}", now.lamps), at("start_lever_grip"), Some(Noise::Lamp(now.lamps)));
            }
            if now.running && !was.running {
                say(heard, "reactor catches".into(), at("reactor"), Some(Noise::Start));
            }
            // STOP throws the switches and the lever back itself; its own bang covers that.
            if !stopped {
                for i in 0..3 {
                    if now.switches[i] != was.switches[i] {
                        say(heard, format!("click switch {}", i + 1), at(&format!("toggle_boot_{}", i + 1)), Some(Noise::Click(Click::Switch)));
                    }
                }
                if now.lever != was.lever {
                    say(heard, "click lever".into(), at("start_lever_grip"), Some(Noise::Click(Click::Lever)));
                }
            }
            if now.cover != was.cover {
                say(heard, "click cover".into(), at("scram_button"), Some(Noise::Click(Click::Cover)));
            }
        }
        // A jam gone is a thump: only the thump frees a corner, and a joiner starts from none.
        if m.table_jam != 0 && s.table_jam == 0 {
            let from = inside(trial.geo.anchor("seat").at + TABLE_FRAME, true);
            say(heard, "table thump".into(), Some(from), Some(Noise::Thump));
        }
        m.table_jam = s.table_jam;
    }

    for told in set_downs.read() {
        m.cases.entry(told.case).or_default().put_down = Some(PutDown::new(tick));
    }

    // Before the slides: a caught case is in somebody's hands, whatever the book says yet.
    for c in catches.read() {
        let track = m.cases.entry(c.case).or_default();
        (track.caught, track.put_down) = (Some(tick), None);
        track.motion.taken();
        let (p, aboard) = match c.frame {
            FrameRef::Ship(_) => (c.pos, true),
            FrameRef::Planet(_) => (frame.to_local(c.pos), false),
        };
        let number = c.id.unwrap_or_else(|| c.case.index_u32());
        say(heard, format!("caught case {number} at {:.2} m/s", c.speed), Some(inside(p, aboard)), Some(Noise::Catch { speed: c.speed as f32, mass: c.mass as f32 }));
    }

    // Cargo sliding in this ship's cabin.
    heard.slides.clear();
    for (e, c, id, secured, _) in &w.crates {
        if c.item {
            continue;
        }
        let track = m.cases.entry(e).or_default();
        let number = id.map_or(e.index_u32(), |i| i.0);
        // The book says who holds it: on the host also the guests, on a guest the host.
        let held = w.grab.held.is_some_and(|h| h.crate_e == e) || id.is_some_and(|i| w.cargo_net.as_deref().is_some_and(|n| n.book.holder(i.0).is_some()));
        let was = track.motion.sliding;
        // Back in somebody's hands. (A guest's book may still name itself just after its own F.)
        let other = id.and_then(|i| w.cargo_net.as_deref().and_then(|n| n.book.holder(i.0))).is_some_and(|p| p != w.items.me());
        if other || w.grab.held.is_some_and(|h| h.crate_e == e) {
            track.put_down = None;
        }
        let speed = if c.ship != Some(ship_e) || c.locked || secured || held {
            track.motion.taken();
            None
        } else {
            let bottom = c.body.pos.y - c.body.half.y;
            let on_deck = shape.and_then(|s| s.floor_below(c.body.pos)).is_none_or(|floor| bottom - floor < 0.2);
            track.motion.step(c.body.pos, on_deck, dt)
        };
        let from = inside(c.body.pos, c.ship == Some(ship_e));
        if let Some(speed) = speed {
            if !was {
                let knock = track.ended.is_none_or(|t| tick - t > SAME_SLIDE);
                say(heard, format!("slide start case {number} at {speed:.2} m/s{}", if knock { ", knock" } else { "" }), Some(from), None);
                (track.since, track.top) = (tick, 0.0);
            }
            track.top = track.top.max(speed);
            heard.slides.push((number, speed as f32, c.body.mass as f32, from));
        } else if was {
            track.ended = Some(tick);
            say(heard, format!("slide end case {number} after {:.2} s, up to {:.2} m/s", (tick - track.since) as f64 * dt, track.top), Some(from), None);
        }
    }
    m.cases.retain(|e, _| w.crates.contains(*e));
    heard.slides.sort_by_key(|s| s.0);

    // Ramp and service door.
    for mech in &w.mechs {
        let (motor, moving, open, name) = match mech.which {
            Which::Ramp => (&mut m.ramp, &mut heard.ramp, &mut heard.ramp_open, "ramp"),
            Which::Door => (&mut m.door, &mut heard.door, &mut heard.door_open, "door"),
        };
        let changed = motor.step(mech.leaf.moving(), MOTOR_HOLD);
        *moving = motor.on;
        *open = mech.shown_pos() as f32;
        if changed {
            let text = format!("{name} {} at {:.2}", if motor.on { "starts" } else { "stops" }, mech.leaf.pos());
            say(heard, text, Some(mech_spot(&trial, mech.which)), None);
        }
    }

    // Latches.
    let quiet = guest && m.joined.is_some_and(joining);
    for r in latches.read() {
        let (e, latch) = match *r {
            SecureResult::Secured(e) => (e, Latch::Secure),
            SecureResult::Released(e) => (e, Latch::Release),
            SecureResult::Refused(e, _) | SecureResult::ReleaseRefused(e, _) | SecureResult::RailRefused(e, _) | SecureResult::UnlatchRefused(e, _) => (e, Latch::Refused),
        };
        let Ok((_, c, id, _, at)) = w.crates.get(e) else { continue };
        if quiet {
            continue;
        }
        let p = if c.ship.is_some() { c.body.pos } else { frame.to_local(c.body.pos) };
        // The latch of the case's rail spot; a case that is on none answers itself.
        let spot = rails.and_then(|r| at.and_then(|a| r.bay.spots.get(a.spot)).or_else(|| r.bay.spots.iter().find(|s| c.ship.is_some() && s.contains(p))));
        let from = inside(spot.map_or(p, |s| s.floor() + DVec3::Y * LATCH_UP), c.ship.is_some());
        let number = id.map_or(e.index_u32(), |i| i.0);
        say(heard, format!("latch {latch:?} case {number}"), Some(from), Some(Noise::Latch(latch)));
    }

    // Impacts.
    for hit in impacts.read() {
        if hit.speed < SILENT_IMPACT {
            continue;
        }
        let (p, aboard) = match hit.frame {
            FrameRef::Ship(_) => (hit.pos, true),
            FrameRef::Planet(_) => (frame.to_local(hit.pos), false),
        };
        let number = hit.id.unwrap_or_else(|| hit.case.index_u32());
        let track = m.cases.get_mut(&hit.case);
        if let Some(t) = &track
            && t.caught.is_some_and(|c| tick - c < CATCH_QUIET)
        {
            continue;
        }
        let contact = track.map_or(Contact::Hit, |t| {
            let contact = t.put_down.as_mut().map_or(Contact::Hit, |p| p.contact(tick, dt, hit.speed));
            if contact == Contact::Hit {
                t.put_down = None;
            } else {
                // Put there: what it still moves is no slide, and no case breaking loose.
                t.motion.taken();
            }
            contact
        });
        match contact {
            Contact::SetDown => {
                let text = format!("set down case {number} at {:.2} m/s {:.0} kg", hit.speed, hit.mass);
                say(heard, text, Some(inside(p, aboard)), Some(Noise::SetDown { mass: hit.mass as f32 }));
                continue;
            }
            Contact::Settling => continue,
            Contact::Hit => {}
        }
        let text = format!("impact case {number} {:.2} m/s {:.0} kg{}", hit.speed, hit.mass, if aboard { "" } else { " outside" });
        say(heard, text, Some(inside(p, aboard)), Some(Noise::Impact { speed: hit.speed as f32, mass: hit.mass as f32 }));
    }

    // Set down without a touch.
    for (&e, track) in &mut m.cases {
        let Ok((_, c, id, ..)) = w.crates.get(e) else { continue };
        if !track.put_down.as_mut().is_some_and(|p| p.untouched(tick, dt, c.body.pos)) {
            continue;
        }
        let p = if c.ship.is_some() { c.body.pos } else { frame.to_local(c.body.pos) };
        let number = id.map_or(e.index_u32(), |i| i.0);
        say(heard, format!("set down case {number} without a touch {:.0} kg", c.body.mass), Some(inside(p, c.ship.is_some())), Some(Noise::SetDown { mass: c.body.mass as f32 }));
    }

    // The coffee machine.
    for &UseRequest(e) in uses.read() {
        if w.buttons.contains(e) {
            say(heard, "coffee brews".into(), Some(Spot { at: coffee::SPOUT, place: Place::Upper }), Some(Noise::Coffee));
        }
    }

    // The frame under hard flying.
    let contact = grounded || w.support.landed() || w.support.feet.iter().any(|f| f.contact);
    let (stress, accel) = m.hull.step(vel.0.wide(), spin.0.wide(), parked || contact, dt);
    heard.stress = stress as f32;
    match m.creaking {
        None if stress > CREAK_FROM => {
            // The side the hull is pushed from; straight ahead or astern: the other one than last time.
            let lateral = (rot.0.wide().inverse() * accel).x;
            heard.side = if lateral.abs() > 5.0 { -lateral.signum() } else if heard.side > 0.0 { -1.0 } else { 1.0 };
            m.creaking = Some((tick, stress));
            let side = if heard.side > 0.0 { "starboard" } else { "port" };
            say(heard, format!("hull creaks ({side}), stress {stress:.2} at {:.0} m/s2", accel.length()), None, None);
        }
        Some((since, worst)) if stress < CREAK_END => {
            m.creaking = None;
            say(heard, format!("hull quiet after {:.1} s, worst stress {worst:.2}", (tick - since) as f64 * dt), None, None);
        }
        Some((since, worst)) => m.creaking = Some((since, worst.max(stress))),
        None => {}
    }

    // Touchdown.
    let clearance = ship.ground.clearance_at(w.planet.as_ref(), pos.0);
    if let Some(sink) = m.touchdown.step(pos.0, w.planet.up(pos.0), clearance, contact, parked, dt) {
        let from = Spot { at: GEAR_AT, place: Place::Hold };
        say(heard, format!("landing, sink {sink:.2} m/s"), Some(from), Some(Noise::Landing { sink: sink.max(SOFTEST_LANDING) as f32 }));
    }
}

/// The ramp is heard at its hinge, the door in its doorway.
fn mech_spot(trial: &StarterShip, which: Which) -> Spot {
    match which {
        Which::Ramp => Spot { at: trial.geo.anchor("ramp_hinge").at, place: Place::Ramp },
        Which::Door => Spot { at: trial.geo.anchor("door_service").at + DVec3::Y * DOORWAY_UP, place: Place::Upper },
    }
}

#[derive(SystemParam)]
struct Head<'w, 's> {
    players: Query<'w, 's, &'static Player>,
    ships: Query<'w, 's, (&'static Position, &'static Rotation, Option<&'static BodyInterp>, Option<&'static CabinShape>, Option<&'static HelmView>)>,
    floors: Query<'w, 's, (&'static ChildOf, &'static Position, &'static Rotation, &'static ColliderTransform), With<CabinFloor>>,
    cameras: Query<'w, 's, &'static WorldPose, With<MainCamera>>,
    fixed: Res<'w, Time<Fixed>>,
}

impl Head<'_, '_> {
    /// Without a camera (headless) the player's own eye and look.
    fn ears(&self, trial: &StarterShip, window: bool, ramp: f32, door: f32) -> Option<Ears> {
        let ship_e = trial.ship?;
        let (pos, rot, interp, shape, helm) = self.ships.get(ship_e).ok()?;
        let pl = self.players.single().ok()?;
        let frame = cabin_frame(ship_e, (pos, rot), &self.floors);
        let aboard = pl.ship == Some(ship_e);
        let feet = if aboard { pl.w.pos } else { frame.to_local(pl.w.pos) };
        let helm = helm.filter(|_| pl.seated);
        let body = helm.map_or(feet + DVec3::Y * EYE_HEIGHT, |h| h.eye);
        let inside = aboard || pl.seated && shape.is_some_and(|s| s.contains(feet, 0.3));
        let split = (trial.geo.lower_deck + trial.geo.main_deck) * 0.5;
        let zone = if !inside { Place::Outside } else if feet.y < split { Place::Hold } else { Place::Upper };
        let camera = self.cameras.single().ok().filter(|_| window);
        let (eye, look) = match camera {
            // The camera is placed against the ship as drawn, between the ticks.
            Some(c) => {
                let (at, turned) = interp.map_or((pos.0, rot.0.wide()), |i| i.at(self.fixed.overstep_fraction_f64()));
                (turned.inverse() * (c.pos - at), turned.inverse() * c.rot)
            }
            None => match helm {
                Some(h) => (h.eye, h.local_pose(default(), default()).1),
                None => {
                    let (forward, up) = if aboard { (pl.w.forward, pl.cabin_up) } else { (frame.rot.inverse() * pl.w.forward, frame.rot.inverse() * pl.up) };
                    (body, walker_core::look_rot(walker_core::look_dir(forward, up, pl.pitch), up))
                }
            },
        };
        let mess = trial.geo.volumes.iter().find(|v| v.name == "mess").map_or((DVec3::ZERO, DVec3::ZERO), |v| (v.min, v.max));
        Some(Ears { body, zone, eye, look, door, ramp, mess })
    }
}

/// Sends what sounds to the mixer, as this player's head hears it now; in a headless scenario also
/// renders the tick's samples.
#[allow(clippy::too_many_arguments)]
fn speak(
    mut heard: ResMut<Heard>,
    head: Head,
    trial: Res<StarterShip>,
    settings: Res<Settings>,
    tuning: Res<Tuning>,
    audio: Res<ShipAudio>,
    mut log: ResMut<CueLog>,
    live: Option<Res<Live>>,
    net: Option<Res<Net>>,
    script: Option<Res<Script>>,
    mut recording: ResMut<Recording>,
) {
    let Some(ears) = head.ears(&trial, live.is_some(), heard.ramp_open, heard.door_open) else {
        heard.cues.clear();
        return;
    };
    let motor = |which, moving| Motor { moving, hear: ears.hear(mech_spot(&trial, which)) };
    // The plating beside the listener; from outside, the flank amidships.
    let outside = ears.zone == Place::Outside;
    let flank = DVec3::new(HULL_SIDE * if heard.side < 0.0 { -1.0 } else { 1.0 }, if outside { 3.0 } else { ears.body.y }, if outside { 0.0 } else { ears.body.z });
    let state = ShipState {
        volume: settings.master(),
        hull: Hull { stress: heard.stress, hear: ears.hear(Spot { at: flank, place: ears.zone }) },
        engines: Engines { hear: ears.hear(Spot { at: DRIVE_AT, place: Place::Drive }), ..heard.engines },
        slides: heard.slides.iter().map(|&(case, speed_mps, mass_kg, from)| Slide { case, speed_mps, mass_kg, hear: ears.hear(from) }).collect(),
        reactor: {
            let (running, load, dark, trap) = heard.reactor;
            let spot = |name: &str| {
                let at = trial.geo.anchor(name).at;
                let place = if at.y < (trial.geo.lower_deck + trial.geo.main_deck) * 0.5 { Place::Hold } else { Place::Upper };
                Spot { at, place }
            };
            sound_core::Reactor { running, load, dark, trap, stand: ears.hear(spot("start_lever_grip")), hear: ears.hear(spot("reactor")), hull: ears.hear(Spot { at: flank, place: ears.zone }) }
        },
        ramp: motor(Which::Ramp, heard.ramp),
        door: motor(Which::Door, heard.door),
        ..Default::default()
    };
    let who = net.as_deref().map_or("", |n| if n.cfg.host { "[host]" } else { "[guest]" });
    let heard = &mut *heard;
    let mut mixer = audio.mixer.lock().unwrap_or_else(PoisonError::into_inner);
    mixer.set_mix(tuning.sound);
    mixer.set_state(&state);
    heard.shots.retain(|&(id, from)| mixer.update_shot(id, ears.hear(from)));
    for cue in heard.cues.drain(..) {
        if let (Some(from), Some(noise)) = (cue.from, &cue.sound) {
            let hear = ears.hear(from);
            let id = mixer.event(match *noise {
                Noise::Coffee => Event::Coffee { hear },
                Noise::Stop => Event::Scram { hear },
                Noise::Thump => Event::TableThump { hear },
                Noise::Lamp(step) => Event::Lamp { step, hear },
                Noise::Start => Event::ReactorStart { hear },
                Noise::Click(click) => Event::Click { click, hear },
                Noise::Impact { speed, mass } => Event::Impact { speed_mps: speed, mass_kg: mass, hear },
                Noise::Latch(latch) => Event::Latch { latch, hear },
                Noise::SetDown { mass } => Event::SetDown { mass_kg: mass, hear },
                Noise::Catch { speed, mass } => Event::Catch { speed_mps: speed, mass_kg: mass, hear },
                Noise::Landing { sink } => Event::Landing { sink_mps: sink, hear },
            });
            // A press during a brew does nothing.
            if id.is_none() && matches!(noise, Noise::Coffee) {
                continue;
            }
            heard.shots.extend(id.map(|id| (id, from)));
        }
        let bearing = cue.from.map_or(String::new(), |s| format!(" [{}]", ears.bearing(s.at)));
        let line = format!("sound{who}: {:.2} s {}{bearing}", cue.time, cue.text);
        println!("{line}");
        if log.lines.len() >= LINES_MAX {
            log.lines.pop_front();
        }
        log.lines.push_back(line);
    }
    if live.is_none() && script.is_some() && !recording.saved && recording.samples.len() < WAV_MAX {
        let mut buf = [0.0; FRAMES_PER_TICK * 2];
        mixer.render(&mut buf);
        recording.samples.extend(buf.map(|s| (s * f32::from(i16::MAX)).round() as i16));
    }
}

/// The samples of a headless scenario run, until the script is done.
#[derive(Resource, Default)]
struct Recording {
    samples: Vec<i16>,
    saved: bool,
}

/// `ship_sound.wav` and the cue lines, once, into the scenario's output folder.
fn save_recording(script: Res<Script>, mut recording: ResMut<Recording>, log: Res<CueLog>) {
    if !script.done || recording.saved || recording.samples.is_empty() {
        return;
    }
    recording.saved = true;
    let samples = std::mem::take(&mut recording.samples);
    let lines: String = log.lines.iter().map(|l| format!("{l}\n")).collect();
    let dir = &script.out_dir;
    let written = std::fs::create_dir_all(dir)
        .and_then(|()| output::write_wav(&dir.join("ship_sound.wav"), &samples))
        .and_then(|()| std::fs::write(dir.join("ship_sound.log"), lines));
    match written {
        Ok(()) => println!("sound: {:.1} s recorded to {}", samples.len() as f64 / f64::from(SAMPLE_RATE * 2), dir.join("ship_sound.wav").display()),
        Err(e) => println!("sound: recording not written: {e}"),
    }
}
