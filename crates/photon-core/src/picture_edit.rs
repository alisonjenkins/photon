//! Changing a picture before it is sent: see [`photon_api::picture_edit`].

use std::io::Cursor;
use std::sync::Arc;

use image::DynamicImage;
use image::ImageDecoder;
use image::ImageEncoder;
use image::Rgba;
use image::RgbaImage;
use image::codecs::png::CompressionType;
use image::codecs::png::FilterType;
use image::codecs::png::PngEncoder;
use photon_api::drafts::DraftAttachment;
use photon_api::media::Picture;
use photon_api::picture_edit::Ink;
use photon_api::picture_edit::NotEditable;
use photon_api::picture_edit::Part;
use photon_api::picture_edit::PictureEdit;
use photon_api::picture_edit::Spot;
use photon_api::picture_edit::line_reach;

/// The most memory a picture to edit may take: a little over an 8K screen.
const MOST_BYTES: u64 = 160 * 1024 * 1024;

/// The longest side of the small copy shown over the message box.
const PREVIEW_SIDE: u32 = 240;

/// The picture in `file` after `edits`.
///
/// # Errors
/// [`NotEditable`] for a file that is no picture, or a very large one.
pub fn edited(file: &[u8], edits: &[PictureEdit]) -> Result<Picture, NotEditable> {
    let mut picture = read(file).map_err(|error| {
        tracing::info!(%error, "a picture cannot be edited");
        NotEditable
    })?;
    for edit in edits {
        match edit {
            PictureEdit::Cover(part) => cover(&mut picture, *part),
            PictureEdit::Crop(part) => picture = crop(&picture, *part),
            PictureEdit::Draw { through, ink } => draw(&mut picture, through, *ink),
            PictureEdit::Turn => picture = image::imageops::rotate90(&picture),
        }
    }
    Ok(shown(picture))
}

/// `picture` as a PNG to send in place of the attachment named `filename`.
///
/// # Errors
/// [`NotEditable`] when its pixels do not fill it.
pub fn attachment(
    filename: &str,
    picture: &Picture,
) -> Result<DraftAttachment, NotEditable> {
    let Picture {
        width,
        height,
        ref rgba,
    } = *picture;
    let mut bytes = Vec::new();
    // Fast, as for a pasted screenshot.
    PngEncoder::new_with_quality(&mut bytes, CompressionType::Fast, FilterType::Adaptive)
        .write_image(rgba, width, height, image::ExtendedColorType::Rgba8)
        .map_err(|error| {
            tracing::warn!(%error, "an edited picture was not written");
            NotEditable
        })?;
    let small = RgbaImage::from_raw(width, height, rgba.to_vec())
        .map(|pixels| DynamicImage::from(pixels).thumbnail(PREVIEW_SIDE, PREVIEW_SIDE));
    let name = filename.rsplit_once('.').map_or(filename, |(name, _)| name);
    Ok(DraftAttachment {
        filename: format!("{name}.png").into(),
        bytes: bytes.into(),
        preview: small.map(|small| shown(small.into_rgba8())),
    })
}

/// The picture in `file`, the way up it is meant to be seen.
fn read(file: &[u8]) -> image::ImageResult<RgbaImage> {
    let mut reader = image::ImageReader::new(Cursor::new(file)).with_guessed_format()?;
    let mut limits = image::Limits::default();
    limits.max_alloc = Some(MOST_BYTES);
    limits.max_image_width = Some(u16::MAX.into());
    limits.max_image_height = Some(u16::MAX.into());
    reader.limits(limits);
    let mut decoder = reader.into_decoder()?;
    if decoder.total_bytes() > MOST_BYTES {
        return Err(image::ImageError::Limits(
            image::error::LimitError::from_kind(
                image::error::LimitErrorKind::InsufficientMemory,
            ),
        ));
    }
    let way_up = decoder.orientation()?;
    let mut picture = DynamicImage::from_decoder(decoder)?;
    picture.apply_orientation(way_up);
    Ok(picture.into_rgba8())
}

