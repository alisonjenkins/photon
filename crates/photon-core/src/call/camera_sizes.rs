//! The smaller sizes the camera is sent in beside the full one.
//!
//! In a call of many, most tiles are small, and a receiver that takes in full pictures from
//! everybody cannot keep up. The SFU hands each receiver the size that suits its tile, so the
//! sender encodes the picture again, half and a quarter as wide. Both are cheap beside the full
//! size, and each is encoded only while somebody receives it.

use std::sync::Arc;
use std::time::Instant;

use photon_platform::CallEncoders;
use photon_platform::CallVideoConfig;
use photon_platform::CallVideoEncoder;
use photon_platform::call_media::MediaWriter;
use photon_platform::call_media::SentSize;
use photon_platform::call_media::TrackKind;
use photon_platform::codec::VideoCodec;
use photon_types::I420Frame;
use photon_types::PlaintextMedia;

use super::controls::error_chain;
use super::media_pipeline::MIN_KEYFRAME_GAP;
use super::media_pipeline::keyframe_interval;
use super::media_pipeline::worth_a_restart;
use super::upload_fit::Fitted;

/// One encoded frame of a smaller size.
pub(super) struct SmallerFrame {
    pub size: SentSize,
    pub media: PlaintextMedia,
}

/// One smaller size.
struct Smaller {
    size: SentSize,
    /// Somebody receives it, and the connection carries it.
    wanted: bool,
    kbps: u32,
    strained: bool,
    encoder: Option<(CallVideoConfig, Box<dyn CallVideoEncoder>)>,
    /// What no encoder could be made for. It is not tried again for every picture.
    failed: Option<CallVideoConfig>,
    last_keyframe: Option<Instant>,
    /// A receiver asked for a keyframe and none has gone out since.
    asked: bool,
}

impl Smaller {
    const fn new(size: SentSize) -> Self {
        Self {
            size,
            wanted: false,
            kbps: 0,
            strained: false,
            encoder: None,
            failed: None,
            last_keyframe: None,
            asked: false,
        }
    }

    /// Follows whether somebody receives this size, and at which bitrate. While it is not sent it has no encoder.
    fn follow(&mut self, writer: &dyn MediaWriter, track: TrackKind, fitted: &Fitted) {
        self.kbps = fitted.kbps(self.size);
        self.wanted = self.kbps > 0;
        self.strained = fitted.strained;
        self.asked |= writer.take_smaller_keyframe_request(track, self.size);
        if !self.wanted {
            self.encoder = None;
            self.asked = false;
        }
    }

    /// Whether a receiver waits for a keyframe that may go out at `now`.
    fn answers(&self, now: Instant) -> bool {
        self.asked
            && self
                .last_keyframe
                .is_none_or(|at| now.saturating_duration_since(at) >= MIN_KEYFRAME_GAP)
    }

    fn encode(
        &mut self,
        encoders: &dyn CallEncoders,
        mut config: CallVideoConfig,
        picture: &I420Frame,
        now: Instant,
    ) -> Result<Vec<PlaintextMedia>, photon_platform::EncoderError> {
        let of_another_bitrate = |other: CallVideoConfig| {
            let bitrate_kbps = config.bitrate_kbps;
            CallVideoConfig { bitrate_kbps, ..other } == config
        };
        if self.failed.is_some_and(of_another_bitrate) {
            return Ok(Vec::new());
        }
        if let Some((of, encoder)) = self.encoder.as_mut()
            && *of != config
            && of_another_bitrate(*of)
        {
            if encoder.set_bitrate(config.bitrate_kbps) {
                *of = config;
            } else if !worth_a_restart(of.bitrate_kbps, config.bitrate_kbps) {
                config = *of;
            }
        }
        if self.encoder.as_ref().is_none_or(|(of, _)| *of != config) {
            // Taken out first: one that cannot be made must not leave the old one behind.
            self.encoder = None;
            self.last_keyframe = None;
            self.failed = Some(config);
            let encoder = encoders.video_encoder(config)?;
            self.failed = None;
            tracing::info!(
                width = config.width,
                height = config.height,
                encoder = %encoder.implementation(),
                "encoder of a smaller camera size started"
            );
            self.encoder = Some((config, encoder));
        }
        let due = self
            .last_keyframe
            .is_none_or(|at| now.saturating_duration_since(at) >= keyframe_interval(self.strained));
        let keyframe = due || self.answers(now);
        let Some((_, encoder)) = self.encoder.as_mut() else {
            return Ok(Vec::new());
        };
        if keyframe {
            encoder.request_keyframe();
            self.last_keyframe = Some(now);
            self.asked = false;
        }
        let frames = encoder.encode(picture)?;
        Ok(frames.into_iter().map(|frame| frame.data).collect())
    }
}

