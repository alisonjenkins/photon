//! Who in the held call has their microphone off, so each tile can say so.
//!
//! The media reports who is sending microphone audio ([`MediaSession::microphone_senders`]);
//! a member it leaves out is muted, however they muted: Element Call keeps the track and
//! flags it muted, Photon unpublishes it, and a client that joins muted never publishes one.
//! This device's own microphone is known from its controls, not from the SFU.
//!
//! [`MediaSession::microphone_senders`]: elementium_platform::call_media::MediaSession::microphone_senders

use bevy::prelude::*;

pub use photon_core::call::mic_muted::MicMuted;

/// [`MicMuted`] as a Bevy resource: the call owner copies the core's value into it.
#[derive(Resource, Debug, Clone, Default, PartialEq, Eq, Deref, DerefMut)]
pub struct MicMutedRes(pub MicMuted);
