//! Decodes the songs people send that come with a header of their own: FLAC, Vorbis and plain
//! samples, one packet at a time.
//!
//! Each packet brings the file's header, so that decoding can start anywhere. The decoders are
//! Symphonia's, in safe Rust. As with [`AacDecoder`](crate::AacDecoder), they belong in the
//! decoder child (spec 010).

use photon_types::AudioFrame;
use photon_types::PlaintextMedia;
use symphonia_bundle_flac::FlacDecoder;
use symphonia_codec_vorbis::VorbisDecoder;
use symphonia_core::codecs::audio::AudioCodecParameters;
use symphonia_core::codecs::audio::AudioDecoder;
use symphonia_core::codecs::audio::AudioDecoderOptions;
use symphonia_core::codecs::audio::well_known::CODEC_ID_FLAC;
use symphonia_core::codecs::audio::well_known::CODEC_ID_VORBIS;
use symphonia_core::packet::PacketRef;
use symphonia_core::units::Duration;
use symphonia_core::units::Timestamp;

use crate::aac_codec::stereo;

/// Why a packet was not decoded.
#[derive(Debug, thiserror::Error)]
pub enum SongError {
    #[error("the packet does not bring the header it needs")]
    Header,
    #[error("the sound is neither mono nor stereo")]
    Channels,
    #[error("the decoder refused it")]
    Refused(#[from] symphonia_core::errors::Error),
}

/// What a song is packed as.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SongFormat {
    /// With the stream information as header.
    Flac,
    /// With the identification and the setup as header.
    Vorbis,
    /// Samples as they are. See [`plain`] for the header.
    Plain,
}

/// Decodes packets that each start with how long the header is, in two bytes, and the header.
pub struct SongDecoder {
    format: SongFormat,
    /// The decoder for songs with this header.
    inner: Option<(Vec<u8>, Box<dyn AudioDecoder>)>,
}

impl SongDecoder {
    #[must_use]
    pub const fn new(format: SongFormat) -> Self {
        Self {
            format,
            inner: None,
        }
    }

    /// Decode one packet to stereo, at the rate it was recorded with.
    ///
    /// # Errors
    ///
    /// [`SongError`]. The next packet may be fine.
    pub fn decode(&mut self, packet: &PlaintextMedia) -> Result<AudioFrame, SongError> {
        let (length, rest) = packet.as_bytes().split_first_chunk::<2>().ok_or(SongError::Header)?;
        let length = usize::from(u16::from_be_bytes(*length));
        let (header, sound) = rest.split_at_checked(length).ok_or(SongError::Header)?;
        if self.format == SongFormat::Plain {
            return plain(header, sound);
        }
        if self.inner.as_ref().is_none_or(|(of, _)| of != header) {
            self.inner = Some((header.to_vec(), start(self.format, header)?));
        }
        let Some((_, decoder)) = &mut self.inner else {
            return Err(SongError::Header);
        };
        let packet = PacketRef::new(0, Timestamp::ZERO, Duration::ZERO, sound);
        let sound = decoder.decode_ref(&packet)?;
        let (rate, channels) = (sound.spec().rate(), sound.spec().channels().count());
        if !matches!(channels, 1 | 2) {
            return Err(SongError::Channels);
        }
        Ok(stereo(&sound, rate, channels == 2))
    }
}

fn start(format: SongFormat, header: &[u8]) -> Result<Box<dyn AudioDecoder>, SongError> {
    let mut parameters = AudioCodecParameters::new();
    parameters.with_extra_data(header.into());
    let options = AudioDecoderOptions::default();
    Ok(match format {
        SongFormat::Flac => {
            parameters.for_codec(CODEC_ID_FLAC);
            Box::new(FlacDecoder::try_new(&parameters, &options)?)
        }
        SongFormat::Vorbis => {
            parameters.for_codec(CODEC_ID_VORBIS);
            Box::new(VorbisDecoder::try_new(&parameters, &options)?)
        }
        SongFormat::Plain => return Err(SongError::Header),
    })
}

