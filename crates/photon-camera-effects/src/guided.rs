//! Stretching a small mask to the frame along the frame's own edges.
//!
//! A segmenter's mask is coarse: stretched as it is, the person's outline is a soft blur
//! that cuts through hair and shoulders. The fast guided filter (He and Sun, 2015) fits,
//! in each small window of the mask, the mask as a straight-line function of the frame's
//! brightness there, then applies those lines at full size: where the frame has an edge the
//! outline follows it, and where it has none the mask stays smooth. All the fitting happens
//! at the mask's size, so the full-size cost is one multiply-add a pixel, and only near the
//! outline: elsewhere the lines are flat, and whole runs of pixels are known to be the
//! person or not without working any out.

use std::ops::Range;

use crate::grid::{Grid, Plane, Taps, byte, lerp};
use crate::mask::Mask;

/// Mask pixels each way that one fit looks at.
const RADIUS: usize = 2;

/// How much brightness must vary in a window before the fit trusts it as an edge: smaller
/// follows fainter edges, and more noise. Brightness and mask both run 0..=1 here.
const EPSILON: f32 = 1e-3;

/// The lines fitted to `mask`, at its own size: the slope and the offset of each.
fn fit(mask: &Mask, luma: Plane<'_>) -> (Grid, Grid) {
    let (width, height) = (mask.width(), mask.height());
    let guide = Grid::area(luma, width, height).map(|v| v / 255.0);
    let wanted = Grid::from_bytes(width, height, mask.alpha()).map(|v| v / 255.0);

    let mean_guide = guide.box_blur(RADIUS);
    let mean_wanted = wanted.box_blur(RADIUS);
    let mean_product = guide.zip(&wanted, |g, w| g * w).box_blur(RADIUS);
    let mean_square = guide.map(|g| g * g).box_blur(RADIUS);
    let variance = mean_square.zip(&mean_guide, |square, mean| square - mean * mean);
    let covariance = mean_product.zip(
        &mean_guide.zip(&mean_wanted, |g, w| g * w),
        |product, means| product - means,
    );
    let slope = covariance.zip(&variance, |c, v| c / (v + EPSILON));
    let offset = mean_wanted.zip(&slope.zip(&mean_guide, |s, g| s * g), |w, slope_guide| {
        w - slope_guide
    });
    (slope.box_blur(RADIUS), offset.box_blur(RADIUS))
}

/// The mask at full size, one byte per luma pixel (255 = the person), written into `out`.
pub fn full_size_alpha(mask: &Mask, luma: Plane<'_>, out: &mut Vec<u8>) {
    let (slope, offset) = fit(mask, luma);
    let across = Taps::stretch(luma.width, mask.width());
    let down = Taps::stretch(luma.height, mask.height());
    let cells = cells(&across);
    let mut runs = Vec::new();
    let mut lines = Lines::default();
    let mut between = None;
    out.clear();
    out.reserve(luma.width.saturating_mul(luma.height));
    for y in 0..luma.height {
        let (top, bottom, below) = down.at(y);
        // Many rows in turn lie between the same two rows of lines.
        if between != Some((top, bottom)) {
            between = Some((top, bottom));
            let rows = [top, bottom].map(|y| (slope.row(y), offset.row(y)));
            find_runs(&cells, rows, &mut runs);
            lines.stretch(&across, &runs, rows);
        }
        let row = luma.row(y);
        let mut worked = 0usize;
        for (run, sure) in &runs {
            if let Some(sure) = sure {
                out.resize(out.len().saturating_add(run.len()), *sure);
                continue;
            }
            let from = worked;
            worked = worked.saturating_add(run.len());
            lines.alpha_into(from..worked, below, row.get(run.clone()), out);
        }
    }
    // Only a malformed plane runs short; say it is the person, so nothing is painted over.
    out.resize(luma.width.saturating_mul(luma.height), 255);
}

