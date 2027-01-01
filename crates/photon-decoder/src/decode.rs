//! The part of the decoder child that is the same on every system: which decoder a track gets,
//! and how what it decoded is answered.

use std::collections::VecDeque;
use std::io;

use photon_codec::h264_codec::H264Decoder;
use photon_codec::{
    AacDecoder, Mp3Decoder, OpusDecoder, SongDecoder, SongFormat, Vp8Decoder,
};
use photon_types::{I420Frame, PlaintextMedia};

use crate::wire::{MAX_SAMPLES, MediaKind, Refusal, Reply, TrackCodec, picture_bytes};

/// Samples a second per channel, and channels, that every track is decoded to.
const SAMPLE_RATE: u32 = 48_000;
const CHANNELS: u16 = 2;

/// One track's decoder, in software.
pub enum SoftwareDecoder {
    Opus(Box<OpusDecoder>),
    Vp8(Vp8Decoder),
    H264(H264Decoder),
    Aac(Box<AacDecoder>),
    Mp3(Box<Mp3Decoder>),
    Song(Box<SongDecoder>),
    /// With the pictures that are out and were not asked for yet.
    H264File(H264Decoder, VecDeque<I420Frame>),
}

/// What one packet decoded to.
pub enum Decoded {
    Samples(Vec<f32>),
    Picture(I420Frame),
    Nothing,
}

impl SoftwareDecoder {
    pub fn new(codec: TrackCodec) -> Result<Self, Refusal> {
        match codec {
            TrackCodec::Opus => OpusDecoder::new(SAMPLE_RATE, CHANNELS)
                .map(|decoder| Self::Opus(Box::new(decoder)))
                .map_err(|_| Refusal::Start),
            TrackCodec::Vp9 => Vp8Decoder::vp9().map(Self::Vp8).map_err(|_| Refusal::Start),
            TrackCodec::Vp8 => Vp8Decoder::new().map(Self::Vp8).map_err(|_| Refusal::Start),
            TrackCodec::H264 => H264Decoder::new()
                .map(Self::H264)
                .map_err(|_| Refusal::Start),
            TrackCodec::Aac => Ok(Self::Aac(Box::default())),
            TrackCodec::Mp3 => Ok(Self::Mp3(Box::default())),
            TrackCodec::Flac => Ok(Self::song(SongFormat::Flac)),
            TrackCodec::Vorbis => Ok(Self::song(SongFormat::Vorbis)),
            TrackCodec::Plain => Ok(Self::song(SongFormat::Plain)),
            TrackCodec::H264File => H264Decoder::for_file()
                .map(|decoder| Self::H264File(decoder, VecDeque::new()))
                .map_err(|_| Refusal::Start),
        }
    }

    fn song(format: SongFormat) -> Self {
        Self::Song(Box::new(SongDecoder::new(format)))
    }

    /// Decode `packet`, before which `lost` others never came. Only Opus fills in for those.
    pub fn decode(&mut self, packet: &PlaintextMedia, lost: u8) -> Result<Decoded, Refusal> {
        let pictures = match self {
            Self::Opus(decoder) => {
                return decoder
                    .decode_after_loss(packet, lost)
                    .map(|frame| Decoded::Samples(frame.data))
                    .map_err(|_| Refusal::Packet);
            }
            Self::Aac(decoder) => {
                return decoder
                    .decode(packet)
                    .map(|frame| Decoded::Samples(frame.data))
                    .map_err(|_| Refusal::Packet);
            }
            Self::Mp3(decoder) => {
                return decoder
                    .decode(packet)
                    .map(|frame| Decoded::Samples(frame.data))
                    .map_err(|_| Refusal::Packet);
            }
            Self::Song(decoder) => {
                return decoder
                    .decode(packet)
                    .map(|frame| Decoded::Samples(frame.data))
                    .map_err(|_| Refusal::Packet);
            }
            Self::H264File(decoder, out) => {
                // Every picture is shown, so none is dropped for a newer one.
                let more = if !packet.as_bytes().is_empty() {
                    decoder.decode(packet)
                } else if out.is_empty() {
                    decoder.remaining()
                } else {
                    Ok(Vec::new())
                };
                out.extend(more.map_err(|_| Refusal::Packet)?);
                return Ok(out.pop_front().map_or(Decoded::Nothing, Decoded::Picture));
            }
            Self::Vp8(decoder) => decoder.decode(packet),
            Self::H264(decoder) => decoder.decode(packet),
        };
        newest(pictures)
    }
}

/// A slot shows only the newest picture, so an older one is not worth sending.
pub fn newest<E>(pictures: Result<Vec<I420Frame>, E>) -> Result<Decoded, Refusal> {
    pictures
        .map(|mut pictures| pictures.pop().map_or(Decoded::Nothing, Decoded::Picture))
        .map_err(|_| Refusal::Packet)
}

/// Put what was decoded in the shared buffer, with `write_output`, and say what is there.
pub fn answer(
    kind: MediaKind,
    seq: u32,
    decoded: Result<Decoded, Refusal>,
    write_output: impl FnOnce(&[u8]) -> io::Result<()>,
) -> io::Result<Reply> {
    let refused = |refusal| Ok(Reply::Refused { seq, refusal });
    match decoded {
        Err(refusal) => refused(refusal),
        Ok(Decoded::Nothing) => Ok(Reply::Nothing { seq }),
        Ok(Decoded::Samples(samples)) => {
            let count = u32::try_from(samples.len()).unwrap_or(u32::MAX);
            if count > MAX_SAMPLES {
                return refused(Refusal::TooLarge);
            }
            let bytes: Vec<u8> = samples
                .iter()
                .flat_map(|sample| sample.to_le_bytes())
                .collect();
            write_output(&bytes)?;
            Ok(Reply::Samples {
                seq,
                samples: count,
            })
        }
        Ok(Decoded::Picture(picture)) => {
            let (width, height) = (picture.width(), picture.height());
            let strides = u32::try_from(picture.y_stride())
                .ok()
                .zip(u32::try_from(picture.uv_stride()).ok());
            let Some((y_stride, uv_stride)) = strides else {
                return refused(Refusal::TooLarge);
            };
            let bytes = picture_bytes(width, height, y_stride, uv_stride, kind.output_room())
                .and_then(|bytes| usize::try_from(bytes).ok());
            let data = picture.into_data();
            let Some(data) = bytes.and_then(|bytes| data.get(..bytes)) else {
                return refused(Refusal::TooLarge);
            };
            write_output(data)?;
            Ok(Reply::Picture {
                seq,
                width,
                height,
                y_stride,
                uv_stride,
            })
        }
    }
}
