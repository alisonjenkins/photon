//! Reads where the packets of a FLAC file lie (RFC 9639). Nothing in it is trusted, and no
//! sound is decoded: that happens in the decoder's own process.

use std::time::Duration;

use photon_platform::video_player::ClipSound;
use photon_platform::video_player::Piece;
use photon_platform::video_player::SoundCodec;

use crate::mp3;

/// The largest packet read. Those of two channels stay well below it.
const LARGEST: usize = 60 * 1024;

/// The most samples a packet may hold: what the decoder's process hands over at once.
const LONGEST: u16 = 8_192;

/// How long the stream information is.
const INFORMATION: usize = 34;

/// What the header of a packet says.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct Header {
    /// Whether the packets are counted in samples and not one by one.
    by_sample: bool,
    /// Which one it is, counted so.
    number: u64,
    samples: u32,
}

impl Header {
    /// The number the packet after it has.
    fn next(self) -> u64 {
        let step = if self.by_sample { u64::from(self.samples) } else { 1 };
        self.number.saturating_add(step)
    }
}

/// The checksum at the end of a header.
fn checksum(bytes: &[u8]) -> u8 {
    bytes.iter().fold(0, |sum, &byte| {
        (0..8).fold(sum ^ byte, |sum, _| (sum << 1) ^ if sum & 0x80 == 0 { 0 } else { 7 })
    })
}

/// Reads the header at the start of `bytes`.
fn header(bytes: &[u8]) -> Option<Header> {
    let [first, second, third, fourth, lead] = *bytes.first_chunk::<5>()?;
    if first != 0xff || second & 0xfe != 0xf8 || fourth & 1 == 1 {
        return None;
    }
    // The number has as many bytes as its first one starts with ones.
    let more = usize::try_from(lead.leading_ones()).ok()?;
    if more == 1 || more > 7 {
        return None;
    }
    let kept = lead & 0x7f_u8.checked_shr(u32::try_from(more).ok()?).unwrap_or(0);
    let end = 4_usize.checked_add(more.max(1))?;
    let mut number = u64::from(kept);
    for &byte in bytes.get(5..end)? {
        if byte & 0xc0 != 0x80 {
            return None;
        }
        number = (number << 6) | u64::from(byte & 0x3f);
    }
    let at = |place: usize| end.checked_add(place).and_then(|at| bytes.get(at)).copied();
    let size = third >> 4;
    let (samples, after) = match size {
        0 => return None,
        1 => (192, 0),
        2..=5 => (144 << size, 0),
        6 => (u32::from(at(0)?).saturating_add(1), 1),
        7 => (u32::from(u16::from_be_bytes([at(0)?, at(1)?])).saturating_add(1), 2),
        _ => (1 << size, 0),
    };
    let rate = match third & 0xf {
        12 => 1,
        13 | 14 => 2,
        15 => return None,
        _ => 0,
    };
    let end = end.checked_add(after)?.checked_add(rate)?;
    if *bytes.get(end)? != checksum(bytes.get(..end)?) {
        return None;
    }
    Some(Header {
        by_sample: second & 1 == 1,
        number,
        samples,
    })
}

/// Where the packet after `from` starts, which has to be the one `held` says comes next.
fn after(file: &[u8], from: usize, held: Header) -> Option<(usize, Header)> {
    let near = from.saturating_add(LARGEST).min(file.len());
    (from.saturating_add(1)..near)
        .filter(|&at| file.get(at) == Some(&0xff))
        .find_map(|at| {
            let found = header(file.get(at..)?)?;
            let follows = found.by_sample == held.by_sample && found.number == held.next();
            follows.then_some((at, found))
        })
}

