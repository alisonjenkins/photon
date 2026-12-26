//! The pictures a replaced camera background can be (spec 020): the built-in ones Photon
//! draws itself, and one the person picked, read and checked here.
//!
//! Every picture comes out as an [`I420Frame`] at its own size; the camera effect scales it
//! to cover each camera picture, so built-ins are drawn small and a picked picture is shrunk
//! to [`MAX_PICTURE_SIDE`].

#![allow(
    clippy::suboptimal_flops,
    reason = "mul_add is a library call without FMA, and this runs per pixel"
)]

use std::path::Path;

use photon_api::camera_effects::{BackgroundChoice, BackgroundId, CameraEffectsEditError};
use photon_text::tr;
use photon_types::I420Frame;

use crate::picture::decode_within;

/// The most bytes a picked picture's file may hold.
pub const MAX_PICTURE_BYTES: u64 = 32 * 1024 * 1024;

/// The longest side a picked picture is kept at. Larger ones are shrunk, keeping their shape.
pub const MAX_PICTURE_SIDE: u32 = 1920;

/// How big built-ins are drawn: smooth gradients lose nothing when scaled up.
const BUILT_IN_WIDTH: u16 = 640;
const BUILT_IN_HEIGHT: u16 = 360;

/// A colour as red, green and blue in 0..=255.
type Colour = [f32; 3];

/// One built-in background: its stable name (kept in the settings file), what the person
/// reads, and how to paint it at a point, `x` and `y` running 0..=1 from the top left.
struct BuiltIn {
    name: &'static str,
    label: &'static str,
    paint: fn(f32, f32) -> Colour,
}

const BUILT_INS: [BuiltIn; 4] = [
    BuiltIn {
        name: "dusk",
        label: "Dusk",
        paint: dusk,
    },
    BuiltIn {
        name: "ocean",
        label: "Ocean",
        paint: ocean,
    },
    BuiltIn {
        name: "forest",
        label: "Forest",
        paint: forest,
    },
    BuiltIn {
        name: "studio",
        label: "Studio",
        paint: studio,
    },
];

/// The built-in backgrounds, in the order the page offers them.
pub fn built_in_choices() -> impl Iterator<Item = BackgroundChoice> {
    BUILT_INS.iter().map(|built_in| BackgroundChoice {
        id: BackgroundId::BuiltIn(built_in.name.into()),
        label: built_in.label.into(),
    })
}

/// The choice for a picked picture at `path`, labelled with its file's name.
#[must_use]
pub fn picked_choice(path: &str) -> BackgroundChoice {
    let label = Path::new(path)
        .file_name()
        .and_then(|name| name.to_str())
        .unwrap_or_else(|| tr!("Your picture"));
    BackgroundChoice {
        id: BackgroundId::Picked(path.into()),
        label: label.into(),
    }
}

/// The picture `id` stands for.
///
/// # Errors
/// [`CameraEffectsEditError::PictureTooLarge`] for a picked file over
/// [`MAX_PICTURE_BYTES`], and [`CameraEffectsEditError::PictureUnreadable`] for one that
/// cannot be read or is not a picture, or a built-in name Photon does not have.
pub fn load(id: &BackgroundId) -> Result<I420Frame, CameraEffectsEditError> {
    match id {
        BackgroundId::BuiltIn(name) => {
            built_in(name).ok_or_else(|| CameraEffectsEditError::PictureUnreadable {
                path: name.to_string(),
                reason: "Photon has no built-in background by that name".to_owned(),
            })
        }
        BackgroundId::Picked(path) => picked(path),
    }
}

/// The built-in background called `name`, drawn.
#[must_use]
pub fn built_in(name: &str) -> Option<I420Frame> {
    let built_in = BUILT_INS.iter().find(|built_in| built_in.name == name)?;
    let (width, height) = (f32::from(BUILT_IN_WIDTH), f32::from(BUILT_IN_HEIGHT));
    to_i420(BUILT_IN_WIDTH, BUILT_IN_HEIGHT, |x, y| {
        let colour = (built_in.paint)(f32::from(x) / width, f32::from(y) / height);
        let grain = dither(x, y);
        colour.map(|channel| channel + grain)
    })
}

/// The picture at `path`, checked and shrunk to [`MAX_PICTURE_SIDE`].
///
/// # Errors
/// As [`load`].
pub fn picked(path: &str) -> Result<I420Frame, CameraEffectsEditError> {
    let unreadable = |reason: String| CameraEffectsEditError::PictureUnreadable {
        path: path.to_owned(),
        reason,
    };
    let bytes = std::fs::metadata(path)
        .map_err(|error| unreadable(error.to_string()))?
        .len();
    if bytes > MAX_PICTURE_BYTES {
        return Err(CameraEffectsEditError::PictureTooLarge {
            path: path.to_owned(),
            bytes,
        });
    }
    let contents = std::fs::read(path).map_err(|error| unreadable(error.to_string()))?;
    from_bytes(&contents).map_err(unreadable)
}

