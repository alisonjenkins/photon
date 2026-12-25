//! The pieces of an MP4 that was written bit by bit: its index says little, and each fragment
//! (`moof`) brings its own (ISO 14496-12, 8.8). Browsers and screen recorders write them, as
//! such a file is whole at any moment.

use std::time::Duration;

use photon_platform::video_player::Piece;

use super::Bytes;
use super::MOST_PIECES;
use super::time;

/// The flag of a piece that needs those before it.
const NEEDS_OTHERS: u32 = 0x1_0000;

/// What the pieces of a track are like unless they say otherwise.
#[derive(Debug, Clone, Copy, Default)]
struct Usual {
    lasts: u32,
    size: u32,
    flags: u32,
}

/// The number other boxes call a track by.
pub(super) fn number_of(track: Bytes<'_>) -> Option<u32> {
    let (version, mut rest) = track.find(*b"tkhd")?.versioned()?;
    rest.take(if version == 1 { 16 } else { 8 })?;
    rest.u32()
}

/// What the index says of the fragments of track `number`, or `None` when there are none.
fn usual(movie: Bytes<'_>, number: u32) -> Option<Usual> {
    let extends = movie.find(*b"mvex")?.boxes().filter(|(name, _)| name == b"trex");
    extends.filter_map(|(_, held)| held.versioned()).find_map(|(_, mut rest)| {
        let (track, _) = (rest.u32()?, rest.u32()?);
        let usual = Usual {
            lasts: rest.u32()?,
            size: rest.u32()?,
            flags: rest.u32()?,
        };
        (track == number).then_some(usual)
    })
}

/// The flags of a box that has them, and what follows.
fn flagged(mut held: Bytes<'_>) -> Option<(u32, Bytes<'_>)> {
    Some((held.u32()? & 0x00ff_ffff, held))
}

/// Reads the next number if `flag` says that it is there.
fn said(rest: &mut Bytes<'_>, flags: u32, flag: u32) -> Option<Option<u32>> {
    if flags & flag == 0 {
        return Some(None);
    }
    rest.u32().map(Some)
}

/// A track while its fragments are read.
struct Track<'a> {
    pieces: &'a mut Vec<Piece>,
    usual: Usual,
    scale: u32,
    /// When the track starts, and how much of its front is left out.
    starts: (Duration, Duration),
    /// How many bytes the file has.
    size: usize,
    decoded_at: u64,
}

impl Track<'_> {
    /// Reads a run (`trun`), which starts at `from` unless it says how far from `base` it does.
    /// Gives where it ends. `None` ends the reading: it is damaged or cut off.
    fn run(&mut self, held: Bytes<'_>, base: usize, from: usize, usual: Usual) -> Option<usize> {
        let (flags, mut rest) = flagged(held)?;
        let count = rest.u32()?;
        let mut start = match said(&mut rest, flags, 1)? {
            Some(offset) => {
                let offset = i32::from_be_bytes(offset.to_be_bytes());
                base.checked_add_signed(isize::try_from(offset).ok()?)?
            }
            None => from,
        };
        let mut first = said(&mut rest, flags, 4)?;
        for _ in 0..count {
            if self.pieces.len() >= MOST_PIECES {
                return None;
            }
            let lasts = said(&mut rest, flags, 0x100)?.unwrap_or(usual.lasts);
            let len = said(&mut rest, flags, 0x200)?.unwrap_or(usual.size);
            let own = said(&mut rest, flags, 0x400)?;
            let shift = said(&mut rest, flags, 0x800)?.unwrap_or(0);
            let flags = first.take().or(own).unwrap_or(usual.flags);
            let len = usize::try_from(len).ok()?;
            let end = start.checked_add(len).filter(|&end| end <= self.size)?;
            // A shift may be back in time, written as such whatever the version says.
            let shift = i64::from(i32::from_be_bytes(shift.to_be_bytes()));
            let at = time(self.decoded_at.saturating_add_signed(shift), self.scale)?;
            let (waits, skips) = self.starts;
            self.pieces.push(Piece {
                start,
                len,
                at: at.saturating_add(waits).saturating_sub(skips),
                key: flags & NEEDS_OTHERS == 0,
            });
            self.decoded_at = self.decoded_at.checked_add(u64::from(lasts))?;
            start = end;
        }
        Some(start)
    }

    /// Reads what fragment `held`, which starts at `moof`, says about track `number`.
    fn fragment(&mut self, held: Bytes<'_>, moof: usize, number: u32) -> Option<()> {
        // Where the pieces of a part lie that does not say so: behind those of the one before.
        let mut behind = Some(moof);
        for (_, part) in held.boxes().filter(|(name, _)| name == b"traf") {
            let (flags, mut rest) = flagged(part.find(*b"tfhd")?)?;
            let of = rest.u32()?;
            let base = if flags & 1 == 1 {
                usize::try_from(rest.number(true)?).ok()?
            } else if flags & 0x2_0000 != 0 {
                moof
            } else {
                behind?
            };
            if of != number {
                // Only one that says where it lies can follow this.
                behind = None;
                continue;
            }
            said(&mut rest, flags, 2)?;
            let usual = Usual {
                lasts: said(&mut rest, flags, 8)?.unwrap_or(self.usual.lasts),
                size: said(&mut rest, flags, 0x10)?.unwrap_or(self.usual.size),
                flags: said(&mut rest, flags, 0x20)?.unwrap_or(self.usual.flags),
            };
            if let Some((version, mut from)) = part.find(*b"tfdt").and_then(Bytes::versioned) {
                self.decoded_at = from.number(version == 1)?;
            }
            let mut from = base;
            for (_, run) in part.boxes().filter(|(name, _)| name == b"trun") {
                from = self.run(run, base, from, usual)?;
            }
            behind = Some(from);
        }
        Some(())
    }
}

