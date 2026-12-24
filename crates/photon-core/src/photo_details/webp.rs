//! WebP: keep the chunks that draw the picture.

use super::Unreadable;
use super::exif;
use super::read::plus;
use super::read::take;

/// `RIFF`, the size of the rest, `WEBP`.
const HEADER: usize = 12;
/// In the picture's flags: it has EXIF, and it has XMP.
const HAS_EXIF: u8 = 0x08;
const HAS_XMP: u8 = 0x04;

const DRAWS: [&[u8]; 7] = [
    b"ALPH", b"ANIM", b"ANMF", b"ICCP", b"VP8 ", b"VP8L", b"VP8X",
];

pub fn is(bytes: &[u8]) -> bool {
    bytes.starts_with(b"RIFF") && bytes.get(8..HEADER) == Some(b"WEBP")
}

pub fn strip(bytes: &[u8]) -> Result<Vec<u8>, Unreadable> {
    let end = plus(size(bytes, 4)?, 8)?;
    let bytes = take(bytes, 0, end)?;
    let mut chunks = Vec::with_capacity(bytes.len());
    let mut way = None;
    let mut at = HEADER;
    while at < end {
        let kind = take(bytes, at, 4)?;
        let len = size(bytes, plus(at, 4)?)?;
        let body = take(bytes, plus(at, 8)?, len)?;
        if DRAWS.contains(&kind) {
            put(&mut chunks, kind, body)?;
        } else if kind == b"EXIF" {
            // Some writers put JPEG's mark before the block.
            way = exif::orientation(body.strip_prefix(b"Exif\0\0").unwrap_or(body));
        }
        // A chunk of odd length has a byte after it.
        at = plus(plus(at, 8)?, len.next_multiple_of(2))?;
    }
    if chunks.starts_with(b"VP8X")
        && let Some(flags) = chunks.get_mut(8)
    {
        *flags &= !(HAS_EXIF | HAS_XMP);
        if let Some(way) = way {
            *flags |= HAS_EXIF;
            put(&mut chunks, b"EXIF", &exif::only(way))?;
        }
    }
    let mut kept = Vec::with_capacity(plus(chunks.len(), HEADER)?);
    kept.extend(b"RIFF");
    kept.extend(sized(plus(chunks.len(), 4)?)?);
    kept.extend(b"WEBP");
    kept.extend(chunks);
    Ok(kept)
}

fn put(chunks: &mut Vec<u8>, kind: &[u8], body: &[u8]) -> Result<(), Unreadable> {
    chunks.extend(kind);
    chunks.extend(sized(body.len())?);
    chunks.extend(body);
    if !body.len().is_multiple_of(2) {
        chunks.push(0);
    }
    Ok(())
}

/// The little-endian size at `at`.
fn size(bytes: &[u8], at: usize) -> Result<usize, Unreadable> {
    let four = take(bytes, at, 4)?.try_into().map_err(|_| Unreadable)?;
    usize::try_from(u32::from_le_bytes(four)).map_err(|_| Unreadable)
}

fn sized(len: usize) -> Result<[u8; 4], Unreadable> {
    u32::try_from(len)
        .map(u32::to_le_bytes)
        .map_err(|_| Unreadable)
}
