//! Reads where the pictures and the sound of a `WebM` file lie (RFC 8794 and 9559).
//!
//! As with [`mp4`](crate::mp4), this only reads the file's index and decodes nothing.

use std::sync::Arc;
use std::time::Duration;

use photon_platform::video_player::ClipSound;
use photon_platform::video_player::PictureCodec;
use photon_platform::video_player::Piece;
use photon_platform::video_player::SoundCodec;
use photon_platform::video_player::Turn;
use photon_platform::video_player::VideoClip;

/// The most pictures and packets of sound read: over four hours at 60 pictures a second.
const MOST_PIECES: usize = 2_000_000;

/// Why a file is not a video that can be played.
#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
pub enum Unreadable {
    #[error("the file holds neither pictures nor sound")]
    Empty,
    #[error("the pictures are in a format this can't play")]
    UnknownFormat,
}

/// The elements that are read, by the number the format gives them.
mod id {
    pub const SEGMENT: u32 = 0x1853_8067;
    pub const INFO: u32 = 0x1549_a966;
    pub const TIME_SCALE: u32 = 0x2a_d7b1;
    pub const TRACKS: u32 = 0x1654_ae6b;
    pub const TRACK: u32 = 0xae;
    pub const TRACK_NUMBER: u32 = 0xd7;
    pub const TRACK_KIND: u32 = 0x83;
    pub const CODEC: u32 = 0x86;
    pub const CLUSTER: u32 = 0x1f43_b675;
    pub const CLUSTER_TIME: u32 = 0xe7;
    pub const SIMPLE_BLOCK: u32 = 0xa3;
    pub const BLOCK_GROUP: u32 = 0xa0;
    pub const BLOCK: u32 = 0xa1;
    /// In a group: the block needs the one this far from it.
    pub const NEEDS: u32 = 0xfb;
}

/// Reads a file from the front.
#[derive(Clone, Copy)]
struct Reader<'a> {
    file: &'a [u8],
    at: usize,
    end: usize,
}

/// One element: what it is, and where what it holds lies.
struct Element<'a> {
    id: u32,
    held: Reader<'a>,
}

impl<'a> Reader<'a> {
    const fn new(file: &'a [u8]) -> Self {
        Self {
            file,
            at: 0,
            end: file.len(),
        }
    }

    const fn left(self) -> usize {
        self.end.saturating_sub(self.at)
    }

    fn u8(&mut self) -> Option<u8> {
        if self.at >= self.end {
            return None;
        }
        let byte = *self.file.get(self.at)?;
        self.at = self.at.checked_add(1)?;
        Some(byte)
    }

    /// A number that says in its first byte how many bytes it has, and whether all its bits
    /// are ones. `keep` leaves the mark in, as ids have it.
    fn number(&mut self, keep: bool) -> Option<(u64, bool)> {
        let first = self.u8()?;
        let more = first.leading_zeros();
        if more > 7 {
            return None;
        }
        let bits = 0x7f_u8.checked_shr(more).unwrap_or(0);
        let mut ones = first & bits == bits;
        let mut value = u64::from(if keep { first } else { first & bits });
        for _ in 0..more {
            let byte = self.u8()?;
            ones &= byte == u8::MAX;
            value = (value << 8) | u64::from(byte);
        }
        Some((value, ones))
    }

    /// The next element. One of unknown length, as a live recording has them, goes on to the
    /// end, and so does one that was cut off.
    fn next(&mut self) -> Option<Element<'a>> {
        let id = u32::try_from(self.number(true)?.0).ok()?;
        let (length, unknown) = self.number(false)?;
        let left = self.left();
        let length = usize::try_from(length).unwrap_or(left);
        let held = Self {
            end: self.at.checked_add(if unknown { left } else { length.min(left) })?,
            ..*self
        };
        self.at = held.end;
        Some(Element { id, held })
    }

    /// Everything as one number.
    fn whole(mut self) -> Option<u64> {
        if self.left() > 8 {
            return None;
        }
        let mut value = 0;
        while let Some(byte) = self.u8() {
            value = (value << 8) | u64::from(byte);
        }
        Some(value)
    }

    fn bytes(self) -> &'a [u8] {
        self.file.get(self.at..self.end).unwrap_or_default()
    }
}

