//! HEIC, AVIF, MP4 and MOV: files of boxes that say where in the file other parts are.
//!
//! Taking bytes out would move those parts, so details are blanked where they stand.

use std::io::Cursor;
use std::io::Read;
use std::io::Seek;
use std::io::SeekFrom;
use std::ops::Range;

use super::Unreadable;
use super::exif;
use super::samples;
use super::read::number;
use super::read::plus;
use super::read::take;

/// One box: what it is, where that is written, and what is in it.
pub struct Part {
    pub kind: [u8; 4],
    kind_at: usize,
    pub body: Range<usize>,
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

/// Blank the details in the picture or video `bytes`.
pub fn strip(bytes: &mut [u8]) -> Result<(), Unreadable> {
    let blanks = Blanks::find(&mut Cursor::new(&*bytes))?;
    blanks.lay(0, bytes);
    Ok(())
}

/// The most of a file that is held at once to look for its details. The lists of a video of many
/// hours are far smaller.
const MOST_HELD: usize = 512 * 1024 * 1024;
/// The most parts a file is followed through.
const MOST_PARTS: usize = 1_000_000;

/// Where the details of a file are, and what goes there instead.
#[derive(Debug, Default)]
pub struct Blanks(Vec<Blank>);

/// Bytes to make zeros of, but for `says` that many bytes in.
#[derive(Debug)]
struct Blank {
    place: Range<usize>,
    skip: usize,
    says: &'static [u8],
}

impl Blanks {
    /// Look for the details of the picture or video `file`. Only the parts that can tell of them
    /// are read.
    pub fn find(file: &mut (impl Read + Seek)) -> Result<Self, Unreadable> {
        let end = file.seek(SeekFrom::End(0)).map_err(|_| Unreadable)?;
        let end = usize::try_from(end).map_err(|_| Unreadable)?;
        let top = top_parts(file, end)?;
        let in_pieces = top.iter().any(|part| part.kind == *b"moof");
        let mut found = Found {
            end,
            ..Found::default()
        };
        for part in top {
            match &part.kind {
                b"moov" => {
                    let bytes = held(file, &part.body)?;
                    found.from = part.body.start;
                    movie(&bytes, in_pieces, &mut found)?;
                    found.from = 0;
                }
                b"meta" => {
                    let bytes = held(file, &part.body)?;
                    found.items.extend(details_of(&bytes, part.body.start, end)?);
                }
                b"ftyp" | b"styp" | b"mdat" | b"moof" | b"mfra" | b"sidx" | b"ssix" | b"wide"
                | b"pnot" | b"PICT" => {}
                // Among these a phone's short clip, inside its picture.
                _ => found.hide(&part)?,
            }
        }
        Ok(found.blanks())
    }

    /// Blank what is in `bytes`, which stand at `at` in the file.
    pub fn lay(&self, at: usize, bytes: &mut [u8]) {
        for blank in &self.0 {
            let place = blank.place.clone();
            if let Some((part, _)) = shared(at, bytes, place.start, place.len()) {
                part.fill(0);
            }
            let says = place.start.saturating_add(blank.skip);
            if let Some((part, from)) = shared(at, bytes, says, blank.says.len())
                && let Some(says) = blank.says.get(from..)
            {
                for (to, says) in part.iter_mut().zip(says) {
                    *to = *says;
                }
            }
        }
    }
}

/// What of the `len` bytes at `start` of a file is in `bytes`, which stand at `at`, and how many
/// of the `len` come before that.
fn shared(at: usize, bytes: &mut [u8], start: usize, len: usize) -> Option<(&mut [u8], usize)> {
    let end = start.saturating_add(len).saturating_sub(at).min(bytes.len());
    let first = start.saturating_sub(at);
    let part = bytes.get_mut(first..end)?;
    Some((part, at.saturating_sub(start)))
}

/// The part `place` of `file`.
fn held(file: &mut (impl Read + Seek), place: &Range<usize>) -> Result<Vec<u8>, Unreadable> {
    if place.len() > MOST_HELD {
        return Err(Unreadable);
    }
    let start = u64::try_from(place.start).map_err(|_| Unreadable)?;
    file.seek(SeekFrom::Start(start)).map_err(|_| Unreadable)?;
    let mut bytes = vec![0; place.len()];
    file.read_exact(&mut bytes).map_err(|_| Unreadable)?;
    Ok(bytes)
}

/// The boxes of `file`, which is `end` bytes long, without what is in them.
fn top_parts(file: &mut (impl Read + Seek), end: usize) -> Result<Vec<Part>, Unreadable> {
    let mut found = Vec::new();
    let mut at = 0;
    while plus(at, 8)? <= end {
        if found.len() >= MOST_PARTS {
            return Err(Unreadable);
        }
        let head = held(file, &(at..plus(at, 16)?.min(end)))?;
        let part = part_at(&head, at, end)?;
        at = part.body.end;
        found.push(part);
    }
    Ok(found)
}

/// What is to be blanked.
#[derive(Default)]
struct Found {
    /// How long the file is.
    end: usize,
    /// Where in the file the bytes looked through now start.
    from: usize,
    boxes: Vec<Blank>,
    /// The EXIF and XMP of a picture.
    items: Vec<Range<usize>>,
    /// Times, and what a blanked track says while the video plays.
    runs: Vec<Range<usize>>,
}

impl Found {
    /// Make free space of `part` of the bytes looked through.
    fn hide(&mut self, part: &Part) -> Result<(), Unreadable> {
        let kind_at = plus(self.from, part.kind_at)?;
        let place = |place: Range<usize>, says| Blank {
            place,
            skip: 0,
            says,
        };
        self.boxes.push(place(kind_at..plus(kind_at, 4)?, b"free"));
        let body = plus(self.from, part.body.start)?..plus(self.from, part.body.end)?;
        self.boxes.push(place(body, b""));
        Ok(())
    }

