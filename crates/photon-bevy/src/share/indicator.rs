//! The what's-being-shared indicator (FR-020).
//!
//! The model, [`ShareIndicator`], lives in the core and the state that holds it in
//! `photon-native`. [`ShareIndicatorState`] wraps that state as a Bevy resource.

use bevy::prelude::*;

pub use photon_core::call::indicator::{AudioIndicator, ShareIndicator, VideoIndicator};
use photon_native::share::indicator::ShareIndicatorState as State;

/// The indicator on screen, if a share is starting or active.
#[derive(Resource, Debug, Default, Deref, DerefMut)]
pub struct ShareIndicatorState(State);
