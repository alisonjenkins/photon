//! [`FakeCallEncoders`]: the call-encoding port with no codec behind it.
//!
//! Its packets are a short header that says what a real encoder would have produced (the
//! codec, the size and whether it is a keyframe), so a test can read back what was sent
//! without decoding anything. Its JPEGs are any bytes between a start and an end marker.

use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};

use photon_types::{AudioFrame, I420Frame, MjpegFrame, PlaintextMedia};

use crate::call_encode::{
    AudioTuning, CallAudioEncoder, CallEncoders, CallPacket, CallVideoConfig, CallVideoEncoder,
};
use crate::codec::{CodecImpl, EncoderError, VideoCodec};

/// The first byte of every packet the fake video encoder makes.
const VIDEO_TAG: u8 = b'V';
/// The first byte of every packet the fake Opus encoder makes.
const AUDIO_TAG: u8 = b'A';
/// The last byte of a packet from a fake Opus encoder tuned for music.
const MUSIC_TAG: u8 = b'M';
const JPEG_START: [u8; 2] = [0xFF, 0xD8];
const JPEG_END: [u8; 2] = [0xFF, 0xD9];
/// Mid-grey, in every plane: a flat picture.
const GREY: u8 = 0x80;

/// What a fake video packet says about the picture it stands for.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct FakeVideoPacket {
    pub codec: VideoCodec,
    pub width: u32,
    pub height: u32,
    pub keyframe: bool,
}

impl FakeVideoPacket {
    const LEN: usize = 11;

    fn encode(self) -> Vec<u8> {
        let mut bytes = Vec::with_capacity(Self::LEN);
        bytes.push(VIDEO_TAG);
        bytes.push(codec_byte(self.codec));
        bytes.push(u8::from(self.keyframe));
        bytes.extend_from_slice(&self.width.to_le_bytes());
        bytes.extend_from_slice(&self.height.to_le_bytes());
        bytes
    }

    /// Reads back a packet the fake video encoder made. `None` for anything else.
    #[must_use]
    pub fn parse(bytes: &[u8]) -> Option<Self> {
        let header: &[u8; Self::LEN] = bytes.get(..Self::LEN)?.try_into().ok()?;
        let [tag, codec, keyframe, w0, w1, w2, w3, h0, h1, h2, h3] = *header;
        (tag == VIDEO_TAG).then_some(())?;
        Some(Self {
            codec: codec_from_byte(codec)?,
            width: u32::from_le_bytes([w0, w1, w2, w3]),
            height: u32::from_le_bytes([h0, h1, h2, h3]),
            keyframe: keyframe == 1,
        })
    }
}

const fn codec_byte(codec: VideoCodec) -> u8 {
    match codec {
        VideoCodec::Vp8 => 8,
        VideoCodec::Vp9 => 9,
        VideoCodec::H264 => 4,
        VideoCodec::Av1 => 1,
    }
}

const fn codec_from_byte(byte: u8) -> Option<VideoCodec> {
    match byte {
        8 => Some(VideoCodec::Vp8),
        9 => Some(VideoCodec::Vp9),
        4 => Some(VideoCodec::H264),
        1 => Some(VideoCodec::Av1),
        _ => None,
    }
}

/// The call-encoding port over no codec. Clones share their counts.
///
/// Encodes VP8 and H.264, as the native encoders do, and refuses an odd size, as they do.
/// Takes no JPEG straight to the encoder unless made by [`Self::with_gpu_jpeg`] or
/// [`Self::with_unreadable_gpu_jpeg`]: [`CallVideoEncoder::encode_mjpeg`] answers `None`, so
/// the pipeline decodes first.
#[derive(Clone, Debug, Default)]
pub struct FakeCallEncoders {
    decodes: Arc<AtomicU64>,
    gpu_jpeg: GpuJpeg,
    no_h264: bool,
    /// The narrowest picture there is an encoder for.
    narrowest: u32,
}

/// What the fake's encoders do with a camera JPEG.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
enum GpuJpeg {
    #[default]
    Absent,
    /// Encodes it and gives its pixels back.
    Works,
    /// Encodes it and fails to give its pixels back.
    Unreadable,
}

impl FakeCallEncoders {
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    /// Encoders for VP8 alone.
    #[must_use]
    pub fn without_h264() -> Self {
        Self {
            no_h264: true,
            ..Self::default()
        }
    }