/// Pixels of a row, and the alpha every one of them has if that is known beforehand.
type Run = (Range<usize>, Option<u8>);

/// The lines of a target row's unsure pixels, side by side, at the two source rows that the
/// row lies between.
#[derive(Default)]
struct Lines {
    slopes: [Vec<f32>; 2],
    offsets: [Vec<f32>; 2],
}

impl Lines {
    /// Read the lines for the unsure `runs`, from `rows` as [`find_runs`] takes them.
    fn stretch(&mut self, across: &Taps, runs: &[Run], rows: [(&[f32], &[f32]); 2]) {
        let into = self.slopes.iter_mut().zip(&mut self.offsets);
        for ((slopes, offsets), (slope, offset)) in into.zip(rows) {
            slopes.clear();
            offsets.clear();
            for (run, _) in runs.iter().filter(|(_, sure)| sure.is_none()) {
                slopes.extend(across.read(run.clone(), slope));
                offsets.extend(across.read(run.clone(), offset));
            }
        }
    }

    /// Add to `out` the alpha of unsure pixels `at`, as bright as `luma`, `below` of the way
    /// from the upper source row to the lower.
    fn alpha_into(&self, at: Range<usize>, below: f32, luma: Option<&[u8]>, out: &mut Vec<u8>) {
        let [s0, s1] = self.slopes.each_ref().map(|row| row.get(at.clone()));
        let [o0, o1] = self.offsets.each_ref().map(|row| row.get(at.clone()));
        let slopes = s0.unwrap_or_default().iter().zip(s1.unwrap_or_default());
        let offsets = o0.unwrap_or_default().iter().zip(o1.unwrap_or_default());
        let lines = slopes.zip(offsets).zip(luma.unwrap_or_default());
        out.extend(lines.map(|(((&s0, &s1), (&o0, &o1)), &luma)| {
            let (slope, offset) = (lerp(s0, s1, below), lerp(o0, o1, below));
            byte(slope * f32::from(luma) + offset * 255.0)
        }));
    }
}

/// The pixels of a target row that read the same two source columns, for each such pair.
fn cells(across: &Taps) -> Vec<(Range<usize>, [usize; 2])> {
    let mut cells: Vec<(Range<usize>, [usize; 2])> = Vec::new();
    for (x, (left, right, _)) in across.iter().enumerate() {
        let end = x.saturating_add(1);
        match cells.last_mut() {
            Some((pixels, columns)) if *columns == [left, right] => pixels.end = end,
            _ => cells.push((x..end, [left, right])),
        }
    }
    cells
}

/// The runs of a target row that lies between two source rows, each a row of slopes and one
/// of offsets.
///
/// Every pixel of a cell is a blend of the lines at its four corners, so where all four give
/// the person (or none of them) at the darkest and at the brightest a pixel can be, so does
/// every pixel between.
fn find_runs(
    cells: &[(Range<usize>, [usize; 2])],
    rows: [(&[f32], &[f32]); 2],
    runs: &mut Vec<Run>,
) {
    runs.clear();
    for (pixels, columns) in cells {
        let (mut low, mut high) = (f32::MAX, f32::MIN);
        for (slope, offset) in rows {
            for &x in columns {
                let read = |row: &[f32]| row.get(x).copied().unwrap_or(f32::NAN);
                let dark = read(offset) * 255.0;
                let bright = read(slope) * 255.0 + dark;
                low = low.min(dark).min(bright);
                high = high.max(dark).max(bright);
            }
        }
        // A little inside where `byte` rounds to each end, for what the blend itself rounds.
        let sure = if high < 0.4 {
            Some(0)
        } else if low > 254.6 {
            Some(255)
        } else {
            None
        };
        match runs.last_mut() {
            Some((run, same)) if *same == sure => run.end = pixels.end,
            _ => runs.push((pixels.clone(), sure)),
        }
    }
}

