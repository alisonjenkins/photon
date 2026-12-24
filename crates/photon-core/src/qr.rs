//! Draws a QR code as a picture.

use std::sync::Arc;

use photon_api::media::Picture;
use qrcode::bits::Bits;
use qrcode::types::Color;
use qrcode::{EcLevel, QrCode, Version};

/// The white squares a scanner needs around the code.
const BORDER: usize = 4;
/// The largest size of code there is.
const LARGEST: i16 = 40;
const WHITE: [u8; 4] = [255; 4];
const BLACK: [u8; 4] = [0, 0, 0, 255];

/// `bytes` as a code, one pixel for each square, with its white border; `None` when they are
/// too many for one.
///
/// They go in as plain bytes. `QrCode::new` would cut them into parts of different kinds, and
/// some phones then read the bytes wrong.
pub fn picture(bytes: &[u8]) -> Option<Picture> {
    let code = (1..=LARGEST).find_map(|size| {
        let mut bits = Bits::new(Version::Normal(size));
        bits.push_byte_data(bytes).ok()?;
        bits.push_terminator(EcLevel::L).ok()?;
        QrCode::with_bits(bits, EcLevel::L).ok()
    })?;
    let width = code.width();
    let squares = code.to_colors();
    let side = width.saturating_add(BORDER.saturating_mul(2));
    let border = || std::iter::repeat_n(WHITE, BORDER);
    let edge = || std::iter::repeat_n(WHITE, side.saturating_mul(BORDER));
    let rows = squares.chunks(width).flat_map(|row| {
        let row = row.iter().map(|square| match square {
            Color::Dark => BLACK,
            Color::Light => WHITE,
        });
        border().chain(row).chain(border())
    });
    let rgba: Arc<[u8]> = edge().chain(rows).chain(edge()).flatten().collect();
    let side = u32::try_from(side).ok()?;
    Some(Picture {
        width: side,
        height: side,
        rgba,
    })
}

#[cfg(test)]
mod tests {
    #![allow(clippy::arithmetic_side_effects, clippy::expect_used)]

    use super::*;

    fn is_dark(picture: &Picture, x: usize, y: usize) -> bool {
        let side = usize::try_from(picture.width).expect("a small picture");
        let pixel = picture.rgba.chunks(4).nth(y * side + x);
        pixel.expect("inside the picture") == BLACK
    }

    #[test]
    fn a_code_has_its_corner_mark_inside_a_white_border() {
        let picture = picture(b"MATRIX and some bytes \x00\xff").expect("it fits");
        assert_eq!(picture.width, picture.height);
        let side = usize::try_from(picture.width).expect("a small picture");
        assert_eq!(picture.rgba.len(), side * side * 4);
        for at in 0..side {
            for edge in 0..BORDER {
                assert!(!is_dark(&picture, at, edge));
                assert!(!is_dark(&picture, edge, at));
                assert!(!is_dark(&picture, at, side - 1 - edge));
                assert!(!is_dark(&picture, side - 1 - edge, at));
            }
        }
        // The top left mark: a dark ring of 7 squares, then a light one.
        for at in 0..7 {
            assert!(is_dark(&picture, BORDER + at, BORDER));
            assert!(is_dark(&picture, BORDER, BORDER + at));
        }
        assert!(!is_dark(&picture, BORDER + 1, BORDER + 1));
        assert!(is_dark(&picture, BORDER + 2, BORDER + 2));
    }

    #[test]
    fn more_bytes_make_a_larger_code_until_they_do_not_fit() {
        let small = picture(&[7; 20]).expect("it fits");
        let large = picture(&[7; 400]).expect("it fits");
        assert!(small.width < large.width);
        assert_eq!(picture(&[7; 4000]), None);
    }
}
