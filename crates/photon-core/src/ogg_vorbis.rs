//! Reads the Vorbis packets out of an Ogg file. Nothing in it is trusted, and no sound is
//! decoded: that happens in the decoder's own process.

use std::time::Duration;

use photon_platform::video_player::ClipSound;
use photon_platform::video_player::Piece;
use photon_platform::video_player::SoundCodec;

use crate::ogg_opus::page;

/// The most the two header packets that are kept may hold.
const LARGEST_HEADER: usize = 40 * 1024;
/// The largest packet of sound read.
const LARGEST_PACKET: usize = 20 * 1024;

/// A song: its packets one after the other, where each lies there, and how long it lasts.
pub struct Song {
    pub file: Vec<u8>,
    pub sound: ClipSound,
    pub length: Duration,
}

/// What the identification says.
#[derive(Debug, Clone, Copy)]
struct Opening {
    rate: u32,
    /// How long the short packets are and how long the long ones, in samples. Half of each lies
    /// over the one before, and half under the one after.
    blocks: [u64; 2],
}

/// Reads `packet`, if it opens a mono or stereo stream.
fn opens(packet: &[u8]) -> Option<Opening> {
    let details = packet.strip_prefix(b"\x01vorbis\0\0\0\0")?;
    let (&channels, rest) = details.split_first()?;
    let rate = u32::from_le_bytes(*rest.first_chunk()?);
    if !matches!(channels, 1 | 2) || !(4_000..=192_000).contains(&rate) {
        return None;
    }
    // After three bit rates.
    let sizes = *rest.get(16)?;
    let (short, long) = (sizes & 0xf, sizes >> 4);
    let known = (6..=13).contains(&short) && (short..=13).contains(&long);
    known.then_some(Opening {
        rate,
        blocks: [1 << short, 1 << long],
    })
}

/// Reads bits from the end of a packet to its start.
#[derive(Clone, Copy)]
struct Backwards<'a> {
    packet: &'a [u8],
    left: usize,
}

impl Backwards<'_> {
    fn bits(&mut self, count: u32) -> Option<u32> {
        let mut value = 0;
        for _ in 0..count {
            self.left = self.left.checked_sub(1)?;
            let byte = *self.packet.get(self.left / 8)?;
            value = (value << 1) | u32::from((byte >> (self.left % 8)) & 1);
        }
        Some(value)
    }
}

/// Which of the modes that packets can have are long ones.
///
/// They are the last thing in the setup. Before them lies all a decoder needs, whose length is
/// only known to one who reads it whole, so they are read from the end.
fn modes(setup: &[u8]) -> Option<Vec<bool>> {
    let mut from_end = Backwards {
        packet: setup,
        left: setup.len().checked_mul(8)?,
    };
    // The last bit that says something is a one.
    while from_end.bits(1)? == 0 {}
    let mut read = Vec::new();
    let mut found = None;
    while read.len() < 64 {
        // The mapping, then two numbers that are always nothing.
        if from_end.bits(8)? > 63 || from_end.bits(32)? != 0 {
            break;
        }
        read.push(from_end.bits(1)? == 1);
        // How many there are, less one, stands before the first.
        let mut ahead = from_end;
        let before = ahead.bits(6)?;
        if usize::try_from(before).ok()?.checked_add(1) == Some(read.len()) {
            found = Some(read.len());
        }
    }
    read.truncate(found?);
    read.reverse();
    Some(read)
}

/// How long the packets are in samples.
struct Lengths {
    opening: Opening,
    /// Which modes are long.
    modes: Vec<bool>,
    /// The length of the last one.
    before: Option<u64>,
}

impl Lengths {
    /// How many samples come out with `packet`; `None` when it holds no sound.
    fn of(&mut self, packet: &[u8]) -> Option<u64> {
        let first = usize::from(*packet.first()?);
        if first & 1 == 1 {
            return None;
        }
        // As many bits as the number of the last mode takes.
        let most = self.modes.len().checked_next_power_of_two()?.saturating_sub(1);
        let long = *self.modes.get((first >> 1) & most)?;
        let [short_block, long_block] = self.opening.blocks;
        let block = if long { long_block } else { short_block };
        // The first only starts what the second ends.
        let before = self.before.replace(block);
        Some(before.map_or(0, |before| before.saturating_add(block) / 4))
    }
}

