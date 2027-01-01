//! The sandbox behind the traits the rest of Photon decodes through: [`RemoteDecoders`] for
//! calls, and the platform's [`VideoDecoderFactory`] for a game stream shared into a call.

use std::sync::Arc;

use photon_codec::pixel_convert::i420_to_rgba;
use photon_codec::{
    Pause, RemoteAudioDecoder, RemoteDecodeError, RemoteDecoders, RemoteVideoDecoder, VideoCodec,
};
use photon_platform::DecoderStats;
use photon_platform::codec as platform;
use photon_platform::{CodecCaps, CodecImpl, DecoderError, SlotFrame, VideoDecoderFactory};
use photon_types::{AudioFrame, PlaintextMedia, VideoFrame};
use thiserror::Error;

use crate::host::{DecoderHost, Output, SandboxError, TrackDecoder, TrackState};
use crate::link::DecoderSandbox;
use crate::on_card::{Card, CardFirst};
use crate::wire::{MediaKind, TrackCodec};

const SAMPLE_RATE: u32 = 48_000;
const CHANNELS: u16 = 2;

/// Decoders that run in confined children: one child for audio, one for video, and one for
/// H.264 on the graphics card. Clones share them, and no child runs until something is decoded.
#[derive(Clone)]
pub struct SandboxedDecoders {
    audio: DecoderHost,
    video: DecoderHost,
    card: Card,
}

impl SandboxedDecoders {
    /// Children confined by `sandbox`.
    #[must_use]
    pub fn new(sandbox: Arc<dyn DecoderSandbox>) -> Self {
        Self {
            audio: DecoderHost::new(Arc::clone(&sandbox), MediaKind::Audio),
            video: DecoderHost::new(Arc::clone(&sandbox), MediaKind::Video),
            card: Card::new(sandbox),
        }
    }

    /// Children confined the way this operating system allows.
    ///
    /// The running executable must call [`crate::run_as_decoder_child`] first in `main`. On
    /// every other system but Linux, the program `photon-decoder` must lie next to it.
    /// Where Photon has no sandbox yet, every packet is refused.
    #[must_use]
    pub fn for_this_system() -> Self {
        #[cfg(target_os = "linux")]
        let sandbox = crate::linux::LinuxSandbox::new();
        #[cfg(any(target_os = "freebsd", target_os = "macos", target_os = "openbsd"))]
        let sandbox = crate::unix::UnixSandbox::new();
        #[cfg(windows)]
        let sandbox = crate::windows::WindowsSandbox::new();
        #[cfg(not(any(
            target_os = "freebsd",
            target_os = "linux",
            target_os = "macos",
            target_os = "openbsd",
            windows
        )))]
        let sandbox = NoSandbox;
        Self::new(Arc::new(sandbox))
    }

    /// As [`Self::for_this_system`], for files the user plays: see [`DecoderHost::for_files`].
    #[must_use]
    pub fn for_files() -> Self {
        let decoders = Self::for_this_system();
        Self {
            audio: decoders.audio.for_files(),
            video: decoders.video.for_files(),
            card: decoders.card,
        }
    }
}

impl SandboxedDecoders {
    /// A decoder for the pictures of a video in a file, which are in `codec`.
    #[must_use]
    pub fn file_pictures(&self, codec: TrackCodec) -> TrackDecoder {
        self.video.track(codec)
    }

    /// A decoder for the sound of a video or a song in a file, which is in `codec`.
    #[must_use]
    pub fn file_sound(&self, codec: TrackCodec) -> TrackDecoder {
        self.audio.track(codec)
    }
}

/// A system Photon cannot confine a decoder on yet, so it decodes nothing there.
#[cfg(not(any(
    target_os = "freebsd",
    target_os = "linux",
    target_os = "macos",
    target_os = "openbsd",
    windows
)))]
struct NoSandbox;

#[cfg(not(any(
    target_os = "freebsd",
    target_os = "linux",
    target_os = "macos",
    target_os = "openbsd",
    windows
)))]
impl DecoderSandbox for NoSandbox {
    fn spawn(&self, _: MediaKind) -> Result<crate::link::Started, crate::link::SpawnError> {
        Err(crate::link::SpawnError::Unsupported)
    }
}

/// No confined decoder exists for a codec.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Error)]
#[error("the decoder sandbox has no {} decoder", .0.sdp_name())]
pub struct NoDecoder(VideoCodec);

const fn track_codec(codec: VideoCodec) -> Result<TrackCodec, NoDecoder> {
    match codec {
        VideoCodec::Vp8 => Ok(TrackCodec::Vp8),
        VideoCodec::H264 => Ok(TrackCodec::H264),
        VideoCodec::Av1 => Err(NoDecoder(codec)),
    }
}

impl RemoteDecoders for SandboxedDecoders {
    fn video(
        &self,
        codec: VideoCodec,
        stream: Option<&str>,
    ) -> Result<Box<dyn RemoteVideoDecoder>, RemoteDecodeError> {
        let codec = track_codec(codec).map_err(RemoteDecodeError::new)?;
        Ok(Box::new(match codec {
            TrackCodec::H264 => {
                VideoTrack::CardFirst(CardFirst::new(&self.card, &self.video, stream))
            }
            codec => VideoTrack::Software(self.video.track_of(codec, stream)),
        }))
    }