#[cfg(test)]
#[allow(
    clippy::expect_used,
    clippy::arithmetic_side_effects,
    reason = "tests build fixed frames and fail loudly"
)]
mod tests {
    use super::{fit, full_size_alpha};
    use crate::grid::{Plane, Resampler, Taps, byte};
    use crate::mask::Mask;

    fn luma(bytes: &[u8], width: usize) -> Plane<'_> {
        Plane {
            bytes,
            width,
            height: bytes.len() / width,
            stride: width,
        }
    }

    /// Skipping the sure parts must not change a pixel: one line read across a whole row at
    /// a time, as if every pixel were near the outline, gives the same.
    #[test]
    fn known_runs_are_what_working_every_pixel_out_gives() {
        let (width, height) = (160, 90);
        // Busy enough that the outline has edges to follow.
        let frame: Vec<u8> = (0..width * height)
            .map(|at| u8::try_from((at * 97 + at / width * 31) % 256).unwrap_or(0))
            .collect();
        // Sure on both sides, a soft outline, and a doubtful patch.
        let alpha = (0..32 * 18).map(|at: usize| match (at % 32, at / 32) {
            (0..=3, 0..=3) => 90,
            (x, _) => u8::try_from((x.saturating_sub(13) * 64).min(255)).unwrap_or(255),
        });
        let mask = Mask::new(32, 18, alpha.collect()).expect("valid mask");
        let luma = luma(&frame, width);
        let mut found = Vec::new();
        full_size_alpha(&mask, luma, &mut found);

        let (slope, offset) = fit(&mask, luma);
        let taps = || (Taps::stretch(width, 32), Taps::stretch(height, 18));
        let ((across, down), (across_too, down_too)) = (taps(), taps());
        let mut slopes = Resampler::new(across, down);
        let mut offsets = Resampler::new(across_too, down_too);
        let mut every = Vec::new();
        for y in 0..height {
            let lines = slopes.row(y, |y| slope.row(y)).iter();
            let lines = lines.zip(offsets.row(y, |y| offset.row(y)));
            let row = lines.zip(luma.row(y));
            every.extend(row.map(|((&s, &o), &b)| byte(s * f32::from(b) + o * 255.0)));
        }
        assert!(found.contains(&0) && found.contains(&255));
        assert_eq!(found, every);
    }

    #[test]
    fn a_sure_mask_stays_sure_at_full_size() {
        let frame: Vec<u8> = (0..64u8).map(|v| v.wrapping_mul(37)).collect();
        for sure in [0, 255] {
            let mask = Mask::filled(4, 4, sure).expect("valid mask");
            let mut alpha = Vec::new();
            full_size_alpha(&mask, luma(&frame, 8), &mut alpha);
            assert_eq!(alpha, vec![sure; 64]);
        }
    }

    /// A coarse mask whose edge falls a little off the frame's edge snaps to the frame's.
    #[test]
    fn the_outline_follows_the_frames_edge() {
        // 32 x 8 frame: bright person in columns 0..13, dark wall after.
        let frame: Vec<u8> = (0..8)
            .flat_map(|_| (0..32).map(|x| if x < 13 { 220 } else { 30 }))
            .collect();
        // 8 x 2 mask, each cell 4 columns: the person's edge called at column 16.
        let mask = Mask::new(8, 2, [255, 255, 255, 255, 0, 0, 0, 0].repeat(2)).expect("valid");
        let mut alpha = Vec::new();
        full_size_alpha(&mask, luma(&frame, 32), &mut alpha);
        let row = alpha.get(32 * 4..32 * 5).expect("row 4");
        let at = |x: usize| row.get(x).copied().unwrap_or_default();
        assert!(at(12) > 200, "inside the person: {row:?}");
        assert!(
            at(13) < 128,
            "more wall than person just past the edge: {row:?}"
        );
        assert!(at(20) < 60, "the wall a little further on: {row:?}");
    }
}
