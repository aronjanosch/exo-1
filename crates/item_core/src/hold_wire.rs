//! The fire in the starter ship's hold on the wire (#395). The host owns it; the guests only hear.
use serde::{Deserialize, Serialize};

/// Host to clients: the whole fire, on every change a few times a second and to a peer that joins.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct HoldNews {
    /// Burning squares of the hold's grid and their height, 1..255 for up to 1.
    pub cells: Vec<(u8, u8)>,
    /// 0 clear .. 255 full of smoke.
    pub smoke: u8,
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::wire::{decode, encode, ToClient};

    #[test]
    fn the_fire_travels_as_it_is() {
        for news in [HoldNews::default(), HoldNews { cells: vec![(1, 102), (11, 255)], smoke: 77 }] {
            match decode::<ToClient>(&encode(&ToClient::Hold(news.clone()))) {
                Some(ToClient::Hold(back)) => assert_eq!(back, news),
                other => panic!("the hold's news: {other:?}"),
            }
        }
    }
}
