//! What the game tells the mixer. Numbers are taken as they come; the mixer clamps them.

/// How a source reaches THIS listener. Every client computes it for its own player.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Hear {
    pub distance_m: f32,
    pub barrier: Barrier,
    /// Direction from the listener's head to the source in head space: x right, y up, z back,
    /// as a camera. Any length; zero or not finite is centred.
    pub dir: [f32; 3],
}

impl Hear {
    pub const HERE: Hear = Hear { distance_m: 0.0, barrier: Barrier::Clear, dir: [0.0; 3] };

    /// Centred, until `toward` says where it is.
    pub fn new(distance_m: f32, barrier: Barrier) -> Hear {
        Hear { distance_m, barrier, dir: [0.0; 3] }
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
    pub hear: Hear,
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
    Latch { latch: Latch, hear: Hear },
    Landing { sink_mps: f32, hear: Hear },
    ReactorStart { hear: Hear },
    Scram { hear: Hear },
    /// The hit on JB-1.
    Sparks { strength: f32, hear: Hear },
    /// One whole brew, about 8 s.
    Coffee { hear: Hear },
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Latch {
    Secure,
    Release,
    Refused,
}