/// The song in `file`, or `None` when it holds none this can play.
pub fn read(file: &[u8]) -> Option<Song> {
    let (first, _) = page(file)?;
    let serial = first.serial;
    let mut rest = file;
    let mut opening = None;
    let mut lengths: Option<Lengths> = None;
    let mut headers = 0_u8;
    // What a decoder needs to start.
    let mut header = Vec::new();
    let mut held: Vec<u8> = Vec::new();
    let mut song = Vec::new();
    let mut pieces: Vec<Piece> = Vec::new();
    let mut samples = 0_u64;
    let mut said = 0_u64;
    // A file cut off while it was sent plays as far as it goes.
    while let Some((page, after)) = page(rest) {
        rest = after;
        if page.serial != serial {
            continue;
        }
        if !page.continued {
            held.clear();
        }
        // It says so with ones when no packet ends on it.
        if page.samples != u64::MAX {
            said = page.samples;
        }
        let mut body = page.body;
        for &length in page.lengths {
            let (part, left) = body.split_at_checked(usize::from(length))?;
            body = left;
            // One too large is held a little longer than allowed, so that it is seen to be.
            if held.len() <= LARGEST_HEADER {
                held.extend_from_slice(part);
            }
            // A full part goes on in the next one.
            if length == u8::MAX {
                continue;
            }
            let packet = std::mem::take(&mut held);
            if let Some(lengths) = &mut lengths {
                let Some(new) = lengths.of(&packet).filter(|_| packet.len() <= LARGEST_PACKET)
                else {
                    continue;
                };
                pieces.push(Piece {
                    start: song.len(),
                    len: packet.len(),
                    at: time(samples, lengths.opening.rate),
                    key: true,
                });
                song.extend_from_slice(&packet);
                samples = samples.saturating_add(new);
                continue;
            }
            match headers {
                0 => {
                    opening = Some(opens(&packet)?);
                    header = packet;
                }
                // What the song is called.
                1 => {}
                _ => {
                    if !packet.starts_with(b"\x05vorbis") {
                        return None;
                    }
                    header.extend_from_slice(&packet);
                    if header.len() > LARGEST_HEADER {
                        return None;
                    }
                    lengths = Some(Lengths {
                        opening: opening?,
                        modes: modes(&packet)?,
                        before: None,
                    });
                }
            }
            headers = headers.saturating_add(1);
        }
    }
    let rate = opening?.rate;
    (samples > 0).then_some(())?;
    // The last packet may hold more than belongs to the song. A piece cut out of a longer
    // stream says more than there is.
    let length = if said == 0 { samples } else { said.min(samples) };
    Some(Song {
        file: song,
        sound: ClipSound {
            packets: pieces.into(),
            codec: SoundCodec::Vorbis {
                rate,
                header: header.into(),
            },
        },
        length: time(length, rate),
    })
}

fn time(samples: u64, rate: u32) -> Duration {
    let micros = samples.saturating_mul(1_000_000).checked_div(u64::from(rate));
    Duration::from_micros(micros.unwrap_or(0))
}

#[cfg(test)]
#[allow(clippy::expect_used, clippy::indexing_slicing, clippy::panic)]
mod tests {
    use super::*;

    /// 0.6 seconds of a 440 Hz tone in 32 kHz stereo.
    const SONG: &[u8] = include_bytes!("../tests/data/song.ogg");

    #[test]
    fn it_finds_the_packets_their_times_and_what_a_decoder_needs() {
        let song = read(SONG).expect("a song");
        assert_eq!(song.length, Duration::from_millis(600));
        let SoundCodec::Vorbis { rate: 32_000, header } = &song.sound.codec else {
            panic!("not as it was made: {:?}", song.sound.codec);
        };
        assert!(header.starts_with(b"\x01vorbis"));
        assert!(header[30..].starts_with(b"\x05vorbis"));
        let packets = &song.sound.packets;
        assert!(packets.len() > 10);
        assert!(packets.is_sorted_by_key(|packet| packet.at));
        assert_eq!(packets[0].at, Duration::ZERO);
        // Long packets add as much as half of one, and the first adds nothing.
        assert_eq!(packets[1].at, Duration::ZERO);
        let last = packets.last().expect("one");
        assert!(last.at < song.length);
        assert_eq!(last.start + last.len, song.file.len());
    }

    #[test]
    fn a_broken_file_never_points_outside_itself() {
        let check = |file: &[u8]| {
            if let Some(song) = read(file) {
                let within = |packet: &Piece| packet.start + packet.len <= song.file.len();
                assert!(song.sound.packets.iter().all(within));
            }
        };
        for len in 0..SONG.len() {
            check(&SONG[..len]);
        }
        for at in (0..200).chain(SONG.len() - 200..SONG.len()) {
            for bits in [1, 0x80, 0xff] {
                let mut file = SONG.to_vec();
                file[at] ^= bits;
                check(&file);
            }
        }
        assert!(read(b"OggS").is_none() && read(b"").is_none());
    }
}
