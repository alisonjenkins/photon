//! Making the pictures of a video smaller before it is sent.
//!
//! They are decoded in the confined child, as for playing. What comes out are only pixels,
//! which are encoded here as those of a camera are.

use std::sync::mpsc::Receiver;
use std::sync::mpsc::sync_channel;
use std::time::Duration;

use photon_codec::h264_codec::H264Encoder;
use photon_codec::pixel_convert::scale_i420;
use photon_platform::video_player::PictureCodec;
use photon_platform::video_player::SmallPicture;
use photon_platform::video_player::SmallVideo;
use photon_platform::video_player::SmallerPictures;
use photon_platform::video_player::VideoClip;
use photon_types::I420Frame;

use super::Pictures;
use super::turned;

/// How many pictures wait for the encoder at most.
const WAITING: usize = 4;

/// Playing can start this often in the file.
const KEY_EVERY: Duration = Duration::from_secs(4);

/// How much too early a picture may come and still count as the next.
const EARLY: Duration = Duration::from_millis(4);

/// Picks the pictures that are kept when there are more a second than wanted.
struct Picks {
    step: Duration,
    due: Duration,
}

impl Picks {
    fn new(a_second: u32) -> Self {
        Self {
            step: Duration::from_secs(1).checked_div(a_second).unwrap_or_default(),
            due: Duration::ZERO,
        }
    }

    fn keeps(&mut self, at: Duration) -> bool {
        if at.saturating_add(EARLY) < self.due {
            return false;
        }
        self.due = self.due.saturating_add(self.step).max(at);
        true
    }
}

/// `width` and `height` made to fit `side`, both even.
fn fitted(width: u32, height: u32, side: u32) -> (u32, u32) {
    let longest = width.max(height).max(1);
    let fit = |length: u32| {
        let length = if longest <= side {
            length
        } else {
            let scaled = u64::from(length).saturating_mul(u64::from(side));
            let scaled = scaled.checked_div(u64::from(longest)).unwrap_or(0);
            u32::try_from(scaled).unwrap_or(side)
        };
        length.max(2) & !1
    };
    (fit(width), fit(height))
}

/// The pictures of `clip`, decoded by `decoder`, made as small as `wanted`.
pub(super) fn smaller(
    clip: &VideoClip,
    decoder: &mut impl Pictures,
    wanted: SmallerPictures,
    tell: &(dyn Fn(u8) -> bool + Sync),
) -> Option<SmallVideo> {
    std::thread::scope(|threads| {
        let (hand_over, pictures) = sync_channel(WAITING);
        let encoding = std::thread::Builder::new()
            .name("video-smaller".to_owned())
            .spawn_scoped(threads, move || encoded(&pictures, wanted))
            .inspect_err(|error| tracing::error!(%error, "a video could not be made smaller"))
            .ok()?;
        let all = decoded(clip, decoder, wanted, tell, &mut |at, picture| {
            hand_over.send((at, picture)).ok()
        });
        drop(hand_over);
        let video = encoding.join().ok()??;
        all.map(|()| video)
    })
}

/// Hand each picture that is kept on, upright and with fewer pixels. `None` when that ended
/// before the last.
fn decoded(
    clip: &VideoClip,
    decoder: &mut impl Pictures,
    wanted: SmallerPictures,
    tell: &(dyn Fn(u8) -> bool + Sync),
    hand_over: &mut dyn FnMut(Duration, I420Frame) -> Option<()>,
) -> Option<()> {
    let mut times: Vec<Duration> = clip.pictures.iter().map(|piece| piece.at).collect();
    // They come out in the order they are shown.
    times.sort_unstable();
    let mut times = times.into_iter();
    // H.264 gives a picture out some packets later; the others at once, or never.
    let out_of_order = matches!(clip.codec, PictureCodec::H264 { .. });
    let mut picks = Picks::new(wanted.a_second);
    let mut done = 0;
    for index in 0_usize.. {
        let ended = index >= clip.pictures.len();
        let packet = if ended { Vec::new() } else { clip.picture(index)? };
        let picture = decoder
            .next(&packet)
            .inspect_err(|error| tracing::warn!(%error, "a video is not made smaller"))
            .ok()?;
        let Some(picture) = picture else {
            if ended {
                break;
            }
            if !out_of_order {
                times.next();
            }
            continue;
        };
        // More pictures than packets: the rest have no time to be shown at.
        let Some(at) = times.next() else {
            break;
        };
        let now = u8::try_from(at.as_millis().saturating_mul(100).checked_div(clip.length.as_millis())?);
        let now = now.unwrap_or(100).min(100);
        if now > done || index == 0 {
            done = now;
            if !tell(now) {
                return None;
            }
        }
        if !picks.keeps(at) {
            continue;
        }
        let (width, height) = fitted(picture.width(), picture.height(), wanted.side);
        hand_over(at, turned(scale_i420(&picture, width, height)?, clip.turn))?;
    }
    // Some were never given out: rather send it whole than with a part missing.
    (times.len() < WAITING).then_some(())
}

