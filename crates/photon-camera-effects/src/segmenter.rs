//! Finding the person, and how often to ask (spec 020 T071).
//!
//! A [`Segmenter`] runs a model over a frame and says where the person is. It is the costly
//! part, so [`MaskCadence`] runs it at most 15 times a second, not at all while the picture
//! holds still, and blends each new mask into the last so the outline does not flicker. The
//! compositor runs every frame with whatever mask the cadence last kept.

use std::fmt;

use elementium_types::media::I420Frame;

use crate::grid::{Grid, Plane};
use crate::mask::Mask;

/// Says where the person is in a frame.
pub trait Segmenter {
    /// The person in `frame`, as a mask of the segmenter's own size.
    ///
    /// # Errors
    ///
    /// [`SegmentError`] when the model cannot run on this frame; the cadence keeps the last
    /// mask, and the caller says so once.
    fn segment(&mut self, frame: &I420Frame) -> Result<Mask, SegmentError>;
}

/// Why a segmenter could not find the person.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SegmentError {
    pub reason: String,
}

impl fmt::Display for SegmentError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "could not find the person in the frame: {}", self.reason)
    }
}

impl std::error::Error for SegmentError {}

/// The fewest microseconds between two runs: 15 a second (spec 020 FR, T071).
pub const MIN_INTERVAL_US: u64 = 66_666;

/// How much of each new mask goes into the kept one: the rest is the last, so a mask that
/// jumps for one frame moves only part of the way.
const NEW_WEIGHT: f32 = 0.6;

/// The mean change in a tiny thumbnail's brightness, out of 255, below which the picture is
/// still and the model is not run again.
const STILL_BELOW: f32 = 1.5;

/// Thumbnail size the stillness check compares.
const THUMB: (usize, usize) = (16, 9);

/// Runs a [`Segmenter`] only as often as it is worth, and keeps a steady mask.
#[derive(Debug)]
pub struct MaskCadence<S> {
    segmenter: S,
    kept: Option<Mask>,
    last_run_us: Option<u64>,
    thumbnail: Option<Grid>,
}

impl<S: Segmenter> MaskCadence<S> {
    pub const fn new(segmenter: S) -> Self {
        Self {
            segmenter,
            kept: None,
            last_run_us: None,
            thumbnail: None,
        }
    }

    /// The mask to composite `frame` with, running the segmenter first if it is due: never
    /// within [`MIN_INTERVAL_US`] of the last run, and only once the picture has moved.
    ///
    /// # Errors
    ///
    /// The segmenter's [`SegmentError`]. The last mask is kept and is still there on the
    /// next call; with none yet, there is nothing to composite.
    pub fn mask_for(&mut self, frame: &I420Frame) -> Result<Option<&Mask>, SegmentError> {
        let now = frame.timestamp_us();
        let thumbnail = thumbnail(frame);
        if self.due(now, &thumbnail) {
            self.last_run_us = Some(now);
            self.thumbnail = Some(thumbnail);
            let fresh = self.segmenter.segment(frame)?;
            self.kept = Some(match self.kept.take() {
                Some(kept) => blend(&kept, fresh),
                None => fresh,
            });
        }
        Ok(self.kept.as_ref())
    }

    fn due(&self, now: u64, thumbnail: &Grid) -> bool {
        let Some(last) = self.last_run_us else {
            return true;
        };
        // A timestamp that went back is a new stream: start over.
        let Some(since) = now.checked_sub(last) else {
            return true;
        };
        if since < MIN_INTERVAL_US {
            return false;
        }
        match (&self.kept, &self.thumbnail) {
            (Some(_), Some(kept)) => moved(kept, thumbnail),
            // Nothing kept yet (the last run failed): try again, at the same pace.
            _ => true,
        }
    }
}

/// The frame's brightness at [`THUMB`] size.
fn thumbnail(frame: &I420Frame) -> Grid {
    let luma = Plane {
        bytes: frame.y(),
        width: usize::try_from(frame.width()).unwrap_or(0),
        height: usize::try_from(frame.height()).unwrap_or(0),
        stride: frame.y_stride(),
    };
    Grid::area(luma, THUMB.0, THUMB.1)
}

/// Whether two thumbnails differ by more than [`STILL_BELOW`] on average.
fn moved(before: &Grid, now: &Grid) -> bool {
    let change = before.zip(now, |a, b| (a - b).abs());
    change.mean() >= STILL_BELOW
}

