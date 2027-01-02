//! [`CallEncoders`] over this machine's codecs: libvpx, openh264 or VA-API, libopus, the
//! SIMD colour converters and the pure-Rust JPEG decoder.

use photon_codec::{
    EncoderConfig, EncoderKind, NegotiatedEncoder, OpusEncoder, OpusEncoderConfig, VideoEncoder,
};
use photon_platform::codec::VideoCodec;
use photon_platform::{
    AudioTuning, CallAudioEncoder, CallEncoders, CallPacket, CallVideoConfig, CallVideoEncoder,
    CodecImpl, EncoderError,
};
use photon_types::{AudioFrame, I420Frame, MjpegFrame, PlaintextMedia};

/// The codecs this build links. Stateless: every encoder it makes is its own.
#[derive(Debug, Clone, Copy, Default)]
pub struct NativeCallEncoders;

const fn native_codec(codec: VideoCodec) -> Option<photon_codec::VideoCodec> {
    match codec {
        VideoCodec::Vp8 => Some(photon_codec::VideoCodec::Vp8),
        VideoCodec::H264 => Some(photon_codec::VideoCodec::H264),
        VideoCodec::Av1 => Some(photon_codec::VideoCodec::Av1),
        VideoCodec::Vp9 => None,
    }
}

fn init_error(error: impl std::error::Error + Send + Sync + 'static) -> EncoderError {
    EncoderError::Init {
        source: Box::new(error),
    }
}

fn encode_error(error: impl std::error::Error + Send + Sync + 'static) -> EncoderError {
    EncoderError::Encode {
        source: Box::new(error),
    }
}

impl CallEncoders for NativeCallEncoders {
    fn video_encoder(
        &self,
        config: CallVideoConfig,
    ) -> Result<Box<dyn CallVideoEncoder>, EncoderError> {
        let codec = native_codec(config.codec).ok_or(EncoderError::UnsupportedCodec {
            codec: config.codec,
        })?;
        let encoder = NegotiatedEncoder::new(
            codec,
            EncoderConfig {
                width: config.width,
                height: config.height,
                bitrate_kbps: config.bitrate_kbps,
                max_framerate: config.max_framerate,
            },
        )
        .map_err(init_error)?;
        Ok(Box::new(NativeVideoEncoder(encoder)))
    }

    fn file_encoder(
        &self,
        config: CallVideoConfig,
    ) -> Result<Box<dyn CallVideoEncoder>, EncoderError> {
        if config.codec != VideoCodec::H264 {
            return self.video_encoder(config);
        }
        let encoder = NegotiatedEncoder::for_file(EncoderConfig {
            width: config.width,
            height: config.height,
            bitrate_kbps: config.bitrate_kbps,
            max_framerate: config.max_framerate,
        })
        .map_err(init_error)?;
        Ok(Box::new(NativeVideoEncoder(encoder)))
    }

    fn opus_encoder(
        &self,
        sample_rate: u32,
        channels: u16,
        tuning: AudioTuning,
    ) -> Result<Box<dyn CallAudioEncoder>, EncoderError> {
        let config = match tuning {
            AudioTuning::Voice => OpusEncoderConfig::default(),
            AudioTuning::Music => OpusEncoderConfig::music(channels),
        };
        let encoder =
            OpusEncoder::with_config(sample_rate, channels, config).map_err(init_error)?;
        Ok(Box::new(NativeAudioEncoder(encoder)))
    }

    fn rgba_to_i420(&self, width: u32, height: u32, rgba: &[u8]) -> I420Frame {
        photon_codec::rgba_to_i420(width, height, rgba)
    }

    fn scale_i420(&self, frame: &I420Frame, width: u32, height: u32) -> Option<I420Frame> {
        photon_codec::scale_i420(frame, width, height)
    }

    fn decode_mjpeg(&self, jpeg: &MjpegFrame) -> Option<I420Frame> {
        photon_media::mjpeg::decode_to_i420(jpeg.bytes())
    }

    fn resample(&self, samples: &[f32], channels: u16, from_rate: u32, to_rate: u32) -> Vec<f32> {
        photon_media::audio_playback::resample_interleaved(
            samples, channels, from_rate, to_rate,
        )
    }
}

