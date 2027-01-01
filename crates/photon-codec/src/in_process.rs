//! Decoders that run in this very process, with nothing between a hostile packet and the
//! account.
//!
//! For tests, whose packets are their own. The feature that compiles this in is for
//! `[dev-dependencies]` only, which `scripts/check-crate-boundaries.sh` enforces. The app's
//! decoders are in `photon-decoder`.

use photon_platform::SlotFrame;
use photon_platform::codec as plat;
use photon_types::{AudioFrame, I420Frame, PlaintextMedia};

use crate::codec_error::{Codec, CodecError, CodecErrorKind};
use crate::hardware::{CodecFactory, software_impl, to_crate, to_platform};
use crate::remote::{RemoteAudioDecoder, RemoteDecodeError, RemoteDecoders, RemoteVideoDecoder};
use crate::video::{VideoCodec, VideoDecoder};

/// Decodes in this very process, with nothing between a hostile packet and the account.
#[derive(Debug, Clone, Copy, Default)]
pub struct InProcessDecoders;

impl RemoteDecoders for InProcessDecoders {
    fn video(
        &self,
        codec: VideoCodec,
        _: Option<&str>,
    ) -> Result<Box<dyn RemoteVideoDecoder>, RemoteDecodeError> {
        NegotiatedDecoder::new(codec)
            .map(|decoder| -> Box<dyn RemoteVideoDecoder> { Box::new(decoder) })
            .map_err(RemoteDecodeError::new)
    }

    fn audio(&self, _: Option<&str>) -> Result<Box<dyn RemoteAudioDecoder>, RemoteDecodeError> {
        crate::OpusDecoder::new(48_000, 2)
            .map(|decoder| -> Box<dyn RemoteAudioDecoder> { Box::new(decoder) })
            .map_err(RemoteDecodeError::new)
    }
}

impl RemoteVideoDecoder for NegotiatedDecoder {
    fn decode(
        &mut self,
        packet: &PlaintextMedia,
        on_gpu: bool,
    ) -> Result<Option<SlotFrame>, RemoteDecodeError> {
        self.decode_for_slot(packet, on_gpu)
            .map_err(RemoteDecodeError::new)
    }
}

impl RemoteAudioDecoder for crate::OpusDecoder {
    fn decode(&mut self, packet: &PlaintextMedia) -> Result<AudioFrame, RemoteDecodeError> {
        Self::decode(self, packet, 960).map_err(RemoteDecodeError::new)
    }

    fn decode_after_loss(
        &mut self,
        packet: &PlaintextMedia,
        lost: u8,
    ) -> Result<AudioFrame, RemoteDecodeError> {
        Self::decode_after_loss(self, packet, lost).map_err(RemoteDecodeError::new)
    }
}

/// The decoder for whichever codec was negotiated. See [`crate::NegotiatedEncoder`].
pub enum NegotiatedDecoder {
    Vp8(crate::vpx_codec::Vp8Decoder),
    H264(crate::h264_codec::H264Decoder),
    #[cfg(all(target_os = "linux", feature = "vaapi"))]
    VaapiH264(crate::vaapi::h264_decode::H264Decoder),
}

impl NegotiatedDecoder {
    /// Build the decoder for `codec`.
    ///
    /// # Errors
    ///
    /// Returns an error if the decoder fails to initialise.
    pub fn new(codec: VideoCodec) -> Result<Self, CodecError> {
        match codec {
            VideoCodec::Vp8 => Ok(Self::Vp8(crate::vpx_codec::Vp8Decoder::new()?)),
            VideoCodec::H264 => {
                // Hardware first, software if it is not there. Decode is the side that
                // must never fail, so the fallback is not a fallback in name only: a
                // machine with no GPU, or a driver that encodes H.264 but will not decode
                // it, gets a working picture rather than a black tile.
                #[cfg(all(target_os = "linux", feature = "vaapi"))]
                if let Ok(hw) = crate::vaapi::h264_decode::H264Decoder::new() {
                    tracing::info!("H.264 will be decoded on the GPU");
                    return Ok(Self::VaapiH264(hw));
                }
                tracing::info!("H.264 will be decoded in software");
                Ok(Self::H264(crate::h264_codec::H264Decoder::new()?))
            }
            VideoCodec::Av1 => Err(CodecError::new(Codec::Av1, CodecErrorKind::Unsupported)),
        }
    }

