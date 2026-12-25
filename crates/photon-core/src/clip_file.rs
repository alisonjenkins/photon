//! Reads a video or a song someone sent, whichever kind of file it is in.

use std::sync::Arc;
use std::time::Duration;

use photon_platform::video_player::ClipSound;
use photon_platform::video_player::PictureCodec;
use photon_platform::video_player::Piece;
use photon_platform::video_player::SoundCodec;
use photon_platform::video_player::Turn;
use photon_platform::video_player::VideoClip;
use photon_platform::voice_player::VoiceClip;

use crate::flac;
use crate::mp3;
use crate::mp4;
use crate::ogg_opus;
use crate::ogg_vorbis;
use crate::wav;
use crate::webm;

/// How a `WebM` file starts.
const EBML: [u8; 4] = [0x1a, 0x45, 0xdf, 0xa3];

/// Why a file cannot be played.
#[derive(Debug, thiserror::Error)]
pub enum Unreadable {
    #[error("the Ogg file is not readable")]
    Ogg(#[from] ogg_opus::Unreadable),
    #[error("the WebM file is not readable")]
    WebM(#[from] webm::Unreadable),
    #[error("the file is no MP4 or song that is readable")]
    Other(#[from] mp4::Unreadable),
}

/// The video or song in `file`. What the file is called or says it is does not count.
///
/// # Errors
/// [`Unreadable`] when it holds none this can play.
pub fn read(file: impl Into<Arc<Vec<u8>>>) -> Result<VideoClip, Unreadable> {
    let file = file.into();
    if file.starts_with(b"OggS") {
        if let Some(song) = ogg_vorbis::read(&file) {
            return Ok(sound_alone(song.file, song.sound, song.length));
        }
        return Ok(song(&ogg_opus::read(&file)?));
    }
    if file.starts_with(&EBML) {
        return Ok(webm::read(file)?);
    }
    if file.get(4..8) == Some(b"ftyp") {
        return Ok(mp4::read(file)?);
    }
    // Old QuickTime files start with any box, so songs are asked first: they are the pickier.
    match plain_song(&file) {
        Some((sound, length)) => Ok(sound_alone(file, sound, length)),
        None => Ok(mp4::read(file)?),
    }
}

/// The song in a file that is neither an Ogg nor an MP4, and how long it lasts.
pub fn plain_song(file: &[u8]) -> Option<(ClipSound, Duration)> {
    flac::read(file).or_else(|| wav::read(file)).or_else(|| mp3::read(file))
}

/// `packets` as the pieces of a file that holds nothing else.
fn song(voice: &VoiceClip) -> VideoClip {
    let mut file = Vec::new();
    let mut at = Duration::ZERO;
    let mut packets = Vec::with_capacity(voice.packets.len());
    for packet in voice.packets.iter() {
        packets.push(Piece {
            start: file.len(),
            len: packet.bytes.len(),
            at,
            key: true,
        });
        file.extend_from_slice(&packet.bytes);
        at = at.saturating_add(packet.lasts());
    }
    let sound = ClipSound {
        packets: packets.into(),
        codec: SoundCodec::Opus,
    };
    sound_alone(file, sound, at)
}

fn sound_alone(file: impl Into<Arc<Vec<u8>>>, sound: ClipSound, length: Duration) -> VideoClip {
    VideoClip {
        file: file.into(),
        pictures: Arc::from([]),
        codec: PictureCodec::None,
        turn: Turn::None,
        sound: Some(sound),
        unheard: false,
        length,
    }
}

#[cfg(test)]
#[allow(clippy::expect_used)]
mod tests {
    use super::*;

    const SONG: &[u8] = include_bytes!("../tests/data/song.mp3");
    const VIDEO: &[u8] = include_bytes!("../tests/data/small.mp4");
    const QUICK_TIME: &[u8] = include_bytes!("../tests/data/turned.mov");
    const WEBM: &[u8] = include_bytes!("../tests/data/small.webm");

    #[test]
    fn it_tells_the_kinds_of_file_apart() {
        for file in [VIDEO, QUICK_TIME, WEBM] {
            assert!(!read(file.to_vec()).expect("a video").pictures.is_empty());
        }
        let song = read(SONG.to_vec()).expect("a song");
        assert!(song.pictures.is_empty() && song.sound.is_some());
        let songs: [&[u8]; 2] = [
            include_bytes!("../tests/data/song.flac"),
            include_bytes!("../tests/data/song.ogg"),
        ];
        for song in songs {
            let song = read(song.to_vec()).expect("a song");
            assert_eq!(song.length, Duration::from_millis(600));
            assert!(song.pictures.is_empty() && song.sound(0).is_some());
        }
        assert!(matches!(read(b"OggS and no more".to_vec()), Err(Unreadable::Ogg(_))));
        assert!(matches!(read(b"a letter".to_vec()), Err(Unreadable::Other(_))));
        assert!(read(Vec::<u8>::new()).is_err());
    }

    #[test]
    fn a_song_of_opus_is_its_packets_one_after_the_other() {
        let packet = |bytes: &[u8]| photon_platform::voice_player::VoicePacket {
            bytes: bytes.to_vec(),
            samples: 960,
        };
        let clip = song(&VoiceClip {
            packets: vec![packet(&[1, 2]), packet(&[3])].into(),
        });
        assert_eq!(clip.sound(0).as_deref(), Some(&[1, 2][..]));
        assert_eq!(clip.sound(1).as_deref(), Some(&[3][..]));
        assert_eq!(clip.sound(2), None);
        assert_eq!(clip.length, Duration::from_millis(40));
    }
}
