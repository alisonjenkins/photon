//! What a file says about itself before it is sent: how large its picture is and how long it
//! lasts. Whoever gets it can then leave room for it, and show its time, before they load it.

use std::io::Cursor;

use image::ImageDecoder;
use image::ImageReader;
use image::ImageResult;
use image::metadata::Orientation;
use photon_client::MediaDetails;

use crate::clip_file::plain_song;
use crate::mp4;
use crate::ogg_opus;
use crate::ogg_vorbis;

/// What `file` says about itself. Nothing for a kind this does not know. Only its headers are
/// read; no picture is decoded.
#[must_use]
pub fn details(file: &[u8]) -> MediaDetails {
    if image::guess_format(file).is_ok() {
        return MediaDetails {
            size: size(file)
                .inspect_err(|error| tracing::debug!(%error, "a picture does not say its size"))
                .ok(),
            ..MediaDetails::default()
        };
    }
    let length = if file.starts_with(b"OggS") {
        ogg_vorbis::read(file)
            .map(|song| song.length)
            .or_else(|| ogg_opus::read(file).ok().map(|clip| clip.lasts()))
    } else if let Some((_, length)) = plain_song(file) {
        Some(length)
    } else {
        return mp4::said(file);
    };
    MediaDetails {
        length,
        ..MediaDetails::default()
    }
}

/// How large the picture in `file` is when it stands the right way up.
fn size(file: &[u8]) -> ImageResult<(u32, u32)> {
    let mut decoder = ImageReader::new(Cursor::new(file))
        .with_guessed_format()?
        .into_decoder()?;
    let (width, height) = decoder.dimensions();
    Ok(match decoder.orientation()? {
        Orientation::Rotate90
        | Orientation::Rotate270
        | Orientation::Rotate90FlipH
        | Orientation::Rotate270FlipH => (height, width),
        _ => (width, height),
    })
}

#[cfg(test)]
#[allow(clippy::expect_used)]
mod tests {
    use std::time::Duration;

    use image::DynamicImage;
    use image::ImageFormat;

    use super::*;

    fn picture(format: ImageFormat) -> Vec<u8> {
        let mut file = Cursor::new(Vec::new());
        DynamicImage::new_rgb8(30, 20)
            .write_to(&mut file, format)
            .expect("a file");
        file.into_inner()
    }

    #[test]
    fn a_picture_says_its_size_the_right_way_up() {
        for format in [ImageFormat::Png, ImageFormat::Jpeg, ImageFormat::WebP, ImageFormat::Gif] {
            let details = details(&picture(format));
            assert_eq!((details.size, details.length), (Some((30, 20)), None), "{format:?}");
        }
        // An EXIF block that says "turn me a quarter clockwise", after the first two bytes.
        let exif: &[u8] = b"\xff\xe1\x00\x22Exif\0\0II*\0\x08\0\0\0\x01\0\x12\x01\x03\0\x01\0\0\0\x06\0\0\0\0\0\0\0";
        let photo = picture(ImageFormat::Jpeg);
        let (start, rest) = photo.split_at(2);
        let turned = details(&[start, exif, rest].concat());
        assert_eq!(turned.size, Some((20, 30)));
    }

    #[test]
    fn a_video_says_its_size_and_length_and_a_song_its_length() {
        let video = details(include_bytes!("../tests/data/small.mp4"));
        assert_eq!(video.size, Some((128, 72)));
        assert_eq!(video.length, Some(Duration::from_millis(1200)));
        let on_its_side = details(include_bytes!("../tests/data/turned.mov"));
        assert_eq!(on_its_side.size, Some((72, 128)));
        let song = details(include_bytes!("../tests/data/song.mp3"));
        assert!(song.size.is_none() && song.length.is_some());
    }

    #[test]
    fn a_file_that_says_nothing_is_sent_without() {
        let cut = picture(ImageFormat::Png);
        let cut = cut.get(..12).expect("its start");
        for file in [cut, b"a letter", b"OggS and no more", b"\0\0\0\x08moov", b""] {
            assert_eq!(details(file), MediaDetails::default());
        }
    }
}
