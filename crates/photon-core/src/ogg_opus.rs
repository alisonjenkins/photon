//! Reads the Opus packets out of an Ogg file, the form voice messages are sent in
//! (RFC 3533 and RFC 7845).
//!
//! The file is from someone else. This only splits it up, in safe Rust and within limits, and
//! decodes no sound: that happens in the decoder's own process.

use photon_platform::voice_player::VoiceClip;
use photon_platform::voice_player::VoicePacket;

/// The most one Opus packet can hold: 48 frames of 1275 bytes.
const LARGEST_PACKET: usize = 61_200;
/// The longest an Opus packet lasts, 120 ms, in samples of 48 kHz.
const LONGEST_PACKET: u32 = 5_760;
/// The longest message played: four hours of the usual 20 ms packets.
const MOST_PACKETS: usize = 720_000;
/// The size of a page's header, before the lengths of what it holds.
const PAGE_HEADER: usize = 27;

/// Why a file is not a voice message that can be played.
#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
pub enum Unreadable {
    #[error("the file is not Ogg")]
    NotOgg,
    #[error("the file does not hold Opus sound this can play")]
    NotOpus,
    #[error("the file is damaged")]
    Damaged,
    #[error("the message is too long to play")]
    TooLong,
}

struct Page<'a> {
    serial: &'a [u8],
    /// Its first packet goes on from the page before.
    continued: bool,
    lengths: &'a [u8],
    body: &'a [u8],
}

/// The first page of `file`, and what follows it.
fn page(file: &[u8]) -> Option<(Page<'_>, &[u8])> {
    let (header, rest) = file.split_at_checked(PAGE_HEADER)?;
    if !header.starts_with(b"OggS\0") {
        return None;
    }
    let (lengths, rest) = rest.split_at_checked(usize::from(*header.last()?))?;
    let size = lengths.iter().map(|&length| usize::from(length)).sum();
    let (body, rest) = rest.split_at_checked(size)?;
    let page = Page {
        serial: header.get(14..18)?,
        continued: header.get(5)? & 1 == 1,
        lengths,
        body,
    };
    Some((page, rest))
}

/// How many samples of 48 kHz `packet` says it holds, or `None` when it is no Opus packet.
fn samples_in(packet: &[u8]) -> Option<u32> {
    let head = *packet.first()?;
    let config = head >> 3;
    let frame: u32 = match (config, config & 3) {
        (0..=11, 0) | (12..=15, 0 | 2) | (16.., 2) => 480,
        (0..=11, 1) | (12..=15, _) | (16.., 3) => 960,
        (0..=11, 2) => 1_920,
        (0..=11, _) => 2_880,
        (16.., 0) => 120,
        (16.., _) => 240,
    };
    let frames = match head & 3 {
        0 => 1,
        1 | 2 => 2,
        _ => u32::from(*packet.get(1)? & 0x3f),
    };
    let samples = frame.saturating_mul(frames);
    (1..=LONGEST_PACKET).contains(&samples).then_some(samples)
}

/// Whether `packet` opens a stream of mono or stereo Opus.
fn opens_opus(packet: &[u8]) -> bool {
    // Its version, its channels, and that they are one plain mono or stereo stream.
    packet.starts_with(b"OpusHead")
        && packet.get(8).is_some_and(|version| version >> 4 == 0)
        && matches!(packet.get(9), Some(1 | 2))
        && packet.get(18) == Some(&0)
}

/// The packets of the voice message in `file`.
///
/// # Errors
/// [`Unreadable`] when it holds none this can play.
pub fn read(file: &[u8]) -> Result<VoiceClip, Unreadable> {
    let (first, _) = page(file).ok_or(Unreadable::NotOgg)?;
    let serial = first.serial;
    let mut rest = file;
    // The two header packets come first, then the sound.
    let mut headers = 0_u8;
    let mut held = Vec::new();
    let mut packets = Vec::new();
    // A file cut off while it was sent plays as far as it goes.
    while let Some((page, after)) = page(rest) {
        rest = after;
        if page.serial != serial {
            continue;
        }
        if !page.continued {
            held.clear();
        }
        let mut body = page.body;
        for &length in page.lengths {
            let (part, left) = body
                .split_at_checked(usize::from(length))
                .ok_or(Unreadable::Damaged)?;
            body = left;
            held.extend_from_slice(part);
            if held.len() > LARGEST_PACKET && headers > 1 {
                return Err(Unreadable::Damaged);
            }
            // A full piece goes on in the next one.
            if length == u8::MAX {
                continue;
            }
            let packet = std::mem::take(&mut held);
            match headers {
                0 if !opens_opus(&packet) => return Err(Unreadable::NotOpus),
                0 | 1 => headers = headers.saturating_add(1),
                _ if packets.len() >= MOST_PACKETS => return Err(Unreadable::TooLong),
                _ => {
                    if let Some(samples) = samples_in(&packet) {
                        packets.push(VoicePacket {
                            bytes: packet,
                            samples,
                        });
                    }
                }
            }
        }
    }
    if packets.is_empty() {
        return Err(Unreadable::Damaged);
    }
    Ok(VoiceClip {
        packets: packets.into(),
    })
}

