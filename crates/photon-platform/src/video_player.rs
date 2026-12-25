//! Playing a video someone sent.
//!
//! The core reads the file's container itself and hands over where each picture and each piece
//! of sound lies. A player decodes them where a fault in a decoder cannot reach the account
//! (spec 010), puts the pictures in a slot the GUI draws from, and plays the sound.

use std::sync::Arc;
use std::time::Duration;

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
    H264 {
        /// What a decoder has to read before the first picture, in the form it takes it.
        parameters: Arc<[u8]>,
        /// How many bytes say how long each unit of a picture is: 1, 2 or 4.
        length_bytes: usize,
    },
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

/// The sound of a video: AAC, one packet a piece.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ClipSound {
    pub packets: Arc<[Piece]>,
    /// Which of the standard rates it has, as AAC counts them.
    pub rate_index: u8,
    /// One or two.
    pub channels: u8,
}

/// A video, ready to be decoded.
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
    pub length: Duration,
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
        let PictureCodec::H264 {
            parameters,
            length_bytes,
        } = &self.codec;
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

    /// Packet `index` of the sound with the header that says how to decode it (ADTS), or
    /// `None` past the last or when it is damaged.
    #[must_use]
    pub fn sound(&self, index: usize) -> Option<Vec<u8>> {
        let sound = self.sound.as_ref()?;
        let piece = *sound.packets.get(index)?;
        let mut packet = adts_header(sound, piece.len)?.to_vec();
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

/// The header of a packet of AAC-LC that holds `len` bytes; `None` when it cannot say so.
fn adts_header(sound: &ClipSound, len: usize) -> Option<[u8; 7]> {
    const HEADER: u16 = 7;
    const LARGEST: u16 = 0x1fff;
    let whole = u16::try_from(len).ok()?.checked_add(HEADER)?;
    if whole > LARGEST || sound.rate_index > 12 || !matches!(sound.channels, 1 | 2) {
        return None;
    }
    let [high, low] = whole.to_be_bytes();
    Some([
        0xff,
        // MPEG-4, and no checksum.
        0xf1,
        // AAC-LC.
        0x40 | (sound.rate_index << 2),
        (sound.channels << 6) | (high >> 3),
        (high << 5) | (low >> 3),
        // The rest of the length, then that nothing is said of how full the buffer is.
        (low << 5) | 0x1f,
        0xfc,
    ])
}

/// Plays videos.
pub trait VideoPlayer: Send + Sync {
    /// Play `clip` starting `from` that far into it: its pictures go into `slot`, and `tell`
    /// hears how it goes. Returns at once.
    fn play(&self, clip: VideoClip, from: Duration, slot: FrameSlot, tell: TellVoice) -> VoiceRun;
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
                rate_index: 4,
                channels: 2,
            }),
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