struct NativeVideoEncoder(NegotiatedEncoder);

fn packets(frames: Vec<photon_codec::EncodedFrame>) -> Vec<CallPacket> {
    frames
        .into_iter()
        .map(|frame| CallPacket {
            data: frame.data,
            keyframe: frame.is_keyframe,
        })
        .collect()
}

impl CallVideoEncoder for NativeVideoEncoder {
    fn implementation(&self) -> CodecImpl {
        match self.0.kind() {
            EncoderKind::Hardware(api) => CodecImpl::Hardware {
                api: api.to_owned(),
            },
            EncoderKind::Software(codec) => CodecImpl::Software {
                codec: codec.to_owned(),
            },
        }
    }

    fn request_keyframe(&mut self) {
        self.0.request_keyframe();
    }

    fn set_bitrate(&mut self, kbps: u32) -> bool {
        // openh264 takes a bitrate only as it is made, and says nothing when told another.
        let fixed = matches!(self.0.kind(), EncoderKind::Software(_))
            && VideoEncoder::codec(&self.0) == photon_codec::VideoCodec::H264;
        if fixed {
            return false;
        }
        VideoEncoder::set_bitrate(&mut self.0, kbps)
            .inspect_err(|error| tracing::warn!(%error, kbps, "an encoder refused a bitrate"))
            .is_ok()
    }

    fn encode(&mut self, picture: &I420Frame) -> Result<Vec<CallPacket>, EncoderError> {
        VideoEncoder::encode(&mut self.0, picture)
            .map(packets)
            .map_err(encode_error)
    }

    fn encode_mjpeg(&mut self, jpeg: &[u8]) -> Option<Result<Vec<CallPacket>, EncoderError>> {
        self.0
            .encode_mjpeg(jpeg)
            .map(|result| result.map(packets).map_err(encode_error))
    }

    fn decode_mjpeg(&mut self, jpeg: &[u8]) -> Option<Result<I420Frame, EncoderError>> {
        self.0
            .decode_mjpeg(jpeg)
            .map(|result| result.map_err(encode_error))
    }

    fn mjpeg_picture(&mut self) -> Option<Result<I420Frame, EncoderError>> {
        self.0
            .mjpeg_picture()
            .map(|result| result.map_err(encode_error))
    }
}

struct NativeAudioEncoder(OpusEncoder);

impl CallAudioEncoder for NativeAudioEncoder {
    fn encode(&mut self, frame: &AudioFrame) -> Result<PlaintextMedia, EncoderError> {
        self.0.encode(frame).map_err(encode_error)
    }
}

