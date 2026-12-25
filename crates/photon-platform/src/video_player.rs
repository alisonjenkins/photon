//! Playing a video someone sent.
//!
//! The core reads the file's container itself and hands over where each picture and each piece
//! of sound lies. A player decodes them where a fault in a decoder cannot reach the account
//! (spec 010), puts the pictures in a slot the GUI draws from, and plays the sound.

use std::sync::Arc;
use std::time::Duration;

use photon_types::VideoFrame;

use crate::FrameSlot;
use crate::voice_player::TellVoice;
use crate::voice_player::VoiceRun;

/// What starts each unit of H.264 in the form decoders take it (Annex B).
const UNIT_START: [u8; 4] = [0, 0, 0, 1];

/// One picture or one packet of sound, as it lies in the file: not decoded, and not to be
/// trusted.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Piece {
    pub start: usize,
    pub len: usize,
    /// When it is shown or heard.
    pub at: Duration,
    /// It needs none of those before it.
    pub key: bool,
}

/// How the pictures are packed.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum PictureCodec {
    /// There are none: it is a song.
    None,
    H264 {
        /// What a decoder has to read before the first picture, in the form it takes it.
        parameters: Arc<[u8]>,
        /// How many bytes say how long each unit of a picture is: 1, 2 or 4.
        length_bytes: usize,
    },
    /// Each picture is as a decoder takes it.
    Vp8,
    /// As [`Self::Vp8`].
    Vp9,
}

/// How far a picture is turned clockwise to stand upright. Phones record as they are held and
/// say so beside the pictures.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum Turn {
    #[default]
    None,
    Quarter,
    Half,
    ThreeQuarters,
}

/// How the sound is packed.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SoundCodec {
    /// AAC-LC.
    Aac {
        /// Which of the [standard rates](AAC_RATES) it has.
        rate_index: u8,
        /// One or two.
        channels: u8,
    },
    /// MPEG layer III, each packet with its header, of this many samples a second.
    Mp3 { rate: u32 },
    Opus,
    /// With what the file says of its stream (STREAMINFO).
    Flac { rate: u32, header: Arc<[u8]> },
    /// With the identification and the setup the file starts with.
    Vorbis { rate: u32, header: Arc<[u8]> },
    /// Samples as they are, little end first. The header is the rate in four bytes, the
    /// channels, the bits of a sample, and 1 if it is a number with a point.
    Plain { rate: u32, header: [u8; 7] },
}

/// The rates AAC can have, in samples a second.
const AAC_RATES: [u32; 13] = [
    96_000, 88_200, 64_000, 48_000, 44_100, 32_000, 24_000, 22_050, 16_000, 12_000, 11_025, 8_000,
    7_350,
];

impl SoundCodec {
    /// How many samples a second it is decoded to.
    #[must_use]
    pub fn rate(&self) -> u32 {
        match self {
            Self::Aac { rate_index, .. } => AAC_RATES.get(usize::from(*rate_index)).copied(),
            Self::Mp3 { rate }
            | Self::Flac { rate, .. }
            | Self::Vorbis { rate, .. }
            | Self::Plain { rate, .. } => Some(*rate),
            Self::Opus => None,
        }
        .unwrap_or(48_000)
    }
}

/// The sound of a video or a song, one packet a piece.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ClipSound {
    pub packets: Arc<[Piece]>,
    pub codec: SoundCodec,
}

/// A video or a song, ready to be decoded.
#[derive(Debug, Clone)]
pub struct VideoClip {
    /// The whole file, which the pieces lie in.
    pub file: Arc<Vec<u8>>,
    /// In the order they are decoded, which is not always the order they are shown.
    pub pictures: Arc<[Piece]>,
    pub codec: PictureCodec,
    pub turn: Turn,
    /// `None` when it has none, or none this can play.
    pub sound: Option<ClipSound>,
    /// It has sound, but of a kind this can't play.
    pub unheard: bool,
    pub length: Duration,
}

/// How the pictures of a video made smaller are to be.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SmallerPictures {
    /// The most pixels to a side.
    pub side: u32,
    /// The most of them a second.
    pub a_second: u32,
    /// How many bits a second they take together, in thousands.
    pub kbps: u32,
}

