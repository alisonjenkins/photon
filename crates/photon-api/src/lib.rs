//! The contract between the Photon core and every GUI (spec 016).
//!
//! This crate depends on `elementium-types` only: no async runtime, no GUI toolkit, no
//! Matrix SDK. GUIs depend on it and never on `photon-core`.

pub mod ids;
pub mod observable;

pub use ids::{DeviceId, DraftId, EventId, Millis, RoomId, UserId, Volume};
