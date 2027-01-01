//! The phone's cameras for calls, through the NDK camera API.
//!
//! Only the sums are built off a phone, for their tests.

use photon_platform::video_player::Turn;

#[cfg(target_os = "android")]
mod phone;
#[cfg(target_os = "android")]
pub use phone::AndroidCameraBackend;

/// `AIMAGE_FORMAT_YUV_420_888`, as the camera lists it.
const YUV_420_888: i32 = 0x23;
/// The largest picture a call takes from the camera.
const WANTED: (u32, u32) = (1280, 720);

/// Which way a camera looks, in the order they are listed.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum Facing {
    Front,
    Back,
    External,
}

/// The sizes the camera can send as YUV, from its list of stream configurations: groups of
/// format, width, height and direction, where direction 0 is output.
#[must_use]
pub fn yuv_sizes(configurations: &[i32]) -> Vec<(u32, u32)> {
    configurations
        .as_chunks::<4>()
        .0
        .iter()
        .filter_map(|group| match *group {
            [YUV_420_888, width, height, 0] => {
                Some((u32::try_from(width).ok()?, u32::try_from(height).ok()?))
            }
            _ => None,
        })
        .collect()
}

/// The largest size within [`WANTED`], widest first among equals; the smallest there is when
/// all are larger.
#[must_use]
pub fn chosen_size(sizes: &[(u32, u32)]) -> Option<(u32, u32)> {
    let area = |&(width, height): &(u32, u32)| u64::from(width).saturating_mul(u64::from(height));
    sizes
        .iter()
        .filter(|(width, height)| *width <= WANTED.0 && *height <= WANTED.1)
        .max_by_key(|size| (area(size), size.0))
        .or_else(|| sizes.iter().min_by_key(|size| area(size)))
        .copied()
}

/// How far to turn a picture clockwise to stand upright. `sensor` is how the camera sits in
/// the phone, `display` how far the screen is turned from its natural way up, both in degrees.
#[must_use]
pub const fn turn(sensor: i32, facing: Facing, display: i32) -> Turn {
    let degrees = match facing {
        Facing::Front => sensor.saturating_add(display),
        Facing::Back | Facing::External => sensor.saturating_sub(display),
    };
    match degrees.rem_euclid(360) {
        90 => Turn::Quarter,
        180 => Turn::Half,
        270 => Turn::ThreeQuarters,
        _ => Turn::None,
    }
}

/// One plane of a picture without its padding. A row starts every `row_stride` bytes and a
/// pixel every `pixel_stride` bytes; the last row may stop at its last pixel.
///
/// `None` when `data` is too short for `width` x `height`.
#[must_use]
pub fn packed_plane(
    data: &[u8],
    row_stride: usize,
    pixel_stride: usize,
    width: usize,
    height: usize,
) -> Option<Vec<u8>> {
    if pixel_stride == 0 {
        return None;
    }
    let row_length = width
        .checked_sub(1)?
        .checked_mul(pixel_stride)?
        .checked_add(1)?;
    let mut packed = Vec::with_capacity(width.checked_mul(height)?);
    for row in 0..height {
        let start = row.checked_mul(row_stride)?;
        let row = data.get(start..start.checked_add(row_length)?)?;
        packed.extend(row.iter().step_by(pixel_stride));
    }
    Some(packed)
}

#[cfg(test)]
mod tests {
    use super::{Facing, Turn, chosen_size, packed_plane, turn, yuv_sizes};

    #[test]
    fn only_yuv_output_sizes_are_offered() {
        let configurations = [
            0x23, 640, 480, 0, // taken
            0x23, 800, 600, 1, // an input
            0x100, 1920, 1080, 0, // JPEG
            0x23, 1280, 720, 0, // taken
        ];
        assert_eq!(yuv_sizes(&configurations), [(640, 480), (1280, 720)]);
    }

    #[test]
    fn the_largest_size_up_to_720p_is_chosen() {
        let sizes = [(1920, 1080), (640, 480), (1280, 720), (960, 720)];
        assert_eq!(chosen_size(&sizes), Some((1280, 720)));
        assert_eq!(
            chosen_size(&[(3840, 2160), (1920, 1080)]),
            Some((1920, 1080))
        );
        assert_eq!(chosen_size(&[]), None);
    }

    #[test]
    fn a_picture_is_turned_by_the_sensor_and_the_screen() {
        assert_eq!(turn(90, Facing::Back, 0), Turn::Quarter);
        assert_eq!(turn(270, Facing::Front, 0), Turn::ThreeQuarters);
        assert_eq!(turn(90, Facing::Back, 90), Turn::None);
        assert_eq!(turn(270, Facing::Front, 90), Turn::None);
        assert_eq!(turn(90, Facing::Back, 270), Turn::Half);
    }

    #[test]
    fn row_padding_is_left_out() {
        // 3x2 in rows of 5; the last row stops at its last pixel.
        let data = [1, 2, 3, 0, 0, 4, 5, 6];
        assert_eq!(
            packed_plane(&data, 5, 1, 3, 2),
            Some(vec![1, 2, 3, 4, 5, 6])
        );
    }

    #[test]
    fn interleaved_colour_is_taken_apart() {
        // Two planes of 2x2 sharing rows of 6, each one byte into the other.
        let data = [1, 9, 2, 8, 0, 0, 3, 7, 4, 6];
        assert_eq!(packed_plane(&data[..9], 6, 2, 2, 2), Some(vec![1, 2, 3, 4]));
        assert_eq!(packed_plane(&data[1..], 6, 2, 2, 2), Some(vec![9, 8, 7, 6]));
    }

    #[test]
    fn a_short_plane_is_refused() {
        assert_eq!(packed_plane(&[1, 2, 3, 4, 5], 3, 1, 3, 2), None);
        assert_eq!(packed_plane(&[1, 2], 2, 0, 2, 1), None);
        assert_eq!(packed_plane(&[], 0, 1, 0, 1), None);
    }
}
