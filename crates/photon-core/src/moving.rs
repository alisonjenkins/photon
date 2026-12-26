//! Turning an animated GIF, WebP or PNG into frames a GUI can play, within limits.
//!
//! Remote pictures are untrusted, and a small file can hold many large frames. So the frames
//! are kept small, shrink further when there are many, and what a file may cost to decode is
//! capped. Past the cap the frames read so far play.

use std::io::Cursor;
use std::sync::Arc;
use std::time::Duration;

use image::AnimationDecoder as _;
use image::Frames;
use image::ImageDecoder;
use image::ImageFormat;
use image::RgbaImage;
use image::codecs::gif::GifDecoder;
use image::codecs::png::PngDecoder;
use image::codecs::webp::WebPDecoder;
use photon_api::media::MovingFrame;
use photon_api::media::MovingPicture;

use crate::picture::DecodeError;
use crate::picture::MAX_DECODE_BYTES;

/// What the frames of one picture may take, and what they may cost to decode.
#[derive(Debug, Clone, Copy)]
pub struct MovingLimits {
    /// The longest side of a frame.
    pub max_side: u32,
    /// Halving the frames to fit [`Self::max_bytes`] stops at this side.
    pub min_side: u32,
    /// The memory all frames take together.
    pub max_bytes: usize,
    /// The pixels decoded in all, before shrinking.
    pub max_pixels: u64,
    /// The memory decoding may take.
    pub max_alloc: u64,
    /// The frames kept.
    pub max_frames: usize,
    /// The shortest a frame is shown. A shorter one takes the time of those after it in place of
    /// them, so the picture lasts as long as it did.
    pub min_shown: Duration,
    /// A picture over a limit does not move at all, rather than being cut short.
    pub whole: bool,
}

impl Default for MovingLimits {
    fn default() -> Self {
        Self {
            max_side: 480,
            min_side: 120,
            max_bytes: 64 * 1024 * 1024,
            max_pixels: 1_000_000_000,
            max_alloc: MAX_DECODE_BYTES,
            max_frames: usize::MAX,
            min_shown: Duration::ZERO,
            whole: false,
        }
    }
}

/// A frame shown for 10 ms or less is shown for this long, as browsers do.
const UNTIMED: Duration = Duration::from_millis(100);

/// The frames of `bytes`, or `None` when it is a picture that does not move.
///
/// # Errors
/// [`DecodeError`] when the first two frames cannot be read, or one frame needs more memory
/// than a still picture may take. Damage after them ends the picture there.
pub fn decode_moving(
    bytes: &[u8],
    limits: MovingLimits,
) -> Result<Option<MovingPicture>, DecodeError> {
    let reader = Cursor::new(bytes);
    let format = image::guess_format(bytes)?;
    let decoder_limits = || {
        let mut within = image::Limits::default();
        within.max_alloc = Some(limits.max_alloc);
        within
    };
    match format {
        ImageFormat::Gif => {
            let mut decoder = GifDecoder::new(reader)?;
            decoder.set_limits(decoder_limits())?;
            let size = decoder.dimensions();
            collect(decoder.into_frames(), size, limits)
        }
        ImageFormat::WebP => {
            let mut decoder = WebPDecoder::new(reader)?;
            if !decoder.has_animation() {
                return Ok(None);
            }
            decoder.set_limits(decoder_limits())?;
            let size = decoder.dimensions();
            collect(decoder.into_frames(), size, limits)
        }
        ImageFormat::Png => {
            let decoder = PngDecoder::with_limits(reader, decoder_limits())?;
            if !decoder.is_apng()? {
                return Ok(None);
            }
            let size = decoder.dimensions();
            collect(decoder.apng()?.into_frames(), size, limits)
        }
        _ => Ok(None),
    }
}

