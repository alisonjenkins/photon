//! Finding the person, and how often to ask (spec 020 T071).
//!
//! A [`Segmenter`] runs a model over a frame and says where the person is. It is the costly
//! part, so [`MaskCadence`] runs it at most 15 times a second, not at all while the picture
//! holds still, and blends each new mask into the last so the outline does not flicker. The
//! compositor runs every frame with whatever mask the cadence last kept.

use std::fmt;

use photon_types::media::I420Frame;

use crate::grid::{Grid, Plane, byte, real};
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

/// How sure, out of 255, the model must be that a pixel is the person before any of it is
/// shown, and from where all of it is. A pixel it cannot decide on is more often the room
/// than the person, and showing a third of the room is worse than losing a wisp of hair.
const SHOWN_FROM: f32 = 128.0;
const SHOWN_WHOLE_FROM: f32 = 217.0;

/// The mean change in a tiny thumbnail's brightness, out of 255, below which the picture is
/// still and the model is not run again.
const STILL_BELOW: f32 = 1.5;

/// The change in any one part of the thumbnail that counts as movement however still the
/// rest is: a person who leans aside changes only the few parts they leave.
const PART_STILL_BELOW: f32 = 6.0;

/// The mean change a run makes to the kept mask, out of 255, below which it has settled.
/// Until then the model runs on, even if the picture holds still: each run moves the mask
/// only part of the way, so stopping early would leave where the person was uncovered.
const SETTLED_BELOW: f32 = 0.5;

/// Thumbnail size the stillness check compares.
const THUMB: (usize, usize) = (16, 9);

/// Runs a [`Segmenter`] only as often as it is worth, and keeps a steady mask.
#[derive(Debug)]
pub struct MaskCadence<S> {
    segmenter: S,
    /// Whether people behind the nearest one are kept too.
    everyone: bool,
    kept: Option<Mask>,
    /// Whether the last run hardly changed `kept`.
    settled: bool,
    last_run_us: Option<u64>,
    thumbnail: Option<Grid>,
}

impl<S: Segmenter> MaskCadence<S> {
    pub const fn new(segmenter: S) -> Self {
        Self {
            segmenter,
            everyone: false,
            kept: None,
            settled: true,
            last_run_us: None,
            thumbnail: None,
        }
    }

    /// Keep everyone the segmenter finds, rather than the nearest person and anyone about as
    /// large beside them.
    #[must_use]
    pub const fn keeping_everyone(mut self, everyone: bool) -> Self {
        self.everyone = everyone;
        self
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
            // Decided before blending: the other way round, a person who moves is only 60%
            // there after one run, and would be taken for doubtful and appear late.
            let fresh = decided(self.segmenter.segment(frame)?);
            let fresh = if self.everyone {
                fresh
            } else {
                fresh.nearest()
            };
            let blended = match &self.kept {
                Some(kept) => blend(kept, fresh),
                None => fresh,
            };
            self.settled = self
                .kept
                .as_ref()
                .is_none_or(|kept| mean_change(kept, &blended) < SETTLED_BELOW);
            self.kept = Some(blended);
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
            (Some(_), Some(kept)) => !self.settled || moved(kept, thumbnail),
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

/// Whether two thumbnails differ by [`STILL_BELOW`] on average, or by [`PART_STILL_BELOW`]
/// anywhere.
fn moved(before: &Grid, now: &Grid) -> bool {
    let change = before.zip(now, |a, b| (a - b).abs());
    change.mean() >= STILL_BELOW || change.values().iter().any(|&v| v >= PART_STILL_BELOW)
}

/// The mean change from `before` to `now`, two masks of one size, out of 255.
fn mean_change(before: &Mask, now: &Mask) -> f32 {
    let pairs = before.alpha().iter().zip(now.alpha());
    let total: f32 = pairs.map(|(&a, &b)| f32::from(a.abs_diff(b))).sum();
    total / real(now.alpha().len().max(1))
}

/// `mask` with what the model doubts taken for the room, and what it is fairly sure of for
/// the person, with a smooth step between so that the outline stays soft.
fn decided(mask: Mask) -> Mask {
    let alpha = mask.alpha().iter().map(|&sure| {
        let along = (f32::from(sure) - SHOWN_FROM) / (SHOWN_WHOLE_FROM - SHOWN_FROM);
        let along = along.clamp(0.0, 1.0);
        byte(along * along * (3.0 - 2.0 * along) * 255.0)
    });
    Mask::from_parts(mask.width(), mask.height(), alpha.collect()).unwrap_or(mask)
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
            byte((new - old) * NEW_WEIGHT + old)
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
    use photon_types::media::I420Frame;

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
        let mut cadence = cadence(vec![Ok(255)]);
        assert_eq!(alpha(cadence.mask_for(&frame(50, 0)).expect("runs")), 255);
        for second in 1..5 {
            let mask = cadence
                .mask_for(&frame(50, second * 1_000_000))
                .expect("kept");
            assert_eq!(alpha(mask), 255);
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
        assert_eq!(alpha(mask), 153);
    }

    /// The room must not show faintly through wherever the model is in two minds.
    #[test]
    fn what_the_model_doubts_is_not_shown() {
        for (sure, shown) in [(0, 0), (77, 0), (128, 0), (217, 255), (255, 255)] {
            let mut cadence = cadence(vec![Ok(sure)]);
            let mask = cadence.mask_for(&frame(50, 0)).expect("runs");
            assert_eq!(alpha(mask), shown, "{sure} sure");
        }
    }

    /// The person leaves, and the picture then holds still.
    #[test]
    fn a_mask_settles_after_the_picture_stops_moving() {
        let mut cadence = cadence(vec![Ok(255), Ok(0)]);
        cadence.mask_for(&frame(0, 0)).expect("first");
        for run in 1..=20 {
            cadence
                .mask_for(&frame(200, run * MIN_INTERVAL_US))
                .expect("runs");
        }
        assert_eq!(alpha(cadence.kept.as_ref()), 0);
        let runs = cadence.segmenter.runs;
        assert!(runs < 12, "{runs} runs: it stops once settled");
    }

    /// One part of sixteen by nine changes a lot; the mean barely moves.
    #[test]
    fn movement_in_one_part_of_the_picture_is_movement() {
        let mut cadence = cadence(vec![Ok(255), Ok(0)]);
        cadence.mask_for(&frame(100, 0)).expect("first");
        let mut luma = vec![100; 32 * 18];
        for pixel in luma.iter_mut().take(2) {
            *pixel = 160;
        }
        let chroma = vec![128; 16 * 9];
        let moved = I420Frame::from_planes(32, 18, &luma, &chroma, &chroma, MIN_INTERVAL_US)
            .expect("valid frame");
        cadence.mask_for(&moved).expect("runs");
        assert_eq!(cadence.segmenter.runs, 2);
    }

    /// Finds a person across eight pixels and another across one.
    struct Two;

    impl Segmenter for Two {
        fn segment(&mut self, _frame: &I420Frame) -> Result<Mask, SegmentError> {
            let alpha = [255, 0, 255, 255, 255, 255, 255, 255, 255, 255].to_vec();
            Ok(Mask::new(10, 1, alpha).expect("valid mask"))
        }
    }

    #[test]
    fn someone_behind_is_shown_only_when_everyone_is_kept() {
        for (everyone, shown) in [(false, 0), (true, 255)] {
            let mut cadence = MaskCadence::new(Two).keeping_everyone(everyone);
            let mask = cadence.mask_for(&frame(50, 0)).expect("runs");
            assert_eq!(alpha(mask), shown);
        }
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
