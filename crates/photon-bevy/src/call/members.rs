//! Who is in the call this device holds: this device first, then everyone else subscribed to.
//!
//! [`CallMembers`] is the UI's copy, written by the call owner with the rest of the call's
//! status. Only the user id is known for a person, so that is what the lines show.

use bevy::prelude::*;

pub use photon_core::call::members::{CallMembers, Speaking};

/// [`CallMembers`] as a Bevy resource: the call owner copies the core's value into it.
#[derive(Resource, Debug, Clone, Default, PartialEq, Eq, Deref, DerefMut)]
pub struct CallMembersRes(pub CallMembers);

/// [`Speaking`] as a Bevy resource: the call owner copies the core's value into it.
#[derive(Resource, Debug, Clone, Default, PartialEq, Eq, Deref, DerefMut)]
pub struct SpeakingRes(pub Speaking);
