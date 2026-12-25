//! Reads where the packets of an MP3 file lie. Nothing in it is trusted.

use std::time::Duration;

use photon_platform::video_player::ClipSound;
use photon_platform::video_player::Piece;
use photon_platform::video_player::SoundCodec;

/// How far apart two packets may be: some files have a stray tag between them.
const FARTHEST: usize = 64 * 1024;

/// What the header of a packet says.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct Header {
    len: usize,
    rate: u32,
    samples: u32,
    /// How many bytes come before the sound itself.
    before: usize,
}

/// Reads the header at the start of `bytes`, for layer III.
fn header(bytes: &[u8]) -> Option<Header> {
    const KBITS: [u32; 14] = [32, 40, 48, 56, 64, 80, 96, 112, 128, 160, 192, 224, 256, 320];
    const KBITS_LOW: [u32; 14] = [8, 16, 24, 32, 40, 48, 56, 64, 80, 96, 112, 128, 144, 160];
    const RATES: [u32; 3] = [44_100, 48_000, 32_000];
    let [first, second, third, fourth] = *bytes.first_chunk::<4>()?;
    if first != 0xff || second & 0xe6 != 0xe2 {
        return None;
    }
    // MPEG 2 has half the rates of MPEG 1, and MPEG 2.5 a quarter.
    let (full, part) = match (second >> 3) & 3 {
        3 => (true, 1),
        2 => (false, 2),
        0 => (false, 4),
        _ => return None,
    };
    let kbits = if full { &KBITS } else { &KBITS_LOW };
    let kbits = *kbits.get(usize::from(third >> 4).checked_sub(1)?)?;
    let rate = RATES.get(usize::from((third >> 2) & 3))?.checked_div(part)?;
    let samples: u32 = if full { 1152 } else { 576 };
    let len = samples
        .checked_mul(125)?
        .checked_mul(kbits)?
        .checked_div(rate)?
        .checked_add(u32::from((third >> 1) & 1))?;
    let mono = fourth >> 6 == 3;
    // The header, then what tells how the sound lies in it.
    let start: usize = match (full, mono) {
        (true, false) => 36,
        (true, true) | (false, false) => 21,
        (false, true) => 13,
    };
    let checksum = if second & 1 == 0 { 2 } else { 0 };
    Some(Header {
        len: usize::try_from(len).ok()?,
        rate,
        samples,
        before: start.saturating_add(checksum),
    })
}

/// How long the tag at the start of `file` is, if there is one.
pub fn tag(file: &[u8]) -> usize {
    let Some([b'I', b'D', b'3', _, _, _, length @ ..]) = file.first_chunk::<10>() else {
        return 0;
    };
    // Seven bits a byte, and its own ten bytes are not counted.
    length
        .iter()
        .fold(0_usize, |sum, &byte| (sum << 7) | usize::from(byte & 0x7f))
        .saturating_add(10)
}

/// The first packet at or after `from`, and what its header says. Bytes that only look like
/// one are passed over: the next has to follow it, or the file end.
fn next(file: &[u8], from: usize) -> Option<(usize, Header)> {
    let near = from.saturating_add(FARTHEST).min(file.len());
    (from..near).find_map(|at| {
        let found = header(file.get(at..)?)?;
        let after = file.get(at.checked_add(found.len)?..)?;
        let follows = after.len() < 4
            || after.starts_with(b"TAG")
            || header(after).is_some_and(|next| next.rate == found.rate);
        follows.then_some((at, found))
    })
}

/// Whether `packet` only says how long the file is: it has no sound.
fn is_index(packet: &[u8], header: Header) -> bool {
    let named = |at: usize, names: &[&[u8]]| {
        let rest = packet.get(at..).unwrap_or_default();
        names.iter().any(|name| rest.starts_with(name))
    };
    named(header.before, &[b"Xing", b"Info"]) || named(36, &[b"VBRI"])
}

/// The song in `file` and how long it lasts, or `None` when it holds none.
pub fn read(file: &[u8]) -> Option<(ClipSound, Duration)> {
    let (mut at, first) = next(file, tag(file))?;
    if is_index(file.get(at..)?, first) {
        at = at.checked_add(first.len)?;
    }
    let rate = first.rate;
    let time = |samples: u64| {
        let micros = samples.saturating_mul(1_000_000).checked_div(u64::from(rate));
        Duration::from_micros(micros.unwrap_or(0))
    };
    let mut packets = Vec::new();
    let mut samples = 0_u64;
    while let Some((start, found)) = next(file, at) {
        at = start.checked_add(found.len)?;
        if found.rate != rate {
            continue;
        }
        packets.push(Piece {
            start,
            len: found.len,
            at: time(samples),
            key: true,
        });
        samples = samples.saturating_add(u64::from(found.samples));
    }
    (!packets.is_empty()).then(|| {
        let sound = ClipSound {
            packets: packets.into(),
            codec: SoundCodec::Mp3 { rate },
        };
        (sound, time(samples))
    })
}

#[cfg(test)]
#[allow(clippy::expect_used, clippy::indexing_slicing)]
mod tests {
    use super::*;

    /// A tag, then a second of mono at 44.1 kHz. Made with ffmpeg.
    const SONG: &[u8] = include_bytes!("../tests/data/song.mp3");

    #[test]
    fn it_finds_every_packet_after_the_tag() {
        let (sound, length) = read(SONG).expect("a song");
        assert_eq!(sound.codec, SoundCodec::Mp3 { rate: 44_100 });
        assert_eq!(sound.packets[0].at, Duration::ZERO);
        assert_eq!(sound.packets[1].at, Duration::from_micros(26_122));
        for (index, pair) in sound.packets.windows(2).enumerate() {
            assert_eq!(pair[0].start + pair[0].len, pair[1].start, "after packet {index}");
        }
        let first = &SONG[sound.packets[0].start..];
        assert!(!is_index(first, header(first).expect("a header")));
        let ms = length.as_millis();
        assert!((1000..1100).contains(&ms), "{ms} ms");
    }

    #[test]
    fn it_goes_on_after_something_strange_between_packets() {
        let (whole, _) = read(SONG).expect("a song");
        let middle = whole.packets[10].start;
        let mut file = SONG.to_vec();
        file.splice(middle..middle, [0xff; 1000]);
        let (sound, _) = read(&file).expect("a song");
        // The one before is not followed by a packet, so it is left out.
        assert_eq!(sound.packets.len(), whole.packets.len() - 1);
    }

    #[test]
    fn any_cut_or_flipped_file_is_read_without_harm() {
        for len in 0..SONG.len() {
            let _ = read(&SONG[..len]);
        }
        for at in (0..SONG.len()).step_by(7) {
            let mut file = SONG.to_vec();
            file[at] ^= 0x55;
            if let Some((sound, _)) = read(&file) {
                let lies_in = |piece: &Piece| piece.start + piece.len <= file.len();
                assert!(sound.packets.iter().all(lies_in));
            }
        }
        assert!(read(b"no song at all").is_none());
        assert!(read(&vec![0xff; 100_000]).is_none());
    }
}