/// `fresh` blended into `kept` by [`NEW_WEIGHT`], or `fresh` alone if the sizes differ.
fn blend(kept: &Mask, fresh: Mask) -> Mask {
    if (kept.width(), kept.height()) != (fresh.width(), fresh.height()) {
        return fresh;
    }
    let alpha = kept
        .alpha()
        .iter()
        .zip(fresh.alpha())
        .map(|(&old, &new)| {
            let (old, new) = (f32::from(old), f32::from(new));
            crate::grid::byte((new - old) * NEW_WEIGHT + old)
        })
        .collect();
    Mask::from_parts(fresh.width(), fresh.height(), alpha).unwrap_or(fresh)
}

#[cfg(test)]
#[allow(
    clippy::expect_used,
    clippy::arithmetic_side_effects,
    reason = "tests build fixed frames and fail loudly"
)]
mod tests {
    use elementium_types::media::I420Frame;

    use super::{MIN_INTERVAL_US, MaskCadence, SegmentError, Segmenter};
    use crate::mask::Mask;

    /// Answers with the masks it is given in turn, and counts its runs.
    struct Scripted {
        answers: Vec<Result<u8, SegmentError>>,
        runs: usize,
    }

    impl Segmenter for Scripted {
        fn segment(&mut self, _frame: &I420Frame) -> Result<Mask, SegmentError> {
            let answer = self.answers.get(self.runs).cloned().unwrap_or(Ok(0));
            self.runs += 1;
            answer.map(|alpha| Mask::filled(4, 2, alpha).expect("valid mask"))
        }
    }

    fn cadence(answers: Vec<Result<u8, SegmentError>>) -> MaskCadence<Scripted> {
        MaskCadence::new(Scripted { answers, runs: 0 })
    }

    fn frame(brightness: u8, at_us: u64) -> I420Frame {
        let luma = vec![brightness; 32 * 18];
        let chroma = vec![128; 16 * 9];
        I420Frame::from_planes(32, 18, &luma, &chroma, &chroma, at_us).expect("valid frame")
    }

    fn alpha(mask: Option<&Mask>) -> u8 {
        mask.and_then(|m| m.alpha().first().copied())
            .expect("a mask")
    }

    #[test]
    fn the_first_frame_is_segmented_and_a_still_picture_is_not_again() {
        let mut cadence = cadence(vec![Ok(200)]);
        assert_eq!(alpha(cadence.mask_for(&frame(50, 0)).expect("runs")), 200);
        for second in 1..5 {
            let mask = cadence
                .mask_for(&frame(50, second * 1_000_000))
                .expect("kept");
            assert_eq!(alpha(mask), 200);
        }
        assert_eq!(cadence.segmenter.runs, 1);
    }

    #[test]
    fn a_moving_picture_is_segmented_at_most_fifteen_times_a_second() {
        let mut cadence = cadence(Vec::new());
        // 30 frames a second for one second, each brighter than the last.
        for n in 0..30u8 {
            let at = u64::from(n) * 33_333;
            cadence.mask_for(&frame(n * 8, at)).expect("runs");
        }
        assert!(
            cadence.segmenter.runs <= 15,
            "{} runs",
            cadence.segmenter.runs
        );
        assert!(
            cadence.segmenter.runs >= 14,
            "{} runs",
            cadence.segmenter.runs
        );
    }

    #[test]
    fn a_new_mask_moves_the_kept_one_only_part_of_the_way() {
        let mut cadence = cadence(vec![Ok(0), Ok(250)]);
        cadence.mask_for(&frame(0, 0)).expect("first");
        let mask = cadence
            .mask_for(&frame(200, MIN_INTERVAL_US))
            .expect("second");
        assert_eq!(alpha(mask), 150);
    }

    #[test]
    fn a_failed_run_keeps_the_last_mask() {
        let failure = SegmentError {
            reason: "model gave up".to_owned(),
        };
        let mut cadence = cadence(vec![Ok(255), Err(failure.clone())]);
        cadence.mask_for(&frame(0, 0)).expect("first");
        assert_eq!(cadence.mask_for(&frame(200, MIN_INTERVAL_US)), Err(failure));
        let kept = cadence
            .mask_for(&frame(200, MIN_INTERVAL_US + 1))
            .expect("kept");
        assert_eq!(alpha(kept), 255);
    }

    #[test]
    fn a_failure_before_any_mask_leaves_nothing_to_composite() {
        let failure = SegmentError {
            reason: "no model".to_owned(),
        };
        let mut cadence = cadence(vec![Err(failure)]);
        assert!(cadence.mask_for(&frame(0, 0)).is_err());
        assert_eq!(cadence.mask_for(&frame(0, 1)), Ok(None));
    }
}
