//! Pixel arithmetic the compositor shares: a byte plane to read, a grid of reals to work in,
//! and the few conversions between them that cannot be written without a cast.

use std::ops::Range;

/// A plane of bytes, `width` x `height`, its rows `stride` bytes apart.
#[derive(Debug, Clone, Copy)]
pub struct Plane<'a> {
    pub bytes: &'a [u8],
    pub width: usize,
    pub height: usize,
    pub stride: usize,
}

impl<'a> Plane<'a> {
    /// Row `y` without its padding, short or empty past the plane's end (which a
    /// well-formed plane never is).
    pub fn row(&self, y: usize) -> &'a [u8] {
        let row = self
            .bytes
            .get(y.saturating_mul(self.stride)..)
            .unwrap_or_default();
        row.get(..self.width).unwrap_or(row)
    }
}

/// How many rows of bytes a `u16` can add up without wrapping: 257 times 255 is its largest
/// value.
const ROWS_A_SUM_HOLDS: usize = 257;

/// `source` at half its size each way, rounded to bytes, into `out`: what [`Grid::area`]
/// gives, for the one size a frame's chroma always asks for. An odd last row or column
/// stands for itself.
pub fn halve_into(source: Plane<'_>, out: &mut Vec<u8>) {
    let (width, height) = (source.width.div_ceil(2), source.height.div_ceil(2));
    if !(source.width.is_multiple_of(2) && source.height.is_multiple_of(2)) {
        Grid::area(source, width, height).bytes_into(out);
        return;
    }
    out.clear();
    out.reserve(width.saturating_mul(height));
    for y in 0..height {
        let top = source.row(y.saturating_mul(2));
        let bottom = source.row(y.saturating_mul(2).saturating_add(1));
        let pairs = top.as_chunks::<2>().0.iter().zip(bottom.as_chunks::<2>().0);
        out.extend(pairs.map(|(&[a, b], &[c, d])| quarter(a, b, c, d)));
    }
}

/// The mean of four bytes, rounded to nearest, halves up.
#[allow(
    clippy::as_conversions,
    clippy::cast_possible_truncation,
    reason = "the mean of four bytes is a byte"
)]
const fn quarter(a: u8, b: u8, c: u8, d: u8) -> u8 {
    // At most 4 * 255 + 2, so nothing wraps.
    let sum = (a as u16)
        .wrapping_add(b as u16)
        .wrapping_add(c as u16)
        .wrapping_add(d as u16);
    (sum.wrapping_add(2) >> 2) as u8
}

/// Reals in a `width` x `height` grid, row by row. Pixel `(x, y)` covers `x..x + 1`, so its
/// centre is at `x + 0.5`.
#[derive(Debug, Clone, PartialEq)]
pub struct Grid {
    width: usize,
    height: usize,
    values: Vec<f32>,
}

impl Grid {
    /// A grid whose every value `f` gives.
    pub fn from_fn(width: usize, height: usize, mut f: impl FnMut(usize, usize) -> f32) -> Self {
        let mut values = Vec::with_capacity(width.saturating_mul(height));
        for y in 0..height {
            for x in 0..width {
                values.push(f(x, y));
            }
        }
        Self {
            width,
            height,
            values,
        }
    }

    /// A grid of whole numbers, one byte each, row by row.
    pub fn from_bytes(width: usize, height: usize, bytes: &[u8]) -> Self {
        Self {
            width,
            height,
            values: bytes.iter().copied().map(f32::from).collect(),
        }
    }