    /// Decode one packet for a frame slot, which shows only the newest picture.
    ///
    /// With `on_gpu`, a hardware decoder lends that picture to the GUI where it can.
    /// Every other picture, and every picture of a software decoder, comes back as pixels.
    ///
    /// # Errors
    ///
    /// As [`VideoDecoder::decode`].
    pub fn decode_for_slot(
        &mut self,
        data: &PlaintextMedia,
        on_gpu: bool,
    ) -> Result<Option<photon_platform::SlotFrame>, CodecError> {
        #[cfg(all(target_os = "linux", feature = "vaapi"))]
        if on_gpu && let Self::VaapiH264(d) = self {
            return d
                .decode_packet_for_slot(data.as_bytes())
                .map_err(|e| CodecError::new(Codec::H264Vaapi, CodecErrorKind::Vaapi(e)));
        }
        #[cfg(not(all(target_os = "linux", feature = "vaapi")))]
        let _ = on_gpu;
        let newest = VideoDecoder::decode(self, data)?.pop();
        Ok(newest.map(|frame| photon_platform::SlotFrame::Picture(frame.into())))
    }
}

impl VideoDecoder for NegotiatedDecoder {
    fn codec(&self) -> VideoCodec {
        match self {
            Self::Vp8(d) => d.codec(),
            Self::H264(d) => VideoDecoder::codec(d),
            #[cfg(all(target_os = "linux", feature = "vaapi"))]
            Self::VaapiH264(d) => VideoDecoder::codec(d),
        }
    }

    fn decode(&mut self, data: &PlaintextMedia) -> Result<Vec<I420Frame>, CodecError> {
        match self {
            Self::Vp8(d) => VideoDecoder::decode(d, data),
            Self::H264(d) => VideoDecoder::decode(d, data),
            #[cfg(all(target_os = "linux", feature = "vaapi"))]
            Self::VaapiH264(d) => VideoDecoder::decode(d, data),
        }
    }
}

/// Codecs this crate can decode in software: libvpx for VP8, openh264 for H.264.
const SOFTWARE_DECODE: &[VideoCodec] = &[VideoCodec::Vp8, VideoCodec::H264];

/// A packet that completed no picture, where the platform trait promises one.
#[derive(Debug, thiserror::Error)]
#[error("the decoder produced no frame from this packet")]
struct NoFrame;

impl CodecFactory {
    /// Which implementation [`create_decoder`](plat::VideoDecoderFactory::create_decoder)
    /// would try first for `config`.
    ///
    /// # Errors
    ///
    /// [`plat::DecoderError::UnsupportedCodec`] when neither implementation does the codec.
    pub fn plan_decoder(
        &self,
        config: plat::DecoderConfig,
    ) -> Result<plat::CodecImpl, plat::DecoderError> {
        let unsupported = || plat::DecoderError::UnsupportedCodec {
            codec: config.codec,
        };
        let codec = to_crate(config.codec).ok_or_else(unsupported)?;
        if let Some(api) = self.hardware_decode_api(codec) {
            return Ok(plat::CodecImpl::Hardware { api });
        }
        if SOFTWARE_DECODE.contains(&codec) {
            return Ok(software_impl(codec));
        }
        Err(unsupported())
    }