    /// These encoders, but none for a picture narrower than `width`.
    #[must_use]
    pub const fn no_narrower_than(mut self, width: u32) -> Self {
        self.narrowest = width;
        self
    }

    /// Encoders on a GPU that takes a camera's JPEG as it is.
    #[must_use]
    pub fn with_gpu_jpeg() -> Self {
        Self {
            gpu_jpeg: GpuJpeg::Works,
            ..Self::default()
        }
    }

    /// As [`Self::with_gpu_jpeg`], but the decoded pixels can never be read back.
    #[must_use]
    pub fn with_unreadable_gpu_jpeg() -> Self {
        Self {
            gpu_jpeg: GpuJpeg::Unreadable,
            ..Self::default()
        }
    }

    /// How many JPEGs [`CallEncoders::decode_mjpeg`] has been asked to decode.
    #[must_use]
    pub fn decodes(&self) -> u64 {
        self.decodes.load(Ordering::Relaxed)
    }

    /// A JPEG of a `width` x `height` picture, as this fake decodes it.
    #[must_use]
    pub fn jpeg(width: u32, height: u32) -> MjpegFrame {
        let mut bytes = JPEG_START.to_vec();
        bytes.extend_from_slice(&JPEG_END);
        MjpegFrame::new(width, height, bytes, 0)
    }
}

/// A flat grey picture of `width` x `height`; `None` if that size cannot be allocated.
fn flat(width: u32, height: u32) -> Option<I420Frame> {
    let (w, h) = (usize::try_from(width).ok()?, usize::try_from(height).ok()?);
    let chroma = w.div_ceil(2).checked_mul(h.div_ceil(2))?;
    let y = vec![GREY; w.checked_mul(h)?];
    let uv = vec![GREY; chroma];
    I420Frame::from_planes(width, height, &y, &uv, &uv, 0)
}

impl CallEncoders for FakeCallEncoders {
    fn video_encoder(
        &self,
        config: CallVideoConfig,
    ) -> Result<Box<dyn CallVideoEncoder>, EncoderError> {
        match config.codec {
            codec @ VideoCodec::H264 if self.no_h264 => {
                return Err(EncoderError::UnsupportedCodec { codec });
            }
            VideoCodec::Vp8 | VideoCodec::H264 => {}
            codec @ (VideoCodec::Vp9 | VideoCodec::Av1) => {
                return Err(EncoderError::UnsupportedCodec { codec });
            }
        }
        if !config.width.is_multiple_of(2)
            || !config.height.is_multiple_of(2)
            || config.width == 0
            || config.width < self.narrowest
        {
            return Err(EncoderError::UnsupportedResolution {
                codec: config.codec,
                width: config.width,
                height: config.height,
            });
        }
        Ok(Box::new(FakeVideoEncoder {
            config,
            keyframe_due: true,
            gpu_jpeg: self.gpu_jpeg,
            took_jpeg: false,
        }))
    }

    fn opus_encoder(
        &self,
        _sample_rate: u32,
        channels: u16,
        tuning: AudioTuning,
    ) -> Result<Box<dyn CallAudioEncoder>, EncoderError> {
        if channels == 0 {
            return Err(EncoderError::Init {
                source: "an Opus encoder needs at least one channel".into(),
            });
        }
        Ok(Box::new(FakeAudioEncoder { channels, tuning }))
    }

    fn rgba_to_i420(&self, width: u32, height: u32, _rgba: &[u8]) -> I420Frame {
        flat(width, height).unwrap_or_default()
    }

    fn scale_i420(&self, frame: &I420Frame, width: u32, height: u32) -> Option<I420Frame> {
        if width < 2 || height < 2 || width > frame.width() || height > frame.height() {
            return None;
        }
        if (width, height) == (frame.width(), frame.height()) {
            return Some(frame.clone());
        }
        flat(width, height)
    }

    fn decode_mjpeg(&self, jpeg: &MjpegFrame) -> Option<I420Frame> {
        self.decodes.fetch_add(1, Ordering::Relaxed);
        let bytes = jpeg.bytes();
        (bytes.starts_with(&JPEG_START) && bytes.ends_with(&JPEG_END) && bytes.len() >= 4)
            .then_some(())?;
        flat(jpeg.width(), jpeg.height())
    }