    /// `source` shrunk (or grown) to `width` x `height`, each value the mean of the source
    /// pixels it covers, so that nothing aliases.
    pub fn area(source: Plane<'_>, width: usize, height: usize) -> Self {
        // Each cell's columns, as the run of source pixels it takes from a row in turn.
        let columns: Vec<Range<usize>> =
            (0..width).map(|at| span(at, width, source.width)).collect();
        let mut values = Vec::with_capacity(width.saturating_mul(height));
        let mut totals = vec![0u32; width];
        let mut sums = vec![0u16; source.width];
        for at in 0..height {
            let mut rows = span(at, height, source.height);
            let row_count = rows.len();
            totals.fill(0);
            // Whole rows are added up first, column by column, which the compiler vectorises;
            // then each cell adds up its few columns.
            while !rows.is_empty() {
                sums.fill(0);
                for y in rows.by_ref().take(ROWS_A_SUM_HOLDS) {
                    for (sum, &pixel) in sums.iter_mut().zip(source.row(y)) {
                        *sum = sum.wrapping_add(u16::from(pixel));
                    }
                }
                for (total, columns) in totals.iter_mut().zip(&columns) {
                    let sums = sums.get(columns.clone()).unwrap_or_default();
                    let sum: u32 = sums.iter().map(|&sum| u32::from(sum)).sum();
                    *total = total.saturating_add(sum);
                }
            }
            for (&total, columns) in totals.iter().zip(&columns) {
                let count = row_count.saturating_mul(columns.len());
                values.push(if count > 0 {
                    real(usize::try_from(total).unwrap_or(0)) / real(count)
                } else {
                    0.0
                });
            }
        }
        Self {
            width,
            height,
            values,
        }
    }

    /// The values rounded to bytes, row by row, into `out`.
    pub fn bytes_into(&self, out: &mut Vec<u8>) {
        out.clear();
        out.extend(self.values.iter().map(|&v| byte(v)));
    }

    /// Row `y`, empty past the grid's end.
    pub fn row(&self, y: usize) -> &[f32] {
        let start = y.saturating_mul(self.width);
        self.values
            .get(start..start.saturating_add(self.width))
            .unwrap_or_default()
    }

    /// The value at a pixel, the nearest edge standing in past the grid's border.
    pub fn at(&self, x: usize, y: usize) -> f32 {
        let x = x.min(self.width.saturating_sub(1));
        let y = y.min(self.height.saturating_sub(1));
        let at = y.saturating_mul(self.width).saturating_add(x);
        self.values.get(at).copied().unwrap_or(0.0)
    }

    /// Every value, row by row.
    pub fn values(&self) -> &[f32] {
        &self.values
    }

    /// The mean of every value, 0 for an empty grid.
    pub fn mean(&self) -> f32 {
        let sum: f32 = self.values.iter().sum();
        if self.values.is_empty() {
            0.0
        } else {
            sum / real(self.values.len())
        }
    }

    /// Each value changed on its own.
    pub fn map(&self, f: impl Fn(f32) -> f32) -> Self {
        Self {
            width: self.width,
            height: self.height,
            values: self.values.iter().map(|&v| f(v)).collect(),
        }
    }

    /// Two grids of one size combined value by value.
    pub fn zip(&self, other: &Self, f: impl Fn(f32, f32) -> f32) -> Self {
        Self {
            width: self.width,
            height: self.height,
            values: self
                .values
                .iter()
                .zip(&other.values)
                .map(|(&a, &b)| f(a, b))
                .collect(),
        }
    }

    /// The mean of each pixel's square neighbourhood, `radius` pixels each way, the window
    /// shrinking at the border rather than reaching past it.
    pub fn box_blur(&self, radius: usize) -> Self {
        let (width, height) = (self.width, self.height);
        let stride = width.max(1);
        let mut across = Vec::with_capacity(width.saturating_mul(height));
        for row in self.values.chunks(stride) {
            box_row(row, radius, &mut across);
        }
        // The same down each column, a whole row of running sums at a time.
        let mut values = vec![0.0; across.len()];
        let mut sums = vec![0.0f32; width];
        let row_of = |y: usize| across.chunks(stride).nth(y).unwrap_or_default();
        let (mut low, mut high) = (0, 0);
        for (y, out) in values.chunks_mut(stride).enumerate() {
            let (want_low, want_high) = window(y, radius, height);
            while high < want_high {
                sums.iter_mut()
                    .zip(row_of(high))
                    .for_each(|(sum, &v)| *sum += v);
                high = high.saturating_add(1);
            }
            while low < want_low {
                sums.iter_mut()
                    .zip(row_of(low))
                    .for_each(|(sum, &v)| *sum -= v);
                low = low.saturating_add(1);
            }
            let count = real(high.saturating_sub(low));
            out.iter_mut()
                .zip(&sums)
                .for_each(|(out, &sum)| *out = sum / count);
        }
        Self {
            width,
            height,
            values,
        }
    }
}

