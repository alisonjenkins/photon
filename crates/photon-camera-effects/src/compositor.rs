//! Putting a new background behind the person, on the CPU (spec 020 T072).

use photon_api::camera_effects::{BlurStrength, Rgb};
use photon_types::media::I420Frame;

use crate::grid::{Grid, Plane, Resampler, Taps, byte, halve_into, real};
use crate::guided::full_size_alpha;
use crate::mask::Mask;

/// What goes behind the person.
#[derive(Debug, Clone, Copy)]
pub enum Background<'a> {
    /// The frame's own background, blurred.
    Blur(BlurStrength),
    /// One plain colour.
    Colour(Rgb),
    /// A picture, scaled to cover the frame and cropped to fit.
    Picture(&'a I420Frame),
}

/// The CPU compositor. It keeps its working buffers between frames, so a call allocates
/// once rather than every frame.
#[derive(Debug, Default)]
pub struct CpuCompositor {
    /// The person at the frame's size, one byte per luma pixel.
    alpha: Vec<u8>,
    /// The same at the chroma planes' size.
    chroma_alpha: Vec<u8>,
    /// One row of the background, as bytes.
    behind: Vec<u8>,
}

impl CpuCompositor {
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    /// Put `background` behind the person `mask` finds in `frame`, in place.
    pub fn composite(&mut self, frame: &mut I420Frame, mask: &Mask, background: &Background<'_>) {
        let sizes = PlaneSizes::of(frame);
        full_size_alpha(mask, PlaneOf::Luma.read(frame), &mut self.alpha);
        let alpha = Plane {
            bytes: &self.alpha,
            width: sizes.luma.0,
            height: sizes.luma.1,
            stride: sizes.luma.0,
        };
        halve_into(alpha, &mut self.chroma_alpha);
        let chroma_alpha = Plane {
            bytes: &self.chroma_alpha,
            width: sizes.chroma.0,
            height: sizes.chroma.1,
            stride: sizes.chroma.0,
        };
        let (y_stride, uv_stride) = (frame.y_stride(), frame.uv_stride());
        let (y, u, v) = frame.planes_mut();
        let planes = [
            (y, y_stride, alpha, PlaneOf::Luma),
            (u, uv_stride, chroma_alpha, PlaneOf::BlueDifference),
            (v, uv_stride, chroma_alpha, PlaneOf::RedDifference),
        ];
        for (bytes, stride, alpha, which) in planes {
            let size = (alpha.width, alpha.height);
            let mut fill = match background {
                Background::Colour(rgb) => Fill::Flat(which.of(studio_yuv(*rgb))),
                Background::Picture(picture) => Fill::picture(which.read(picture), size),
                Background::Blur(strength) => {
                    let plane = Plane {
                        bytes: &*bytes,
                        width: size.0,
                        height: size.1,
                        stride,
                    };
                    Fill::blurred(plane, chroma_alpha, which, *strength)
                }
            };
            blend(bytes, stride, alpha, &mut fill, &mut self.behind);
        }
    }
}

/// The frame's planes' sizes, in pixels.
struct PlaneSizes {
    luma: (usize, usize),
    chroma: (usize, usize),
}

impl PlaneSizes {
    fn of(frame: &I420Frame) -> Self {
        let width = usize::try_from(frame.width()).unwrap_or(0);
        let height = usize::try_from(frame.height()).unwrap_or(0);
        Self {
            luma: (width, height),
            chroma: (width.div_ceil(2), height.div_ceil(2)),
        }
    }
}

#[derive(Debug, Clone, Copy)]
enum PlaneOf {
    Luma,
    BlueDifference,
    RedDifference,
}

impl PlaneOf {
    const fn of(self, [y, u, v]: [u8; 3]) -> u8 {
        match self {
            Self::Luma => y,
            Self::BlueDifference => u,
            Self::RedDifference => v,
        }
    }

    /// Frame pixels across one of this plane's.
    const fn scale(self) -> usize {
        match self {
            Self::Luma => 1,
            Self::BlueDifference | Self::RedDifference => 2,
        }
    }

