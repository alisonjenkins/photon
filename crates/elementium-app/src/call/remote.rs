//! How the other people in the call play: each one's volume, and whose screen share is
//! watched.
//!
//! A remote screen share is opt in. Its tile stays hidden and its audio silent until the user
//! asks to watch it, and a share that ends is forgotten, so the next one is opt in again.
//! Volume is per Matrix user, so every device of theirs follows it, and lasts for the call.
//! A share's audio has a volume of its own, apart from the sharer's voice.

use bevy::prelude::*;

pub use photon_core::call::remote::{
    FULL_VOLUME_PERCENT, MAX_VOLUME_PERCENT, RemoteMedia, RemotePlayback, VOLUME_STEP_PERCENT,
    gain_of, visible_tiles,
};

/// [`RemoteMedia`] as a Bevy resource: the call owner copies the core's value into it.
#[derive(Resource, Debug, Clone, Default, PartialEq, Eq, Deref, DerefMut)]
pub struct RemoteMediaRes(pub RemoteMedia);