/// The window `radius` each way of `at`, along an axis `len` long: it covers `low..high`.
fn window(at: usize, radius: usize, len: usize) -> (usize, usize) {
    let low = at.saturating_sub(radius);
    let high = at
        .saturating_add(radius)
        .saturating_add(1)
        .min(len)
        .max(low.saturating_add(1));
    (low, high)
}

/// The mean of the window `radius` each way of every value of `row`, added to `out`.
fn box_row(row: &[f32], radius: usize, out: &mut Vec<f32>) {
    let edge = |at: usize| {
        let (low, high) = window(at, radius, row.len());
        let values = row.get(low..high).unwrap_or_default();
        values.iter().sum::<f32>() / real(values.len().max(1))
    };
    let size = radius.saturating_mul(2).saturating_add(1);
    // How many windows fit whole.
    let whole = row.len().saturating_add(1).saturating_sub(size);
    if whole == 0 {
        out.extend((0..row.len()).map(edge));
        return;
    }
    out.extend((0..radius).map(edge));
    let start = out.len();
    out.resize(start.saturating_add(whole), 0.0);
    let sums = out.get_mut(start..).unwrap_or_default();
    // The row added to itself once per window pixel, each time one pixel further along. For
    // the few pixels a window has, that beats a running sum: the compiler vectorises it, and
    // a running sum has to finish each addition before the next.
    for offset in 0..size {
        let shifted = row.get(offset..).unwrap_or_default();
        for (sum, &value) in sums.iter_mut().zip(shifted) {
            *sum += value;
        }
    }
    let count = real(size);
    for sum in sums.iter_mut() {
        *sum /= count;
    }
    out.extend((radius.saturating_add(whole)..row.len()).map(edge));
}

/// The source pixels cell `at` of `cells` covers, along an axis `len` pixels long: at least
/// one, so a grid larger than its source repeats pixels rather than reading none.
fn span(at: usize, cells: usize, len: usize) -> Range<usize> {
    let start = at.saturating_mul(len).checked_div(cells).unwrap_or(0);
    let end = at
        .saturating_add(1)
        .saturating_mul(len)
        .checked_div(cells)
        .unwrap_or(0)
        .max(start.saturating_add(1))
        .min(len);
    start.min(len.saturating_sub(1))..end
}

/// Where each pixel along one axis of a target reads from along a source's: the two source
/// pixels either side of it, and how far it is from the first.
#[derive(Debug, Clone)]
pub struct Taps(Vec<(usize, usize, f32)>);

impl Taps {
    /// `target` pixels whose centres `map` places along a source `source` pixels long.
    pub fn new(target: usize, source: usize, map: impl Fn(f32) -> f32) -> Self {
        Self(
            (0..target)
                .map(|at| taps(map(real(at) + 0.5), source))
                .collect(),
        )
    }

    /// `target` pixels spread evenly over a source `source` pixels long.
    pub fn stretch(target: usize, source: usize) -> Self {
        let ratio = real(source) / real(target.max(1));
        Self::new(target, source, |centre| centre * ratio)
    }

    /// What target pixel `at` reads: two source pixels, and how far it is from the first.
    pub fn at(&self, at: usize) -> (usize, usize, f32) {
        self.0.get(at).copied().unwrap_or((0, 0, 0.0))
    }

    /// The values target pixels `at` read from a source row.
    pub fn read<'r, T: Copy + Default>(
        &'r self,
        at: Range<usize>,
        row: &'r [T],
    ) -> impl Iterator<Item = f32> + 'r
    where
        f32: From<T>,
    {
        let read = |x: usize| f32::from(row.get(x).copied().unwrap_or_default());
        let taps = self.0.get(at).unwrap_or_default();
        taps.iter()
            .map(move |&(left, right, t)| lerp(read(left), read(right), t))
    }

    /// What each target pixel reads, in turn.
    pub fn iter(&self) -> impl Iterator<Item = (usize, usize, f32)> {
        self.0.iter().copied()
    }
}

