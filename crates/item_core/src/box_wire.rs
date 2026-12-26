//! Junction box 1 of the starter ship on the wire (#395). The host owns it; a guest asks for a
//! state (never "toggle") and hears the host's. An ask carries no position: the host knows where
//! the asker stands.
use serde::{Deserialize, Serialize};

/// Client to host.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum BoxAsk {
    /// The wrench is held on the box.
    Start,
    /// Let go, looked or walked away, changed the tool.
    Stop,
    /// The engines' switch on the box.
    Switch { on: bool },
    /// The cabin power's switch beside it.
    Cabin { on: bool },
}

/// Something that happened to the box.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum BoxEventKind {
    Damaged,
    Smoking,
    Ignited,
    Repaired,
    /// A damaged, cool box spits a short burst of sparks: often right after a blow, then now and
    /// then, the reminder that it is still broken. Sparks, the light's flicker and the crackle hang on this.
    Sparked,
}

#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct BoxState {
    /// 1 whole .. 0.
    pub condition: f64,
    /// 0 cool .. 1 burning.
    pub heat: f64,
    /// It has burned once.
    pub burnt: bool,
    pub engines_on: bool,
    pub cabin_on: bool,
    /// The player who repairs it now.
    pub repairer: Option<u32>,
    /// Share of the engines' power the box lets through.
    pub pass: f64,
}

/// Host to clients.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub enum BoxNews {
    /// On every change, several times a second while something moves, and to a peer that joins.
    State(BoxState),
    /// Once; `at` is in the ship frame.
    Happened { what: BoxEventKind, at: [f64; 3] },
    /// The host did not start, or ended, this player's repair or switch: reach, tool or another player.
    Refused,
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::wire::{decode, encode, ToClient, ToHost};

    #[test]
    fn asks_and_news_travel_as_they_are() {
        for ask in [BoxAsk::Start, BoxAsk::Stop, BoxAsk::Switch { on: false }, BoxAsk::Cabin { on: false }] {
            assert_eq!(decode::<ToHost>(&encode(&ToHost::Box(ask))), Some(ToHost::Box(ask)));
        }
        let state = BoxState { condition: 0.59, heat: 0.25, burnt: true, engines_on: false, cabin_on: true, repairer: Some(2), pass: 0.3 };
        for news in [BoxNews::State(state), BoxNews::Happened { what: BoxEventKind::Ignited, at: [-2.6, 2.05, 4.22] }, BoxNews::Refused] {
            match decode::<ToClient>(&encode(&ToClient::Box(news))) {
                Some(ToClient::Box(back)) => assert_eq!(back, news),
                other => panic!("the box news: {other:?}"),
            }
        }
    }
}
