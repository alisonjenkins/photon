//! The microphone's processing back-ends (spec 020, lane V2).
//!
//! Each implements a stage trait from `elementium_platform::voice`, so the core's chain runs
//! it without knowing which engine it is. They are pure Rust and build for the browser too.

pub mod rnnoise;

pub use rnnoise::RnnoiseSuppressor;
