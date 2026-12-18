//! The decode limit on the longest side: a picture past it is shrunk on either axis, and one
//! within it comes back as decoded, with no GUI.
#![cfg(feature = "fake")]
#![allow(clippy::expect_used)]

use std::io::Cursor;

use photon_core::picture::decode_within;

fn source(width: u32, height: u32) -> image::RgbaImage {
    image::RgbaImage::from_fn(width, height, |x, y| {
        let byte = |v: u32| u8::try_from(v & 0xff).expect("masked to a byte");
        image::Rgba([
            byte(x.wrapping_mul(37)),
            byte(y.wrapping_mul(91)),
            byte(x.wrapping_add(y).wrapping_mul(13)),
            255,
        ])
    })
}

fn png_of(picture: &image::RgbaImage) -> Vec<u8> {
    let mut bytes = Vec::new();
    picture
        .write_to(&mut Cursor::new(&mut bytes), image::ImageFormat::Png)
        .expect("encode test png");
    bytes
}

#[test]
fn a_picture_taller_than_the_limit_shrinks_its_height() {
    let bytes = png_of(&source(10, 2048));
    let image = decode_within(&bytes, 1024).expect("decodes");
    assert_eq!((image.width(), image.height()), (5, 1024));
}

#[test]
fn a_picture_wider_than_the_limit_shrinks_its_width() {
    let bytes = png_of(&source(2048, 10));
    let image = decode_within(&bytes, 1024).expect("decodes");
    assert_eq!((image.width(), image.height()), (1024, 5));
}

#[test]
fn a_picture_exactly_at_the_limit_is_kept_pixel_for_pixel() {
    let wide = source(4, 2);
    let image = decode_within(&png_of(&wide), 4).expect("decodes");
    assert_eq!(image.to_rgba8().as_raw(), wide.as_raw());

    let tall = source(2, 4);
    let image = decode_within(&png_of(&tall), 4).expect("decodes");
    assert_eq!(image.to_rgba8().as_raw(), tall.as_raw());
}