/// The song in `file` and how long it lasts, or `None` when it holds none.
pub fn read(file: &[u8]) -> Option<(ClipSound, Duration)> {
    let mut at = mp3::tag(file);
    if file.get(at..)?.first_chunk::<4>()? != b"fLaC" {
        return None;
    }
    at = at.checked_add(4)?;
    let information = file.get(at.checked_add(4)?..)?.get(..INFORMATION)?;
    // The stream information comes first, then whatever else, up to the one marked as last.
    if *file.get(at)? & 0x7f != 0 {
        return None;
    }
    loop {
        let [kind, a, b, c] = *file.get(at..)?.first_chunk::<4>()?;
        let length = usize::try_from(u32::from_be_bytes([0, a, b, c])).ok()?;
        at = at.checked_add(4)?.checked_add(length)?;
        if kind & 0x80 != 0 {
            break;
        }
    }
    // 20 bits of rate and 3 of channels, less one.
    let [a, b, c] = *information.get(10..)?.first_chunk::<3>()?;
    let rate = u32::from_be_bytes([0, a, b, c]) >> 4;
    let longest = u16::from_be_bytes(*information.get(2..)?.first_chunk()?);
    if rate == 0 || longest > LONGEST || (c >> 1) & 7 > 1 {
        return None;
    }
    let time = |samples: u64| {
        let micros = samples.saturating_mul(1_000_000).checked_div(u64::from(rate));
        Duration::from_micros(micros.unwrap_or(0))
    };
    let mut held = header(file.get(at..)?)?;
    let mut packets = Vec::new();
    let mut samples = 0_u64;
    loop {
        let next = after(file, at, held);
        let end = next.map_or(file.len(), |(next, _)| next);
        let len = end.checked_sub(at)?;
        if len <= LARGEST {
            packets.push(Piece {
                start: at,
                len,
                at: time(samples),
                key: true,
            });
            samples = samples.saturating_add(u64::from(held.samples));
        }
        // One damaged in the middle plays as far as it goes.
        let Some((next, found)) = next else {
            break;
        };
        (at, held) = (next, found);
    }
    (!packets.is_empty()).then(|| {
        let sound = ClipSound {
            packets: packets.into(),
            codec: SoundCodec::Flac {
                rate,
                header: information.into(),
            },
        };
        (sound, time(samples))
    })
}

#[cfg(test)]
#[allow(clippy::expect_used, clippy::indexing_slicing, clippy::panic)]
mod tests {
    use super::*;

    /// 0.6 seconds of a 440 Hz tone in 32 kHz stereo, with a tag after the information.
    const SONG: &[u8] = include_bytes!("../tests/data/song.flac");

    #[test]
    fn it_finds_every_packet_and_when_it_is_heard() {
        let (sound, length) = read(SONG).expect("a song");
        assert_eq!(length, Duration::from_millis(600));
        let SoundCodec::Flac { rate: 32_000, header } = &sound.codec else {
            panic!("not as it was made: {:?}", sound.codec);
        };
        assert_eq!(header.len(), INFORMATION);
        let packets = &sound.packets;
        assert!(packets.len() > 3);
        assert!(packets.is_sorted_by_key(|packet| packet.at));
        for pair in packets.windows(2) {
            assert_eq!(pair[0].start + pair[0].len, pair[1].start);
        }
        let last = packets.last().expect("one");
        assert_eq!(last.start + last.len, SONG.len());
    }

    #[test]
    fn a_tag_before_it_is_passed_over() {
        let tagged = [b"ID3\x04\0\0\0\0\0\x03abc", SONG].concat();
        let (sound, _) = read(&tagged).expect("a song");
        let (bare, _) = read(SONG).expect("a song");
        assert_eq!(sound.packets.len(), bare.packets.len());
        assert_eq!(sound.packets[0].start, bare.packets[0].start + 13);
    }

    #[test]
    fn a_broken_file_never_points_outside_itself() {
        for len in 0..SONG.len() {
            if let Some((sound, _)) = read(&SONG[..len]) {
                assert!(sound.packets.iter().all(|packet| packet.start + packet.len <= len));
            }
        }
        for at in 0..200 {
            for bits in [1, 0x80, 0xff] {
                let mut file = SONG.to_vec();
                file[at] ^= bits;
                if let Some((sound, _)) = read(&file) {
                    let within = |packet: &Piece| packet.start + packet.len <= file.len();
                    assert!(sound.packets.iter().all(within));
                }
            }
        }
        assert!(read(b"fLaC").is_none() && read(b"").is_none() && read(&[0xff; 99]).is_none());
    }
}