/// The pictures of a video, encoded again to take less room.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SmallVideo {
    /// Upright, width first.
    pub size: (u32, u32),
    /// In the order they are shown, the first of them one to start at.
    pub pictures: Vec<SmallPicture>,
}

/// One picture of a [`SmallVideo`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SmallPicture {
    pub at: Duration,
    /// Whether decoding can start here.
    pub key: bool,
    /// H.264 with start codes (annex B).
    pub data: Vec<u8>,
}

impl VideoClip {
    fn bytes(&self, piece: Piece) -> Option<&[u8]> {
        self.file.get(piece.start..piece.start.checked_add(piece.len)?)
    }

    /// Picture `index` as a decoder takes it, or `None` past the last or when it is damaged.
    #[must_use]
    pub fn picture(&self, index: usize) -> Option<Vec<u8>> {
        let piece = *self.pictures.get(index)?;
        let mut rest = self.bytes(piece)?;
        let (parameters, length_bytes) = match &self.codec {
            PictureCodec::H264 {
                parameters,
                length_bytes,
            } => (parameters, length_bytes),
            PictureCodec::Vp8 | PictureCodec::Vp9 => return Some(rest.to_vec()),
            PictureCodec::None => return None,
        };
        let mut packet = Vec::with_capacity(piece.len.saturating_add(parameters.len()));
        if piece.key {
            packet.extend_from_slice(parameters);
        }
        while !rest.is_empty() {
            let (length, after) = rest.split_at_checked(*length_bytes)?;
            let length = length
                .iter()
                .fold(0_usize, |sum, &byte| (sum << 8) | usize::from(byte));
            let (unit, after) = after.split_at_checked(length)?;
            rest = after;
            if !unit.is_empty() {
                packet.extend_from_slice(&UNIT_START);
                packet.extend_from_slice(unit);
            }
        }
        Some(packet)
    }

    /// Packet `index` of the sound as a decoder takes it, which for AAC is with the header that
    /// says how to decode it (ADTS); or `None` past the last or when it is damaged.
    #[must_use]
    pub fn sound(&self, index: usize) -> Option<Vec<u8>> {
        let sound = self.sound.as_ref()?;
        let piece = *sound.packets.get(index)?;
        let mut packet = match &sound.codec {
            SoundCodec::Aac {
                rate_index,
                channels,
            } => adts_header(*rate_index, *channels, piece.len)?.to_vec(),
            SoundCodec::Mp3 { .. } | SoundCodec::Opus => Vec::new(),
            SoundCodec::Flac { header, .. } | SoundCodec::Vorbis { header, .. } => led_by(header)?,
            SoundCodec::Plain { header, .. } => led_by(header)?,
        };
        packet.extend_from_slice(self.bytes(piece)?);
        Some(packet)
    }

    /// Where to start decoding to show the picture at `at`: the last one before it that needs
    /// none of those before.
    #[must_use]
    pub fn start_for(&self, at: Duration) -> usize {
        self.pictures
            .iter()
            .rposition(|piece| piece.key && piece.at <= at)
            .unwrap_or(0)
    }
}

/// The start of a packet that brings `header`: how long that is, and then itself.
fn led_by(header: &[u8]) -> Option<Vec<u8>> {
    let length = u16::try_from(header.len()).ok()?.to_be_bytes();
    Some([&length, header].concat())
}

/// The header of a packet of AAC-LC that holds `len` bytes; `None` when it cannot say so.
fn adts_header(rate_index: u8, channels: u8, len: usize) -> Option<[u8; 7]> {
    const HEADER: u16 = 7;
    const LARGEST: u16 = 0x1fff;
    let whole = u16::try_from(len).ok()?.checked_add(HEADER)?;
    if whole > LARGEST || rate_index > 12 || !matches!(channels, 1 | 2) {
        return None;
    }
    let [high, low] = whole.to_be_bytes();
    Some([
        0xff,
        // MPEG-4, and no checksum.
        0xf1,
        // AAC-LC.
        0x40 | (rate_index << 2),
        (channels << 6) | (high >> 3),
        (high << 5) | (low >> 3),
        // The rest of the length, then that nothing is said of how full the buffer is.
        (low << 5) | 0x1f,
        0xfc,
    ])
}

