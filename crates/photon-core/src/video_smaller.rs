//! Making a video smaller before it is sent: fewer pixels and pictures, and the sound as it is.

use std::sync::Arc;
use std::time::Duration;

use photon_api::smaller::SMALLER_VIDEO_SIDE;
use photon_platform::video_player::PictureCodec;
use photon_platform::video_player::SmallVideo;
use photon_platform::video_player::SmallerPictures;
use photon_platform::video_player::SoundCodec;
use photon_platform::video_player::VideoClip;
use photon_platform::video_player::VideoPlayer;

use crate::mp4;
use crate::share_clip::h264::Parameters;
use crate::share_clip::moments::Clip;
use crate::share_clip::moments::Packing;
use crate::share_clip::moments::Piece;
use crate::share_clip::mp4 as written;
use crate::share_clip::mp4::Colours;
use crate::share_clip::mp4::SoundEntry;

/// The most pictures a second.
const A_SECOND: u32 = 30;

/// How many pixels get a thousand bits a second: 2,500 of them for 1280 by 720.
const PIXELS_A_KBIT: u32 = 369;

/// What a video of few pixels gets at least, in thousands of bits a second.
const LEAST_KBPS: u32 = 400;

/// How many samples a packet of AAC holds.
const AAC_SAMPLES: u32 = 1_024;

/// The video in `file` made smaller, as an MP4. `None` for a file that is no video `player`
/// can decode, that would hardly get smaller or would lose its sound, or when `tell` says not
/// to go on.
pub fn smaller(
    player: &dyn VideoPlayer,
    file: &Arc<Vec<u8>>,
    tell: &(dyn Fn(u8) -> bool + Sync),
) -> Option<Vec<u8>> {
    let clip = mp4::read(Arc::clone(file)).ok()?;
    let of = mp4::said(file).size?;
    if clip.pictures.is_empty() || !matches!(clip.codec, PictureCodec::H264 { .. }) {
        return None;
    }
    if clip.unheard {
        tracing::info!("a video is sent as it is: it would lose its sound");
        return None;
    }
    let sound = sound(&clip)?;
    let wanted = wanted(of);
    let worth_it = file.len().saturating_sub(file.len() / 4);
    if expected(&clip, &sound, wanted.kbps) >= worth_it {
        tracing::info!("a video is sent as it is: it is small for its length");
        return None;
    }
    let made = player.smaller(&clip, wanted, tell)?;
    let colours = mp4::colours(file).unwrap_or_else(|| Colours::guessed(of));
    let made = file_of(&clip, made, sound, colours)?;
    (made.len() < worth_it).then_some(made)
}

/// How small the pictures are to be of a video that is this large.
fn wanted((width, height): (u32, u32)) -> SmallerPictures {
    let longest = u64::from(width.max(height)).max(1);
    let side = u64::from(SMALLER_VIDEO_SIDE).min(longest);
    let pixels = u64::from(width)
        .saturating_mul(u64::from(height))
        .saturating_mul(side.saturating_mul(side))
        .checked_div(longest.saturating_mul(longest))
        .unwrap_or(0);
    let kbps = u32::try_from(pixels / u64::from(PIXELS_A_KBIT)).unwrap_or(u32::MAX);
    SmallerPictures {
        side: SMALLER_VIDEO_SIDE,
        a_second: A_SECOND,
        kbps: kbps.max(LEAST_KBPS),
    }
}

/// About how many bytes the file will have.
fn expected(clip: &VideoClip, sound: &[Piece], kbps: u32) -> usize {
    let pictures = clip.length.as_millis().saturating_mul(u128::from(kbps)) / 8;
    let sound = sound.iter().map(|piece| piece.data.len()).sum();
    usize::try_from(pictures).unwrap_or(usize::MAX).saturating_add(sound)
}

/// The packets of the sound as they lie in the file. `None` when one is damaged.
fn sound(clip: &VideoClip) -> Option<Vec<Piece>> {
    let Some(sound) = &clip.sound else {
        return Some(Vec::new());
    };
    // Those that only warm the decoder up are left out: they all stand at the start.
    let first = sound.packets.partition_point(|packet| packet.at.is_zero());
    let packets = sound.packets.get(first.saturating_sub(1)..)?;
    let read = |packet: &photon_platform::video_player::Piece| {
        let end = packet.start.checked_add(packet.len)?;
        Some(Piece {
            at: packet.at,
            key: true,
            data: clip.file.get(packet.start..end)?.into(),
        })
    };
    packets.iter().map(read).collect()
}