    /// The hardware API that decodes `codec`, if any.
    ///
    /// The probe reports encode profiles only. A VAAPI H.264 encoder implies the driver's
    /// H.264 decode path is worth trying, and it is only a hint: the decoder falls back to
    /// software if the hardware one fails to open, and `implementation()` reports what
    /// actually happened.
    fn hardware_decode_api(&self, codec: VideoCodec) -> Option<String> {
        if codec != VideoCodec::H264 {
            return None;
        }
        self.hardware_encoders()
            .iter()
            .find(|c| c.codec == VideoCodec::H264)
            .map(|c| c.backend.name().to_owned())
    }
}

impl plat::VideoDecoderFactory for CodecFactory {
    fn capabilities(&self) -> plat::CodecCaps {
        let hardware = self
            .hardware_decode_api(VideoCodec::H264)
            .map_or_else(Vec::new, |_| vec![plat::VideoCodec::H264]);
        plat::CodecCaps {
            hardware,
            software: SOFTWARE_DECODE.iter().map(|&c| to_platform(c)).collect(),
        }
    }

    fn create_decoder(
        &self,
        config: plat::DecoderConfig,
    ) -> Result<Box<dyn plat::VideoDecoder>, plat::DecoderError> {
        let planned = self.plan_decoder(config)?;
        let codec = to_crate(config.codec).ok_or(plat::DecoderError::UnsupportedCodec {
            codec: config.codec,
        })?;
        let init = |source: crate::CodecError| plat::DecoderError::Init {
            source: Box::new(source),
        };
        let inner = if matches!(planned, plat::CodecImpl::Hardware { .. }) {
            // Tries the GPU and falls back to software itself.
            NegotiatedDecoder::new(codec).map_err(init)?
        } else {
            match codec {
                VideoCodec::Vp8 => {
                    NegotiatedDecoder::Vp8(crate::vpx_codec::Vp8Decoder::new().map_err(init)?)
                }
                VideoCodec::H264 => {
                    NegotiatedDecoder::H264(crate::h264_codec::H264Decoder::new().map_err(init)?)
                }
                VideoCodec::Av1 => {
                    return Err(plat::DecoderError::UnsupportedCodec {
                        codec: config.codec,
                    });
                }
            }
        };
        Ok(Box::new(PlatformDecoder { inner }))
    }
}

/// A crate decoder behind the platform [`plat::VideoDecoder`] trait: one encoded frame in,
/// RGBA out.
struct PlatformDecoder {
    inner: NegotiatedDecoder,
}

impl plat::VideoDecoder for PlatformDecoder {
    fn implementation(&self) -> plat::CodecImpl {
        match &self.inner {
            NegotiatedDecoder::Vp8(_) => software_impl(VideoCodec::Vp8),
            NegotiatedDecoder::H264(_) => software_impl(VideoCodec::H264),
            #[cfg(all(target_os = "linux", feature = "vaapi"))]
            NegotiatedDecoder::VaapiH264(_) => plat::CodecImpl::Hardware {
                api: crate::hardware::EncoderBackend::Vaapi.name().to_owned(),
            },
        }
    }

    fn decode(
        &mut self,
        frame: &plat::EncodedFrame,
    ) -> Result<photon_types::VideoFrame, plat::DecoderError> {
        // The platform contract hands over bytes that are already decrypted.
        let media = photon_types::PlaintextMedia::from_decrypted(frame.data.clone());
        let decoded = VideoDecoder::decode(&mut self.inner, &media).map_err(|e| {
            plat::DecoderError::Decode {
                source: Box::new(e),
            }
        })?;
        let last = decoded.last().ok_or_else(|| plat::DecoderError::Decode {
            source: Box::new(NoFrame),
        })?;
        let mut rgba = crate::pixel_convert::i420_to_rgba(last);
        rgba.timestamp_us = frame.timestamp_us;
        Ok(rgba)
    }
}

