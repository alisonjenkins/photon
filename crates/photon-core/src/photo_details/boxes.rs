//! HEIC, AVIF, MP4 and MOV: files of boxes that say where in the file other parts are.
//!
//! Taking bytes out would move those parts, so details are blanked where they stand.

use std::ops::Range;

use super::Unreadable;
use super::exif;
use super::read::number;
use super::read::plus;
use super::read::take;

/// One box: what it is, where that is written, and what is in it.
struct Part {
    kind: [u8; 4],
    kind_at: usize,
    body: Range<usize>,
}

pub fn is_picture_or_video(bytes: &[u8]) -> bool {
    match bytes.get(4..8) {
        // Music and audio books keep their title and cover where a video keeps its place.
        Some(b"ftyp") => !matches!(bytes.get(8..12), Some(b"M4A " | b"M4B " | b"M4P ")),
        // Old MOV files start with any of these.
        Some(b"moov" | b"mdat" | b"wide" | b"pnot") => true,
        _ => false,
    }
}

pub fn strip(bytes: &mut [u8]) -> Result<(), Unreadable> {
    let mut blank = Vec::new();
    let mut items = Vec::new();
    for part in parts(bytes, 0..bytes.len())? {
        match &part.kind {
            b"moov" => {
                for part in parts(bytes, part.body)? {
                    if part.kind == *b"trak" {
                        blank.extend(parts(bytes, part.body)?.into_iter().filter(tells));
                    } else if tells(&part) {
                        blank.push(part);
                    }
                }
            }
            b"meta" => items.extend(details_of(bytes, part.body)?),
            // A phone's short clip, inside its picture.
            b"mpvd" => blank.push(part),
            _ if tells(&part) => blank.push(part),
            _ => {}
        }
    }
    for part in blank {
        let kind = plus(part.kind_at, 4)?;
        bytes
            .get_mut(part.kind_at..kind)
            .ok_or(Unreadable)?
            .copy_from_slice(b"free");
        bytes.get_mut(part.body).ok_or(Unreadable)?.fill(0);
    }
    for item in items {
        let item = bytes.get_mut(item).ok_or(Unreadable)?;
        item.fill(0);
        // Four zeros, then EXIF that says nothing, so that a strict reader still finds some.
        if let Some(start) = item.get_mut(4..)
            && let Some(start) = start.get_mut(..exif::EMPTY.len())
        {
            start.copy_from_slice(exif::EMPTY);
        }
    }
    Ok(())
}

/// Whether the box tells about the video rather than being part of it.
const fn tells(part: &Part) -> bool {
    matches!(&part.kind, b"meta" | b"udta" | b"uuid")
}

/// The boxes one after another in `within`.
fn parts(bytes: &[u8], within: Range<usize>) -> Result<Vec<Part>, Unreadable> {
    let mut found = Vec::new();
    let mut at = within.start;
    // MOV may end a list of boxes with four zeros.
    while plus(at, 8)? <= within.end {
        let kind_at = plus(at, 4)?;
        let kind = take(bytes, kind_at, 4)?
            .try_into()
            .map_err(|_| Unreadable)?;
        let (head, end) = match number(bytes, at, 4)? {
            0 => (8, within.end),
            1 => (16, plus(at, number(bytes, plus(at, 8)?, 8)?)?),
            len => (8, plus(at, len)?),
        };
        let start = plus(at, head)?;
        if end < start || end > within.end {
            return Err(Unreadable);
        }
        found.push(Part {
            kind,
            kind_at,
            body: start..end,
        });
        at = end;
    }
    Ok(found)
}

/// Where the EXIF and XMP of the picture file whose `meta` box is `body` are.
fn details_of(bytes: &[u8], body: Range<usize>) -> Result<Vec<Range<usize>>, Unreadable> {
    // A version and flags come first.
    let inside = parts(bytes, plus(body.start, 4)?..body.end)?;
    let find = |kind: &[u8; 4]| {
        inside
            .iter()
            .find(|part| part.kind == *kind)
            .map(|part| part.body.clone())
    };
    let Some(names) = find(b"iinf") else {
        return Ok(Vec::new());
    };
    let wanted = named_details(bytes, names)?;
    if wanted.is_empty() {
        return Ok(Vec::new());
    }
    let places = find(b"iloc").ok_or(Unreadable)?;
    let data = find(b"idat").map(|data| data.start);
    let found = places_of(take(bytes, places.start, places.len())?, &wanted, data)?;
    if found.iter().any(|place| place.end > bytes.len()) {
        return Err(Unreadable);
    }
    Ok(found)
}

/// The numbers of the items in the list `names` that hold EXIF or XMP.
fn named_details(bytes: &[u8], names: Range<usize>) -> Result<Vec<usize>, Unreadable> {
    let count = if number(bytes, names.start, 1)? == 0 { 2 } else { 4 };
    let first = plus(plus(names.start, 4)?, count)?;
    let mut wanted = Vec::new();
    for entry in parts(bytes, first..names.end)? {
        if entry.kind != *b"infe" {
            continue;
        }
        let at = entry.body.start;
        let id = match number(bytes, at, 1)? {
            2 => 2,
            3 => 4,
            _ => return Err(Unreadable),
        };
        // After the item's number come two bytes on how it is protected, then what it is.
        let kind = take(bytes, plus(plus(at, 6)?, id)?, 4)?;
        if matches!(kind, b"Exif" | b"mime" | b"uri ") {
            wanted.push(number(bytes, plus(at, 4)?, id)?);
        }
    }
    Ok(wanted)
}

/// Where the items `wanted` are in the file, from its list of places. `data` is where the items
/// kept beside the list start.
fn places_of(
    list: &[u8],
    wanted: &[usize],
    data: Option<usize>,
) -> Result<Vec<Range<usize>>, Unreadable> {
    let mut list = Fields { bytes: list, at: 0 };
    let version = list.next(1)?;
    list.next(3)?;
    let widths = list.next(2)?;
    let width = |shift: u32| (widths >> shift) & 0xf;
    let (offset, length, base) = (width(12), width(8), width(4));
    let index = if version == 0 { 0 } else { width(0) };
    let id = if version < 2 { 2 } else { 4 };
    let mut found = Vec::new();
    let mut missing = wanted.to_vec();
    for _ in 0..list.next(id)? {
        let item = list.next(id)?;
        let how = if version == 0 { 0 } else { list.next(2)? & 0xf };
        let elsewhere = list.next(2)? != 0;
        let base = list.next(base)?;
        let extents = list.next(2)?;
        let is_wanted = wanted.contains(&item);
        let from = match (is_wanted, how, elsewhere) {
            (true, 0, false) => base,
            (true, 1, false) => plus(base, data.ok_or(Unreadable)?)?,
            (true, ..) => return Err(Unreadable),
            (false, ..) => 0,
        };
        for _ in 0..extents {
            list.next(index)?;
            let start = list.next(offset)?;
            let len = list.next(length)?;
            if is_wanted {
                // No length means the whole file, which cannot be blanked.
                if len == 0 {
                    return Err(Unreadable);
                }
                let start = plus(from, start)?;
                found.push(start..plus(start, len)?);
            }
        }
        missing.retain(|id| *id != item);
    }
    if missing.is_empty() {
        Ok(found)
    } else {
        Err(Unreadable)
    }
}

/// Numbers read one after another.
struct Fields<'a> {
    bytes: &'a [u8],
    at: usize,
}

impl Fields<'_> {
    fn next(&mut self, len: usize) -> Result<usize, Unreadable> {
        let value = number(self.bytes, self.at, len)?;
        self.at = plus(self.at, len)?;
        Ok(value)
    }
}