    /// Blank `run` of the bytes looked through.
    fn clear(&mut self, run: &Range<usize>) -> Result<(), Unreadable> {
        let run = plus(self.from, run.start)?..plus(self.from, run.end)?;
        self.runs.push(run);
        Ok(())
    }

    fn blanks(self) -> Blanks {
        let runs = self.runs.into_iter().map(|place| Blank {
            place,
            skip: 0,
            says: b"",
        });
        // Four zeros, then EXIF that says nothing, so that a strict reader still finds some.
        let items = self.items.into_iter().map(|place| {
            let fits = place.len() >= exif::EMPTY.len().saturating_add(4);
            Blank {
                place,
                skip: 4,
                says: if fits { exif::EMPTY } else { b"" },
            }
        });
        Blanks(self.boxes.into_iter().chain(runs).chain(items).collect())
    }
}

/// Look through `bytes`, the content of the `moov` box. `in_pieces` is whether the video is
/// split into parts that each say where their own samples are.
fn movie(bytes: &[u8], in_pieces: bool, found: &mut Found) -> Result<(), Unreadable> {
    for part in parts(bytes, 0..bytes.len())? {
        match &part.kind {
            b"mvhd" => found.clear(&times(bytes, &part)?)?,
            b"trak" => track(bytes, &part, in_pieces, found)?,
            b"iods" | b"mvex" => {}
            // The place is spread through the video, or everything here is compressed.
            b"gps " | b"cmov" => return Err(Unreadable),
            _ => found.hide(&part)?,
        }
    }
    Ok(())
}

/// Look through one track. Only pictures and sound stay: cameras write the place into tracks of
/// data, and some into subtitles.
fn track(
    bytes: &[u8],
    track: &Part,
    in_pieces: bool,
    found: &mut Found,
) -> Result<(), Unreadable> {
    let inside = parts(bytes, track.body.clone())?;
    let media = inside.iter().find(|part| part.kind == *b"mdia");
    let media = parts(bytes, media.ok_or(Unreadable)?.body.clone())?;
    let handler = media.iter().find(|part| part.kind == *b"hdlr");
    let handler = plus(handler.ok_or(Unreadable)?.body.start, 8)?;
    if !matches!(take(bytes, handler, 4)?, b"vide" | b"auxv" | b"soun") {
        if in_pieces {
            return Err(Unreadable);
        }
        found.runs.extend(samples::of(bytes, &media, found.end)?);
        return found.hide(track);
    }
    for part in inside.into_iter().chain(media) {
        match &part.kind {
            b"tkhd" | b"mdhd" => found.clear(&times(bytes, &part)?)?,
            b"mdia" | b"hdlr" | b"minf" | b"elng" | b"edts" | b"tref" | b"trgr" | b"tapt"
            | b"clip" | b"matt" | b"load" => {}
            _ => found.hide(&part)?,
        }
    }
    Ok(())
}

/// Where the header `part` says when it was made and last changed. Zeros say that is not known.
fn times(bytes: &[u8], part: &Part) -> Result<Range<usize>, Unreadable> {
    let len = if number(bytes, part.body.start, 1)? == 1 { 16 } else { 8 };
    let start = plus(part.body.start, 4)?;
    let end = plus(start, len)?;
    if end > part.body.end {
        return Err(Unreadable);
    }
    Ok(start..end)
}

/// The boxes one after another in `within`.
pub fn parts(bytes: &[u8], within: Range<usize>) -> Result<Vec<Part>, Unreadable> {
    let mut found = Vec::new();
    let mut at = within.start;
    // MOV may end a list of boxes with four zeros.
    while plus(at, 8)? <= within.end {
        let part = part_at(bytes.get(at..).ok_or(Unreadable)?, at, within.end)?;
        at = part.body.end;
        found.push(part);
    }
    Ok(found)
}

/// The box at `at`, whose first bytes are `head`, in a list that ends at `end`.
fn part_at(head: &[u8], at: usize, end: usize) -> Result<Part, Unreadable> {
    let kind = take(head, 4, 4)?.try_into().map_err(|_| Unreadable)?;
    let (before, stop) = match number(head, 0, 4)? {
        0 => (8, end),
        1 => (16, plus(at, number(head, 8, 8)?)?),
        len => (8, plus(at, len)?),
    };
    let start = plus(at, before)?;
    if stop < start || stop > end {
        return Err(Unreadable);
    }
    Ok(Part {
        kind,
        kind_at: plus(at, 4)?,
        body: start..stop,
    })
}

/// Where the EXIF and XMP of the picture file are whose `meta` box holds `bytes`, `from` bytes
/// into the file. The file ends at `end`.
fn details_of(bytes: &[u8], from: usize, end: usize) -> Result<Vec<Range<usize>>, Unreadable> {
    // A version and flags come first.
    let inside = parts(bytes, 4..bytes.len())?;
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
    let data = find(b"idat").map(|data| plus(from, data.start)).transpose()?;
    let found = places_of(take(bytes, places.start, places.len())?, &wanted, data)?;
    if found.iter().any(|place| place.end > end) {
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
pub struct Fields<'a> {
    pub bytes: &'a [u8],
    pub at: usize,
}

impl Fields<'_> {
    pub fn next(&mut self, len: usize) -> Result<usize, Unreadable> {
        let value = number(self.bytes, self.at, len)?;
        self.at = plus(self.at, len)?;
        Ok(value)
    }
}