fn shown(pixels: RgbaImage) -> Picture {
    let (width, height) = pixels.dimensions();
    Picture {
        width,
        height,
        rgba: Arc::from(pixels.into_raw()),
    }
}

/// How many pixels there are from `from` to `to`, both counted.
fn across(from: u16, to: u16) -> u32 {
    u32::from(to.saturating_sub(from)).saturating_add(1)
}

fn crop(picture: &RgbaImage, part: Part) -> RgbaImage {
    let (width, height) = picture.dimensions();
    // The corner is kept inside, so that there is always something left.
    let left = u32::from(part.left).min(width.saturating_sub(1));
    let top = u32::from(part.top).min(height.saturating_sub(1));
    let (wide, high) = (across(part.left, part.right), across(part.top, part.bottom));
    image::imageops::crop_imm(picture, left, top, wide, high).to_image()
}

fn cover(picture: &mut RgbaImage, part: Part) {
    for y in part.top..=part.bottom {
        for x in part.left..=part.right {
            if let Some(pixel) = picture.get_pixel_mut_checked(x.into(), y.into()) {
                *pixel = Rgba([0, 0, 0, 0xff]);
            }
        }
    }
}

fn draw(picture: &mut RgbaImage, through: &[Spot], ink: Ink) {
    let (width, height) = picture.dimensions();
    let reach = line_reach(width, height);
    if let [only] = through {
        line(picture, *only, *only, reach, ink);
    }
    for ends in through.windows(2) {
        if let [from, to] = ends {
            line(picture, *from, *to, reach, ink);
        }
    }
}

/// A round-ended line, with soft edges.
fn line(picture: &mut RgbaImage, from: Spot, to: Spot, reach: u16, ink: Ink) {
    let edge = reach.saturating_add(1);
    let box_of = Part::between(from, to);
    let start = (f32::from(from.x), f32::from(from.y));
    let along = (f32::from(to.x) - start.0, f32::from(to.y) - start.1);
    let long = along.0.mul_add(along.0, along.1 * along.1);
    for y in box_of.top.saturating_sub(edge)..=box_of.bottom.saturating_add(edge) {
        for x in box_of.left.saturating_sub(edge)..=box_of.right.saturating_add(edge) {
            let Some(pixel) = picture.get_pixel_mut_checked(x.into(), y.into()) else {
                break;
            };
            let at = (f32::from(x) - start.0, f32::from(y) - start.1);
            // How far along the line its nearest place is, from 0 to 1.
            let near = if long > 0.0 {
                (at.0.mul_add(along.0, at.1 * along.1) / long).clamp(0.0, 1.0)
            } else {
                0.0
            };
            let away = (near.mul_add(-along.0, at.0)).hypot(near.mul_add(-along.1, at.1));
            let share = (f32::from(reach) + 0.5 - away).clamp(0.0, 1.0);
            if share > 0.0 {
                tint(pixel, ink.rgb(), share);
            }
        }
    }
}

/// Mix `share` of `ink`, from 0 to 1, into `pixel`.
#[allow(
    clippy::as_conversions,
    clippy::cast_possible_truncation,
    clippy::cast_sign_loss,
    reason = "a mix of two bytes is a byte"
)]
fn tint(pixel: &mut Rgba<u8>, ink: [u8; 3], share: f32) {
    let mix = |old: u8, new: u8| {
        let old = f32::from(old);
        (f32::from(new) - old).mul_add(share, old).round() as u8
    };
    let Rgba([red, green, blue, alpha]) = *pixel;
    let [ink_red, ink_green, ink_blue] = ink;
    *pixel = Rgba([
        mix(red, ink_red),
        mix(green, ink_green),
        mix(blue, ink_blue),
        mix(alpha, 0xff),
    ]);
}

#[cfg(test)]
#[allow(clippy::expect_used, clippy::indexing_slicing)]
mod tests {
    use super::*;