#[cfg(test)]
#[allow(clippy::expect_used, clippy::indexing_slicing)]
mod tests {
    use std::time::Duration;

    use super::*;

    /// A page of stream `serial` holding `packets`, the last of them whole.
    fn a_page(serial: u8, continued: bool, lengths: &[u8], body: &[u8]) -> Vec<u8> {
        let mut page = b"OggS\0".to_vec();
        page.push(u8::from(continued));
        page.extend_from_slice(&[0; 8]);
        page.extend_from_slice(&[serial, 0, 0, 0]);
        page.extend_from_slice(&[0; 8]);
        page.push(u8::try_from(lengths.len()).expect("few lengths"));
        page.extend_from_slice(lengths);
        page.extend_from_slice(body);
        page
    }

    fn whole(serial: u8, packet: &[u8]) -> Vec<u8> {
        let length = u8::try_from(packet.len()).expect("a short packet");
        a_page(serial, false, &[length], packet)
    }

    const HEAD: &[u8] = b"OpusHead\x01\x01\x38\x01\x80\xbb\0\0\0\0\0";

    fn headers() -> Vec<u8> {
        [whole(7, HEAD), whole(7, b"OpusTags")].concat()
    }

    /// 20 ms of wideband speech in one frame.
    const SPEECH: u8 = 9 << 3;

    #[test]
    fn the_packets_come_out_whole_and_in_order() {
        let long = [&[SPEECH][..], &[1; 299]].concat();
        let file = [
            headers(),
            a_page(7, false, &[2, 255], &[&[SPEECH, 5][..], &long[..255]].concat()),
            // Another stream in between is not part of it.
            whole(9, &[SPEECH, 8]),
            a_page(7, true, &[45, 1], &[&long[255..], &[SPEECH][..]].concat()),
        ]
        .concat();
        let clip = read(&file).expect("it plays");
        let packets: Vec<&[u8]> = clip.packets.iter().map(|packet| &*packet.bytes).collect();
        assert_eq!(packets, [&[SPEECH, 5][..], &long, &[SPEECH]]);
        assert_eq!(clip.lasts(), Duration::from_millis(60));
    }

    #[test]
    fn a_packet_says_how_long_it_is() {
        // The first byte: which mode and frame size, then how many frames.
        assert_eq!(samples_in(&[3 << 3]), Some(2_880));
        assert_eq!(samples_in(&[(12 << 3) | 1]), Some(960));
        assert_eq!(samples_in(&[16 << 3]), Some(120));
        assert_eq!(samples_in(&[17 << 3]), Some(240));
        assert_eq!(samples_in(&[(31 << 3) | 3, 3]), Some(2_880));
        assert_eq!(samples_in(&[(31 << 3) | 3, 0]), None, "no frames");
        assert_eq!(samples_in(&[(3 << 3) | 3, 3]), None, "longer than Opus allows");
        assert_eq!(samples_in(&[(31 << 3) | 3]), None);
        assert_eq!(samples_in(&[]), None);
    }

    #[test]
    fn what_is_not_opus_in_ogg_is_refused() {
        assert_eq!(read(b"ID3 an mp3"), Err(Unreadable::NotOgg));
        assert_eq!(read(b""), Err(Unreadable::NotOgg));
        assert_eq!(read(&whole(7, b"\x01vorbis")), Err(Unreadable::NotOpus));
        let mut surround = HEAD.to_vec();
        surround[9] = 6;
        assert_eq!(read(&whole(7, &surround)), Err(Unreadable::NotOpus));
        assert_eq!(read(&headers()), Err(Unreadable::Damaged), "no sound in it");
    }

    #[test]
    fn a_file_cut_short_plays_as_far_as_it_goes() {
        let file = [headers(), whole(7, &[SPEECH]), whole(7, &[SPEECH, 1, 2])].concat();
        let cut = &file[..file.len() - 1];
        assert_eq!(read(cut).expect("the start plays").packets.len(), 1);
    }

    #[test]
    fn a_packet_that_never_ends_is_refused() {
        let endless = a_page(7, true, &[255; 255], &vec![0; 255 * 255]);
        let start = a_page(7, false, &[255], &[0; 255]);
        assert_eq!(
            read(&[headers(), start, endless].concat()),
            Err(Unreadable::Damaged)
        );
    }

    #[test]
    fn no_bytes_make_it_panic() {
        let file = [headers(), whole(7, &[SPEECH, 1, 2])].concat();
        for at in 0..file.len() {
            for value in [0, 1, 127, 255] {
                let mut broken = file.clone();
                broken[at] = value;
                let _ = read(&broken);
                let _ = read(&broken[..at]);
            }
        }
    }
}
