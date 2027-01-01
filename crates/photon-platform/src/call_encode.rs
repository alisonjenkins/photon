//! The encoding a call's send pipeline needs from the machine.
//!
//! Video and Opus encoders, and the picture and sample work around them that needs native
//! code: colour conversion, scaling, JPEG decoding and resampling.
//!
//! Decided 2026-12-15 (T049a): a port of its own rather than [`VideoEncoderFactory`]. The
//! pipeline asks an encoder for a keyframe ahead of the frame rather than with it, hands a
//! camera's JPEG straight to encoders that decode on the GPU, takes several packets from one
//! picture, and encodes Opus. The factory's one-picture-in, one-frame-out encoder has none of
//! that, and widening it would change every implementation for one caller.
//!
//! [`VideoEncoderFactory`]: crate::VideoEncoderFactory

use photon_types::{AudioFrame, I420Frame, MjpegFrame, PlaintextMedia};

use crate::codec::{CodecImpl, EncoderError, VideoCodec};

/// What a call's video encoder is asked to make.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct CallVideoConfig {
    pub codec: VideoCodec,
    /// Even, and the size of every picture the encoder is given.
    pub width: u32,
    pub height: u32,
    pub bitrate_kbps: u32,
    pub max_framerate: u32,
}

/// What an Opus encoder is tuned for (spec 020).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum AudioTuning {
    /// Speech: the `VoIP` application at a call's speech bitrate.
    #[default]
    Voice,
    /// Music and teaching: the audio application at a music bitrate, nothing cut in quiet
    /// passages.
    Music,
}

/// One encoded video packet, ready for the transport.
#[derive(Debug)]
pub struct CallPacket {
    pub data: PlaintextMedia,
    /// Whether a decoder can start here.
    pub keyframe: bool,
}

/// The encoders and picture work of a call's send pipeline. Shared by its worker threads.
pub trait CallEncoders: Send + Sync {
    /// An encoder for `config`.
    ///
    /// # Errors
    ///
    /// [`EncoderError::UnsupportedCodec`] when nothing here encodes `config.codec`, or
    /// [`EncoderError::Init`] when the encoder refused the configuration.
    fn video_encoder(
        &self,
        config: CallVideoConfig,
    ) -> Result<Box<dyn CallVideoEncoder>, EncoderError>;

    /// An encoder of a file for `config`: it leaves no picture out, though that may take more
    /// than the bitrate asked for. A call's leaves out what does not fit.
    ///
    /// # Errors
    ///
    /// As [`Self::video_encoder`].
    fn file_encoder(
        &self,
        config: CallVideoConfig,
    ) -> Result<Box<dyn CallVideoEncoder>, EncoderError> {
        self.video_encoder(config)
    }

    /// An Opus encoder for `channels` (1 or 2) at `sample_rate`, tuned for `tuning`.
    ///
    /// # Errors
    ///
    /// [`EncoderError::Init`] when the encoder refused the configuration.
    fn opus_encoder(
        &self,
        sample_rate: u32,
        channels: u16,
        tuning: AudioTuning,
    ) -> Result<Box<dyn CallAudioEncoder>, EncoderError>;

    /// `rgba` (`width` x `height`, 4 bytes a pixel, at least that long) as I420.
    fn rgba_to_i420(&self, width: u32, height: u32, rgba: &[u8]) -> I420Frame;

    /// `frame` shrunk to `width` x `height`. `None` when that is not a shrink to at least
    /// 2x2.
    fn scale_i420(&self, frame: &I420Frame, width: u32, height: u32) -> Option<I420Frame>;

    /// A camera JPEG as pixels at its own size. `None` when it is corrupt.
    fn decode_mjpeg(&self, jpeg: &MjpegFrame) -> Option<I420Frame>;

    /// Interleaved `samples` (`channels` wide) from `from_rate` to `to_rate`.
    fn resample(&self, samples: &[f32], channels: u16, from_rate: u32, to_rate: u32) -> Vec<f32>;
}

/// A video encoder working for one track at one size.
pub trait CallVideoEncoder: Send {
    /// Which implementation this is, for the call's statistics.
    fn implementation(&self) -> CodecImpl;

    /// Make the next picture a keyframe.
    fn request_keyframe(&mut self);

    /// Send `kbps` from the next picture on, without a keyframe. `false` from an encoder that
    /// keeps the bitrate it was made with: to change that, make another.
    fn set_bitrate(&mut self, _kbps: u32) -> bool {
        false
    }

    /// Encode one picture at the configured size. Usually one packet; an encoder may hold a
    /// picture back and return none, or catch up with several.
    ///
    /// # Errors
    ///
    /// [`EncoderError::Encode`] when the encoder rejects the picture.
    fn encode(&mut self, picture: &I420Frame) -> Result<Vec<CallPacket>, EncoderError>;

    /// Encode a camera JPEG without decoding it here: a GPU that decodes JPEG does the whole
    /// job. `None` when this encoder cannot, so the caller decodes it and calls
    /// [`Self::encode`].
    ///
    /// # Errors
    ///
    /// [`EncoderError::Encode`] when the encoder took the JPEG and failed on it. The caller
    /// can still decode it and try [`Self::encode`].
    fn encode_mjpeg(&mut self, jpeg: &[u8]) -> Option<Result<Vec<CallPacket>, EncoderError>>;

    /// Decode a camera JPEG on the GPU into pixels at the configured size, for a caller that
    /// changes the picture before [`Self::encode`]. `None` when this encoder cannot.
    ///
    /// # Errors
    ///
    /// [`EncoderError::Encode`] when the GPU took the JPEG and failed on it.
    fn decode_mjpeg(&mut self, _jpeg: &[u8]) -> Option<Result<I420Frame, EncoderError>> {
        None
    }

    /// The pixels, at the configured size, of the JPEG [`Self::encode_mjpeg`] took last:
    /// already decoded, so this is one copy. `None` when there is none.
    ///
    /// # Errors
    ///
    /// [`EncoderError::Encode`] when the picture is there and cannot be read.
    fn mjpeg_picture(&mut self) -> Option<Result<I420Frame, EncoderError>> {
        None
    }
}

/// An Opus encoder at a fixed rate and channel count.
pub trait CallAudioEncoder: Send {
    /// Encode one 20 ms frame.
    ///
    /// # Errors
    ///
    /// [`EncoderError::Encode`] when the encoder rejects the frame.
    fn encode(&mut self, frame: &AudioFrame) -> Result<PlaintextMedia, EncoderError>;
}
