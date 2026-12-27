pub mod aac_codec;
pub mod capture_format;
pub mod codec_error;
pub mod h264_bitstream;
pub mod h264_codec;
pub mod h264_slice_header;
pub mod hardware;
#[cfg(feature = "in-process-decode")]
pub mod in_process;
pub mod mp3_codec;
pub mod opus_codec;
pub mod pixel_convert;
mod planes;
pub mod remote;
pub mod song_codec;
#[cfg(all(target_os = "linux", feature = "vaapi"))]
#[allow(unsafe_code, reason = "VAAPI FFI; every block carries a SAFETY comment")]
pub mod vaapi;
#[cfg(all(target_os = "linux", feature = "vaapi"))]
#[allow(unsafe_code, reason = "VAAPI FFI; every block carries a SAFETY comment")]
pub mod vaapi_probe;
pub mod video;
#[allow(unsafe_code, reason = "libvpx FFI; every block carries a SAFETY comment")]
pub mod vpx_codec;

pub use aac_codec::AacDecoder;
pub use capture_format::{CaptureFormat, ConversionCost, EncodeTarget};
pub use codec_error::{Codec, CodecError, CodecErrorKind};
pub use hardware::{
    CodecFactory, EncoderBackend, EncoderCapability, available_encoders, best_backend,
};
#[cfg(feature = "in-process-decode")]
pub use in_process::{InProcessDecoders, NegotiatedDecoder};
pub use mp3_codec::Mp3Decoder;
pub use opus_codec::{OpusDecoder, OpusEncoder, OpusEncoderConfig, OpusSignal};
pub use pixel_convert::{
    MAX_PACKED_REDUCTION, PackedLayout, PackedReducer, bgra_to_i420, halve_i420, halve_rgba,
    i420_to_rgba, packed_to_i420, packed_to_i420_reduced, rgb_to_i420, rgba_to_i420, scale_i420,
    scaled_dimensions, yuy2_to_i420,
};
pub use remote::{Pause, RemoteAudioDecoder, RemoteDecodeError, RemoteDecoders, RemoteVideoDecoder};
pub use song_codec::SongDecoder;
pub use song_codec::SongFormat;
pub use video::{
    EncodedFrame, EncoderConfig, EncoderKind, NegotiatedEncoder, PixelLayout, VideoCodec,
    VideoDecoder, VideoEncoder,
};
pub use vpx_codec::{Vp8Decoder, Vp8Encoder, Vp8Packet};
