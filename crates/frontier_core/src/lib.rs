//! Spike `frontier-port`: a small port on real planet ground. Finds building sites, lays out a
//! walkable port by competing methods, measures what breaks, and runs the few people who live
//! there while the crew is away. No Bevy types, seeded, the same result on every run.
//!
//! Metres and seconds. Site frame: x east, y north, z up as height above the base radius.
pub mod draw;
pub mod explore;
pub mod ground;
pub mod layout;
pub mod measure;
pub mod sites;
pub mod story;
pub mod town;

pub use campaign_core::Rng;
pub use glam::{DVec2, dvec2};