/// Encode what `pictures` hands over. `None` when there is nothing, or when one is refused.
fn encoded(
    pictures: &Receiver<(Duration, I420Frame)>,
    wanted: SmallerPictures,
) -> Option<SmallVideo> {
    let mut encoder: Option<H264Encoder> = None;
    let mut size = (0, 0);
    let mut small: Vec<SmallPicture> = Vec::new();
    let mut last_key = Duration::ZERO;
    while let Ok((at, picture)) = pictures.recv() {
        let encoder = if let Some(encoder) = &mut encoder {
            encoder
        } else {
            size = (picture.width(), picture.height());
            let new = H264Encoder::for_file(size.0, size.1, wanted.kbps, wanted.a_second);
            encoder.insert(refused(new)?)
        };
        if at.saturating_sub(last_key) >= KEY_EVERY {
            photon_codec::VideoEncoder::request_keyframe(encoder);
        }
        for frame in refused(encoder.encode(&picture))? {
            if frame.is_keyframe {
                last_key = at;
            }
            small.push(SmallPicture {
                at,
                key: frame.is_keyframe,
                data: frame.data.as_bytes().to_vec(),
            });
        }
    }
    (!small.is_empty()).then_some(SmallVideo {
        size,
        pictures: small,
    })
}

fn refused<T>(made: Result<T, photon_codec::CodecError>) -> Option<T> {
    made.inspect_err(|error| tracing::warn!(%error, "a video is not made smaller"))
        .ok()
}

#[cfg(test)]
#[allow(clippy::arithmetic_side_effects, clippy::expect_used, clippy::indexing_slicing)]
mod tests {
    use std::sync::Arc;
    use std::sync::Mutex;

    use photon_decoder::host::SandboxError;
    use photon_platform::video_player::Piece;
    use photon_platform::video_player::Turn;

    use super::*;

    const WANTED: SmallerPictures = SmallerPictures {
        side: 64,
        a_second: 30,
        kbps: 300,
    };

    /// `count` pictures at 60 a second.
    fn clip(count: u32, turn: Turn) -> VideoClip {
        let pieces: Vec<Piece> = (0..count)
            .map(|index| Piece {
                start: 0,
                len: 1,
                at: Duration::from_secs(1) * index / 60,
                key: index == 0,
            })
            .collect();
        VideoClip {
            file: Arc::new(vec![1]),
            pictures: pieces.into(),
            codec: PictureCodec::Vp8,
            turn,
            sound: None,
            unheard: false,
            length: Duration::from_secs(1) * count / 60,
        }
    }

    /// Gives a grey picture of 128 by 96 for each packet, up to `last`.
    struct Greys {
        given: usize,
        last: usize,
    }

    impl Pictures for Greys {
        fn next(&mut self, packet: &[u8]) -> Result<Option<I420Frame>, SandboxError> {
            self.given += 1;
            if packet.is_empty() || self.given > self.last {
                return Ok(None);
            }
            // Close to the one before, so that no picture starts a new scene.
            let shade = u8::try_from(self.given % 8).expect("small");
            let (y, uv) = (vec![shade; 128 * 96], vec![128; 64 * 48]);
            Ok(I420Frame::from_planes(128, 96, &y, &uv, &uv, 0))
        }
    }

    const ALL: Greys = Greys {
        given: 0,
        last: usize::MAX,
    };

    #[test]
    fn it_keeps_half_the_pictures_of_a_fast_video_and_makes_them_fit() {
        let told = Mutex::new(Vec::new());
        let tell = |done| {
            told.lock().expect("told").push(done);
            true
        };
        let video = smaller(&clip(600, Turn::Quarter), &mut { ALL }, WANTED, &tell).expect("a video");
        assert_eq!(video.size, (48, 64), "it stands upright");
        assert!((299..=301).contains(&video.pictures.len()), "{}", video.pictures.len());
        assert!(video.pictures.is_sorted_by_key(|picture| picture.at));
        let keys: Vec<u64> = video
            .pictures
            .iter()
            .filter(|picture| picture.key)
            .map(|picture| picture.at.as_secs())
            .collect();
        assert_eq!(keys, [0, 4, 8]);
        let told = told.into_inner().expect("told");
        assert!(told.is_sorted() && told.last() == Some(&99), "{told:?}");
    }

    #[test]
    fn it_ends_when_told_to() {
        assert_eq!(smaller(&clip(600, Turn::None), &mut { ALL }, WANTED, &|done| done < 50), None);
    }

    #[test]
    fn nothing_comes_of_a_video_of_which_a_part_is_missing() {
        let mut half = Greys { given: 0, last: 0 };
        assert_eq!(smaller(&clip(60, Turn::None), &mut half, WANTED, &|_| true), None);
    }

    #[test]
    fn a_picture_fits_with_even_sides_and_is_never_made_larger() {
        assert_eq!(fitted(1920, 1080, 1280), (1280, 720));
        assert_eq!(fitted(1080, 1920, 1280), (720, 1280));
        assert_eq!(fitted(2532, 1170, 1280), (1280, 590));
        assert_eq!(fitted(641, 359, 1280), (640, 358));
        assert_eq!(fitted(1, 9000, 1280), (2, 1280));
    }
}
