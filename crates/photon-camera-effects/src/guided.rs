//! Stretching a small mask to the frame along the frame's own edges.
//!
//! A segmenter's mask is coarse: stretched as it is, the person's outline is a soft blur
//! that cuts through hair and shoulders. The fast guided filter (He and Sun, 2015) fits,
//! in each small window of the mask, the mask as a straight-line function of the frame's
//! brightness there, then applies those lines at full size: where the frame has an edge the
//! outline follows it, and where it has none the mask stays smooth. All the fitting happens
//! at the mask's size, so the full-size cost is one multiply-add a pixel.

use crate::grid::{Grid, Plane, Resampler, Taps, byte};
use crate::mask::Mask;

/// Mask pixels each way that one fit looks at.
const RADIUS: usize = 2;

/// How much brightness must vary in a window before the fit trusts it as an edge: smaller
/// follows fainter edges, and more noise. Brightness and mask both run 0..=1 here.
const EPSILON: f32 = 1e-3;

/// The mask at full size, one byte per luma pixel (255 = the person), written into `out`.
pub fn full_size_alpha(mask: &Mask, luma: Plane<'_>, out: &mut Vec<u8>) {
    let (width, height) = (mask.width(), mask.height());
    let wanted = Plane {
        bytes: mask.alpha(),
        width,
        height,
        stride: width,
    };
    let guide = Grid::area(luma, width, height).map(|v| v / 255.0);
    let wanted = Grid::area(wanted, width, height).map(|v| v / 255.0);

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
    let slope = slope.box_blur(RADIUS);
    let offset = offset.box_blur(RADIUS);

    let across = Taps::stretch(luma.width, width);
    let down = Taps::stretch(luma.height, height);
    let mut slopes = Resampler::new(across.clone(), down.clone());
    let mut offsets = Resampler::new(across, down);
    out.clear();
    out.reserve(luma.width.saturating_mul(luma.height));
    for y in 0..luma.height {
        let slope_row = slopes.row(y, width, |x, y| slope.at(x, y));
        let offset_row = offsets.row(y, width, |x, y| offset.at(x, y));
        let brightness = luma
            .bytes
            .get(y.saturating_mul(luma.stride)..)
            .unwrap_or_default();
        out.extend(
            slope_row
                .iter()
                .zip(offset_row)
                .zip(brightness)
                .map(|((&s, &o), &b)| byte(s * f32::from(b) + o * 255.0)),
        );
    }
    // Only a malformed plane runs short; say it is the person, so nothing is painted over.
    out.resize(luma.width.saturating_mul(luma.height), 255);
}

#[cfg(test)]
#[allow(
    clippy::expect_used,
    clippy::arithmetic_side_effects,
    reason = "tests build fixed frames and fail loudly"
)]
mod tests {
    use super::full_size_alpha;
    use crate::grid::Plane;
    use crate::mask::Mask;

    fn luma(bytes: &[u8], width: usize) -> Plane<'_> {
        Plane {
            bytes,
            width,
            height: bytes.len() / width,
            stride: width,
        }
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
