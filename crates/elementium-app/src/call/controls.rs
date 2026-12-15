//! In-call controls for the Bevy app (T110, FR-015).
//!
//! The controls themselves live in the core ([`photon_core::call::controls`]). This module
//! fixes their share seam to the app's [`AppShare`], and holds the Bevy side: the request
//! message, the status resource and the plugin that registers them.

use bevy::prelude::*;

pub use crate::share::control::{AppShare, ScreenBackends, ShareControlsExt, ShareError};
pub use photon_core::call::controls::{
    CallControlRequest, MediaTap, ShareChange, ShareControl, ShareState, error_chain,
};
use photon_core::call::controls::ControlsStatus as CoreControlsStatus;

/// The call controls with the app's share code behind them.
pub type CallControls<A, C> = photon_core::call::controls::CallControls<A, C, AppShare>;

/// Why a control failed, with the app's share errors.
pub type ControlsError = photon_core::call::controls::ControlsError<ShareError>;

/// A [`CallControlRequest`] as a Bevy message: the plain request is what the call task takes,
/// and this wrapper is what a UI writes.
#[derive(Message, Debug, Clone, PartialEq, Eq, Deref)]
pub struct CallControlMsg(pub CallControlRequest);

impl From<CallControlRequest> for CallControlMsg {
    fn from(request: CallControlRequest) -> Self {
        Self(request)
    }
}

impl From<CallControlMsg> for CallControlRequest {
    fn from(message: CallControlMsg) -> Self {
        message.0
    }
}

/// What the controls show right now: the core's status as a Bevy resource, which the call
/// owner copies the core's value into.
#[derive(Resource, Debug, Clone, Default, PartialEq, Eq, Deref, DerefMut)]
pub struct ControlsStatus(pub CoreControlsStatus);

impl From<CoreControlsStatus> for ControlsStatus {
    fn from(status: CoreControlsStatus) -> Self {
        Self(status)
    }
}

/// Registers the request message and the status resource. The system that applies requests
/// belongs to whoever owns the session.
pub struct ControlsPlugin;

impl Plugin for ControlsPlugin {
    fn build(&self, app: &mut App) {
        app.add_message::<CallControlMsg>()
            .init_resource::<ControlsStatus>();
    }
}
