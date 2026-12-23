//! JPEG: keep the segments that draw the picture, and stop where it ends.

use super::Unreadable;
use super::exif;
use super::read::number;
use super::read::plus;
use super::read::take;

pub const START: &[u8] = &[0xff, 0xd8, 0xff];

const EXIF: &[u8] = b"Exif\0\0";

pub fn strip(bytes: &[u8]) -> Result<Vec<u8>, Unreadable> {
    let mut kept = Vec::with_capacity(bytes.len());
    kept.extend(take(bytes, 0, 2)?);
    let mut at = 2;
    loop {
        // Any number of ff may stand before a marker.
        while take(bytes, plus(at, 1)?, 1)? == [0xff] {
            at = plus(at, 1)?;
        }
        let &[0xff, marker] = take(bytes, at, 2)? else {
            return Err(Unreadable);
        };
        match marker {
            // The picture ends. Phones put a second picture, or a clip, after it.
            0xd9 => {
                kept.extend([0xff, marker]);
                return Ok(kept);
            }
            0x01 | 0xd0..=0xd7 => {
                kept.extend([0xff, marker]);
                at = plus(at, 2)?;
                continue;
            }
            _ => {}
        }
        let len = number(bytes, plus(at, 2)?, 2)?;
        let end = plus(plus(at, 2)?, len)?;
        let segment = take(bytes, at, plus(len, 2)?)?;
        let body = segment.get(4..).ok_or(Unreadable)?;
        if draws(marker, body) {
            kept.extend(segment);
        } else if let Some(way) = body.strip_prefix(EXIF).and_then(exif::orientation) {
            let tiff = exif::only(way);
            let len = u16::try_from(tiff.len().saturating_add(8)).map_err(|_| Unreadable)?;
            kept.extend([0xff, 0xe1]);
            kept.extend(len.to_be_bytes());
            kept.extend(EXIF);
            kept.extend(tiff);
        }
        at = end;
        if marker == 0xda {
            let pixels = bytes.get(at..).ok_or(Unreadable)?;
            let Some(len) = scan_len(pixels) else {
                // Cut off in its pixels: what came still shows.
                kept.extend(pixels);
                return Ok(kept);
            };
            kept.extend(take(bytes, at, len)?);
            at = plus(at, len)?;
        }
    }
}

/// Whether the segment is needed to draw the picture as meant.
fn draws(marker: u8, body: &[u8]) -> bool {
    match marker {
        0xe0 => body.starts_with(b"JFIF\0"),
        0xe2 => body.starts_with(b"ICC_PROFILE\0"),
        // Adobe's says how the colours are stored.
        0xee => body.starts_with(b"Adobe"),
        0xe1..=0xef | 0xfe => false,
        _ => true,
    }
}

/// How far the pixels run before the next marker: ff with 00 is a pixel byte, and ff with d0 to
/// d7 a mark between pixels.
fn scan_len(pixels: &[u8]) -> Option<usize> {
    pixels.windows(2).position(|pair| {
        matches!(pair, &[0xff, next] if !matches!(next, 0 | 0xd0..=0xd7 | 0xff))
    })
}