#[cfg(test)]
// Panicking on a failed setup is how these tests fail.
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;

    fn grey(width: u32, height: u32) -> I420Frame {
        let bytes = usize::try_from(width.checked_mul(height).unwrap().checked_mul(4).unwrap());
        NativeCallEncoders.rgba_to_i420(width, height, &vec![0x80; bytes.unwrap()])
    }

    fn config(codec: VideoCodec) -> CallVideoConfig {
        CallVideoConfig {
            codec,
            width: 64,
            height: 48,
            bitrate_kbps: 300,
            max_framerate: 30,
        }
    }

    #[test]
    fn a_new_vp8_encoder_starts_with_a_keyframe_and_names_itself() {
        let mut encoder = NativeCallEncoders
            .video_encoder(config(VideoCodec::Vp8))
            .unwrap();
        let first = encoder.encode(&grey(64, 48)).unwrap();
        assert!(
            first.iter().any(|p| p.keyframe),
            "the first picture must be a keyframe"
        );
        assert_eq!(
            encoder.implementation(),
            CodecImpl::Software {
                codec: "vp8".to_owned()
            }
        );
    }

    /// A call's encoder leaves most of these out, as each is nothing like the one before.
    #[test]
    fn a_file_keeps_every_picture() {
        let noise = |seed: u32| {
            let mut state = seed;
            let bytes: Vec<u8> = std::iter::repeat_with(|| {
                state = state.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
                state.to_le_bytes()[3]
            })
            .take(640 * 360 * 4)
            .collect();
            NativeCallEncoders.rgba_to_i420(640, 360, &bytes)
        };
        let config = CallVideoConfig {
            width: 640,
            height: 360,
            ..config(VideoCodec::H264)
        };
        let mut encoder = NativeCallEncoders.file_encoder(config).unwrap();
        for seed in 0..15 {
            assert_eq!(encoder.encode(&noise(seed)).unwrap().len(), 1, "picture {seed}");
        }
    }

    #[test]
    fn a_requested_keyframe_is_the_next_picture() {
        let mut encoder = NativeCallEncoders
            .video_encoder(config(VideoCodec::Vp8))
            .unwrap();
        encoder.encode(&grey(64, 48)).unwrap();
        let plain = encoder.encode(&grey(64, 48)).unwrap();
        assert!(plain.iter().all(|p| !p.keyframe), "unasked, a delta frame");
        encoder.request_keyframe();
        let asked = encoder.encode(&grey(64, 48)).unwrap();
        assert!(asked.iter().any(|p| p.keyframe), "asked, a keyframe");
    }

    #[test]
    fn vp8_takes_no_jpeg_so_the_caller_decodes_it() {
        let mut encoder = NativeCallEncoders
            .video_encoder(config(VideoCodec::Vp8))
            .unwrap();
        assert!(encoder.encode_mjpeg(&[0xFF, 0xD8]).is_none());
    }

    #[test]
    fn vp9_is_refused_by_name_rather_than_sent_as_something_else() {
        let refused = NativeCallEncoders.video_encoder(config(VideoCodec::Vp9));
        assert!(matches!(
            refused,
            Err(EncoderError::UnsupportedCodec {
                codec: VideoCodec::Vp9
            })
        ));
    }

    #[test]
    fn odd_geometry_fails_at_construction_with_the_codec_error_as_its_cause() {
        let odd = CallVideoConfig {
            width: 63,
            ..config(VideoCodec::Vp8)
        };
        let refused = NativeCallEncoders.video_encoder(odd).err();
        let cause = match refused {
            Some(EncoderError::Init { source }) => source.to_string(),
            other => format!("not an Init error: {other:?}"),
        };
        assert!(cause.contains("63x48"), "{cause}");
    }

    #[test]
    fn opus_encodes_a_20_ms_frame() {
        let mut encoder = NativeCallEncoders
            .opus_encoder(48_000, 1, AudioTuning::Voice)
            .unwrap();
        let packet = encoder
            .encode(&AudioFrame {
                sample_rate: 48_000,
                channels: 1,
                data: vec![0.0; 960],
                timestamp_us: 0,
            })
            .unwrap();
        assert!(!packet.is_empty());
    }

    #[test]
    fn scale_and_resample_reach_the_native_code() {
        let small = NativeCallEncoders
            .scale_i420(&grey(64, 48), 32, 24)
            .unwrap();
        assert_eq!((small.width(), small.height()), (32, 24));
        assert!(
            NativeCallEncoders
                .scale_i420(&grey(64, 48), 128, 96)
                .is_none()
        );
        let resampled = NativeCallEncoders.resample(&[0.0; 441], 1, 44_100, 48_000);
        assert_eq!(resampled.len(), 480);
    }

    #[test]
    fn a_corrupt_jpeg_decodes_to_nothing() {
        let jpeg = MjpegFrame::new(8, 8, vec![0xFF, 0xD8], 0);
        assert!(NativeCallEncoders.decode_mjpeg(&jpeg).is_none());
    }

    #[test]
    fn a_jpeg_decodes_to_its_own_size() {
        let rgb = vec![0x80_u8; 640 * 480 * 3];
        let mut bytes = Vec::new();
        image::codecs::jpeg::JpegEncoder::new_with_quality(&mut bytes, 85)
            .encode(&rgb, 640, 480, image::ExtendedColorType::Rgb8)
            .unwrap();
        let decoded = NativeCallEncoders
            .decode_mjpeg(&MjpegFrame::new(640, 480, bytes, 0))
            .unwrap();
        assert_eq!((decoded.width(), decoded.height()), (640, 480));
    }
}