    fn audio(
        &self,
        stream: Option<&str>,
    ) -> Result<Box<dyn RemoteAudioDecoder>, RemoteDecodeError> {
        let track = self.audio.track_of(TrackCodec::Opus, stream);
        Ok(Box::new(AudioTrack(track)))
    }

    fn retry(&self, stream: &str) {
        self.audio.retry(stream);
        self.video.retry(stream);
    }

    fn stats(&self) -> Vec<DecoderStats> {
        vec![self.audio.stats(), self.video.stats(), self.card.stats()]
    }
}

fn pause_of(track: &TrackDecoder) -> Option<Pause> {
    match track.state() {
        TrackState::Paused { retry_at } => Some(Pause { retry_at }),
        TrackState::Shared | TrackState::Alone => None,
    }
}

enum VideoTrack {
    Software(TrackDecoder),
    CardFirst(CardFirst),
}

impl RemoteVideoDecoder for VideoTrack {
    fn decode(
        &mut self,
        packet: &PlaintextMedia,
        on_gpu: bool,
    ) -> Result<Option<SlotFrame>, RemoteDecodeError> {
        let decoded = match self {
            Self::Software(track) => track.decode(packet.as_bytes()),
            Self::CardFirst(track) => track.decode(packet.as_bytes(), on_gpu),
        };
        match decoded {
            Ok(Output::Picture(picture)) => Ok(Some(SlotFrame::Picture(picture.into()))),
            Ok(Output::Lent(lease)) => Ok(Some(SlotFrame::Gpu(lease))),
            // The host lets a child answer a video packet with nothing but a picture.
            Ok(Output::Nothing | Output::Samples(_)) => Ok(None),
            Err(error) => Err(RemoteDecodeError::new(error)),
        }
    }

    fn paused(&self) -> Option<Pause> {
        pause_of(match self {
            Self::Software(track) => track,
            // Only a stream that crashed in software too is paused.
            Self::CardFirst(track) => track.in_software(),
        })
    }
}

struct AudioTrack(TrackDecoder);

impl RemoteAudioDecoder for AudioTrack {
    fn decode(&mut self, packet: &PlaintextMedia) -> Result<AudioFrame, RemoteDecodeError> {
        self.decode_after_loss(packet, 0)
    }

    fn decode_after_loss(
        &mut self,
        packet: &PlaintextMedia,
        lost: u8,
    ) -> Result<AudioFrame, RemoteDecodeError> {
        let data = match self.0.decode_after_loss(packet.as_bytes(), lost) {
            Ok(Output::Samples(samples)) => samples,
            Ok(Output::Nothing | Output::Picture(_) | Output::Lent(_)) => Vec::new(),
            Err(error) => return Err(RemoteDecodeError::new(error)),
        };
        Ok(AudioFrame {
            sample_rate: SAMPLE_RATE,
            channels: CHANNELS,
            data,
            timestamp_us: 0,
        })
    }

    fn paused(&self) -> Option<Pause> {
        pause_of(&self.0)
    }
}

impl VideoDecoderFactory for SandboxedDecoders {
    fn capabilities(&self) -> CodecCaps {
        CodecCaps {
            hardware: Vec::new(),
            software: vec![platform::VideoCodec::Vp8, platform::VideoCodec::H264],
        }
    }

    fn create_decoder(
        &self,
        config: platform::DecoderConfig,
    ) -> Result<Box<dyn platform::VideoDecoder>, DecoderError> {
        let (codec, name) = match config.codec {
            platform::VideoCodec::Vp8 => (TrackCodec::Vp8, "vp8"),
            platform::VideoCodec::H264 => (TrackCodec::H264, "h264"),
            codec @ (platform::VideoCodec::Vp9 | platform::VideoCodec::Av1) => {
                return Err(DecoderError::UnsupportedCodec { codec });
            }
        };
        Ok(Box::new(StreamDecoder {
            track: self.video.track(codec),
            name,
        }))
    }
}

/// A decoder behind the platform's trait, which wants RGBA.
struct StreamDecoder {
    track: TrackDecoder,
    name: &'static str,
}

/// The platform's trait promises a picture for every packet.
#[derive(Debug, Error)]
enum NoPicture {
    #[error("the packet completed no picture")]
    Incomplete,
    #[error(transparent)]
    Failed(#[from] SandboxError),
}

impl StreamDecoder {
    fn picture(&mut self, frame: &platform::EncodedFrame) -> Result<VideoFrame, NoPicture> {
        let Output::Picture(picture) = self.track.decode(&frame.data)? else {
            return Err(NoPicture::Incomplete);
        };
        let mut rgba = i420_to_rgba(&picture);
        rgba.timestamp_us = frame.timestamp_us;
        Ok(rgba)
    }
}

impl platform::VideoDecoder for StreamDecoder {
    fn implementation(&self) -> CodecImpl {
        CodecImpl::Software {
            codec: self.name.to_owned(),
        }
    }

    fn decode(&mut self, frame: &platform::EncodedFrame) -> Result<VideoFrame, DecoderError> {
        self.picture(frame).map_err(|error| DecoderError::Decode {
            source: Box::new(error),
        })
    }
}
