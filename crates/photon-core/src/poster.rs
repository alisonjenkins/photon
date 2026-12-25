//! The still picture sent along with a video, for others to see before they play it.

use std::sync::Arc;

use image::DynamicImage;
use image::RgbaImage;
use image::codecs::jpeg::JpegEncoder;
use photon_client::MediaDetails;
use photon_client::Poster;
use photon_platform::video_player::VideoPlayer;
use photon_types::VideoFrame;

use crate::clip_file;
use crate::media::off_thread;

/// The most a still is wide and high: what other clients send.
const MOST: (u32, u32) = (800, 600);

/// How good the JPEG is, of 100.
const QUALITY: u8 = 80;

/// `details` with a still of the video in `file`, and with what only reading all of it tells.
/// As they were for anything that is no video `player` can show.
pub async fn with_poster(
    player: Option<Arc<dyn VideoPlayer>>,
    file: &Arc<Vec<u8>>,
    details: MediaDetails,
) -> MediaDetails {
    let Some(player) = player else {
        return details;
    };
    let file = Arc::clone(file);
    let read = off_thread(move || {
        // A picture or a letter is no clip, which is nothing to report.
        let clip = clip_file::read(file).ok()?;
        let still = player.still(&clip);
        Some((clip.length, still.and_then(made)))
    });
    let Some((length, still)) = read.await.flatten() else {
        return details;
    };
    let (size, poster) = still.unzip();
    MediaDetails {
        size: details.size.or(size),
        length: details.length.or_else(|| Some(length).filter(|length| !length.is_zero())),
        poster,
    }
}

/// How large `still` is, and the picture to send of it.
fn made(still: VideoFrame) -> Option<((u32, u32), Poster)> {
    let size = (still.width, still.height);
    let still = RgbaImage::from_raw(still.width, still.height, still.data)?;
    let mut still = DynamicImage::from(still);
    let (width, height) = MOST;
    if size.0 > width || size.1 > height {
        still = still.thumbnail(width, height);
    }
    let still = still.into_rgb8();
    let mut jpeg = Vec::new();
    let written = JpegEncoder::new_with_quality(&mut jpeg, QUALITY).encode_image(&still);
    if let Err(error) = written {
        tracing::warn!(%error, "a video is sent without a still of it");
        return None;
    }
    let poster = Poster {
        jpeg,
        width: still.width(),
        height: still.height(),
    };
    Some((size, poster))
}

#[cfg(test)]
#[allow(clippy::arithmetic_side_effects, clippy::expect_used)]
mod tests {
    use super::*;

    fn grey(width: u32, height: u32) -> VideoFrame {
        let bytes = usize::try_from(width * height * 4).expect("small");
        VideoFrame {
            width,
            height,
            data: vec![90; bytes],
            timestamp_us: 0,
        }
    }

    #[test]
    fn a_large_still_is_shrunk_and_keeps_its_shape() {
        let (size, poster) = made(grey(1920, 1080)).expect("a still");
        assert_eq!(size, (1920, 1080));
        assert_eq!((poster.width, poster.height), (800, 450));
        let read = image::load_from_memory(&poster.jpeg).expect("a JPEG");
        assert_eq!((read.width(), read.height()), (800, 450));
        let (_, small) = made(grey(64, 48)).expect("a still");
        assert_eq!((small.width, small.height), (64, 48));
    }

    #[test]
    fn a_picture_that_does_not_fit_its_size_gives_none() {
        let broken = VideoFrame {
            height: 9,
            ..grey(8, 8)
        };
        assert!(made(broken).is_none());
    }
}