    fn resample(&self, data: &[f32], channels: u16, from_rate: u32, to_rate: u32) -> Vec<f32> {
        let width = usize::from(channels).max(1);
        let frames = u64::try_from(data.len().checked_div(width).unwrap_or(0)).unwrap_or(0);
        let out_frames = frames
            .checked_mul(u64::from(to_rate))
            .and_then(|n| n.checked_div(u64::from(from_rate)))
            .unwrap_or(0);
        let mut out = Vec::new();
        for frame in 0..out_frames {
            let source = frame
                .checked_mul(u64::from(from_rate))
                .and_then(|n| n.checked_div(u64::from(to_rate)))
                .and_then(|n| usize::try_from(n).ok())
                .and_then(|n| n.checked_mul(width));
            let samples = source.and_then(|at| data.get(at..at.checked_add(width)?));
            out.extend_from_slice(samples.unwrap_or(&[]));
        }
        out
    }
}

struct FakeVideoEncoder {
    config: CallVideoConfig,
    keyframe_due: bool,
    gpu_jpeg: GpuJpeg,
    /// Whether a JPEG has been encoded, so there is a picture to give back.
    took_jpeg: bool,
}

impl FakeVideoEncoder {
    /// The pixels of a JPEG the GPU decoded.
    fn pixels(&self) -> Option<Result<I420Frame, EncoderError>> {
        match self.gpu_jpeg {
            GpuJpeg::Absent => None,
            GpuJpeg::Works => flat(self.config.width, self.config.height).map(Ok),
            GpuJpeg::Unreadable => Some(Err(EncoderError::Encode {
                source: "the picture cannot be read back".into(),
            })),
        }
    }
}

impl CallVideoEncoder for FakeVideoEncoder {
    fn implementation(&self) -> CodecImpl {
        CodecImpl::Software {
            codec: "fake".to_owned(),
        }
    }

    fn request_keyframe(&mut self) {
        self.keyframe_due = true;
    }

    fn set_bitrate(&mut self, kbps: u32) -> bool {
        self.config.bitrate_kbps = kbps;
        true
    }

    fn encode(&mut self, frame: &I420Frame) -> Result<Vec<CallPacket>, EncoderError> {
        if (frame.width(), frame.height()) != (self.config.width, self.config.height) {
            return Err(EncoderError::Encode {
                source: format!(
                    "a {}x{} picture for a {}x{} encoder",
                    frame.width(),
                    frame.height(),
                    self.config.width,
                    self.config.height
                )
                .into(),
            });
        }
        let keyframe = std::mem::take(&mut self.keyframe_due);
        let packet = FakeVideoPacket {
            codec: self.config.codec,
            width: self.config.width,
            height: self.config.height,
            keyframe,
        };
        Ok(vec![CallPacket {
            data: PlaintextMedia::from_encoder(packet.encode()),
            keyframe,
        }])
    }

    fn encode_mjpeg(&mut self, _jpeg: &[u8]) -> Option<Result<Vec<CallPacket>, EncoderError>> {
        if self.gpu_jpeg == GpuJpeg::Absent {
            return None;
        }
        self.took_jpeg = true;
        let picture = flat(self.config.width, self.config.height)?;
        Some(self.encode(&picture))
    }

    fn decode_mjpeg(&mut self, _jpeg: &[u8]) -> Option<Result<I420Frame, EncoderError>> {
        self.pixels()
    }

    fn mjpeg_picture(&mut self) -> Option<Result<I420Frame, EncoderError>> {
        self.took_jpeg.then(|| self.pixels()).flatten()
    }
}

struct FakeAudioEncoder {
    channels: u16,
    tuning: AudioTuning,
}

