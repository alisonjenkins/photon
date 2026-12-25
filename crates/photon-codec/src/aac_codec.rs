//! Decodes the sound of videos people send: AAC, one packet at a time.
//!
//! The decoder is Symphonia's, in safe Rust. It still belongs in the decoder child (spec 010):
//! the bytes are someone else's.

use photon_types::AudioFrame;
use photon_types::PlaintextMedia;
use symphonia_codec_aac::AacDecoder as Symphonia;
use symphonia_core::audio::Channels;
use symphonia_core::audio::GenericAudioBufferRef;
use symphonia_core::audio::layouts;
use symphonia_core::codecs::audio::AudioCodecParameters;
use symphonia_core::codecs::audio::AudioDecoder as _;
use symphonia_core::codecs::audio::AudioDecoderOptions;
use symphonia_core::codecs::audio::well_known::CODEC_ID_AAC;
use symphonia_core::packet::PacketRef;
use symphonia_core::units::Duration;
use symphonia_core::units::Timestamp;

/// The header of a packet without a checksum.
const HEADER: usize = 7;

/// The rates a packet's header can name, in samples a second.
const RATES: [u32; 13] = [
    96_000, 88_200, 64_000, 48_000, 44_100, 32_000, 24_000, 22_050, 16_000, 12_000, 11_025, 8_000,
    7_350,
];

/// Why a packet was not decoded.
#[derive(Debug, thiserror::Error)]
pub enum AacError {
    #[error("the packet has no header this reads")]
    Header,
    #[error("the decoder refused it")]
    Refused(#[from] symphonia_core::errors::Error),
}

/// What a packet says of its sound.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct Kind {
    rate: u32,
    stereo: bool,
}

/// What `header` says, for low-complexity AAC in mono or stereo; no other is decoded.
fn kind_of(header: [u8; HEADER]) -> Option<Kind> {
    let [first, second, third, fourth, ..] = header;
    let synced = first == 0xff && second & 0xf6 == 0xf0;
    // No checksum follows, and it is low complexity.
    if !synced || second & 1 == 0 || third >> 6 != 1 {
        return None;
    }
    let stereo = match ((third & 1) << 2) | (fourth >> 6) {
        1 => false,
        2 => true,
        _ => return None,
    };
    let rate = *RATES.get(usize::from((third >> 2) & 0xf))?;
    Some(Kind { rate, stereo })
}

/// Decodes packets of AAC that each bring their header (ADTS).
#[derive(Default)]
pub struct AacDecoder {
    inner: Option<(Kind, Symphonia)>,
}

impl AacDecoder {
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    /// Decode one packet to stereo, at the rate it was recorded with.
    ///
    /// # Errors
    ///
    /// [`AacError`]. The next packet may be fine.
    pub fn decode(&mut self, packet: &PlaintextMedia) -> Result<AudioFrame, AacError> {
        let (header, sound) = packet
            .as_bytes()
            .split_first_chunk::<HEADER>()
            .ok_or(AacError::Header)?;
        let kind = kind_of(*header).ok_or(AacError::Header)?;
        if self.inner.as_ref().is_none_or(|(of, _)| *of != kind) {
            self.inner = Some((kind, start(kind)?));
        }
        let Some((_, decoder)) = &mut self.inner else {
            return Err(AacError::Header);
        };
        let packet = PacketRef::new(0, Timestamp::ZERO, Duration::ZERO, sound);
        Ok(stereo(&decoder.decode_ref(&packet)?, kind.rate, kind.stereo))
    }
}

/// `sound`, which is mono unless `is_stereo`, as stereo.
pub(crate) fn stereo(sound: &GenericAudioBufferRef<'_>, rate: u32, is_stereo: bool) -> AudioFrame {
    let mut data: Vec<f32> = Vec::new();
    sound.copy_to_vec_interleaved(&mut data);
    for sample in &mut data {
        // Nothing after this may meet one that is not a number.
        if !sample.is_finite() {
            *sample = 0.0;
        }
    }
    if !is_stereo {
        data = data.into_iter().flat_map(|sample| [sample, sample]).collect();
    }
    AudioFrame {
        sample_rate: rate,
        channels: 2,
        data,
        timestamp_us: 0,
    }
}

fn start(kind: Kind) -> Result<Symphonia, AacError> {
    let channels: Channels = if kind.stereo {
        layouts::CHANNEL_LAYOUT_STEREO
    } else {
        layouts::CHANNEL_LAYOUT_MONO
    };
    let mut parameters = AudioCodecParameters::new();
    parameters
        .for_codec(CODEC_ID_AAC)
        .with_sample_rate(kind.rate)
        .with_channels(channels);
    Ok(Symphonia::try_new(&parameters, &AudioDecoderOptions::default())?)
}

#[cfg(test)]
#[allow(clippy::expect_used)]
mod tests {
    use super::*;

    #[test]
    fn it_reads_what_a_header_says() {
        let stereo = kind_of([0xff, 0xf1, 0x50, 0x80, 0x7d, 0xff, 0xfc]).expect("stereo");
        assert_eq!((stereo.rate, stereo.stereo), (44_100, true));
        let mono = kind_of([0xff, 0xf1, 0x5c, 0x40, 0x7d, 0xff, 0xfc]).expect("mono");
        assert_eq!((mono.rate, mono.stereo), (22_050, false));
    }

    #[test]
    fn what_it_does_not_decode_is_refused() {
        for header in [
            [0; HEADER],
            // The main profile, six channels, a rate that is none, and a checksum.
            [0xff, 0xf1, 0x10, 0x80, 0, 0, 0],
            [0xff, 0xf1, 0x51, 0x80, 0, 0, 0],
            [0xff, 0xf1, 0x7c, 0x80, 0, 0, 0],
            [0xff, 0xf0, 0x50, 0x80, 0, 0, 0],
        ] {
            assert_eq!(kind_of(header), None, "{header:?}");
        }
    }

    #[test]
    fn a_broken_packet_does_not_stop_the_next() {
        let mut decoder = AacDecoder::new();
        // Nothing, half a header, and a coupling channel, which low complexity has none of.
        let coupled = [0xff, 0xf1, 0x50, 0x80, 1, 0x1f, 0xfc, 0x40];
        for packet in [&[][..], &[0xff, 0xf1], &coupled] {
            let packet = PlaintextMedia::from_decrypted(packet.to_vec());
            assert!(decoder.decode(&packet).is_err());
        }
        // Stereo with nothing in it but its end.
        let silent = [0xff, 0xf1, 0x50, 0x80, 1, 0x1f, 0xfc, 0xe0];
        let sound = decoder.decode(&PlaintextMedia::from_decrypted(silent.to_vec()));
        assert_eq!(sound.expect("silence").data.len(), 2048);
    }
}