/// The picture in `contents`, shrunk to [`MAX_PICTURE_SIDE`]; `Err` says why it is not one.
fn from_bytes(contents: &[u8]) -> Result<I420Frame, String> {
    let picture = decode_within(contents, MAX_PICTURE_SIDE)
        .map_err(|error| error.to_string())?
        .to_rgb8();
    let width = u16::try_from(picture.width()).map_err(|error| error.to_string())?;
    let height = u16::try_from(picture.height()).map_err(|error| error.to_string())?;
    to_i420(width, height, |x, y| {
        picture
            .get_pixel_checked(u32::from(x), u32::from(y))
            .map_or([0.0; 3], |pixel| pixel.0.map(f32::from))
    })
    .ok_or_else(|| "the picture has no pixels".to_owned())
}

/// A `width` x `height` picture painted by `colour_at`, in limited-range BT.601, the range
/// the camera's pictures use. Each chroma sample averages the colours of its 2x2 block.
fn to_i420(width: u16, height: u16, colour_at: impl Fn(u16, u16) -> Colour) -> Option<I420Frame> {
    if width == 0 || height == 0 {
        return None;
    }
    let mut y_plane = Vec::with_capacity(usize::from(width).saturating_mul(usize::from(height)));
    for y in 0..height {
        for x in 0..width {
            y_plane.push(luma(colour_at(x, y)));
        }
    }
    let (chroma_width, chroma_height) = (width.div_ceil(2), height.div_ceil(2));
    let chroma_len = usize::from(chroma_width).saturating_mul(usize::from(chroma_height));
    let mut u_plane = Vec::with_capacity(chroma_len);
    let mut v_plane = Vec::with_capacity(chroma_len);
    let (last_x, last_y) = (width.saturating_sub(1), height.saturating_sub(1));
    for chroma_y in 0..chroma_height {
        let top = chroma_y.saturating_mul(2);
        let bottom = top.saturating_add(1).min(last_y);
        for chroma_x in 0..chroma_width {
            let left = chroma_x.saturating_mul(2);
            let right = left.saturating_add(1).min(last_x);
            let corners = [
                colour_at(left, top),
                colour_at(right, top),
                colour_at(left, bottom),
                colour_at(right, bottom),
            ];
            let mean = [0, 1, 2].map(|channel| {
                corners
                    .iter()
                    .map(|corner| corner.get(channel).copied().unwrap_or(0.0))
                    .sum::<f32>()
                    / 4.0
            });
            let (u, v) = chroma(mean);
            u_plane.push(u);
            v_plane.push(v);
        }
    }
    I420Frame::from_planes(
        u32::from(width),
        u32::from(height),
        &y_plane,
        &u_plane,
        &v_plane,
        0,
    )
}

fn luma([red, green, blue]: Colour) -> u8 {
    byte(16.0 + (65.481 * red + 128.553 * green + 24.966 * blue) / 255.0)
}

fn chroma([red, green, blue]: Colour) -> (u8, u8) {
    (
        byte(128.0 + (-37.797 * red - 74.203 * green + 112.0 * blue) / 255.0),
        byte(128.0 + (112.0 * red - 93.786 * green - 18.214 * blue) / 255.0),
    )
}

/// A real rounded to the nearest byte, clamped to 0..=255.
#[allow(
    clippy::as_conversions,
    clippy::cast_possible_truncation,
    clippy::cast_sign_loss,
    reason = "the value is clamped to 0..=255 first, and a float-to-int `as` saturates anyway"
)]
const fn byte(v: f32) -> u8 {
    (v + 0.5).clamp(0.0, 255.0) as u8
}

/// A fixed, faint 4x4 ordered dither in -0.5..0.5, so a gradient does not band into stripes
/// once it is quantised and encoded.
fn dither(x: u16, y: u16) -> f32 {
    const BAYER: [u8; 16] = [0, 8, 2, 10, 12, 4, 14, 6, 3, 11, 1, 9, 15, 7, 13, 5];
    let at = usize::from((y & 3).wrapping_shl(2) | (x & 3));
    BAYER
        .get(at)
        .map_or(0.0, |&step| (f32::from(step) + 0.5) / 16.0 - 0.5)
}

fn mix(from: Colour, to: Colour, t: f32) -> Colour {
    let t = t.clamp(0.0, 1.0);
    let mut out = from;
    for (channel, target) in out.iter_mut().zip(to) {
        *channel += (target - *channel) * t;
    }
    out
}

/// A violet sky going down to a warm orange horizon.
fn dusk(x: f32, y: f32) -> Colour {
    let sky = mix([43.0, 30.0, 74.0], [214.0, 112.0, 98.0], y * y);
    let glow = 1.0 - ((x - 0.5) * (x - 0.5) * 4.0).min(1.0);
    mix(sky, [242.0, 160.0, 96.0], glow * y * y * y * 0.6)
}

