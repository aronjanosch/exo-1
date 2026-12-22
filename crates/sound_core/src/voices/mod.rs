//! One module per voice. A lasting voice follows the state and yields a sample; a one-shot joins
//! `pool::Shot`.
pub mod engines;
pub mod impact;
pub mod latch;
pub mod pool;
pub mod slide;