fn collect(
    frames: Frames<'_>,
    (width, height): (u32, u32),
    limits: MovingLimits,
) -> Result<Option<MovingPicture>, DecodeError> {
    let cost = u64::from(width).saturating_mul(u64::from(height));
    if cost.saturating_mul(4) > limits.max_alloc {
        let reason = image::error::LimitErrorKind::InsufficientMemory;
        let error = image::error::LimitError::from_kind(reason);
        return Err(DecodeError::Decode(image::ImageError::Limits(error)));
    }
    let mut side = limits.max_side;
    let mut spent = 0_u64;
    let mut kept: Vec<(RgbaImage, Duration)> = Vec::new();
    for frame in frames {
        if limits.whole && spent.saturating_add(cost) > limits.max_pixels {
            tracing::debug!(frames = kept.len(), "a picture costs too much to move");
            return Ok(None);
        }
        spent = spent.saturating_add(cost);
        let frame = match frame {
            Ok(frame) => frame,
            Err(error) if kept.len() < 2 => return Err(error.into()),
            Err(error) => {
                tracing::debug!(%error, frames = kept.len(), "a moving picture ends early");
                break;
            }
        };
        let shown = Duration::from(frame.delay());
        let shown = if shown <= Duration::from_millis(10) {
            UNTIMED
        } else {
            shown
        };
        if let Some((_, before)) = kept.last_mut()
            && *before < limits.min_shown
        {
            *before = before.saturating_add(shown);
            continue;
        }
        kept.push((shrunk(frame.into_buffer(), side), shown));
        while bytes_of(&kept) > limits.max_bytes && side / 2 >= limits.min_side {
            side /= 2;
            kept = kept
                .into_iter()
                .map(|(frame, shown)| (shrunk(frame, side), shown))
                .collect();
        }
        let too_many = bytes_of(&kept) > limits.max_bytes || kept.len() > limits.max_frames;
        if limits.whole && too_many {
            tracing::debug!(frames = kept.len(), "a picture is too large to move");
            return Ok(None);
        }
        if too_many || spent >= limits.max_pixels && !limits.whole {
            tracing::debug!(frames = kept.len(), "a moving picture is cut short");
            break;
        }
    }
    let Some((first, _)) = kept.first().filter(|_| kept.len() > 1) else {
        return Ok(None);
    };
    let (width, height) = first.dimensions();
    Ok(Some(MovingPicture {
        width,
        height,
        frames: kept
            .into_iter()
            .map(|(frame, shown)| MovingFrame {
                rgba: Arc::from(frame.into_raw()),
                shown,
            })
            .collect(),
    }))
}

fn bytes_of(frames: &[(RgbaImage, Duration)]) -> usize {
    frames.iter().map(|(frame, _)| frame.as_raw().len()).sum()
}

/// `frame` no wider or taller than `side`, keeping its shape.
fn shrunk(frame: RgbaImage, side: u32) -> RgbaImage {
    let (width, height) = frame.dimensions();
    let longest = width.max(height);
    if longest <= side {
        return frame;
    }
    let fit = |length: u32| {
        u64::from(length)
            .saturating_mul(u64::from(side))
            .checked_div(u64::from(longest))
            .and_then(|scaled| u32::try_from(scaled).ok())
            .map_or(1, |scaled| scaled.max(1))
    };
    image::imageops::thumbnail(&frame, fit(width), fit(height))
}

#[cfg(test)]
#[allow(clippy::expect_used, reason = "a failed expectation fails the test")]
mod tests {
    use image::Delay;
    use image::Frame;
    use image::Rgba;
    use image::codecs::gif::GifEncoder;

    use super::*;

    /// A GIF `side` across with `frames` frames, each shown for `ms`.
    fn gif(side: u32, frames: u8, ms: u32) -> Vec<u8> {
        let mut bytes = Vec::new();
        let mut encoder = GifEncoder::new(&mut bytes);
        for shade in 0..frames {
            let shade = shade.saturating_mul(40);
            let picture = RgbaImage::from_pixel(side, side / 2, Rgba([shade, 0, 0, 255]));
            let delay = Delay::from_numer_denom_ms(ms, 1);
            encoder
                .encode_frame(Frame::from_parts(picture, 0, 0, delay))
                .expect("encodes");
        }
        drop(encoder);
        bytes
    }

    fn moving(bytes: &[u8], limits: MovingLimits) -> MovingPicture {
        decode_moving(bytes, limits)
            .expect("decodes")
            .expect("it moves")
    }