/// What is known of the file so far.
struct Reading {
    /// How long one step of its clock is, in nanoseconds.
    scale: u64,
    /// When the cluster began, in steps.
    cluster: u64,
    pictures: Option<(u64, PictureCodec, Vec<Piece>)>,
    sound: Option<(u64, Vec<Piece>)>,
    unheard: bool,
    /// It has pictures of a kind this does not play.
    unknown: bool,
}

impl Reading {
    fn track(&mut self, mut entry: Reader<'_>) {
        let (mut number, mut kind, mut codec) = (None, None, &[][..]);
        while let Some(element) = entry.next() {
            match element.id {
                id::TRACK_NUMBER => number = element.held.whole(),
                id::TRACK_KIND => kind = element.held.whole(),
                id::CODEC => codec = element.held.bytes(),
                _ => {}
            }
        }
        // Names may be filled up with zeros.
        let codec = codec.split(|&byte| byte == 0).next().unwrap_or_default();
        let Some(number) = number else {
            return;
        };
        match (kind, codec) {
            (Some(1), b"V_VP8") if self.pictures.is_none() => {
                self.pictures = Some((number, PictureCodec::Vp8, Vec::new()));
            }
            (Some(1), b"V_VP9") if self.pictures.is_none() => {
                self.pictures = Some((number, PictureCodec::Vp9, Vec::new()));
            }
            (Some(1), _) => self.unknown = true,
            (Some(2), b"A_OPUS") if self.sound.is_none() => {
                self.sound = Some((number, Vec::new()));
            }
            (Some(2), _) => {
                self.unheard = true;
                tracing::info!("the sound of a video is in a format this can't play");
            }
            _ => {}
        }
    }

    /// Keep the picture or packet in `block`. `key` says whether it needs none before it, for
    /// a block that does not say so itself.
    fn block(&mut self, mut block: Reader<'_>, key: Option<bool>) -> Option<()> {
        let (track, _) = block.number(false)?;
        let after = i16::from_be_bytes([block.u8()?, block.u8()?]);
        let flags = block.u8()?;
        // Several packets in one block, which neither pictures nor Opus need.
        if flags & 6 != 0 {
            return None;
        }
        let steps = self.cluster.checked_add_signed(i64::from(after)).unwrap_or(0);
        let piece = Piece {
            start: block.at,
            len: block.left(),
            at: Duration::from_nanos(steps.saturating_mul(self.scale)),
            key: key.unwrap_or(flags & 0x80 != 0),
        };
        let pieces = match (&mut self.pictures, &mut self.sound) {
            (Some((number, _, pieces)), _) if *number == track => pieces,
            (_, Some((number, pieces))) if *number == track => pieces,
            _ => return None,
        };
        if pieces.len() < MOST_PIECES && piece.len > 0 {
            pieces.push(piece);
        }
        Some(())
    }

    /// Read all of `file`. What only holds other elements is stepped into and never out of,
    /// so that it does not matter whether its length is known or true.
    fn read(&mut self, file: &[u8]) {
        let mut reader = Reader::new(file);
        while let Some(element) = reader.next() {
            match element.id {
                id::SEGMENT | id::INFO | id::TRACKS | id::CLUSTER => {
                    reader.at = element.held.at;
                }
                id::TIME_SCALE => self.scale = element.held.whole().unwrap_or(self.scale),
                id::TRACK => self.track(element.held),
                id::CLUSTER_TIME => self.cluster = element.held.whole().unwrap_or(self.cluster),
                id::SIMPLE_BLOCK => {
                    let _ = self.block(element.held, None);
                }
                id::BLOCK_GROUP => {
                    let (mut group, mut block, mut key) = (element.held, None, true);
                    while let Some(element) = group.next() {
                        match element.id {
                            id::BLOCK => block = Some(element.held),
                            id::NEEDS => key = false,
                            _ => {}
                        }
                    }
                    let _ = block.and_then(|block| self.block(block, Some(key)));
                }
                _ => {}
            }
        }
    }
}