    fn read(self, frame: &I420Frame) -> Plane<'_> {
        let sizes = PlaneSizes::of(frame);
        let ((width, height), bytes, stride) = match self {
            Self::Luma => (sizes.luma, frame.y(), frame.y_stride()),
            Self::BlueDifference => (sizes.chroma, frame.u(), frame.uv_stride()),
            Self::RedDifference => (sizes.chroma, frame.v(), frame.uv_stride()),
        };
        Plane {
            bytes,
            width,
            height,
            stride,
        }
    }
}

/// The background of one plane, a row at a time.
enum Fill<'a> {
    /// The same value across every row.
    Flat(u8),
    /// A picture's plane already at this one's size.
    Fitted(Plane<'a>),
    /// A picture's plane, scaled to cover this one.
    Picture(Plane<'a>, Resampler),
    /// The plane shrunk and blurred, stretched back over the plane.
    Blurred(Grid, Resampler),
}

impl<'a> Fill<'a> {
    /// `picture` scaled until it fills both sides of a plane `size`, what overflows cropped
    /// equally from both ends.
    fn picture(picture: Plane<'a>, (width, height): (usize, usize)) -> Self {
        if (picture.width, picture.height) == (width, height) {
            return Self::Fitted(picture);
        }
        let (pw, ph) = (real(picture.width), real(picture.height));
        let (fw, fh) = (real(width), real(height));
        let scale = (fw / pw.max(1.0))
            .max(fh / ph.max(1.0))
            .max(f32::MIN_POSITIVE);
        let across = Taps::new(width, picture.width, |x| (x - fw / 2.0) / scale + pw / 2.0);
        let down = Taps::new(height, picture.height, |y| {
            (y - fh / 2.0) / scale + ph / 2.0
        });
        Self::Picture(picture, Resampler::new(across, down))
    }

    /// The background of `plane` blurred, the person left out so they do not smear into
    /// it: each blurred value is the mean of the background pixels around it only, and the
    /// pixel as it was where there are none (deep inside the person, where it is never seen).
    /// `alpha` may be at any size: the person at the chroma planes' size is plenty for a
    /// quarter-size blur, and a quarter of the cost of reading it at the frame's.
    fn blurred(plane: Plane<'_>, alpha: Plane<'_>, which: PlaneOf, strength: BlurStrength) -> Self {
        // Blur at a quarter of the frame's size: four times cheaper per pass, and the radius
        // reaches four times as far.
        let shrink = 4usize.checked_div(which.scale()).unwrap_or(1);
        let width = plane.width.div_ceil(shrink).max(1);
        let height = plane.height.div_ceil(shrink).max(1);
        let radius = match strength {
            BlurStrength::Light => 2,
            BlurStrength::Strong => 5,
        };
        // Two box passes come close to a Gaussian, without the box's hard square edges.
        let blur = |grid: &Grid| grid.box_blur(radius).box_blur(radius);
        let small = Grid::area(plane, width, height);
        let away = Grid::area(alpha, width, height).map(|a| 1.0 - a / 255.0);
        let weighted = blur(&small.zip(&away, |v, w| v * w));
        let weights = blur(&away);
        let blurred = Grid::from_fn(width, height, |x, y| {
            let weight = weights.at(x, y);
            if weight > 0.01 {
                weighted.at(x, y) / weight
            } else {
                small.at(x, y)
            }
        });
        let resampler = Resampler::new(
            Taps::stretch(plane.width, width),
            Taps::stretch(plane.height, height),
        );
        Self::Blurred(blurred, resampler)
    }

    /// The background's row `y`, `width` pixels, written into `out`.
    fn row_into(&mut self, y: usize, width: usize, out: &mut Vec<u8>) {
        out.clear();
        match self {
            Self::Flat(value) => out.resize(width, *value),
            Self::Fitted(plane) => out.extend_from_slice(plane.row(y)),
            Self::Picture(plane, resampler) => {
                out.extend(resampler.row(y, |y| plane.row(y)).iter().map(|&v| byte(v)));
            }
            Self::Blurred(grid, resampler) => {
                out.extend(resampler.row(y, |y| grid.row(y)).iter().map(|&v| byte(v)));
            }
        }
    }
}

/// `picture` scaled to cover a `width` x `height` frame, as [`Background::Picture`] shows it.
///
/// What overflows is cropped equally from both ends. Composited at that size it is not
/// scaled again, so a caller that shows one picture for a whole call fits it once.
///
/// `None` for a size no frame can have.
#[must_use]
pub fn cover(picture: &I420Frame, width: u32, height: u32) -> Option<I420Frame> {
    let luma = (usize::try_from(width).ok()?, usize::try_from(height).ok()?);
    let chroma = (luma.0.div_ceil(2), luma.1.div_ceil(2));
    let fitted = |which: PlaneOf, size: (usize, usize)| {
        let mut fill = Fill::picture(which.read(picture), size);
        let (mut plane, mut row) = (Vec::new(), Vec::new());
        for y in 0..size.1 {
            fill.row_into(y, size.0, &mut row);
            plane.extend_from_slice(&row);
        }
        plane
    };
    I420Frame::from_planes(
        width,
        height,
        &fitted(PlaneOf::Luma, luma),
        &fitted(PlaneOf::BlueDifference, chroma),
        &fitted(PlaneOf::RedDifference, chroma),
        picture.timestamp_us(),
    )
}

/// Mix the background into `bytes` wherever `alpha`, at the plane's size, says it is not the
/// person: rows that are all person are left alone, and cost nothing to fill. `behind` is
/// room for one row.
fn blend(
    bytes: &mut [u8],
    stride: usize,
    alpha: Plane<'_>,
    fill: &mut Fill<'_>,
    behind: &mut Vec<u8>,
) {
    let rows = bytes.chunks_mut(stride.max(1)).take(alpha.height);
    for (y, row) in rows.enumerate() {
        let person = alpha.row(y);
        if person.iter().all(|&a| a == u8::MAX) {
            continue;
        }
        let behind = if let Fill::Fitted(plane) = fill {
            // Already there to read, so nothing to copy first.
            plane.row(y)
        } else {
            fill.row_into(y, alpha.width, behind);
            &*behind
        };
        mix_row(row, person, behind);
    }
}

/// Pixels looked at together for being all person or all background.
const BLOCK: usize = 64;

/// [`mix`] for each pixel of a row. Most of a row is all person, which is left alone, or all
/// background, which is copied.
fn mix_row(row: &mut [u8], person: &[u8], behind: &[u8]) {
    let blocks = row.chunks_mut(BLOCK).zip(person.chunks(BLOCK));
    for ((row, person), behind) in blocks.zip(behind.chunks(BLOCK)) {
        let (all, any) = person
            .iter()
            .fold((u8::MAX, 0), |(all, any), &p| (all & p, any | p));
        if all == u8::MAX {
            continue;
        }
        if any == 0 && row.len() == behind.len() {
            row.copy_from_slice(behind);
            continue;
        }
        // No branch in the loop, so the compiler vectorises it.
        for ((pixel, &person), &behind) in row.iter_mut().zip(person).zip(behind) {
            *pixel = mix(behind, *pixel, person);
        }
    }
}

/// `person` 255ths of `pixel` over `behind`, rounded to nearest: `behind` itself at 0 and
/// `pixel` itself at 255.
#[allow(
    clippy::as_conversions,
    clippy::cast_possible_truncation,
    reason = "the weighted mean of two bytes is a byte"
)]
const fn mix(behind: u8, pixel: u8, person: u8) -> u8 {
    // At most 255 * 255 + 128, so nothing here wraps.
    let sum = (behind as u16)
        .wrapping_mul((u8::MAX as u16).wrapping_sub(person as u16))
        .wrapping_add((pixel as u16).wrapping_mul(person as u16))
        .wrapping_add(128);
    // Exactly the division by 255, without a division.
    (sum.wrapping_add(sum >> 8) >> 8) as u8
}