    #[test]
    fn every_frame_comes_with_its_time_and_keeps_its_shape() {
        let picture = moving(&gif(960, 3, 50), MovingLimits::default());
        assert_eq!((picture.width, picture.height), (480, 240));
        assert_eq!(picture.frames.len(), 3);
        for frame in picture.frames.iter() {
            assert_eq!(frame.rgba.len(), 480 * 240 * 4);
            assert_eq!(frame.shown, Duration::from_millis(50));
        }
    }

    #[test]
    fn a_frame_with_no_time_is_shown_for_a_tenth_of_a_second() {
        let picture = moving(&gif(8, 2, 0), MovingLimits::default());
        assert_eq!(picture.frames.first().map(|frame| frame.shown), Some(UNTIMED));
    }

    #[test]
    fn a_picture_with_one_frame_does_not_move() {
        let one = decode_moving(&gif(8, 1, 50), MovingLimits::default());
        assert_eq!(one.expect("decodes"), None);
        let mut png = Vec::new();
        RgbaImage::new(4, 4)
            .write_to(&mut Cursor::new(&mut png), ImageFormat::Png)
            .expect("encodes");
        let still = decode_moving(&png, MovingLimits::default());
        assert_eq!(still.expect("decodes"), None);
    }

    #[test]
    fn many_frames_shrink_to_fit_and_then_the_rest_is_left_out() {
        let limits = MovingLimits {
            max_side: 64,
            min_side: 16,
            max_bytes: 3 * 32 * 16 * 4,
            ..MovingLimits::default()
        };
        let picture = moving(&gif(64, 3, 50), limits);
        assert_eq!((picture.width, picture.frames.len()), (32, 3));

        let tight = MovingLimits {
            min_side: 64,
            max_bytes: 64 * 32 * 4,
            ..limits
        };
        let picture = moving(&gif(64, 5, 50), tight);
        assert_eq!((picture.width, picture.frames.len()), (64, 2));
    }

    #[test]
    fn decoding_stops_once_it_has_cost_enough() {
        let limits = MovingLimits {
            max_pixels: 3 * 64 * 32,
            ..MovingLimits::default()
        };
        assert_eq!(moving(&gif(64, 6, 50), limits).frames.len(), 3);
    }

    #[test]
    fn a_whole_picture_moves_up_to_each_limit_and_not_past_it() {
        let limits = MovingLimits {
            max_side: 64,
            min_side: 64,
            max_bytes: 4 * 64 * 32 * 4,
            max_pixels: 4 * 64 * 32,
            max_frames: 4,
            whole: true,
            ..MovingLimits::default()
        };
        assert_eq!(moving(&gif(64, 4, 50), limits).frames.len(), 4);
        for tighter in [
            MovingLimits {
                max_bytes: limits.max_bytes - 1,
                ..limits
            },
            MovingLimits {
                max_pixels: limits.max_pixels - 1,
                ..limits
            },
            MovingLimits {
                max_frames: 3,
                ..limits
            },
        ] {
            let still = decode_moving(&gif(64, 4, 50), tighter).expect("decodes");
            assert_eq!(still, None, "{tighter:?}");
        }
    }

    #[test]
    fn a_fast_picture_drops_frames_and_lasts_as_long() {
        let limits = MovingLimits {
            min_shown: Duration::from_millis(33),
            ..MovingLimits::default()
        };
        let picture = moving(&gif(8, 6, 20), limits);
        assert_eq!(picture.frames.len(), 3);
        let lasts: Duration = picture.frames.iter().map(|frame| frame.shown).sum();
        assert_eq!(lasts, Duration::from_millis(120));
    }

    #[test]
    fn a_file_cut_off_plays_what_came_and_a_huge_canvas_is_refused() {
        let whole = gif(64, 5, 50);
        let cut = whole.get(..whole.len() * 3 / 4).expect("a part");
        let frames = moving(cut, MovingLimits::default()).frames.len();
        assert!((2..5).contains(&frames), "{frames}");

        let mut huge = gif(8, 2, 50);
        // The canvas size, little endian, follows the six-byte signature.
        if let Some(size) = huge.get_mut(6..10) {
            size.fill(0xff);
        }
        assert!(decode_moving(&huge, MovingLimits::default()).is_err());
    }
}
