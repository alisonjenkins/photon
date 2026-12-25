//! Decodes the songs people send: MPEG layer III, one packet at a time.
//!
//! The decoder is Symphonia's, in safe Rust. As with [`AacDecoder`](crate::AacDecoder), it
//! belongs in the decoder child (spec 010).

use photon_types::AudioFrame;
use photon_types::PlaintextMedia;
use symphonia_bundle_mp3::MpaDecoder;
use symphonia_core::codecs::audio::AudioCodecParameters;
use symphonia_core::codecs::audio::AudioDecoder as _;
use symphonia_core::codecs::audio::AudioDecoderOptions;
use symphonia_core::codecs::audio::well_known::CODEC_ID_MP3;
use symphonia_core::packet::PacketRef;
use symphonia_core::units::Duration;
use symphonia_core::units::Timestamp;

use crate::aac_codec::stereo;

/// Why a packet was not decoded.
#[derive(Debug, thiserror::Error)]
#[error("the decoder refused it")]
pub struct Mp3Error(#[from] symphonia_core::errors::Error);

/// Decodes packets of MP3 that each bring their header.
#[derive(Default)]
pub struct Mp3Decoder {
    inner: Option<MpaDecoder>,
}

impl Mp3Decoder {
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    /// Decode one packet to stereo, at the rate it was recorded with.
    ///
    /// # Errors
    ///
    /// [`Mp3Error`]. The next packet may be fine: one may need sound kept in those before it,
    /// which are missing where playing starts.
    pub fn decode(&mut self, packet: &PlaintextMedia) -> Result<AudioFrame, Mp3Error> {
        let decoder = if let Some(decoder) = &mut self.inner {
            decoder
        } else {
            let mut parameters = AudioCodecParameters::new();
            parameters.for_codec(CODEC_ID_MP3);
            let decoder = MpaDecoder::try_new(&parameters, &AudioDecoderOptions::default())?;
            self.inner.insert(decoder)
        };
        let packet = PacketRef::new(0, Timestamp::ZERO, Duration::ZERO, packet.as_bytes());
        let sound = decoder.decode_ref(&packet)?;
        let (rate, channels) = (sound.spec().rate(), sound.spec().channels().count());
        Ok(stereo(&sound, rate, channels == 2))
    }
}

#[cfg(test)]
#[allow(clippy::expect_used)]
mod tests {
    use super::*;

    /// The header of a stereo packet of 32 kbit and 32 kHz, which is 144 bytes long.
    const HEADER: [u8; 4] = [0xff, 0xfb, 0x18, 0x00];

    fn packet(header: &[u8], len: usize) -> PlaintextMedia {
        let mut bytes = header.to_vec();
        bytes.resize(len, 0);
        PlaintextMedia::from_decrypted(bytes)
    }

    #[test]
    fn a_broken_packet_does_not_stop_the_next() {
        let mut decoder = Mp3Decoder::new();
        for (header, len) in [(&[][..], 0), (&[0xff, 0xfb], 2), (&HEADER, 20), (&[1; 4], 144)] {
            assert!(decoder.decode(&packet(header, len)).is_err());
        }
        let sound = decoder.decode(&packet(&HEADER, 144)).expect("silence");
        assert_eq!((sound.sample_rate, sound.channels), (32_000, 2));
        assert_eq!(sound.data.len(), 2 * 1152);
    }
}