/// A colour as the camera's studio-range BT.601 Y, U and V.
fn studio_yuv(Rgb { red, green, blue }: Rgb) -> [u8; 3] {
    let (red, green, blue) = (f32::from(red), f32::from(green), f32::from(blue));
    let luma = 0.098f32.mul_add(blue, 0.504f32.mul_add(green, 0.257f32.mul_add(red, 16.0)));
    let blue_difference = 0.439f32.mul_add(
        blue,
        (-0.291f32).mul_add(green, (-0.148f32).mul_add(red, 128.0)),
    );
    let red_difference = (-0.071f32).mul_add(
        blue,
        (-0.368f32).mul_add(green, 0.439f32.mul_add(red, 128.0)),
    );
    [byte(luma), byte(blue_difference), byte(red_difference)]
}

#[cfg(test)]
#[allow(
    clippy::expect_used,
    clippy::indexing_slicing,
    clippy::arithmetic_side_effects,
    clippy::as_conversions,
    clippy::cast_precision_loss,
    reason = "tests build fixed, small frames and fail loudly"
)]
mod tests {
    use photon_api::camera_effects::{BlurStrength, Rgb};
    use photon_types::media::I420Frame;

    use super::{Background, CpuCompositor, cover, mix, studio_yuv};
    use crate::mask::Mask;