impl CallAudioEncoder for FakeAudioEncoder {
    fn encode(&mut self, frame: &AudioFrame) -> Result<PlaintextMedia, EncoderError> {
        if frame.channels != self.channels || frame.data.is_empty() {
            return Err(EncoderError::Encode {
                source: format!(
                    "{} samples of {} channels for a {}-channel encoder",
                    frame.data.len(),
                    frame.channels,
                    self.channels
                )
                .into(),
            });
        }
        let channels = u8::try_from(self.channels).unwrap_or(u8::MAX);
        let packet = match self.tuning {
            AudioTuning::Voice => vec![AUDIO_TAG, channels],
            AudioTuning::Music => vec![AUDIO_TAG, channels, MUSIC_TAG],
        };
        Ok(PlaintextMedia::from_encoder(packet))
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;

    fn config(codec: VideoCodec, width: u32, height: u32) -> CallVideoConfig {
        CallVideoConfig {
            codec,
            width,
            height,
            bitrate_kbps: 500,
            max_framerate: 30,
        }
    }

    #[test]
    fn a_packet_says_its_codec_size_and_whether_it_is_a_keyframe() {
        let encoders = FakeCallEncoders::new();
        let mut encoder = encoders
            .video_encoder(config(VideoCodec::H264, 64, 48))
            .unwrap();
        let picture = flat(64, 48).unwrap();
        let first = encoder.encode(&picture).unwrap();
        let second = encoder.encode(&picture).unwrap();
        encoder.request_keyframe();
        let third = encoder.encode(&picture).unwrap();
        let read = |packets: &[CallPacket]| {
            let packet = packets.first().unwrap();
            let parsed = FakeVideoPacket::parse(packet.data.as_bytes()).unwrap();
            assert_eq!(parsed.keyframe, packet.keyframe, "header and flag agree");
            parsed
        };
        assert_eq!(
            read(&first),
            FakeVideoPacket {
                codec: VideoCodec::H264,
                width: 64,
                height: 48,
                keyframe: true
            }
        );
        assert!(!read(&second).keyframe, "nothing asked, no keyframe");
        assert!(read(&third).keyframe, "asked, a keyframe");
    }

    #[test]
    fn vp9_and_odd_sizes_are_refused_as_the_native_encoders_refuse_them() {
        let encoders = FakeCallEncoders::new();
        assert!(matches!(
            encoders.video_encoder(config(VideoCodec::Vp9, 64, 48)),
            Err(EncoderError::UnsupportedCodec { .. })
        ));
        assert!(matches!(
            encoders.video_encoder(config(VideoCodec::Vp8, 63, 48)),
            Err(EncoderError::UnsupportedResolution { width: 63, .. })
        ));
    }

    #[test]
    fn only_a_marked_jpeg_decodes_and_every_attempt_is_counted() {
        let encoders = FakeCallEncoders::new();
        let shared = encoders.clone();
        let decoded = shared
            .decode_mjpeg(&FakeCallEncoders::jpeg(640, 480))
            .unwrap();
        assert_eq!((decoded.width(), decoded.height()), (640, 480));
        let truncated = MjpegFrame::new(8, 8, JPEG_START.to_vec(), 0);
        assert!(shared.decode_mjpeg(&truncated).is_none());
        assert_eq!(encoders.decodes(), 2, "clones share the count");
    }

    #[test]
    fn scaling_only_shrinks() {
        let encoders = FakeCallEncoders::new();
        let picture = flat(64, 48).unwrap();
        let smaller = encoders.scale_i420(&picture, 32, 24).unwrap();
        assert_eq!((smaller.width(), smaller.height()), (32, 24));
        assert!(encoders.scale_i420(&picture, 128, 96).is_none());
    }

    #[test]
    fn resampling_keeps_the_channel_count_and_scales_the_length() {
        let encoders = FakeCallEncoders::new();
        let stereo = vec![0.5_f32; 441 * 2];
        assert_eq!(encoders.resample(&stereo, 2, 44_100, 48_000).len(), 480 * 2);
    }

    #[test]
    fn an_audio_frame_of_the_wrong_channel_count_is_an_error() {
        let encoders = FakeCallEncoders::new();
        let mut encoder = encoders
            .opus_encoder(48_000, 2, AudioTuning::Voice)
            .unwrap();
        let frame = |channels| AudioFrame {
            sample_rate: 48_000,
            channels,
            data: vec![0.0; 960],
            timestamp_us: 0,
        };
        assert!(encoder.encode(&frame(2)).is_ok());
        assert!(encoder.encode(&frame(1)).is_err());
    }

    #[test]
    fn a_music_tuned_packet_is_marked_as_music() {
        let encoders = FakeCallEncoders::new();
        let frame = AudioFrame {
            sample_rate: 48_000,
            channels: 1,
            data: vec![0.0; 960],
            timestamp_us: 0,
        };
        let packet = |tuning| {
            let mut encoder = encoders.opus_encoder(48_000, 1, tuning).unwrap();
            encoder.encode(&frame).unwrap().as_bytes().to_vec()
        };
        assert_eq!(packet(AudioTuning::Voice), [AUDIO_TAG, 1]);
        assert_eq!(packet(AudioTuning::Music), [AUDIO_TAG, 1, MUSIC_TAG]);
    }
}