/// The file with the pictures of `made` and the `sound` of `clip`.
fn file_of(
    clip: &VideoClip,
    made: SmallVideo,
    sound: Vec<Piece>,
    colours: Colours,
) -> Option<Vec<u8>> {
    let parameters = Parameters::of(&made.pictures.first()?.data)?;
    let entry = match clip.sound.as_ref().map(|sound| &sound.codec) {
        Some(&SoundCodec::Aac {
            rate_index,
            channels,
        }) => {
            let rate = SoundCodec::Aac {
                rate_index,
                channels,
            }
            .rate();
            SoundEntry::Aac {
                rate_index,
                channels,
                rate,
                packet: Duration::from_secs(1)
                    .saturating_mul(AAC_SAMPLES)
                    .checked_div(rate)?,
            }
        }
        Some(SoundCodec::Opus) | None => SoundEntry::Opus,
        Some(_) => return None,
    };
    // The last picture is shown as long as one lasts.
    let last = made.pictures.last()?.at;
    let frame = Duration::from_secs(1).checked_div(A_SECOND)?;
    let clip = Clip {
        packing: Packing::H264(parameters.clone()),
        size: made.size,
        pictures: made
            .pictures
            .into_iter()
            .map(|picture| Piece {
                at: picture.at,
                key: picture.key,
                data: picture.data.into(),
            })
            .collect(),
        sound,
        length: last.saturating_add(frame),
    };
    Some(written::write_with(&clip, &parameters, entry, colours))
}

#[cfg(test)]
#[allow(clippy::arithmetic_side_effects, clippy::expect_used, clippy::indexing_slicing)]
mod tests {
    use photon_platform::FrameSlot;
    use photon_platform::video_player::SmallPicture;
    use photon_platform::voice_player::TellVoice;
    use photon_platform::voice_player::VoiceRun;

    use super::*;

    /// 1.2 seconds with mono sound of 22.05 kHz.
    const SMALL: &[u8] = include_bytes!("../tests/data/small.mp4");

    /// Gives the same two pictures for any video.
    struct Two;

    impl VideoPlayer for Two {
        fn play(&self, _: VideoClip, _: Duration, _: FrameSlot, _: TellVoice) -> VoiceRun {
            VoiceRun::default()
        }

        fn smaller(
            &self,
            _: &VideoClip,
            wanted: SmallerPictures,
            tell: &(dyn Fn(u8) -> bool + Sync),
        ) -> Option<SmallVideo> {
            assert_eq!(wanted.kbps, LEAST_KBPS);
            let key = [0, 0, 0, 1, 0x67, 100, 0, 30, 5, 0, 0, 0, 1, 0x68, 1, 2, 0, 0, 1, 0x65, 9];
            let picture = |at, key, data: &[u8]| SmallPicture {
                at: Duration::from_millis(at),
                key,
                data: data.to_vec(),
            };
            tell(50).then(|| SmallVideo {
                size: (64, 36),
                pictures: vec![
                    picture(0, true, &key),
                    picture(600, false, &[0, 0, 1, 0x41, 7]),
                ],
            })
        }
    }

    /// The same video with so much behind it that it is worth the work.
    fn large() -> Arc<Vec<u8>> {
        Arc::new([SMALL, &[0; 200_000]].concat())
    }

    #[test]
    fn it_has_the_new_pictures_and_the_sound_it_had() {
        let made = smaller(&Two, &large(), &|_| true).expect("a smaller one");
        assert!(made.len() < 10_000);
        assert_eq!(mp4::said(&made).size, Some((64, 36)));
        let made = mp4::read(made).expect("a video");
        let was = mp4::read(SMALL.to_vec()).expect("a video");
        assert_eq!(made.pictures.len(), 2);
        assert_eq!(made.pictures[1].at, Duration::from_millis(600));
        let (made_sound, sound) = (made.sound.as_ref().expect("sound"), was.sound.as_ref().expect("sound"));
        assert_eq!(made_sound.codec, sound.codec);
        // Without the one that is not heard.
        assert_eq!(made_sound.packets.len() + 1, sound.packets.len());
        for (index, packet) in made_sound.packets.iter().enumerate() {
            assert_eq!(made.sound(index), was.sound(index + 1));
            let apart = packet.at.abs_diff(sound.packets[index + 1].at);
            assert!(apart < Duration::from_millis(1), "{index}: {apart:?}");
        }
    }

    #[test]
    fn one_that_is_small_already_is_left_alone() {
        assert_eq!(smaller(&Two, &Arc::new(SMALL.to_vec()), &|_| true), None);
        assert_eq!(smaller(&Two, &Arc::new(b"no video".to_vec()), &|_| true), None);
    }

    #[test]
    fn it_ends_when_told_to() {
        assert_eq!(smaller(&Two, &large(), &|_| false), None);
    }

    #[test]
    fn one_whose_sound_would_be_lost_is_left_alone() {
        let mut file = large().to_vec();
        let at = file.windows(4).position(|name| name == b"mp4a").expect("its sound");
        file[at..at + 4].copy_from_slice(b"ac-3");
        assert_eq!(smaller(&Two, &Arc::new(file), &|_| true), None);
    }

    #[test]
    fn the_bits_go_with_the_pixels() {
        assert_eq!(wanted((1920, 1080)).kbps, 2_497);
        assert_eq!(wanted((1080, 1920)).kbps, 2_497);
        assert_eq!(wanted((1280, 720)).kbps, 2_497);
        assert_eq!(wanted((640, 360)).kbps, 624);
        assert_eq!(wanted((0, 0)).kbps, LEAST_KBPS);
    }
}