    const WIDTH: u32 = 64;
    const HEIGHT: u32 = 32;

    /// A busy frame: every luma pixel differs from its neighbours, chroma varies too.
    fn busy() -> I420Frame {
        let y: Vec<u8> = (0..WIDTH * HEIGHT)
            .map(|i| u8::try_from((i * 97 + (i / WIDTH) * 31) % 200 + 20).unwrap_or(0))
            .collect();
        let chroma = (WIDTH / 2 * HEIGHT / 2) as usize;
        let u: Vec<u8> = (0..chroma)
            .map(|i| u8::try_from(i % 90 + 80).unwrap_or(0))
            .collect();
        let v: Vec<u8> = u.iter().rev().copied().collect();
        I420Frame::from_planes(WIDTH, HEIGHT, &y, &u, &v, 0).expect("valid frame")
    }

    fn flat(yuv: [u8; 3]) -> I420Frame {
        let luma = vec![yuv[0]; (WIDTH * HEIGHT) as usize];
        let chroma = (WIDTH / 2 * HEIGHT / 2) as usize;
        I420Frame::from_planes(
            WIDTH,
            HEIGHT,
            &luma,
            &vec![yuv[1]; chroma],
            &vec![yuv[2]; chroma],
            0,
        )
        .expect("valid frame")
    }

    fn mask(alpha: u8) -> Mask {
        Mask::filled(16, 8, alpha).expect("valid mask")
    }

    fn planes(frame: &I420Frame) -> (Vec<u8>, Vec<u8>, Vec<u8>) {
        (frame.y().to_vec(), frame.u().to_vec(), frame.v().to_vec())
    }

    fn variance(values: &[u8]) -> f64 {
        let n = values.len() as f64;
        let mean = values.iter().map(|&v| f64::from(v)).sum::<f64>() / n;
        values
            .iter()
            .map(|&v| (f64::from(v) - mean).powi(2))
            .sum::<f64>()
            / n
    }

    #[test]
    fn the_person_everywhere_leaves_the_frame_as_it_was() {
        let before = busy();
        for background in [
            Background::Blur(BlurStrength::Strong),
            Background::Colour(Rgb {
                red: 0,
                green: 200,
                blue: 0,
            }),
        ] {
            let mut frame = before.clone();
            CpuCompositor::new().composite(&mut frame, &mask(255), &background);
            assert_eq!(planes(&frame), planes(&before));
        }
    }

    #[test]
    fn no_person_with_a_colour_paints_the_whole_frame_that_colour() {
        let green = Rgb {
            red: 0,
            green: 255,
            blue: 0,
        };
        let mut frame = busy();
        CpuCompositor::new().composite(&mut frame, &mask(0), &Background::Colour(green));
        assert_eq!(planes(&frame), planes(&flat(studio_yuv(green))));
    }