/// The video or song in `file`, which starts as a `WebM` file does.
///
/// # Errors
/// [`Unreadable`] when it holds none this can play.
pub fn read(file: impl Into<Arc<Vec<u8>>>) -> Result<VideoClip, Unreadable> {
    let file = file.into();
    let mut reading = Reading {
        scale: 1_000_000,
        cluster: 0,
        pictures: None,
        sound: None,
        unheard: false,
        unknown: false,
    };
    reading.read(&file);
    let sound = reading.sound.map(|(_, packets)| packets).filter(|packets| !packets.is_empty());
    let pictures = reading.pictures.map(|(_, codec, pictures)| (codec, pictures));
    let (codec, mut pictures) = match pictures.filter(|(_, pictures)| !pictures.is_empty()) {
        Some(pictures) => pictures,
        None if reading.unknown => return Err(Unreadable::UnknownFormat),
        None if sound.is_some() => (PictureCodec::None, Vec::new()),
        None => return Err(Unreadable::Empty),
    };
    // Whatever the file says of it, decoding starts with the first.
    if let Some(first) = pictures.first_mut() {
        first.key = true;
    }
    let unheard = reading.unheard && sound.is_none();
    let packets = sound.iter().flatten();
    let length = pictures.iter().chain(packets).map(|piece| piece.at).max();
    Ok(VideoClip {
        pictures: pictures.into(),
        codec,
        turn: Turn::None,
        sound: sound.map(|packets| ClipSound {
            packets: packets.into(),
            codec: SoundCodec::Opus,
        }),
        unheard,
        length: length.unwrap_or_default(),
        file,
    })
}

#[cfg(test)]
#[allow(clippy::expect_used, clippy::indexing_slicing)]
mod tests {
    use super::*;

    /// 1.2 seconds of 128x72 in VP9 at 10 pictures a second, a key one every 6, with Opus.
    /// Made with ffmpeg.
    const SMALL: &[u8] = include_bytes!("../tests/data/small.webm");
    /// A second of 64x48 in VP8, without sound, written as a live recording is: its parts do
    /// not say how long they are.
    const LIVE: &[u8] = include_bytes!("../tests/data/live.webm");

    fn millis(pieces: &[Piece]) -> Vec<u128> {
        pieces.iter().map(|piece| piece.at.as_millis()).collect()
    }

    fn keys(pieces: &[Piece]) -> Vec<usize> {
        let keys = pieces.iter().enumerate().filter(|(_, piece)| piece.key);
        keys.map(|(index, _)| index).collect()
    }

    #[test]
    fn it_finds_the_pictures_and_the_sound() {
        let clip = read(SMALL.to_vec()).expect("a video");
        assert_eq!(clip.codec, PictureCodec::Vp9);
        assert_eq!(clip.pictures.len(), 12);
        assert_eq!(millis(&clip.pictures)[..3], [0, 100, 200]);
        assert_eq!(keys(&clip.pictures), [0, 6]);
        let sound = clip.sound.as_ref().expect("its sound");
        assert_eq!(sound.codec, SoundCodec::Opus);
        assert!((58..=64).contains(&sound.packets.len()), "{}", sound.packets.len());
        assert!(clip.length >= Duration::from_millis(1100));
    }

    #[test]
    fn a_live_recording_is_read_too() {
        let clip = read(LIVE.to_vec()).expect("a video");
        assert_eq!((clip.codec.clone(), clip.pictures.len()), (PictureCodec::Vp8, 10));
        assert_eq!(keys(&clip.pictures), [0, 5]);
        assert!(clip.sound.is_none());
    }

    #[test]
    fn any_cut_or_flipped_file_is_read_without_harm() {
        for len in 0..LIVE.len() {
            let _ = read(LIVE[..len].to_vec());
        }
        for file in [SMALL, LIVE] {
            for at in 0..file.len() {
                let mut file = file.to_vec();
                file[at] ^= 0x55;
                let Ok(clip) = read(file) else {
                    continue;
                };
                for index in 0..clip.pictures.len() {
                    assert!(clip.picture(index).is_some());
                }
            }
        }
    }
}