/// Reads a source at a target's size, a row at a time, from the top down.
///
/// A target several times the source's size takes many rows from the same two source rows,
/// so those two are kept stretched to the target's width, and each target row costs one
/// blend per pixel of two whole rows, which the compiler vectorises.
#[derive(Debug)]
pub struct Resampler {
    across: Taps,
    down: Taps,
    top: Stretched,
    bottom: Stretched,
    row: Vec<f32>,
}

/// One source row at the target's width.
#[derive(Debug, Default)]
struct Stretched {
    /// Which source row this is; `None` before the first.
    of: Option<usize>,
    values: Vec<f32>,
}

impl Stretched {
    /// Hold source row `y`, whose pixels are `row`, unless it is held already.
    fn hold<T: Copy + Default>(&mut self, y: usize, row: &[T], across: &Taps)
    where
        f32: From<T>,
    {
        if self.of == Some(y) {
            return;
        }
        self.of = Some(y);
        self.values.clear();
        self.values.extend(across.read(0..across.0.len(), row));
    }
}

impl Resampler {
    pub fn new(across: Taps, down: Taps) -> Self {
        Self {
            across,
            down,
            top: Stretched::default(),
            bottom: Stretched::default(),
            row: Vec::new(),
        }
    }

    /// Row `y` of the target, from the source whose rows `source` gives: the same source on
    /// every call.
    pub fn row<'s, T: Copy + Default + 's>(
        &mut self,
        y: usize,
        source: impl Fn(usize) -> &'s [T],
    ) -> &[f32]
    where
        f32: From<T>,
    {
        let (top, bottom, down) = self.down.at(y);
        // Going down the target, the bottom row becomes the top one.
        if self.top.of != Some(top) && self.bottom.of == Some(top) {
            std::mem::swap(&mut self.top, &mut self.bottom);
        }
        self.top.hold(top, source(top), &self.across);
        self.bottom.hold(bottom, source(bottom), &self.across);
        self.row.clear();
        self.row.extend(
            self.top
                .values
                .iter()
                .zip(&self.bottom.values)
                .map(|(&top, &bottom)| lerp(top, bottom, down)),
        );
        &self.row
    }
}

/// The two pixels either side of a point along one axis, and how far it is from the first.
fn taps(at: f32, len: usize) -> (usize, usize, f32) {
    let last = len.saturating_sub(1);
    let centred = (at - 0.5).clamp(0.0, real(last));
    let low = centred.floor();
    let first = index(low);
    (first, first.saturating_add(1).min(last), centred - low)
}

/// The point `t` of the way from `a` to `b`.
pub fn lerp(a: f32, b: f32, t: f32) -> f32 {
    (b - a) * t + a
}

/// A count as a real. Pixel counts are far below 2^24, so this is exact.
#[allow(
    clippy::as_conversions,
    clippy::cast_precision_loss,
    reason = "a pixel count is far below 2^24, where f32 stops being exact"
)]
pub const fn real(n: usize) -> f32 {
    n as f32
}

/// A non-negative real rounded down to an index: NaN and negatives become 0.
#[allow(
    clippy::as_conversions,
    clippy::cast_possible_truncation,
    clippy::cast_sign_loss,
    reason = "a float-to-int `as` saturates, and callers clamp to the grid first"
)]
const fn index(v: f32) -> usize {
    v as usize
}

/// A real rounded to the nearest byte, clamped to 0..=255.
#[allow(
    clippy::as_conversions,
    clippy::cast_possible_truncation,
    clippy::cast_sign_loss,
    reason = "the value is clamped to 0..=255 first, and a float-to-int `as` saturates anyway"
)]
pub const fn byte(v: f32) -> u8 {
    // Adding a half then truncating rounds to nearest; `round` is a library call.
    (v + 0.5).clamp(0.0, 255.0) as u8
}

#[cfg(test)]
#[allow(
    clippy::arithmetic_side_effects,
    clippy::float_cmp,
    reason = "tests build fixed, small grids whose values are exact in f32"
)]
mod tests {
    use super::{Grid, Plane, Resampler, Taps, byte, halve_into};