/// Deep blue at the top, lighter teal below.
fn ocean(x: f32, y: f32) -> Colour {
    mix(
        [11.0, 52.0, 88.0],
        [38.0, 150.0, 160.0],
        y * 0.85 + x * 0.15,
    )
}

/// Dark green to moss, across from the top left.
fn forest(x: f32, y: f32) -> Colour {
    mix([24.0, 52.0, 38.0], [104.0, 138.0, 78.0], x * 0.4 + y * 0.6)
}

/// A soft grey backdrop, lit in the middle and darker at the edges.
fn studio(x: f32, y: f32) -> Colour {
    let (dx, dy) = (x - 0.5, (y - 0.42) * 0.8);
    let distance = (dx * dx + dy * dy) * 3.2;
    mix([118.0, 122.0, 130.0], [36.0, 38.0, 42.0], distance)
}

#[cfg(test)]
#[allow(
    clippy::expect_used,
    clippy::unwrap_used,
    clippy::indexing_slicing,
    reason = "tests fail loudly"
)]
mod tests {
    use super::*;

    fn mean(plane: &[u8]) -> f64 {
        let sum: u64 = plane.iter().map(|&v| u64::from(v)).sum();
        f64::from(u32::try_from(sum).unwrap()) / f64::from(u32::try_from(plane.len()).unwrap())
    }

    #[test]
    fn every_built_in_draws_and_the_choices_name_them_all() {
        let choices: Vec<BackgroundChoice> = built_in_choices().collect();
        assert_eq!(choices.len(), BUILT_INS.len());
        for choice in choices {
            let picture = load(&choice.id).expect("a built-in draws");
            assert_eq!((picture.width(), picture.height()), (640, 360));
        }
    }

    #[test]
    fn an_unknown_built_in_is_unreadable_not_a_panic() {
        let error = load(&BackgroundId::BuiltIn("beach".into())).unwrap_err();
        assert!(matches!(
            error,
            CameraEffectsEditError::PictureUnreadable { path, .. } if path == "beach"
        ));
    }

    #[test]
    fn colours_convert_to_limited_range_bt601() {
        let white = to_i420(2, 2, |_, _| [255.0; 3]).unwrap();
        let black = to_i420(2, 2, |_, _| [0.0; 3]).unwrap();
        let red = to_i420(2, 2, |_, _| [255.0, 0.0, 0.0]).unwrap();
        assert_eq!((white.y()[0], white.u()[0], white.v()[0]), (235, 128, 128));
        assert_eq!(black.y()[0], 16);
        assert_eq!((red.y()[0], red.u()[0], red.v()[0]), (81, 90, 240));
    }

    #[test]
    fn odd_sizes_keep_every_chroma_sample() {
        let picture = to_i420(3, 5, |x, _| [f32::from(x) * 100.0; 3]).unwrap();
        assert_eq!(picture.u().len(), 2 * 3);
        assert_eq!(picture.y()[2], luma([200.0; 3]));
    }

    #[test]
    fn the_dusk_sky_is_darker_at_the_top_than_the_horizon() {
        let picture = built_in("dusk").unwrap();
        let rows = picture.y().chunks(640).collect::<Vec<_>>();
        assert!(mean(rows[0]) + 40.0 < mean(rows[359]));
    }

    #[cfg(not(target_arch = "wasm32"))]
    #[test]
    fn a_picked_png_reads_shrunk_and_a_non_picture_or_missing_file_is_unreadable() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("wide.png");
        image::RgbImage::from_pixel(3000, 100, image::Rgb([0, 0, 255]))
            .save(&path)
            .unwrap();
        let picture = picked(path.to_str().unwrap()).unwrap();
        assert_eq!((picture.width(), picture.height()), (1920, 64));
        assert!(picture.u().iter().all(|&u| u == 240));

        let text = dir.path().join("notes.png");
        std::fs::write(&text, b"not a picture").unwrap();
        for path in [text, dir.path().join("missing.png")] {
            assert!(matches!(
                picked(path.to_str().unwrap()),
                Err(CameraEffectsEditError::PictureUnreadable { .. })
            ));
        }
    }

    #[cfg(not(target_arch = "wasm32"))]
    #[test]
    fn a_picked_file_over_the_limit_is_too_large_before_it_is_read() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("huge.png");
        std::fs::File::create(&path)
            .unwrap()
            .set_len(MAX_PICTURE_BYTES + 1)
            .unwrap();
        assert!(matches!(
            picked(path.to_str().unwrap()),
            Err(CameraEffectsEditError::PictureTooLarge { bytes, .. }) if bytes == MAX_PICTURE_BYTES + 1
        ));
    }

    #[test]
    fn a_picked_choice_is_labelled_with_its_file_name() {
        assert_eq!(
            &*picked_choice("/home/me/Pictures/beach.jpg").label,
            "beach.jpg"
        );
    }
}
