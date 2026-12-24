//! PNG: keep the chunks that draw the picture.

use super::Unreadable;
use super::exif;
use super::read::number;
use super::read::plus;
use super::read::take;

pub const START: &[u8] = b"\x89PNG\r\n\x1a\n";

/// The optional chunks that change how the picture looks: colour, transparency, its size on
/// paper, and the frames of an animation.
const LOOKS: [&[u8]; 16] = [
    b"acTL", b"bKGD", b"cHRM", b"cICP", b"cLLI", b"fcTL", b"fdAT", b"gAMA", b"hIST", b"iCCP",
    b"mDCV", b"pHYs", b"sBIT", b"sPLT", b"sRGB", b"tRNS",
];

pub fn strip(bytes: &[u8]) -> Result<Vec<u8>, Unreadable> {
    let mut kept = Vec::with_capacity(bytes.len());
    kept.extend(START);
    let mut at = START.len();
    loop {
        let len = number(bytes, at, 4)?;
        let kind = take(bytes, plus(at, 4)?, 4)?;
        // Its length, its kind and its checksum are 4 bytes each.
        let whole = take(bytes, at, plus(len, 12)?)?;
        // A chunk no reader may skip starts with a capital.
        let needed = kind.first().is_some_and(u8::is_ascii_uppercase);
        if needed || LOOKS.contains(&kind) {
            kept.extend(whole);
        } else if kind == b"eXIf"
            && let Some(way) = exif::orientation(take(bytes, plus(at, 8)?, len)?)
        {
            let tiff = exif::only(way);
            kept.extend(u32::try_from(tiff.len()).map_err(|_| Unreadable)?.to_be_bytes());
            let mut summed = Vec::from(*b"eXIf");
            summed.extend(tiff);
            kept.extend(&summed);
            kept.extend(checksum(&summed).to_be_bytes());
        }
        if kind == b"IEND" {
            return Ok(kept);
        }
        at = plus(at, whole.len())?;
    }
}

/// PNG's checksum (CRC-32), a bit at a time: it is only ever used on a few bytes.
pub fn checksum(bytes: &[u8]) -> u32 {
    !bytes.iter().fold(u32::MAX, |sum, byte| {
        (0..8).fold(sum ^ u32::from(*byte), |sum, _| {
            let half = sum >> 1;
            if sum & 1 == 1 { half ^ 0xedb8_8320 } else { half }
        })
    })
}