/// Encodes a track's pictures in its smaller sizes.
pub(super) struct SmallerSizes {
    encoders: Arc<dyn CallEncoders>,
    /// From the largest, so each is scaled from the one before.
    sizes: [Smaller; 2],
}

impl SmallerSizes {
    pub(super) fn new(encoders: Arc<dyn CallEncoders>) -> Self {
        Self {
            encoders,
            sizes: SentSize::SMALLER.map(Smaller::new),
        }
    }

    /// Sends the sizes of `track` that `fitted` has room for, and asks `writer` who waits for a
    /// keyframe.
    pub(super) fn follow(
        &mut self,
        writer: &dyn MediaWriter,
        track: TrackKind,
        fitted: &Fitted,
    ) {
        for size in &mut self.sizes {
            size.follow(writer, track, fitted);
        }
    }

    /// Whether a new picture has to be encoded in some smaller size.
    pub(super) fn wanted(&self) -> bool {
        self.sizes.iter().any(|size| size.wanted)
    }

    /// Whether somebody receives a size that cannot be made here, and so needs a larger one.
    pub(super) fn lacking(&self) -> bool {
        self.sizes
            .iter()
            .any(|size| size.wanted && size.failed.is_some())
    }

    /// Whether the last picture has to be encoded again, for a receiver who waits for a
    /// keyframe while the camera delivers nothing.
    pub(super) fn answers(&self, now: Instant) -> bool {
        self.sizes.iter().any(|size| size.answers(now))
    }

    /// Encodes `picture`, which has the full size, in every smaller size somebody receives; a
    /// picture that is not `fresh` only where a keyframe is waited for. Also says how many sizes
    /// failed.
    pub(super) fn encode(
        &mut self,
        picture: &I420Frame,
        fresh: bool,
        codec: VideoCodec,
        max_framerate: u32,
        now: Instant,
    ) -> (Vec<SmallerFrame>, u64) {
        let full = (picture.width(), picture.height());
        let mut frames = Vec::new();
        let mut failed: u64 = 0;
        let mut scaled: Option<I420Frame> = None;
        for size in &mut self.sizes {
            if !(size.wanted && (fresh || size.answers(now))) {
                continue;
            }
            let (width, height) = side_of(full, size.size);
            let from = scaled.as_ref().unwrap_or(picture);
            let Some(smaller) = self.encoders.scale_i420(from, width, height) else {
                failed = failed.saturating_add(1);
                continue;
            };
            let config = CallVideoConfig {
                codec,
                width,
                height,
                bitrate_kbps: size.kbps,
                max_framerate,
            };
            match size.encode(&*self.encoders, config, &smaller, now) {
                Ok(encoded) => frames.extend(encoded.into_iter().map(|media| SmallerFrame {
                    size: size.size,
                    media,
                })),
                Err(error) => {
                    failed = failed.saturating_add(1);
                    tracing::warn!(
                        error = %error_chain(&error),
                        size = ?size.size,
                        "a camera picture failed to encode in a smaller size"
                    );
                }
            }
            scaled = Some(smaller);
        }
        (frames, failed)
    }
}

/// What a picture of `full` measures in `size`: even, as the encoders need it.
fn side_of(full: (u32, u32), size: SentSize) -> (u32, u32) {
    let even = |side: u32| (size.side(side) & !1).max(2);
    (even(full.0), even(full.1))
}
