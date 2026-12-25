//! Softens skin in the camera's picture (backlog B20).
//!
//! Each shade is taken towards the average around it, but only where the two are close, as in
//! the texture of skin. Eyes, hair and the edges of a face stand out by more and are left as
//! they are. Only colours that skin has are touched, told by the picture's colour planes,
//! where all skin lies close together however light or dark it is. No shade is made lighter
//! or darker over an area, and nothing changes shape.
//!
//! The averages are made at half size, which takes a quarter of the work and looks the same.

use photon_types::I420Frame;

/// The area averaged reaches this part of the picture's height in each direction, counted in
/// shades of the half-size picture: three of them at 720 lines.
const REACH: usize = 220;
/// How much of a small difference is taken away, of 255.
const SMOOTHED: u8 = 180;
/// Differences up to this many shades are the texture of skin.
const TEXTURE: u8 = 10;
/// Differences from this many shades on are features, and kept.
const FEATURE: u8 = 26;
/// Where skin lies in the U and V planes: the middle, how far all of it counts, and how far
/// none of it does any more.
const SKIN_U: (u8, u8, u8) = (108, 14, 24);
const SKIN_V: (u8, u8, u8) = (152, 13, 22);

/// A weight, 0 to 255, for each byte.
type Weights = [u8; 256];

/// The softening of one camera, with the memory it reuses from picture to picture.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SoftFocus {
    /// How much of a difference is taken away, by its size.
    smoothed: Weights,
    skin_u: Weights,
    skin_v: Weights,
    /// The picture's shades at half size, then averaged over the area around each.
    small: Vec<u8>,
    averages: Vec<u8>,
    sums: Vec<u32>,
}

impl Default for SoftFocus {
    fn default() -> Self {
        let near = |(middle, all, none): (u8, u8, u8)| {
            weights(|value| !ramp(value.abs_diff(middle), all, none))
        };
        Self {
            smoothed: weights(|difference| {
                scaled(SMOOTHED, !ramp(difference, TEXTURE, FEATURE))
            }),
            skin_u: near(SKIN_U),
            skin_v: near(SKIN_V),
            small: Vec::new(),
            averages: Vec::new(),
            sums: Vec::new(),
        }
    }
}

impl SoftFocus {
    /// Soften the skin in `frame` in place.
    pub fn apply(&mut self, frame: &mut I420Frame) {
        let size = |side: u32| usize::try_from(side).unwrap_or_default();
        let (width, height) = (size(frame.width()), size(frame.height()));
        let (y_stride, uv_stride) = (frame.y_stride(), frame.uv_stride());
        if width < 2 || height < 2 {
            return;
        }
        let small_width = width.div_ceil(2);
        self.shrink(frame.y(), y_stride, width);
        let reach = (height / REACH).max(1);
        average_rows(&mut self.small, small_width, reach, &mut self.sums);
        average_columns(
            &self.small,
            &mut self.averages,
            small_width,
            reach,
            &mut self.sums,
        );
        let (y, u, v) = frame.planes_mut();
        let rows = y
            .chunks_mut(y_stride.saturating_mul(2))
            .zip(u.chunks(uv_stride).zip(v.chunks(uv_stride)))
            .zip(self.averages.chunks(small_width));
        for ((pair, (u, v)), averages) in rows {
            let (top, bottom) = pair.split_at_mut(y_stride.min(pair.len()));
            for row in std::iter::once(top).chain(std::iter::once(bottom)) {
                let shades = row.get_mut(..width).unwrap_or_default().chunks_mut(2);
                for ((shades, average), (u, v)) in shades.zip(averages).zip(u.iter().zip(v)) {
                    let skin = scaled(of(&self.skin_u, *u), of(&self.skin_v, *v));
                    if skin == 0 {
                        continue;
                    }
                    for shade in shades {
                        *shade = self.softened(*shade, *average, skin);
                    }
                }
            }
        }
    }

    /// `shade` taken towards the `average` around it, by how much its place is `skin`.
    fn softened(&self, shade: u8, average: u8, skin: u8) -> u8 {
        let difference = shade.abs_diff(average);
        let taken = scaled(difference, scaled(of(&self.smoothed, difference), skin));
        if shade > average {
            shade.saturating_sub(taken)
        } else {
            shade.saturating_add(taken)
        }
    }

    /// Fill `small` with `y` at half size, each shade the average of up to four.
    fn shrink(&mut self, y: &[u8], stride: usize, width: usize) {
        self.small.clear();
        for pair in y.chunks(stride.saturating_mul(2)) {
            let (top, bottom) = pair.split_at(stride.min(pair.len()));
            // The last row of a picture of odd height stands in for the one missing below it.
            let bottom = if bottom.is_empty() { top } else { bottom };
            let shades = |row| <[u8]>::get(row, ..width).unwrap_or(row).chunks(2);
            let pairs = shades(top).zip(shades(bottom));
            self.small.extend(pairs.map(|(top, bottom)| {
                let sum = in_pair(top).saturating_add(in_pair(bottom));
                u8::try_from(sum.saturating_add(2) / 4).unwrap_or(u8::MAX)
            }));
        }
    }
}