    #[test]
    fn area_means_the_pixels_each_cell_covers() {
        let bytes = [0, 4, 8, 12, 0, 4, 8, 12];
        let plane = Plane {
            bytes: &bytes,
            width: 4,
            height: 2,
            stride: 4,
        };
        let grid = Grid::area(plane, 2, 1);
        assert_eq!((grid.at(0, 0), grid.at(1, 0)), (2.0, 10.0));
    }

    #[test]
    fn resampling_keeps_the_ends_and_blends_between_them() {
        let grid = Grid::from_fn(2, 1, |x, _| if x == 0 { 0.0 } else { 12.0 });
        let mut wider = Resampler::new(Taps::stretch(4, 2), Taps::stretch(1, 1));
        assert_eq!(wider.row(0, |y| grid.row(y)), [0.0, 3.0, 9.0, 12.0]);
        let mut shifted = Resampler::new(Taps::new(2, 2, |c| c + 9.0), Taps::stretch(1, 1));
        assert_eq!(shifted.row(0, |y| grid.row(y)), [12.0, 12.0]);
    }

    #[test]
    fn a_box_blur_keeps_a_flat_grid_and_spreads_a_spike() {
        let flat = Grid::from_fn(5, 5, |_, _| 3.0);
        assert_eq!(flat.box_blur(2), flat);
        let spike = Grid::from_fn(5, 1, |x, _| if x == 2 { 9.0 } else { 0.0 });
        let spread = spike.box_blur(1);
        assert_eq!(
            (spread.at(1, 0), spread.at(2, 0), spread.at(0, 0)),
            (3.0, 3.0, 0.0)
        );
    }

    #[test]
    fn bytes_round_and_clamp() {
        assert_eq!((byte(-3.0), byte(1.5), byte(300.0)), (0, 2, 255));
    }

    /// A byte that jumps about from pixel to pixel.
    fn noise(at: usize) -> u8 {
        u8::try_from(at.wrapping_mul(2_654_435_761) >> 7 & 0xff).unwrap_or(0)
    }

    #[test]
    fn halving_is_the_area_mean_at_every_size() {
        for (width, height) in [(8, 6), (7, 6), (8, 5), (2, 2), (1, 1)] {
            let stride = width + 3;
            let bytes: Vec<u8> = (0..stride * height).map(noise).collect();
            let plane = Plane {
                bytes: &bytes,
                width,
                height,
                stride,
            };
            let (mut halved, mut means) = (Vec::new(), Vec::new());
            halve_into(plane, &mut halved);
            Grid::area(plane, width.div_ceil(2), height.div_ceil(2)).bytes_into(&mut means);
            assert_eq!(halved, means, "{width} x {height}");
        }
    }

    /// Taller than the rows one running sum holds, at the brightest a pixel can be.
    #[test]
    fn a_tall_area_does_not_wrap() {
        let bytes = vec![255; 2 * 1000];
        let plane = Plane {
            bytes: &bytes,
            width: 2,
            height: 1000,
            stride: 2,
        };
        assert_eq!(Grid::area(plane, 1, 1).values(), [255.0]);
    }

    #[test]
    fn a_box_blur_is_the_mean_of_each_window() {
        for (width, height) in [(12, 9), (4, 3), (1, 1)] {
            let grid = Grid::from_fn(width, height, |x, y| f32::from(noise(y * width + x)));
            for radius in [1, 2, 5] {
                let blurred = grid.box_blur(radius);
                for (x, y) in (0..height).flat_map(|y| (0..width).map(move |x| (x, y))) {
                    let near = |at: usize, len: usize| {
                        at.saturating_sub(radius)..(at + radius + 1).min(len)
                    };
                    let window: Vec<f32> = near(y, height)
                        .flat_map(|y| near(x, width).map(move |x| (x, y)))
                        .map(|(x, y)| grid.at(x, y))
                        .collect();
                    let mean = window.iter().sum::<f32>() / super::real(window.len());
                    assert!(
                        (blurred.at(x, y) - mean).abs() < 0.01,
                        "{x},{y} radius {radius}"
                    );
                }
            }
        }
    }
}