    const WHITE: [u8; 4] = [0xff, 0xff, 0xff, 0xff];
    const BLACK: [u8; 4] = [0, 0, 0, 0xff];

    /// A white picture with one grey pixel at the top left.
    fn file(width: u32, height: u32) -> Vec<u8> {
        let mut picture = RgbaImage::from_pixel(width, height, Rgba(WHITE));
        picture.put_pixel(0, 0, Rgba([9, 9, 9, 0xff]));
        attachment("x", &shown(picture)).expect("a picture").bytes.to_vec()
    }

    fn after(edits: &[PictureEdit]) -> RgbaImage {
        let made = edited(&file(40, 20), edits).expect("a picture");
        RgbaImage::from_raw(made.width, made.height, made.rgba.to_vec()).expect("it is filled")
    }

    const fn spot(x: u16, y: u16) -> Spot {
        Spot { x, y }
    }

    #[test]
    fn a_turn_is_clockwise_and_a_crop_keeps_the_part() {
        let turned = after(&[PictureEdit::Turn]);
        assert_eq!(turned.dimensions(), (20, 40));
        assert_eq!(turned.get_pixel(19, 0).0, [9, 9, 9, 0xff]);

        let part = Part::between(spot(30, 12), spot(21, 3));
        let kept = after(&[PictureEdit::Crop(part)]);
        assert_eq!(kept.dimensions(), (10, 10));
        // One drawn on what is left after the first.
        let twice = after(&[PictureEdit::Crop(part), PictureEdit::Turn, PictureEdit::Cover(part)]);
        assert_eq!(twice.dimensions(), (10, 10));
    }

    #[test]
    fn a_crop_or_cover_past_the_edge_stays_inside() {
        let past = Part::between(spot(35, 15), spot(500, 500));
        assert_eq!(after(&[PictureEdit::Crop(past)]).dimensions(), (5, 5));
        let outside = Part::between(spot(400, 400), spot(500, 500));
        assert_eq!(after(&[PictureEdit::Crop(outside)]).dimensions(), (1, 1));
        let covered = after(&[PictureEdit::Cover(past)]);
        assert_eq!(covered.get_pixel(39, 19).0, BLACK);
        assert_eq!(covered.get_pixel(34, 19).0, WHITE);
    }

    #[test]
    fn a_line_goes_through_its_places_and_nowhere_else() {
        let line = |through: &[Spot]| {
            let through = through.to_vec();
            after(&[PictureEdit::Draw { through, ink: Ink::Blue }])
        };
        let [red, green, blue] = Ink::Blue.rgb();
        let drawn = line(&[spot(5, 5), spot(30, 5), spot(30, 15)]);
        for (x, y) in [(5, 5), (17, 5), (30, 5), (30, 10), (30, 15)] {
            assert_eq!(drawn.get_pixel(x, y).0, [red, green, blue, 0xff], "{x} {y}");
        }
        for (x, y) in [(5, 9), (17, 10), (35, 5)] {
            assert_eq!(drawn.get_pixel(x, y).0, WHITE, "{x} {y}");
        }
        assert_ne!(line(&[spot(8, 8)]).get_pixel(8, 8).0, WHITE, "a press leaves no dot");
        assert_eq!(line(&[]).dimensions(), (40, 20));
    }

    #[test]
    fn the_result_is_a_png_of_the_same_name_with_a_small_copy() {
        let picture = edited(&file(480, 240), &[]).expect("a picture");
        let made = attachment("cat.on.mat.jpeg", &picture).expect("a file");
        assert_eq!(&*made.filename, "cat.on.mat.png");
        let preview = made.preview.expect("a small copy");
        assert_eq!((preview.width, preview.height), (240, 120));
        assert_eq!(edited(&made.bytes, &[]), Ok(picture));
    }

    #[test]
    fn what_is_no_picture_is_refused() {
        assert_eq!(edited(b"just notes", &[]), Err(NotEditable));
    }
}