/// Give each shade in `shades`, rows of `width`, the average of those up to `reach` before
/// and after it in its row.
fn average_rows(shades: &mut [u8], width: usize, reach: usize, sums: &mut Vec<u32>) {
    for row in shades.chunks_mut(width) {
        // The sum of all before each place, so any stretch is one subtraction.
        sums.clear();
        sums.push(0);
        let mut sum = 0_u32;
        for shade in row.iter() {
            sum = sum.saturating_add(u32::from(*shade));
            sums.push(sum);
        }
        let across = reach.saturating_mul(2).saturating_add(1);
        // Away from the ends every stretch is as long, so one share serves them all.
        let whole = share_of(across);
        let stretches = sums.iter().zip(sums.iter().skip(across));
        for (shade, (before, up_to)) in row.iter_mut().skip(reach).zip(stretches) {
            *shade = shared(up_to.saturating_sub(*before), whole);
        }
        for at in (0..reach).chain(width.saturating_sub(reach)..width) {
            let from = at.saturating_sub(reach);
            let to = at.saturating_add(reach).saturating_add(1).min(width);
            if let (Some(before), Some(up_to), Some(shade)) =
                (sums.get(from), sums.get(to), row.get_mut(at))
            {
                let share = share_of(to.saturating_sub(from));
                *shade = shared(up_to.saturating_sub(*before), share);
            }
        }
    }
}

/// Fill `averages` with the average, for each of `shades`, of those up to `reach` above and
/// below it.
fn average_columns(
    shades: &[u8],
    averages: &mut Vec<u8>,
    width: usize,
    reach: usize,
    sums: &mut Vec<u32>,
) {
    averages.clear();
    // The sum down each column of the rows within reach of the one being averaged.
    sums.clear();
    sums.resize(width, 0);
    let mut within = 0_usize;
    for row in shades.chunks(width).take(reach) {
        within = within.saturating_add(1);
        add(sums, row);
    }
    let mut coming = shades.chunks(width).skip(reach);
    let mut leaving = shades.chunks(width);
    for at in 0..shades.len().div_ceil(width) {
        if let Some(row) = coming.next() {
            within = within.saturating_add(1);
            add(sums, row);
        }
        if at > reach
            && let Some(row) = leaving.next()
        {
            within = within.saturating_sub(1);
            for (sum, shade) in sums.iter_mut().zip(row) {
                *sum = sum.saturating_sub(u32::from(*shade));
            }
        }
        let share = share_of(within);
        averages.extend(sums.iter().map(|sum| shared(*sum, share)));
    }
}

fn add(sums: &mut [u32], row: &[u8]) {
    for (sum, shade) in sums.iter_mut().zip(row) {
        *sum = sum.saturating_add(u32::from(*shade));
    }
}

/// The two shades of `pair` together; one alone, at the end of an odd row, counts twice.
fn in_pair(pair: &[u8]) -> u16 {
    match pair {
        [left, right] => u16::from(*left).saturating_add(u16::from(*right)),
        [alone] => u16::from(*alone).saturating_mul(2),
        _ => 0,
    }
}

/// What a sum of `count` shades is multiplied by, of 65536, to average them. A
/// multiplication takes a fraction of a division's time, and there is one for each shade.
fn share_of(count: usize) -> u32 {
    let count = u32::try_from(count).unwrap_or(u32::MAX);
    65_536_u32.checked_div(count).unwrap_or_default()
}

/// The average that `sum` and the [`share_of`] its count come to, rounded.
fn shared(sum: u32, share: u32) -> u8 {
    // A shade under a whole number is one short of it only by the share's own rounding.
    let mean = sum.saturating_mul(share).saturating_add(33_000) >> 16;
    u8::try_from(mean).unwrap_or(u8::MAX)
}

/// 0 up to `from`, 255 from `to` on, and evenly between them.
fn ramp(value: u8, from: u8, to: u8) -> u8 {
    let along = u16::from(value.saturating_sub(from)).saturating_mul(255);
    let share = along.checked_div(u16::from(to.saturating_sub(from)));
    u8::try_from(share.unwrap_or(255)).unwrap_or(u8::MAX)
}

/// `value` times `weight` of 255, rounded.
fn scaled(value: u8, weight: u8) -> u8 {
    let product = u16::from(value).saturating_mul(u16::from(weight));
    u8::try_from(product.saturating_add(127) / 255).unwrap_or(u8::MAX)
}

fn weights(weight: impl Fn(u8) -> u8) -> Weights {
    let mut weights = [0; 256];
    for (value, to) in (0..=u8::MAX).zip(weights.iter_mut()) {
        *to = weight(value);
    }
    weights
}