#[cfg(test)]
#[allow(clippy::expect_used, clippy::panic)]
mod tests {
    use super::NegotiatedDecoder;
    use crate::codec_error::{Codec, CodecErrorKind};
    use crate::video::{EncoderConfig, NegotiatedEncoder, VideoCodec, VideoDecoder, VideoEncoder};
    use photon_types::I420Frame;

    /// The first packets of a grey 320x240 VP8 stream.
    fn vp8_packets() -> Vec<crate::video::EncodedFrame> {
        let config = EncoderConfig {
            width: 320,
            height: 240,
            bitrate_kbps: 500,
            max_framerate: 30,
        };
        let grey = I420Frame::from_planes(
            320,
            240,
            &vec![128; 320 * 240],
            &vec![128; 160 * 120],
            &vec![128; 160 * 120],
            0,
        )
        .expect("planes match the geometry");
        let mut encoder = NegotiatedEncoder::new(VideoCodec::Vp8, config).expect("encoder");
        VideoEncoder::encode(&mut encoder, &grey).expect("encode")
    }

    #[test]
    fn a_decoder_decodes_what_the_encoder_produced() {
        let mut decoder = NegotiatedDecoder::new(VideoCodec::Vp8).expect("decoder");
        assert_eq!(VideoDecoder::codec(&decoder), VideoCodec::Vp8);

        let packets = vp8_packets();
        let keyframe = packets
            .iter()
            .find(|p| p.is_keyframe)
            .expect("a keyframe to decode");
        let frames = VideoDecoder::decode(&mut decoder, &keyframe.data).expect("decode");

        assert_eq!(frames.len(), 1);
        assert_eq!(
            frames.first().map(|f| (f.width(), f.height())),
            Some((320, 240))
        );
    }

    /// A software decoder has nothing to lend, so a GPU-taking slot still gets pixels.
    #[test]
    fn a_software_decoder_gives_a_gpu_slot_the_newest_picture_as_pixels() {
        let mut decoder = NegotiatedDecoder::new(VideoCodec::Vp8).expect("VP8 decoder");
        let packets = vp8_packets();
        let mut newest = None;
        for packet in packets {
            if let Some(slot_frame) = decoder.decode_for_slot(&packet.data, true).expect("decode") {
                newest = Some(slot_frame);
            }
        }
        let Some(photon_platform::SlotFrame::Picture(picture)) = newest else {
            panic!("a VP8 key frame decodes to pixels");
        };
        assert_eq!((picture.width(), picture.height()), (320, 240));
    }

    /// Whichever backend is chosen, it must decode the codec that was asked for.
    ///
    /// The selection is by availability, so this is one of the few places where the answer
    /// legitimately differs between machines -- which is exactly why the *contract* is
    /// asserted rather than the branch taken.
    #[test]
    fn the_chosen_h264_decoder_decodes_h264() {
        let decoder = NegotiatedDecoder::new(VideoCodec::H264).expect("some H.264 decoder");
        assert_eq!(VideoDecoder::codec(&decoder), VideoCodec::H264);
    }

    #[test]
    fn vp8_is_still_available() {
        let decoder = NegotiatedDecoder::new(VideoCodec::Vp8).expect("VP8 decoder");
        assert_eq!(VideoDecoder::codec(&decoder), VideoCodec::Vp8);
    }

    /// AV1 has no decoder on any path, and must say so rather than pick a wrong one -- with
    /// a specific `Unsupported` kind naming AV1, not a bare "it failed".
    #[test]
    fn av1_is_refused_rather_than_substituted() {
        // `expect_err` needs `NegotiatedDecoder: Debug`, which it deliberately is not (see
        // its doc comment on why it stays free of a vtable and any per-call overhead); a
        // `let else` reaches the error without that bound.
        let Err(err) = NegotiatedDecoder::new(VideoCodec::Av1) else {
            panic!("AV1 has no decoder");
        };
        assert_eq!(err.codec, Codec::Av1);
        assert!(matches!(err.kind, CodecErrorKind::Unsupported));
    }
}
