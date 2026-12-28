//! types, in f64 (concept repo `design/interaction.md`).
//! All values are starting points for the playtest.
pub mod authority;
pub mod box_wire;
pub mod hold_wire;
pub mod container;
pub mod defs;
pub mod discovery_wire;
pub mod inventory;
pub mod supply;
pub mod cargo_wire;
pub mod machine_wire;
pub mod order_wire;
pub mod ship_wire;
pub mod wire;

pub use authority::{Action, Client, Event, FrameRef, Host, Loose, LooseId, Placement, PlayerId, Reject, Request};
pub use defs::{ItemDef, ItemDefs, Take};
pub use inventory::{Inventory, BAR_SLOTS, CANISTER_TAG, SUIT_TAG};
pub use authority::RackId;
