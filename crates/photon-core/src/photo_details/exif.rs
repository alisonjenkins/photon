//! The one thing kept from EXIF: which way up the picture goes.

/// The tag that says which way up the picture goes.
const ORIENTATION: u16 = 0x0112;
/// Upright, which needs no saying.
const UPRIGHT: u16 = 1;

/// The way up that the EXIF block `tiff` gives, unless it is upright or makes no sense.
pub fn orientation(tiff: &[u8]) -> Option<u16> {
    let little = match tiff.get(..4)? {
        b"II*\0" => true,
        b"MM\0*" => false,
        _ => return None,
    };
    let short = |at: usize| -> Option<u16> {
        let pair = tiff.get(at..at.checked_add(2)?)?.try_into().ok()?;
        Some(if little {
            u16::from_le_bytes(pair)
        } else {
            u16::from_be_bytes(pair)
        })
    };
    let four = tiff.get(4..8)?.try_into().ok()?;
    let directory = usize::try_from(if little {
        u32::from_le_bytes(four)
    } else {
        u32::from_be_bytes(four)
    })
    .ok()?;
    let first = directory.checked_add(2)?;
    (0..usize::from(short(directory)?))
        .filter_map(|entry| first.checked_add(entry.checked_mul(12)?))
        .find(|at| short(*at) == Some(ORIENTATION))
        .and_then(|at| short(at.checked_add(8)?))
        .filter(|way| (UPRIGHT.saturating_add(1)..=8).contains(way))
}

/// An EXIF block that says only `orientation`.
pub fn only(orientation: u16) -> Vec<u8> {
    let mut tiff = Vec::from(*b"MM\0*\0\0\0\x08\0\x01\x01\x12\0\x03\0\0\0\x01");
    tiff.extend(orientation.to_be_bytes());
    // The rest of the value's four bytes, then: no other directory.
    tiff.extend([0; 6]);
    tiff
}

/// An EXIF block that says nothing.
pub const EMPTY: &[u8] = b"MM\0*\0\0\0\x08\0\0\0\0\0\0";
