//! Where in a video file the samples of one of its tracks are.

use std::ops::Range;

use super::Unreadable;
use super::boxes::Fields;
use super::boxes::Part;
use super::boxes::parts;
use super::read::plus;
use super::read::take;

/// The samples of the track whose `mdia` box holds `media`, in runs of one after another. The
/// file they are in ends at `file_end`.
pub fn of(bytes: &[u8], media: &[Part], file_end: usize) -> Result<Vec<Range<usize>>, Unreadable> {
    let info = find(media, *b"minf").ok_or(Unreadable)?;
    let info = parts(bytes, info.body.clone())?;
    let table = find(&info, *b"stbl").ok_or(Unreadable)?;
    let table = parts(bytes, table.body.clone())?;
    let list = |kind: [u8; 4]| {
        find(&table, kind)
            .map(|part| take(bytes, part.body.start, part.body.len()))
            .transpose()
    };
    let mut sizes = match (list(*b"stsz")?, list(*b"stz2")?) {
        (Some(sizes), _) => Sizes::plain(sizes)?,
        (None, Some(sizes)) => Sizes::compact(sizes)?,
        (None, None) => return Err(Unreadable),
    };
    let (places, width) = match (list(*b"stco")?, list(*b"co64")?) {
        (Some(places), _) => (places, 4),
        (None, Some(places)) => (places, 8),
        (None, None) => return Err(Unreadable),
    };
    let mut places = Fields { bytes: places, at: 4 };
    let mut runs = Runs::new(list(*b"stsc")?.ok_or(Unreadable)?)?;
    let mut found = Vec::new();
    for chunk in 1..=places.next(4)? {
        let start = places.next(width)?;
        let end = plus(start, sizes.next(runs.samples_in(chunk)?)?)?;
        if end > file_end {
            return Err(Unreadable);
        }
        found.push(start..end);
    }
    // A sample that no chunk holds could be anywhere.
    if sizes.left > 0 {
        return Err(Unreadable);
    }
    Ok(found)
}

fn find(parts: &[Part], kind: [u8; 4]) -> Option<&Part> {
    parts.iter().find(|part| part.kind == kind)
}

/// How long each sample is.
struct Sizes<'a> {
    list: Fields<'a>,
    /// The length of every sample, when they are all alike.
    each: Option<usize>,
    /// How many bits one length takes in the list.
    bits: usize,
    /// How many samples are not read yet.
    left: usize,
}

impl<'a> Sizes<'a> {
    fn plain(bytes: &'a [u8]) -> Result<Self, Unreadable> {
        let mut list = Fields { bytes, at: 4 };
        let each = Some(list.next(4)?).filter(|each| *each > 0);
        let left = list.next(4)?;
        Ok(Self {
            list,
            each,
            bits: 32,
            left,
        })
    }

    fn compact(bytes: &'a [u8]) -> Result<Self, Unreadable> {
        let mut list = Fields { bytes, at: 7 };
        let bits = list.next(1)?;
        // Two lengths to a byte is something no camera is known to write.
        if !matches!(bits, 8 | 16) {
            return Err(Unreadable);
        }
        let left = list.next(4)?;
        Ok(Self {
            list,
            each: None,
            bits,
            left,
        })
    }

    /// How long the next `count` samples are together.
    fn next(&mut self, count: usize) -> Result<usize, Unreadable> {
        let count = count.min(self.left);
        self.left = self.left.saturating_sub(count);
        if let Some(each) = self.each {
            return each.checked_mul(count).ok_or(Unreadable);
        }
        let width = self.bits / 8;
        (0..count).try_fold(0, |sum, _| plus(sum, self.list.next(width)?))
    }
}

/// How many samples each chunk has, told as runs of chunks with the same number.
struct Runs<'a> {
    list: Fields<'a>,
    /// How many runs are not read yet.
    left: usize,
    samples: usize,
    /// The first chunk of the next run.
    next: Option<usize>,
}

impl<'a> Runs<'a> {
    fn new(bytes: &'a [u8]) -> Result<Self, Unreadable> {
        let mut list = Fields { bytes, at: 4 };
        let left = list.next(4)?;
        let mut runs = Self {
            list,
            left,
            samples: 0,
            next: None,
        };
        runs.read_first()?;
        Ok(runs)
    }

    /// Read where the next run starts, if there is one.
    fn read_first(&mut self) -> Result<(), Unreadable> {
        self.next = if self.left == 0 {
            None
        } else {
            Some(self.list.next(4)?)
        };
        self.left = self.left.saturating_sub(1);
        Ok(())
    }

    /// How many samples `chunk` has. Chunks are asked for in order.
    fn samples_in(&mut self, chunk: usize) -> Result<usize, Unreadable> {
        while self.next.is_some_and(|first| first <= chunk) {
            self.samples = self.list.next(4)?;
            // Which description the samples follow.
            self.list.next(4)?;
            self.read_first()?;
        }
        Ok(self.samples)
    }
}
