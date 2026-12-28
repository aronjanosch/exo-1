//! The delivery order in co-op (#391). The host owns it; a guest names the step it saw on offer and
//! the order it belongs to, so a repeated or late ask does nothing: never a second payment, never
//! an "accept" that turns into "next".
use serde::{Deserialize, Serialize};

/// Client to host.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum OrderAsk {
    Accept { job: u64 },
    /// Clear the receipt of `job` and show the next offer.
    Next { job: u64 },
    /// Hand in what rests in the receiver bay for `job`.
    HandIn { job: u64 },
    /// Only the finds seen in the bay at the time of the press.
    Sell { finds: [bool; 3] },
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum OrderNo {
    /// That step is not on offer any more.
    Outdated,
    OutOfReach,
    /// The host has no fresh pose of the asker.
    Unknown,
}

/// Host to clients.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub enum OrderNews {
    /// `display_core::home_run::OrderState` (that crate sits above this one).
    State(serde_json::Value),
    Refused(OrderNo),
}

/// What is on offer at the start of a tick. Each step is admitted once: of two equal asks in one
/// tick the first counts.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct OnOffer {
    pub accept: Option<u64>,
    pub next: Option<u64>,
    pub hand_in: Option<u64>,
    pub finds: [bool; 3],
}

impl OnOffer {
    /// Whether `ask` still stands; it is used up then.
    pub fn admit(&mut self, ask: OrderAsk) -> bool {
        let (slot, job) = match ask {
            OrderAsk::Sell { finds } => {
                if !finds.contains(&true) || finds != self.finds {
                    return false;
                }
                self.finds = [false; 3];
                return true;
            }
            OrderAsk::Accept { job } => (&mut self.accept, job),
            OrderAsk::Next { job } => (&mut self.next, job),
            OrderAsk::HandIn { job } => (&mut self.hand_in, job),
        };
        if *slot != Some(job) {
            return false;
        }
        *slot = None;
        true
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::wire::{decode, encode, ToClient, ToHost};

    #[test]
    fn a_repeated_or_outdated_ask_is_not_admitted() {
        let mut desk = OnOffer { accept: Some(3), ..Default::default() };
        assert!(!desk.admit(OrderAsk::Next { job: 3 }), "an accept on offer is no next");
        assert!(!desk.admit(OrderAsk::Accept { job: 2 }), "an older order");
        assert!(desk.admit(OrderAsk::Accept { job: 3 }));
        assert!(!desk.admit(OrderAsk::Accept { job: 3 }), "the second of two in a tick");
        let mut running = OnOffer { hand_in: Some(3), ..Default::default() };
        assert!(!running.admit(OrderAsk::Accept { job: 3 }), "already accepted");
        assert!(running.admit(OrderAsk::HandIn { job: 3 }));
        assert!(!running.admit(OrderAsk::HandIn { job: 3 }));
        let mut paid = OnOffer { next: Some(3), ..Default::default() };
        assert!(!paid.admit(OrderAsk::HandIn { job: 3 }), "paid already");
        assert!(!paid.admit(OrderAsk::Accept { job: 3 }));
        assert!(paid.admit(OrderAsk::Next { job: 3 }));
    }

    #[test]
    fn salvage_sale_is_bound_to_the_actual_finds() {
        let finds = [true, false, false];
        let ask = OrderAsk::Sell { finds };
        assert_eq!(decode::<ToHost>(&encode(&ToHost::Order(ask))), Some(ToHost::Order(ask)));
        let mut bay = OnOffer { finds, ..Default::default() };
        assert!(bay.admit(ask));
        assert!(!bay.admit(ask));
        bay.finds = [false, false, true];
        assert!(!bay.admit(ask));
        assert!(bay.admit(OrderAsk::Sell { finds: [false, false, true] }));
    }

    #[test]
    fn the_order_travels_as_it_is() {
        for ask in [OrderAsk::Accept { job: 1 }, OrderAsk::Next { job: 2 }, OrderAsk::HandIn { job: u64::MAX }] {
            assert_eq!(decode::<ToHost>(&encode(&ToHost::Order(ask))), Some(ToHost::Order(ask)));
        }
        for news in [OrderNews::State(serde_json::json!({"desk": "None", "route": true})), OrderNews::Refused(OrderNo::Outdated), OrderNews::Refused(OrderNo::OutOfReach), OrderNews::Refused(OrderNo::Unknown)] {
            match decode::<ToClient>(&encode(&ToClient::Order(news.clone()))) {
                Some(ToClient::Order(back)) => assert_eq!(back, news),
                other => panic!("the order news: {other:?}"),
            }
        }
    }
}