    #[test]
    fn colours_convert_to_studio_range() {
        let black = Rgb {
            red: 0,
            green: 0,
            blue: 0,
        };
        let white = Rgb {
            red: 255,
            green: 255,
            blue: 255,
        };
        assert_eq!(studio_yuv(black), [16, 128, 128]);
        assert_eq!(studio_yuv(white), [235, 128, 128]);
    }

    #[test]
    fn no_person_with_a_picture_shows_the_picture_scaled_to_cover() {
        // A half-size flat picture covers the frame exactly when doubled.
        let picture = {
            let luma = vec![90; (WIDTH / 2 * HEIGHT / 2) as usize];
            let chroma = vec![140; (WIDTH / 4 * HEIGHT / 4) as usize];
            I420Frame::from_planes(WIDTH / 2, HEIGHT / 2, &luma, &chroma, &chroma, 0)
                .expect("valid picture")
        };
        let mut frame = busy();
        CpuCompositor::new().composite(&mut frame, &mask(0), &Background::Picture(&picture));
        assert_eq!(planes(&frame), planes(&flat([90, 140, 140])));
    }

    #[test]
    fn blur_smooths_the_background_and_strong_smooths_more() {
        let before = busy();
        let blurred = |strength| {
            let mut frame = before.clone();
            CpuCompositor::new().composite(&mut frame, &mask(0), &Background::Blur(strength));
            variance(frame.y())
        };
        let (light, strong) = (blurred(BlurStrength::Light), blurred(BlurStrength::Strong));
        assert!(light < variance(before.y()) / 4.0, "light {light}");
        assert!(strong < light, "strong {strong} light {light}");
    }

    /// Person on the left, background on the right: each side keeps to its own half, away
    /// from the soft band the outline is fitted in (four mask cells each way).
    #[test]
    fn a_half_mask_changes_only_the_background_half() {
        let alpha: Vec<u8> = (0..8)
            .flat_map(|_| (0..16).map(|x| if x < 8 { 255 } else { 0 }))
            .collect();
        let half = Mask::new(16, 8, alpha).expect("valid mask");
        let before = busy();
        let mut frame = before.clone();
        let red = Rgb {
            red: 255,
            green: 0,
            blue: 0,
        };
        CpuCompositor::new().composite(&mut frame, &half, &Background::Colour(red));
        let red_y = studio_yuv(red)[0];
        let width = WIDTH as usize;
        for (after, was) in frame.y().chunks(width).zip(before.y().chunks(width)) {
            assert_eq!(
                after[..12],
                was[..12],
                "the person's side, away from the edge"
            );
            assert!(
                after[52..].iter().all(|&p| p == red_y),
                "the background side"
            );
        }
    }

    #[test]
    fn mixing_rounds_to_the_nearest_byte_for_every_input() {
        for person in 0..=255u8 {
            for (behind, pixel) in
                (0..=255u8).flat_map(|b| (0..=255u8).step_by(5).map(move |p| (b, p)))
            {
                let (b, p, a) = (u32::from(behind), u32::from(pixel), u32::from(person));
                let nearest = (b * (255 - a) + p * a + 127) / 255;
                assert_eq!(u32::from(mix(behind, pixel, person)), nearest);
            }
        }
    }

    /// A picture fitted beforehand shows exactly what one scaled on every frame does.
    #[test]
    fn a_picture_fitted_once_composites_the_same() {
        let picture = {
            let small = busy();
            cover(&small, 40, 30).expect("valid picture")
        };
        let fitted = cover(&picture, WIDTH, HEIGHT).expect("valid picture");
        assert_eq!((fitted.width(), fitted.height()), (WIDTH, HEIGHT));
        let composited = |picture| {
            let mut frame = busy();
            CpuCompositor::new().composite(&mut frame, &mask(90), &Background::Picture(picture));
            planes(&frame)
        };
        assert_eq!(composited(&fitted), composited(&picture));
    }
}
