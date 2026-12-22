//! The ship's shared moving parts on the wire (#391). The host owns them; a guest asks for an
//! intent (never "toggle", so two players asking at once do not undo each other) and hears the
//! host's state. An ask carries no position: the host knows where the asker stands.
use serde::{Deserialize, Serialize};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Part {
    Ramp,
    Door,
}

/// The control an ask was made at.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Control {
    Outside,
    Inside,
    DoorAft,
    DoorForward,
    Release,
}

/// Client to host.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct ShipAsk {
    /// The asker's request number, from 1.
    pub seq: u32,
    pub part: Part,
    pub control: Control,
    /// Drive towards open (`true`) or closed.
    pub open: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum LeafMotion {
    Closed,
    Opening,
    Open,
    Closing,
    Stopped,
}

#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct LeafState {
    /// 0 closed .. 1 open.
    pub pos: f64,
    pub motion: LeafMotion,
    /// The direction it last moved in was towards open (decides what a stopped leaf does next).
    pub opening: bool,
    pub blocked: bool,
    pub powered: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum RefuseReason {
    OutOfReach,
    /// The ship does not stand on its feet.
    Interlock,
    NoPower,
    /// The host has no fresh pose of the asker, or does not know the control.
    Unknown,
}

/// Host to clients.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub enum ShipNews {
    /// Every shared part as it is at host time `t`. `ack` is the last request number of the
    /// receiver the host has decided (0: none): older states do not undo a newer prediction.
    State { t: f64, ack: u32, landed: bool, ramp: LeafState, door: LeafState },
    Refused { seq: u32, part: Part, reason: RefuseReason },
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::wire::{decode, encode, ToClient, ToHost};

    #[test]
    fn every_ship_ask_travels_as_it_is() {
        for part in [Part::Ramp, Part::Door] {
            for control in [Control::Outside, Control::Inside, Control::DoorAft, Control::DoorForward, Control::Release] {
                for open in [true, false] {
                    let ask = ShipAsk { seq: 4, part, control, open };
                    assert_eq!(decode::<ToHost>(&encode(&ToHost::Ship(ask))), Some(ToHost::Ship(ask)));
                }
            }
        }
    }

    #[test]
    fn every_ship_news_travels_as_it_is() {
        let leaf = |motion| LeafState { pos: 0.375, motion, opening: true, blocked: false, powered: true };
        let mut news: Vec<ShipNews> = [LeafMotion::Closed, LeafMotion::Opening, LeafMotion::Open, LeafMotion::Closing, LeafMotion::Stopped]
            .into_iter()
            .map(|m| ShipNews::State { t: 12.5, ack: 3, landed: true, ramp: leaf(m), door: leaf(m) })
            .collect();
        for reason in [RefuseReason::OutOfReach, RefuseReason::Interlock, RefuseReason::NoPower, RefuseReason::Unknown] {
            news.push(ShipNews::Refused { seq: 2, part: Part::Door, reason });
        }
        for n in news {
            match decode::<ToClient>(&encode(&ToClient::Ship(n))) {
                Some(ToClient::Ship(back)) => assert_eq!(back, n),
                other => panic!("the ship news: {other:?}"),
            }
        }
    }
}
