//! Making a picture smaller before it is sent: see [`photon_api::smaller`]. The same steps make a
//! copy that has nothing of the file it was made from but the picture.

use std::io::Cursor;

use image::DynamicImage;
use image::ImageDecoder;
use image::ImageEncoder;
use image::ImageFormat;
use image::ImageResult;
use image::codecs::jpeg::JpegDecoder;
use image::codecs::jpeg::JpegEncoder;
use image::codecs::png::CompressionType;
use image::codecs::png::FilterType;
use image::codecs::png::PngDecoder;
use image::codecs::png::PngEncoder;
use image::codecs::webp::WebPDecoder;
use photon_api::smaller::SMALLER_SIDE;

/// The most memory a picture may take: a photo of 60 megapixels.
const MOST_BYTES: u64 = 200 * 1024 * 1024;

/// How good a JPEG stays, of 100: no difference to see at arm's length.
const QUALITY: u8 = 85;
/// The same for a copy that is kept.
const COPY_QUALITY: u8 = 95;

/// A picture made smaller.
pub struct Smaller {
    pub bytes: Vec<u8>,
    /// The file ending of its format, when that is not the one it had.
    ending: Option<&'static str>,
}

impl Smaller {
    /// What to call it instead of `filename`.
    pub fn name(&self, filename: &str) -> String {
        let Some(ending) = self.ending else {
            return filename.to_owned();
        };
        let name = filename.rsplit_once('.').map_or(filename, |(name, _)| name);
        format!("{name}.{ending}")
    }
}

/// The picture in `file` made smaller. `None` for a file that is no still picture, is too
/// large to read, or would hardly get smaller.
pub fn smaller(file: &[u8]) -> Option<Smaller> {
    let how = How {
        side: SMALLER_SIDE,
        quality: QUALITY,
        colours: true,
    };
    let made = match remade(file, &how) {
        Ok(made) => made?,
        Err(error) => {
            tracing::info!(%error, "a picture is sent as it is");
            return None;
        }
    };
    // A little less is not worth what writing a JPEG again takes from it.
    let worth_it = file.len().saturating_sub(file.len() / 4);
    (made.bytes.len() < worth_it).then_some(made)
}

/// A copy of the still picture in `file`, written by Photon from its pixels alone, so that nothing
/// else a stranger put in the file is in it. `None` for any other file.
///
/// The colour profile stays behind as well, being a part of the file that programs read.
pub fn copied(file: &[u8]) -> Option<Smaller> {
    let how = How {
        side: u32::MAX,
        quality: COPY_QUALITY,
        colours: false,
    };
    remade(file, &how)
        .inspect_err(|error| tracing::info!(%error, "a picture is not copied"))
        .ok()?
}

/// How a picture is written again.
struct How {
    /// The longest side it keeps.
    side: u32,
    /// How good a JPEG stays, of 100.
    quality: u8,
    /// The colour profile goes along.
    colours: bool,
}

fn remade(file: &[u8], how: &How) -> ImageResult<Option<Smaller>> {
    let format = image::guess_format(file)?;
    let Some(mut decoder) = still(file, format)? else {
        return Ok(None);
    };
    if decoder.total_bytes() > MOST_BYTES {
        return Ok(None);
    }
    let way_up = decoder.orientation()?;
    // Without it, the colours of a phone's photo would come out dull.
    let colours = if how.colours { decoder.icc_profile()? } else { None };
    let mut picture = DynamicImage::from_decoder(decoder)?;
    if picture.width().max(picture.height()) > how.side {
        picture = picture.resize(
            how.side,
            how.side,
            image::imageops::FilterType::CatmullRom,
        );
    }
    picture.apply_orientation(way_up);

    let mut bytes = Vec::new();
    // A PNG stays one: it may be a screenshot, whose words a JPEG would blur.
    let as_png = format == ImageFormat::Png || picture.color().has_alpha();
    if as_png {
        let encoder = PngEncoder::new_with_quality(
            &mut bytes,
            CompressionType::Default,
            FilterType::Adaptive,
        );
        write(encoder, &picture, colours)?;
    } else {
        let encoder = JpegEncoder::new_with_quality(&mut bytes, how.quality);
        write(encoder, &DynamicImage::from(picture.into_rgb8()), colours)?;
    }
    let ending = match format {
        ImageFormat::Png | ImageFormat::Jpeg => None,
        _ if as_png => Some("png"),
        _ => Some("jpg"),
    };
    Ok(Some(Smaller { bytes, ending }))
}

