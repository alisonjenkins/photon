//! Where a call gets the decoders for what other people send.
//!
//! Those bytes come from strangers, and every decoder is a C library, so the app decodes them
//! in a confined child process (spec 010, `photon-decoder`). The call code knows only these
//! traits, and whoever builds the call says which decoders it gets.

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

/// Makes the decoders for a call's remote tracks, one per track.
pub trait RemoteDecoders: Send + Sync {
    /// A decoder for a new video track.
    ///
    /// # Errors
    ///
    /// [`RemoteDecodeError`] when there is none for `codec`.
    fn video(&self, codec: VideoCodec) -> Result<Box<dyn RemoteVideoDecoder>, RemoteDecodeError>;

    /// A decoder for a new audio track. It gives 48 kHz stereo.
    ///
    /// # Errors
    ///
    /// [`RemoteDecodeError`] when the decoder cannot start.
    fn audio(&self) -> Result<Box<dyn RemoteAudioDecoder>, RemoteDecodeError>;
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
}

/// Decodes one remote audio track.
pub trait RemoteAudioDecoder: Send {
    /// Decode one Opus packet, whatever its length.
    ///
    /// # Errors
    ///
    /// [`RemoteDecodeError`] when the packet was refused.
    fn decode(&mut self, packet: &PlaintextMedia) -> Result<AudioFrame, RemoteDecodeError>;
}
