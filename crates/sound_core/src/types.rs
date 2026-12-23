//! What the game tells the mixer. Numbers are taken as they come; the mixer clamps them.

/// The mix the owner judges in play. Levels in dB on top of the built-in mix; the default changes
/// nothing. The mixer clamps what it is given.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Mix {
    /// Set-downs and other gentle contacts.
    pub set_down_db: f32,
    pub latch_db: f32,
    /// The grab that catches a sliding case.
    pub catch_db: f32,
    pub slam_db: f32,
    /// Engines, hull creaks and sliding cargo.
    pub lasting_db: f32,
    /// The running reactor: hum, fans and pot.
    pub hum_db: f32,
    /// The dark ship: wind and cooling ticks.
    pub quiet_db: f32,
    pub stop_db: f32,
    /// A case this fast or faster slams (m/s).
    /// The start-up: the five lamps and the charge whine.
    pub lamp_db: f32,
    /// The catch.
    pub start_db: f32,
    /// Switches, lever and cover.
    pub click_db: f32,
    pub slam_mps: f32,
}

impl Default for Mix {
    fn default() -> Mix {
        // Set-downs are told apart by the game, so whatever hits faster than this is an
        // accident: flight hits are about 2 to 5.7, a shove 10.
        Mix { set_down_db: 0.0, latch_db: 0.0, catch_db: 0.0, slam_db: 0.0, lasting_db: 0.0, hum_db: 0.0, quiet_db: 0.0, stop_db: 0.0, lamp_db: 0.0, start_db: 0.0, click_db: 0.0, slam_mps: 2.8 }
    }
}

/// How a source reaches THIS listener. Every client computes it for its own player.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Hear {
    pub distance_m: f32,
    pub barrier: Barrier,
    /// Direction from the listener's head to the source in head space: x right, y up, z back,
    /// as a camera. Any length; zero or not finite is centred.
    pub dir: [f32; 3],
    /// The space the SOURCE is in: it answers with that room's echoes, through the same barrier.
    pub room: Room,
}

/// A space of the ship, or the open.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Room {
    /// No answer at all.
    #[default]
    Dry,
    /// Big, steel, a long tail.
    Hold,
    /// The upper deck and the bridge: short and fluttering.
    Corridor,
    /// Small, warm, dark.
    Mess,
    /// No walls: the ground and one far echo.
    Outside,
}

/// A sound with two takes to choose between.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Part {
    Slam,
    Latch,
    Engines,
    Coffee,
    Ramp,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Take {
    #[default]
    A,
    B,
}

impl Part {
    pub const ALL: [Part; 5] = [Part::Slam, Part::Latch, Part::Engines, Part::Coffee, Part::Ramp];

    pub fn name(self) -> &'static str {
        ["slam", "latch", "engines", "coffee", "ramp"][self as usize]
    }

    /// The take's short name; `None` while there is no such take yet.
    pub fn take_name(self, take: Take) -> Option<&'static str> {
        match (self, take) {
            (Part::Slam, Take::A) => Some("heavy crash"),
            (Part::Slam, Take::B) => Some("ringing gong"),
            (Part::Latch, Take::A) => Some("bolt clunk"),
            (Part::Latch, Take::B) => Some("spring bell"),
            (_, Take::A) => Some("current sound"),
            (_, Take::B) => None,
        }
    }
}

impl Hear {
    pub const HERE: Hear = Hear { distance_m: 0.0, barrier: Barrier::Clear, dir: [0.0; 3], room: Room::Dry };

    /// Centred, until `toward` says where it is.
    pub fn new(distance_m: f32, barrier: Barrier) -> Hear {
        Hear { distance_m, barrier, dir: [0.0; 3], room: Room::Dry }
    }

    pub fn in_room(self, room: Room) -> Hear {
        Hear { room, ..self }
    }

    pub fn toward(self, dir: [f32; 3]) -> Hear {
        Hear { dir, ..self }
    }
}

/// A one-shot that is sounding, to move it while it does (`ShipSound::update_shot`).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct ShotId(pub(crate) u64);

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub enum Barrier {
    /// Same room.
    #[default]
    Clear,
    /// Through a doorway, 0 = shut .. 1 = open.
    Door { open: f32 },
    /// Other deck or bulkhead (hold -> bridge).
    Hull,
    /// Listener outside the ship.
    Outside,
}

/// Default = a silent ship.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct ShipState {
    pub volume: f32,
    pub engines: Engines,
    pub hull: Hull,
    pub reactor: Reactor,
    pub junction: Junction,
    pub slides: Vec<Slide>,
    pub ramp: Motor,
    pub door: Motor,
    pub extinguisher: Extinguisher,
    pub fire: Fire,
    pub alarm: Alarm,
}

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Engines {
    pub on: bool,
    /// Main thrust share, 0..1.
    pub effort: f32,
    /// Turning and side thrust share, 0..1.
    pub jets: f32,
    /// Share of the power the drive is missing, 0..1: on batteries it labours.
    pub starve: f32,
    pub hear: Hear,
}

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Hull {
    /// 0 = the cabin field swallows the manoeuvre, 1 = the field's cap.
    pub stress: f32,
    pub hear: Hear,
}

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Reactor {
    pub running: bool,
    pub load: f32,
    /// A ship whose reactor is out: wind and cooling ticks.
    pub dark: bool,
    /// The trap's charge while priming, 0..1: the whine.
    pub trap: f32,
    /// The start stand.
    pub stand: Hear,
    /// The reactor itself.
    pub hear: Hear,
    /// The plating beside the listener, which carries the hum, the fans and the wind.
    pub hull: Hear,
}

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Junction {
    pub damage: f32,
    pub load: f32,
    pub heat: f32,
    pub hear: Hear,
}

/// A case is listed from "slide start" to "slide end".
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Slide {
    /// Any stable id.
    pub case: u32,
    pub speed_mps: f32,
    pub mass_kg: f32,
    pub hear: Hear,
}

/// Ramp and door: start and stop clunks come from the edges of `moving`.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Motor {
    pub moving: bool,
    pub hear: Hear,
}

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Extinguisher {
    pub spraying: bool,
    pub dry: bool,
    pub on_fire: bool,
    pub hear: Hear,
}

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Fire {
    pub intensity: f32,
    pub hear: Hear,
}

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Alarm {
    pub level: AlarmLevel,
    pub hear: Hear,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum AlarmLevel {
    #[default]
    Off,
    Warn,
    Danger,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Event {
    Impact { speed_mps: f32, mass_kg: f32, hear: Hear },
    /// A case put down on purpose, at its first contact and instead of that contact's `Impact`.
    SetDown { mass_kg: f32, hear: Hear },
    /// A sliding case caught by hand.
    Catch { speed_mps: f32, mass_kg: f32, hear: Hear },
    Latch { latch: Latch, hear: Hear },
    Landing { sink_mps: f32, hear: Hear },
    /// The reactor catches.
    ReactorStart { hear: Hear },
    /// STOP.
    Scram { hear: Hear },
    /// One of the start stand's five lamps lights: `step` 1..=5.
    Lamp { step: u8, hear: Hear },
    /// A control at the start stand moves.
    Click { click: Click, hear: Hear },
    /// The hit on JB-1.
    Sparks { strength: f32, hear: Hear },
    /// One whole brew, about 8 s.
    Coffee { hear: Hear },
    /// A flat hand frees the terrain table's jammed corner.
    TableThump { hear: Hear },
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Click {
    Switch,
    Lever,
    Cover,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Latch {
    Secure,
    Release,
    Refused,
}
