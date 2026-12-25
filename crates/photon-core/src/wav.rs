//! Reads where the samples of a WAV file lie. Nothing in it is trusted, and they are made into
//! sound in the decoder's own process.

use std::time::Duration;

use photon_platform::video_player::ClipSound;
use photon_platform::video_player::Piece;
use photon_platform::video_player::SoundCodec;

/// How many packets a second it is cut into.
const PACKETS: u32 = 50;

/// How the samples lie, as the file says.
struct Format {
    rate: u32,
    channels: u8,
    bits: u8,
    point: bool,
}

impl Format {
    /// Reads the `fmt ` part. `None` for what this cannot play.
    fn read(part: &[u8]) -> Option<Self> {
        let two = |at: usize| Some(u16::from_le_bytes(*part.get(at..)?.first_chunk()?));
        let kind = match two(0)? {
            // The kind is said further on.
            0xfffe => two(24)?,
            kind => kind,
        };
        let (channels, bits) = (two(2)?, two(14)?);
        let point = match (kind, bits) {
            (1, 8 | 16 | 24 | 32) => false,
            (3, 32) => true,
            _ => return None,
        };
        let rate = u32::from_le_bytes(*part.get(4..)?.first_chunk()?);
        let known = matches!(channels, 1 | 2) && (4_000..=192_000).contains(&rate);
        known.then_some(Self {
            rate,
            channels: u8::try_from(channels).ok()?,
            bits: u8::try_from(bits).ok()?,
            point,
        })
    }

    /// As the decoder is told of it.
    fn header(&self) -> [u8; 7] {
        let [a, b, c, d] = self.rate.to_be_bytes();
        [a, b, c, d, self.channels, self.bits, u8::from(self.point)]
    }
}

/// The song in `file` and how long it lasts, or `None` when it holds none.
pub fn read(file: &[u8]) -> Option<(ClipSound, Duration)> {
    if !file.starts_with(b"RIFF") || file.get(8..12)? != b"WAVE" {
        return None;
    }
    let mut format = None;
    let mut at = 12_usize;
    let (format, start, len) = loop {
        let head = file.get(at..)?.first_chunk::<8>()?;
        let length = u32::from_le_bytes(*head.last_chunk()?);
        let length = usize::try_from(length).ok()?;
        let start = at.checked_add(8)?;
        let left = file.len().checked_sub(start)?;
        if head.starts_with(b"fmt ") {
            format = Some(Format::read(file.get(start..)?.get(..length)?)?);
        } else if head.starts_with(b"data") {
            // One written while it was recorded may not say how long it is.
            let length = if length == 0 { left } else { length.min(left) };
            break (format?, start, length);
        }
        // Each part is filled up to an even length.
        at = start.checked_add(length)?.checked_add(length % 2)?;
    };
    // Of one moment, in all channels.
    let moment = usize::from(format.channels).checked_mul(usize::from(format.bits / 8))?;
    let moments = len.checked_div(moment)?;
    let step = usize::try_from(format.rate.div_ceil(PACKETS)).ok()?;
    let time = |moments: usize| {
        let nanos = u128::try_from(moments).ok()?.checked_mul(1_000_000_000)?;
        let nanos = nanos.checked_div(u128::from(format.rate))?;
        u64::try_from(nanos).ok().map(Duration::from_nanos)
    };
    let packets = (0..moments)
        .step_by(step)
        .map(|first| {
            Some(Piece {
                start: start.checked_add(first.checked_mul(moment)?)?,
                len: step.min(moments.checked_sub(first)?).checked_mul(moment)?,
                at: time(first)?,
                key: true,
            })
        })
        .collect::<Option<Vec<_>>>()?;
    (!packets.is_empty()).then_some(())?;
    let sound = ClipSound {
        packets: packets.into(),
        codec: SoundCodec::Plain {
            rate: format.rate,
            header: format.header(),
        },
    };
    Some((sound, time(moments)?))
}

#[cfg(test)]
#[allow(clippy::arithmetic_side_effects, clippy::expect_used, clippy::indexing_slicing)]
mod tests {
    use super::*;

    /// A file of 8 kHz with this kind, these channels and bits, and `data` as its samples.
    fn wav(kind: u16, channels: u16, bits: u16, said: u32, data: &[u8]) -> Vec<u8> {
        let mut file = b"RIFF\0\0\0\0WAVELIST\x03\0\0\0abc\0fmt \x28\0\0\0".to_vec();
        let mut format = Vec::new();
        for two in [kind, channels] {
            format.extend(two.to_le_bytes());
        }
        format.extend(8_000_u32.to_le_bytes());
        format.extend([0; 6]);
        format.extend(bits.to_le_bytes());
        format.extend([0; 8]);
        // The kind of one that says it here.
        format.extend(1_u16.to_le_bytes());
        format.resize(40, 0);
        file.extend(format);
        file.extend(b"data");
        file.extend(said.to_le_bytes());
        file.extend(data);
        file
    }

    #[test]
    fn it_is_cut_into_packets_of_whole_moments() {
        let file = wav(1, 2, 16, 1442, &[0; 1450]);
        let (sound, length) = read(&file).expect("a song");
        // 360 moments of four bytes, 160 a packet.
        assert_eq!(length, Duration::from_millis(45));
        let lens: Vec<usize> = sound.packets.iter().map(|packet| packet.len).collect();
        assert_eq!(lens, [640, 640, 160]);
        assert_eq!(sound.packets[0].start, file.len() - 1450);
        assert_eq!(sound.packets[2].at, Duration::from_millis(40));
        let header = [0, 0, 0x1f, 0x40, 2, 16, 0];
        assert_eq!(sound.codec, SoundCodec::Plain { rate: 8_000, header });
    }

    #[test]
    fn every_kind_the_decoder_knows_is_read_and_no_other() {
        let kinds = [(1, 1, 8), (1, 2, 24), (1, 1, 32), (3, 2, 32), (0xfffe, 2, 16)];
        for (kind, channels, bits) in kinds {
            assert!(read(&wav(kind, channels, bits, 80, &[0; 80])).is_some(), "{kind} {bits}");
        }
        for (kind, channels, bits) in [(2, 1, 4), (1, 6, 16), (1, 0, 16), (3, 1, 64), (1, 1, 0)] {
            assert!(read(&wav(kind, channels, bits, 80, &[0; 80])).is_none(), "{kind} {bits}");
        }
    }

    #[test]
    fn one_cut_off_or_without_a_length_plays_to_its_end() {
        for said in [0, 9_000, u32::MAX] {
            let (_, length) = read(&wav(1, 1, 8, said, &[0; 80])).expect("a song");
            assert_eq!(length, Duration::from_millis(10));
        }
        let whole = wav(1, 1, 8, 0, &[0; 80]);
        for len in 0..whole.len() {
            if let Some((sound, _)) = read(&whole[..len]) {
                assert!(sound.packets.iter().all(|packet| packet.start + packet.len <= len));
            }
        }
    }
}