/// Adds the pieces that the fragments in `file` bring for track `number`, if `movie`, its
/// index, says that there are any. One cut off while it was sent plays as far as it goes.
pub(super) fn add(
    pieces: &mut Vec<Piece>,
    file: &[u8],
    (movie, number): (Bytes<'_>, u32),
    scale: u32,
    starts: (Duration, Duration),
) {
    let Some(usual) = usual(movie, number) else {
        return;
    };
    let mut track = Track {
        pieces,
        usual,
        scale,
        starts,
        size: file.len(),
        decoded_at: 0,
    };
    let mut rest = Bytes(file);
    loop {
        let at = file.len().saturating_sub(rest.0.len());
        let Some((name, held)) = rest.next_box() else {
            return;
        };
        if name == *b"moof" && track.fragment(held, at, number).is_none() {
            return;
        }
    }
}

#[cfg(test)]
#[allow(clippy::expect_used, clippy::indexing_slicing)]
mod tests {
    use photon_platform::video_player::VideoClip;

    use crate::mp4::read;
    use crate::mp4::said;

    /// `small.mp4` in two fragments, with nothing in its index.
    const FRAGMENTS: &[u8] = include_bytes!("../../tests/data/fragments.mp4");
    /// The same with the first half in the index, and the second in a fragment that counts
    /// from the start of the file.
    const LATE: &[u8] = include_bytes!("../../tests/data/late_fragments.mp4");
    const WHOLE: &[u8] = include_bytes!("../../tests/data/small.mp4");

    fn clip(file: &[u8]) -> VideoClip {
        read(file.to_vec()).expect("a video")
    }

    fn sounds(clip: &VideoClip) -> Vec<Vec<u8>> {
        (0..).map_while(|index| clip.sound(index)).collect()
    }

    #[test]
    fn the_same_pictures_and_sound_come_out_as_of_the_whole_file() {
        let whole = clip(WHOLE);
        for file in [FRAGMENTS, LATE] {
            let clip = clip(file);
            assert_eq!(clip.pictures.len(), 12);
            for index in 0..12 {
                assert_eq!(clip.picture(index), whole.picture(index), "picture {index}");
                assert_eq!(clip.pictures[index].key, index % 6 == 0);
            }
            assert_eq!(sounds(&clip), sounds(&whole));
        }
    }

    #[test]
    fn each_is_shown_when_it_should_be() {
        let millis = |file| -> Vec<u128> {
            clip(file).pictures.iter().map(|piece| piece.at.as_millis()).collect()
        };
        assert_eq!(millis(LATE), millis(WHOLE));
        // Its index was written before it was known how much later the first one is shown.
        let later: Vec<u128> = millis(WHOLE).iter().map(|at| at + 200).collect();
        assert_eq!(millis(FRAGMENTS), later);
    }

    #[test]
    fn it_says_how_long_it_lasts_though_its_index_does_not() {
        let length = said(FRAGMENTS).length.expect("a length");
        assert!((1_200..1_400).contains(&length.as_millis()), "{length:?}");
        assert_eq!(said(FRAGMENTS).size, Some((128, 72)));
        // This one only knows of its first half.
        let length = said(LATE).length.expect("a length");
        assert!((1_100..1_300).contains(&length.as_millis()), "{length:?}");
    }

    /// Whatever a file says, no piece lies outside it and reading it ends.
    #[test]
    fn no_damage_leads_outside_the_file() {
        let check = |file: Vec<u8>| {
            let size = file.len();
            if let Ok(clip) = read(file) {
                let sound = clip.sound.iter().flat_map(|sound| sound.packets.iter());
                for piece in clip.pictures.iter().chain(sound) {
                    assert!(piece.start + piece.len <= size);
                }
            }
        };
        for file in [FRAGMENTS, LATE] {
            let first = file.windows(4).position(|name| name == b"moof").expect("a fragment");
            for at in first - 4..first + 380 {
                for value in [0, 1, 0x7f, 0xff] {
                    let mut file = file.to_vec();
                    file[at] = value;
                    check(file);
                }
                check(file[..at].to_vec());
            }
        }
    }
}
