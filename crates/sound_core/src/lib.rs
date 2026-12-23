//! The ship's voices, synthesised: state and events in, stereo samples out. No engine types, so the
//! game, the tests and the render tool drive the same mixer.

mod dsp;
mod hear;
mod mixer;
mod reverb;
mod types;
mod voices;

pub use mixer::ShipSound;
pub use types::*;

pub const SAMPLE_RATE: u32 = 44_100;
