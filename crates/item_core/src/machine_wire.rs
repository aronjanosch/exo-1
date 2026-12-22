//! The reactor (#394) and the terrain table's jam (#399) aboard the flying ship on the wire. The host owns it; a guest asks for a
//! state (never "toggle") and hears the host's. An ask carries no position: the host knows where
//! the asker stands.
use crate::wire::StartStage;
use serde::{Deserialize, Serialize};

/// Client to host.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum MachineAsk {
    /// Start switch 0..2 on or off.
    Switch { i: u8, on: bool },
    /// The START lever to detent 0..2 (`reactor_core::startup::LEVER_*`).
    Lever(u8),
    LiftCover,
    Stop,
    /// Free the terrain table's jammed corner.
    Thump,
}

#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct ReactorState {
    pub stage: StartStage,
    pub switches: [bool; 3],
    pub lever: u8,
    pub cover: bool,
    /// The trap's charge, 0..1.
    pub trap: f32,
    /// Share of the thrust the flight gets, 0..1.
    pub thrust: f32,
    /// 0 dark .. 1 running.
    pub glow: f32,
    /// STOPs that worked since the start.
    pub stops: u32,
}

/// Host to clients.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub enum MachineNews {
    /// On every change, several times a second while something moves, and to a peer that joins.
    Reactor(ReactorState),
    /// The asker stood too far away, or the host has no fresh pose of it.
    OutOfReach,
    /// The control no longer offered that when the ask arrived.
    NotNow,
    /// The terrain table's jammed corner 1..4, 0 free: on a change and to a peer that joins.
    TableJam(u8),
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::wire::{decode, encode, ToClient, ToHost};

    #[test]
    fn asks_and_news_travel_as_they_are() {
        for ask in [MachineAsk::Switch { i: 2, on: true }, MachineAsk::Lever(1), MachineAsk::LiftCover, MachineAsk::Stop, MachineAsk::Thump] {
            assert_eq!(decode::<ToHost>(&encode(&ToHost::Machine(ask))), Some(ToHost::Machine(ask)));
        }
        let state = ReactorState { stage: StartStage::Prime, switches: [true, false, true], lever: 1, cover: true, trap: 0.4, thrust: 0.25, glow: 0.0, stops: 3 };
        for news in [MachineNews::Reactor(state), MachineNews::OutOfReach, MachineNews::NotNow, MachineNews::TableJam(3)] {
            match decode::<ToClient>(&encode(&ToClient::Machine(news))) {
                Some(ToClient::Machine(back)) => assert_eq!(back, news),
                other => panic!("the machine news: {other:?}"),
            }
        }
    }
}