fn of(weights: &Weights, value: u8) -> u8 {
    weights.get(usize::from(value)).copied().unwrap_or_default()
}

#[cfg(test)]
#[allow(
    clippy::arithmetic_side_effects,
    clippy::indexing_slicing,
    clippy::unwrap_used,
    reason = "a test that panics is a failing test"
)]
mod tests {
    use super::*;

    const WIDTH: usize = 96;
    const HEIGHT: usize = 64;
    const SKIN: (u8, u8) = (108, 152);

    /// A picture of one colour, `shade` giving each place's brightness.
    fn picture(colour: (u8, u8), shade: impl Fn(usize, usize) -> u8) -> I420Frame {
        let y: Vec<u8> = (0..WIDTH * HEIGHT)
            .map(|at| shade(at % WIDTH, at / WIDTH))
            .collect();
        let chroma = |value| [value; WIDTH * HEIGHT / 4];
        let (u, v) = (chroma(colour.0), chroma(colour.1));
        I420Frame::from_planes(96, 64, &y, &u, &v, 0).unwrap()
    }

    fn softened(mut frame: I420Frame) -> I420Frame {
        SoftFocus::default().apply(&mut frame);
        frame
    }

    /// How far the shades of `frame` are from `middle`, together.
    fn roughness(frame: &I420Frame, middle: u8) -> u32 {
        let away = |shade: &u8| u32::from(shade.abs_diff(middle));
        frame.y().iter().map(away).sum()
    }

    /// Fine texture, six shades up and down.
    fn texture(x: usize, y: usize) -> u8 {
        if (x / 2 + y / 2).is_multiple_of(2) { 114 } else { 126 }
    }

    #[test]
    fn the_texture_of_skin_is_smoothed_and_not_taken_away() {
        let before = picture(SKIN, texture);
        let rough = roughness(&before, 120);
        let after = softened(before);
        let left = roughness(&after, 120);
        assert!(left * 2 < rough, "{left} of {rough}");
        assert!(left * 10 > rough, "skin keeps some texture: {left} of {rough}");
        assert_eq!((after.u()[0], after.v()[0]), SKIN, "colours are left alone");
    }

    #[test]
    fn dark_and_light_skin_are_smoothed_alike() {
        let smoothed = |base: u8| {
            let after = softened(picture(SKIN, |x, y| base + (texture(x, y) - 114)));
            roughness(&after, base + 6)
        };
        assert_eq!(smoothed(40), smoothed(190));
    }

    #[test]
    fn what_is_not_the_colour_of_skin_is_left_as_it_was() {
        for colour in [(128, 128), (170, 90), (90, 100)] {
            let before = picture(colour, texture);
            let after = softened(before.clone());
            assert_eq!(after.y(), before.y(), "{colour:?}");
        }
    }

    #[test]
    fn an_edge_stays_as_sharp_as_it_was() {
        let before = picture(SKIN, |x, _| if x < WIDTH / 2 { 60 } else { 160 });
        let after = softened(before.clone());
        assert_eq!(after.y(), before.y());
    }

    #[test]
    fn an_even_picture_does_not_change() {
        let before = picture(SKIN, |_, _| 120);
        assert_eq!(softened(before.clone()).y(), before.y());
    }

    #[test]
    fn odd_sizes_and_padded_rows_are_read_right() {
        // 5 by 3 in rows of 8, chroma 3 by 2 in rows of 4; the padding is white.
        let mut data = vec![255; 8 * 3 + 4 * 2 * 2];
        for row in 0..3 {
            for x in 0..5 {
                data[row * 8 + x] = if x % 2 == 0 { 114 } else { 126 };
            }
        }
        for row in 0..2 {
            for x in 0..3 {
                data[24 + row * 4 + x] = SKIN.0;
                data[32 + row * 4 + x] = SKIN.1;
            }
        }
        let after = softened(I420Frame::from_padded(5, 3, data, 8, 4, 0).unwrap());
        for row in after.y().chunks(8) {
            assert!(row[..5].iter().all(|shade| (114..=126).contains(shade)));
            assert_eq!(row[5..], [255; 3], "the padding is not part of the picture");
        }
        assert!(roughness(&after, 120) < 9 * 135 + 15 * 6);
    }

    #[test]
    fn a_picture_too_small_to_average_is_left_alone() {
        let before = I420Frame::from_planes(1, 1, &[120], &[108], &[152], 0).unwrap();
        assert_eq!(softened(before.clone()).y(), before.y());
    }

    #[test]
    fn the_averages_take_in_the_edges_without_reading_past_them() {
        let mut row = vec![10, 20, 30, 40];
        average_rows(&mut row, 4, 1, &mut Vec::new());
        assert_eq!(row, [15, 20, 30, 35]);
        let mut down = Vec::new();
        average_columns(&[10, 20, 30, 40], &mut down, 1, 1, &mut Vec::new());
        assert_eq!(down, [15, 20, 30, 35]);
    }
}