/// What reads the picture in `file`; `None` when it moves, or is of a kind left alone.
fn still(file: &[u8], format: ImageFormat) -> ImageResult<Option<Box<dyn ImageDecoder + '_>>> {
    let file = Cursor::new(file);
    Ok(match format {
        ImageFormat::Jpeg => Some(Box::new(JpegDecoder::new(file)?)),
        ImageFormat::Png => {
            let decoder = PngDecoder::new(file)?;
            if decoder.is_apng()? {
                None
            } else {
                Some(Box::new(decoder))
            }
        }
        ImageFormat::WebP => {
            let decoder = WebPDecoder::new(file)?;
            if decoder.has_animation() {
                None
            } else {
                Some(Box::new(decoder))
            }
        }
        _ => None,
    })
}

fn write(
    mut encoder: impl ImageEncoder,
    picture: &DynamicImage,
    colours: Option<Vec<u8>>,
) -> ImageResult<()> {
    if let Some(colours) = colours
        && encoder.set_icc_profile(colours).is_err()
    {
        tracing::debug!("the picture's colours are not described");
    }
    picture.write_with_encoder(encoder)
}

#[cfg(test)]
#[allow(clippy::expect_used)]
mod tests {
    use image::Rgb;
    use image::RgbImage;

    use super::*;

    /// A picture with something in it, so that it takes room.
    fn drawn(width: u32, height: u32) -> DynamicImage {
        let dot = |x: u32, y: u32| {
            let part = |of: u32| u8::try_from(of % 251).unwrap_or(0);
            let [x, y] = [x, y].map(|at| at.wrapping_mul(7));
            Rgb([part(x), part(y), part(x ^ y)])
        };
        RgbImage::from_fn(width, height, dot).into()
    }

    fn jpeg(picture: &DynamicImage, colours: Option<Vec<u8>>) -> Vec<u8> {
        let mut bytes = Vec::new();
        let encoder = JpegEncoder::new_with_quality(&mut bytes, 98);
        write(encoder, picture, colours).expect("a file");
        bytes
    }

    fn encoded(picture: &DynamicImage, format: ImageFormat) -> Vec<u8> {
        let mut bytes = Cursor::new(Vec::new());
        picture.write_to(&mut bytes, format).expect("a file");
        bytes.into_inner()
    }

    #[test]
    fn a_large_photo_gets_fewer_pixels_and_keeps_its_colours() {
        let photo = jpeg(&drawn(3000, 1500), Some(vec![7; 300]));
        let made = smaller(&photo).expect("it shrinks");
        assert!(made.bytes.len() < photo.len());
        assert_eq!(made.name("a.b.JPG"), "a.b.JPG");
        let mut read = JpegDecoder::new(Cursor::new(&made.bytes)).expect("a JPEG");
        assert_eq!(read.dimensions(), (2048, 1024));
        assert_eq!(read.icc_profile().expect("its colours"), Some(vec![7; 300]));
    }

    #[test]
    fn a_photo_on_its_side_is_stood_up() {
        let photo = jpeg(&drawn(3000, 1500), None);
        // An EXIF block that says "turn me a quarter clockwise", after the first two bytes.
        let exif: &[u8] = b"\xff\xe1\x00\x22Exif\0\0II*\0\x08\0\0\0\x01\0\x12\x01\x03\0\x01\0\0\0\x06\0\0\0\0\0\0\0";
        let (start, rest) = photo.split_at(2);
        let made = smaller(&[start, exif, rest].concat()).expect("it shrinks");
        let read = JpegDecoder::new(Cursor::new(&made.bytes)).expect("a JPEG");
        assert_eq!(read.dimensions(), (1024, 2048));
    }

    #[test]
    fn a_png_stays_one_and_a_webp_becomes_a_common_kind() {
        let made = smaller(&encoded(&drawn(3000, 300), ImageFormat::Png)).expect("it shrinks");
        assert_eq!(image::guess_format(&made.bytes).ok(), Some(ImageFormat::Png));
        assert_eq!(made.name("screen.png"), "screen.png");
        let made = smaller(&encoded(&drawn(3000, 300), ImageFormat::WebP)).expect("it shrinks");
        assert_eq!(image::guess_format(&made.bytes).ok(), Some(ImageFormat::Jpeg));
        assert_eq!(made.name("cat.webp"), "cat.jpg");
    }

    #[test]
    fn what_would_not_get_smaller_is_left_alone() {
        let small = smaller(&jpeg(&drawn(300, 300), None)).expect("less of it");
        assert!(smaller(&small.bytes).is_none(), "made worse for nothing");
        assert!(smaller(b"just notes").is_none());
        assert!(smaller(&encoded(&drawn(30, 30), ImageFormat::Gif)).is_none());
    }
}
