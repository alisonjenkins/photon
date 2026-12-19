//! The picture a paste attaches: clipboard pixels become a PNG with a small preview, and a
//! browser's pasted file stays as it is.
#![allow(clippy::expect_used)]

use photon_core::client_port::ClientPortError;
use photon_native::clipboard::{
    PASTED_NAME, extension, from_file, from_rgba,
};

const LIMIT: u64 = 100 * 1024 * 1024;

#[test]
fn clipboard_pixels_become_a_png_with_a_small_preview() {
    let rgba = [0, 128, 255, 255].repeat(1000 * 500);

    let image = from_rgba(1000, 500, rgba, LIMIT).expect("encodes");

    assert_eq!(&*image.filename, "image.png");
    let decoded = image::load_from_memory(&image.bytes).expect("a PNG");
    assert_eq!((decoded.width(), decoded.height()), (1000, 500));
    let preview = image.preview.expect("a preview");
    assert!(preview.width <= 240 && preview.height <= 240);
    assert_eq!(preview.width, 240, "keeps its shape");
}

#[test]
fn pixels_that_do_not_fill_the_picture_are_refused() {
    assert!(from_rgba(4, 4, vec![0; 3], LIMIT).is_err());
}

#[test]
fn a_picture_over_the_limit_is_refused_by_name() {
    let rgba = [7, 7, 7, 255].repeat(64);
    assert!(matches!(
        from_rgba(8, 8, rgba, 10),
        Err(ClientPortError::FileTooLarge { filename, .. }) if filename == "image.png"
    ));
    assert!(matches!(
        from_file("big.png", vec![0; 11], 10),
        Err(ClientPortError::FileTooLarge { filename, .. }) if filename == "big.png"
    ));
}

#[test]
fn a_browser_file_with_no_name_is_called_image_png() {
    let image = from_file("", vec![1], LIMIT).expect("small");
    assert_eq!(&*image.filename, "image.png");
    assert!(image.preview.is_none(), "not a picture that decodes");
}

#[test]
fn the_preview_label_names_the_file_its_size_and_the_keys() {
    let image = from_file("shot.png", vec![0; 2048], LIMIT).expect("small");
    assert_eq!(
        image.label(),
        "shot.png \u{b7} 2.0 KB \u{b7} Enter to send, Esc to remove"
    );
}

#[test]
fn a_browser_file_that_decodes_gets_a_preview() {
    let mut png = Vec::new();
    image::RgbaImage::from_pixel(600, 300, image::Rgba([1, 2, 3, 255]))
        .write_to(&mut std::io::Cursor::new(&mut png), image::ImageFormat::Png)
        .expect("encode test png");
    let image = from_file("shot.png", png.clone(), LIMIT).expect("small");
    assert_eq!(&*image.bytes, png.as_slice(), "the file is sent as it is");
    let preview = image.preview.expect("a preview");
    assert_eq!((preview.width, preview.height), (240, 120));
    assert_eq!(preview.rgba.len(), 240 * 120 * 4);
}

#[test]
fn a_picture_at_the_limit_is_kept() {
    assert!(from_file("edge.png", vec![0; 10], 10).is_ok());
    let rgba = [7, 7, 7, 255].repeat(64);
    let png = from_rgba(8, 8, rgba.clone(), LIMIT).expect("encodes").bytes;
    let exact = u64::try_from(png.len()).expect("small");
    assert!(from_rgba(8, 8, rgba, exact).is_ok(), "a PNG of exactly the limit");
}

#[test]
fn the_refusal_names_the_limit_in_mebibytes() {
    let limit = 3 * 1024 * 1024;
    let refused = from_file("big.bin", vec![0; 3 * 1024 * 1024 + 1], limit);
    assert!(
        matches!(refused, Err(ClientPortError::FileTooLarge { limit_mib: 3, .. })),
        "{refused:?}"
    );
}

#[test]
fn a_pictures_media_type_names_its_extension() {
    assert_eq!(extension("image/jpeg"), "jpg");
    assert_eq!(extension("image/svg+xml"), "svg");
    assert_eq!(extension("image/webp"), "webp");
    assert_eq!(extension("text/plain"), "png");
    assert_eq!(PASTED_NAME, "image.png");
}