/// Samples as they are, little end first. The header is the rate in four bytes, the channels,
/// how many bits a sample has, and 1 if it is a number with a point.
fn plain(header: &[u8], sound: &[u8]) -> Result<AudioFrame, SongError> {
    let [a, b, c, d, channels, bits, point] =
        *<&[u8; 7]>::try_from(header).map_err(|_| SongError::Header)?;
    if !matches!(channels, 1 | 2) {
        return Err(SongError::Channels);
    }
    // Whole numbers are moved to the top of 32 bits.
    let whole = |[a, b, c, d]: [u8; 4]| {
        let (left, right) = (f32::from(i16::from_le_bytes([c, d])), u16::from_le_bytes([a, b]));
        (left + f32::from(right) / 65_536.0) / 32_768.0
    };
    let mut data: Vec<f32> = match (bits, point) {
        // The smallest have no sign: half way is silence.
        (8, 0) => sound.iter().map(|&byte| (f32::from(byte) - 128.0) / 128.0).collect(),
        (16, 0) => pieces(sound).map(|[a, b]| whole([0, 0, a, b])).collect(),
        (24, 0) => pieces(sound).map(|[a, b, c]| whole([0, a, b, c])).collect(),
        (32, 0) => pieces(sound).map(whole).collect(),
        (32, 1) => pieces(sound).map(f32::from_le_bytes).collect(),
        _ => return Err(SongError::Header),
    };
    for sample in &mut data {
        // Nothing after this may meet one that is not a number.
        *sample = if sample.is_finite() { sample.clamp(-1.0, 1.0) } else { 0.0 };
    }
    if channels == 1 {
        data = data.into_iter().flat_map(|sample| [sample, sample]).collect();
    } else if data.len() % 2 == 1 {
        data.pop();
    }
    Ok(AudioFrame {
        sample_rate: u32::from_be_bytes([a, b, c, d]),
        channels: 2,
        data,
        timestamp_us: 0,
    })
}

fn pieces<const N: usize>(sound: &[u8]) -> impl Iterator<Item = [u8; N]> {
    sound.chunks_exact(N).filter_map(|piece| piece.try_into().ok())
}

#[cfg(test)]
#[allow(clippy::expect_used)]
mod tests {
    use super::*;

    fn packet(header: &[u8], sound: &[u8]) -> PlaintextMedia {
        let length = u16::try_from(header.len()).expect("short");
        PlaintextMedia::from_decrypted([&length.to_be_bytes(), header, sound].concat())
    }

    fn plain_header(channels: u8, bits: u8, point: u8) -> [u8; 7] {
        let [a, b, c, d] = 44_100_u32.to_be_bytes();
        [a, b, c, d, channels, bits, point]
    }

    #[test]
    fn plain_samples_of_every_size_come_out_the_same() {
        let mut decoder = SongDecoder::new(SongFormat::Plain);
        let half = 0.5_f32.to_le_bytes();
        let cases: [(u8, u8, &[u8]); 5] = [
            (8, 0, &[192]),
            (16, 0, &[0, 0x40]),
            (24, 0, &[0, 0, 0x40]),
            (32, 0, &[0, 0, 0, 0x40]),
            (32, 1, &half),
        ];
        for (bits, point, sample) in cases {
            let header = plain_header(1, bits, point);
            let sound = decoder.decode(&packet(&header, sample)).expect("sound");
            assert_eq!((sound.sample_rate, sound.channels), (44_100, 2));
            assert_eq!(sound.data, [0.5, 0.5], "{bits} bits");
        }
        let header = plain_header(2, 16, 0);
        let sound = decoder.decode(&packet(&header, &[0, 0x80, 0, 0x40, 1, 1])).expect("sound");
        assert_eq!(sound.data, [-1.0, 0.5], "a half pair is left out");
    }

    #[test]
    fn what_is_no_number_is_silence_and_what_is_too_loud_is_held() {
        let mut decoder = SongDecoder::new(SongFormat::Plain);
        let sound = [f32::NAN, 7.0].map(f32::to_le_bytes).concat();
        let sound = decoder.decode(&packet(&plain_header(2, 32, 1), &sound)).expect("sound");
        assert_eq!(sound.data, [0.0, 1.0]);
    }

    #[test]
    fn a_broken_packet_is_refused() {
        let sizes = [plain_header(3, 16, 0), plain_header(2, 13, 0), plain_header(0, 16, 0)];
        for format in [SongFormat::Flac, SongFormat::Vorbis, SongFormat::Plain] {
            let mut decoder = SongDecoder::new(format);
            for bytes in [&[][..], &[0], &[0, 9, 1], &[0, 0], &[0, 3, 1, 2, 3, 4]] {
                let packet = PlaintextMedia::from_decrypted(bytes.to_vec());
                assert!(decoder.decode(&packet).is_err(), "{format:?} {bytes:?}");
            }
            for header in &sizes {
                assert!(decoder.decode(&packet(header, &[0; 8])).is_err(), "{format:?}");
            }
        }
    }
}
