//! Where a call gets the decoders for what other people send.
//!
//! Those bytes come from strangers, and every decoder is a C library, so the app decodes them
//! in a confined child process (spec 010, `photon-decoder`). The call code knows only these
//! traits, and whoever builds the call says which decoders it gets.

use std::time::Instant;

use photon_platform::DecoderStats;
use photon_platform::{BoxError, SlotFrame};
use photon_types::{AudioFrame, PlaintextMedia};

use crate::video::VideoCodec;

/// A packet that was not decoded. The next one may be: hand it over as usual.
#[derive(Debug, thiserror::Error)]
#[error(transparent)]
pub struct RemoteDecodeError(BoxError);

impl RemoteDecodeError {
    #[must_use]
    pub fn new(cause: impl Into<BoxError>) -> Self {
        Self(cause.into())
    }
}

/// A track nothing of is decoded, because its packets kept crashing the decoder.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Pause {
    /// When it is tried again by itself. `None`: never, not even when asked.
    pub retry_at: Option<Instant>,
}

/// Makes the decoders for a call's remote tracks, one per track.
///
/// `stream` names whose track it is, the same each time that person publishes it. What the
/// decoder remembers against it, crashes above all, then outlives the track.
pub trait RemoteDecoders: Send + Sync {
    /// A decoder for a new video track.
    ///
    /// # Errors
    ///
    /// [`RemoteDecodeError`] when there is none for `codec`.
    fn video(
        &self,
        codec: VideoCodec,
        stream: Option<&str>,
    ) -> Result<Box<dyn RemoteVideoDecoder>, RemoteDecodeError>;

    /// A decoder for a new audio track. It gives 48 kHz stereo.
    ///
    /// # Errors
    ///
    /// [`RemoteDecodeError`] when the decoder cannot start.
    fn audio(&self, stream: Option<&str>)
    -> Result<Box<dyn RemoteAudioDecoder>, RemoteDecodeError>;

    /// Try `stream` again now if it is paused, rather than when its wait is over.
    fn retry(&self, _stream: &str) {}

    /// How the decoders are doing, one entry for each kind of media.
    fn stats(&self) -> Vec<DecoderStats> {
        Vec::new()
    }
}

/// Decodes one remote video track.
pub trait RemoteVideoDecoder: Send {
    /// Decode one packet for a frame slot, which shows only the newest picture.
    ///
    /// With `on_gpu`, the picture may be lent from GPU memory rather than given as pixels.
    ///
    /// # Errors
    ///
    /// [`RemoteDecodeError`] when the packet was refused. A keyframe may help.
    fn decode(
        &mut self,
        packet: &PlaintextMedia,
        on_gpu: bool,
    ) -> Result<Option<SlotFrame>, RemoteDecodeError>;

    /// Whether the track is paused.
    fn paused(&self) -> Option<Pause> {
        None
    }
}

/// Decodes one remote audio track.
pub trait RemoteAudioDecoder: Send {
    /// Decode one Opus packet, whatever its length.
    ///
    /// # Errors
    ///
    /// [`RemoteDecodeError`] when the packet was refused.
    fn decode(&mut self, packet: &PlaintextMedia) -> Result<AudioFrame, RemoteDecodeError>;

    /// As [`Self::decode`], where the `lost` packets right before this one never came. The
    /// sound that fills in for them comes first, as far as there is a use in any.
    ///
    /// Only for packets that are known to be lost: filling in for one that is not spoils the
    /// sound of those that follow.
    ///
    /// # Errors
    ///
    /// As [`Self::decode`].
    fn decode_after_loss(
        &mut self,
        packet: &PlaintextMedia,
        lost: u8,
    ) -> Result<AudioFrame, RemoteDecodeError> {
        let _ = lost;
        self.decode(packet)
    }

    /// Whether the track is paused.
    fn paused(&self) -> Option<Pause> {
        None
    }
}
