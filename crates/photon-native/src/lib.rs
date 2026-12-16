//! The native call stack behind the contracts (spec 016, R17, T065).
//!
//! `photon-core` may not link the concrete call back-ends, so each binary injects them at
//! its wiring point. This crate is that wiring, written once: the device, encoder, capture
//! and share code that used to live in `photon-bevy`, free of any GUI toolkit
//! (`scripts/check-crate-boundaries.sh` refuses `bevy`, `winit`, `iced` and `wgpu` here).
//! A binary builds a call from these parts the same way whichever front end it has.

#[cfg(target_os = "linux")]
pub mod devices;

#[cfg(target_os = "linux")]
pub mod native_encoders;
pub mod share;
pub mod stream_share;