/// Plays videos, and songs, which are videos without pictures.
pub trait VideoPlayer: Send + Sync {
    /// Play `clip` starting `from` that far into it: its pictures go into `slot`, and `tell`
    /// hears how it goes. Returns at once.
    fn play(&self, clip: VideoClip, from: Duration, slot: FrameSlot, tell: TellVoice) -> VoiceRun;

    /// The first picture of `clip`, standing upright. Takes as long as decoding it does. `None`
    /// when it has none, none that can be decoded, or this player only plays.
    fn still(&self, _clip: &VideoClip) -> Option<VideoFrame> {
        None
    }

    /// The pictures of `clip` made as small as `wanted`, standing upright. Takes long, so
    /// `tell` hears how much of a hundred is done and says whether to go on. `None` when it
    /// said no, when a picture is damaged, or when this player only plays.
    fn smaller(
        &self,
        _clip: &VideoClip,
        _wanted: SmallerPictures,
        _tell: &(dyn Fn(u8) -> bool + Sync),
    ) -> Option<SmallVideo> {
        None
    }
}

#[cfg(test)]
#[allow(clippy::expect_used)]
mod tests {
    use super::*;

    const fn piece(start: usize, len: usize, at: u64, key: bool) -> Piece {
        Piece {
            start,
            len,
            at: Duration::from_millis(at),
            key,
        }
    }

    fn clip(file: &[u8], pictures: &[Piece], sound: &[Piece]) -> VideoClip {
        VideoClip {
            file: Arc::new(file.to_vec()),
            pictures: pictures.into(),
            codec: PictureCodec::H264 {
                parameters: [0, 0, 0, 1, 0x67].into(),
                length_bytes: 2,
            },
            turn: Turn::None,
            sound: Some(ClipSound {
                packets: sound.into(),
                codec: SoundCodec::Aac {
                    rate_index: 4,
                    channels: 2,
                },
            }),
            unheard: false,
            length: Duration::from_secs(1),
        }
    }

    #[test]
    fn a_picture_is_repacked_and_a_key_one_brings_the_parameters() {
        let file = [0, 2, 0x65, 9, 0, 0, 0, 1, 0x41];
        let clip = clip(&file, &[piece(0, 6, 0, true), piece(6, 3, 40, false)], &[]);
        let key = clip.picture(0).expect("the first");
        assert_eq!(key, [0, 0, 0, 1, 0x67, 0, 0, 0, 1, 0x65, 9]);
        assert_eq!(clip.picture(1).expect("the second"), [0, 0, 0, 1, 0x41]);
        assert_eq!(clip.picture(2), None);
    }

    #[test]
    fn a_picture_that_says_it_goes_on_past_its_end_is_damaged() {
        let file = [0, 9, 0x65, 9];
        let pieces = [piece(0, 4, 0, true), piece(3, 4, 0, true)];
        let clip = clip(&file, &pieces, &pieces);
        assert_eq!((clip.picture(0), clip.picture(1)), (None, None));
        assert_eq!(clip.sound(1), None);
    }

    #[test]
    fn a_packet_of_sound_says_its_rate_channels_and_length() {
        let file = vec![7; 1000];
        let clip = clip(&file, &[], &[piece(0, 1000, 0, true)]);
        let packet = clip.sound(0).expect("the packet");
        // 44.1 kHz stereo, 1007 bytes with the header.
        assert_eq!(packet.get(..7), Some(&[0xff, 0xf1, 0x50, 0x80, 0x7d, 0xff, 0xfc][..]));
        assert_eq!(packet.len(), 1007);
    }

    #[test]
    fn decoding_starts_at_the_key_picture_before() {
        let pictures = [
            piece(0, 1, 0, true),
            piece(0, 1, 80, false),
            piece(0, 1, 40, false),
            piece(0, 1, 120, true),
            piece(0, 1, 160, false),
        ];
        let clip = clip(&[0], &pictures, &[]);
        let from = |ms| clip.start_for(Duration::from_millis(ms));
        assert_eq!([from(0), from(100), from(120), from(9_000)], [0, 0, 3, 3]);
    }
}
