//! Reads where the pictures and the sound of an MP4 or `QuickTime` file lie (ISO 14496-12, -14
//! and -15).
//!
//! The file is from someone else. This only reads its index, in safe Rust and within limits,
//! and decodes nothing: that happens in the decoder's own process.

use std::sync::Arc;
use std::time::Duration;

use photon_client::MediaDetails;
use photon_platform::video_player::ClipSound;
use photon_platform::video_player::PictureCodec;
use photon_platform::video_player::Piece;
use photon_platform::video_player::SoundCodec;
use photon_platform::video_player::Turn;
use photon_platform::video_player::VideoClip;

use crate::share_clip::mp4::Colours;

mod fragments;

/// The most pictures or packets of sound read of one track: over four hours at 60 a second.
const MOST_PIECES: usize = 1_000_000;
/// The most tracks looked at. A video has one of pictures, one of sound, and perhaps a few of
/// subtitles or other languages.
const MOST_TRACKS: usize = 32;

/// Why a file is not a video that can be played.
#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
pub enum Unreadable {
    #[error("the file is not MP4, or has no index")]
    NotMp4,
    #[error("the file holds neither pictures nor sound")]
    Empty,
    #[error("the pictures are in a format this can't play")]
    UnknownFormat,
    #[error("the file is damaged")]
    Damaged,
}

/// Bytes read from the front, each read giving `None` past the end.
#[derive(Clone, Copy)]
struct Bytes<'a>(&'a [u8]);

impl<'a> Bytes<'a> {
    fn take(&mut self, count: usize) -> Option<&'a [u8]> {
        let (taken, rest) = self.0.split_at_checked(count)?;
        self.0 = rest;
        Some(taken)
    }

    fn array<const N: usize>(&mut self) -> Option<[u8; N]> {
        self.take(N)?.try_into().ok()
    }

    fn u8(&mut self) -> Option<u8> {
        self.array::<1>().map(|[byte]| byte)
    }

    fn u16(&mut self) -> Option<u16> {
        self.array().map(u16::from_be_bytes)
    }

    fn u32(&mut self) -> Option<u32> {
        self.array().map(u32::from_be_bytes)
    }

    fn i32(&mut self) -> Option<i32> {
        self.array().map(i32::from_be_bytes)
    }

    /// Four bytes, or eight in the wide form of a box.
    fn number(&mut self, wide: bool) -> Option<u64> {
        if wide {
            return self.array().map(u64::from_be_bytes);
        }
        self.u32().map(u64::from)
    }

    /// The next box: its name and what it holds.
    fn next_box(&mut self) -> Option<([u8; 4], Self)> {
        let mut rest = *self;
        let size = rest.u32()?;
        let name = rest.array()?;
        let held = match size {
            // It goes on to the end.
            0 => rest.0.len(),
            1 => {
                let size = rest.array().map(u64::from_be_bytes)?;
                usize::try_from(size).ok()?.checked_sub(16)?
            }
            _ => usize::try_from(size).ok()?.checked_sub(8)?,
        };
        // One cut off while it was sent is read as far as it goes.
        let held = rest.take(held.min(rest.0.len()))?;
        *self = rest;
        Some((name, Bytes(held)))
    }

    fn boxes(mut self) -> impl Iterator<Item = ([u8; 4], Self)> {
        std::iter::from_fn(move || self.next_box())
    }

    /// The first box called `name` in this one.
    fn find(self, name: [u8; 4]) -> Option<Self> {
        self.boxes().find(|(found, _)| *found == name).map(|(_, held)| held)
    }

    /// The box at the end of `path`.
    fn at(self, path: &[&[u8; 4]]) -> Option<Self> {
        path.iter().try_fold(self, |within, name| within.find(**name))
    }

    /// The version of a box that has one, and what follows its flags.
    fn versioned(mut self) -> Option<(u8, Self)> {
        let [version, ..] = self.array::<4>()?;
        Some((version, self))
    }

    /// A box that is a list: what follows its version and count.
    fn list(self) -> Option<Self> {
        let (_, mut rest) = self.versioned()?;
        rest.u32()?;
        Some(rest)
    }
}

/// `count` of `scale` a second as a time. A scale of nothing gives no time.
fn time(count: u64, scale: u32) -> Option<Duration> {
    let nanos = u128::from(count)
        .checked_mul(1_000_000_000)?
        .checked_div(u128::from(scale))?;
    u64::try_from(nanos).ok().map(Duration::from_nanos)
}

/// The units a second a `mvhd` or `mdhd` box counts time in.
fn scale_of(header: Bytes<'_>) -> Option<u32> {
    let (version, mut rest) = header.versioned()?;
    // When it was made and changed.
    rest.take(if version == 1 { 16 } else { 8 })?;
    rest.u32().filter(|&scale| scale > 0)
}

/// How a track's pictures are turned.
fn turn_of(track: Bytes<'_>) -> Option<Turn> {
    let (version, mut rest) = track.find(*b"tkhd")?.versioned()?;
    rest.take(if version == 1 { 48 } else { 36 })?;
    let mut sides = [0_i32; 4];
    for (index, side) in sides.iter_mut().enumerate() {
        *side = rest.i32()?.signum();
        // Each pair is followed by a number that only a tilted picture uses.
        if index % 2 == 1 {
            rest.u32()?;
        }
    }
    Some(match sides {
        [0, 1, -1, 0] => Turn::Quarter,
        [-1, 0, 0, -1] => Turn::Half,
        [0, -1, 1, 0] => Turn::ThreeQuarters,
        _ => Turn::None,
    })
}

/// How large a track's pictures are shown, once turned.
fn size_of(track: Bytes<'_>) -> Option<(u32, u32)> {
    let turn = turn_of(track)?;
    let (version, mut rest) = track.find(*b"tkhd")?.versioned()?;
    rest.take(if version == 1 { 84 } else { 72 })?;
    // Pixels, then a fraction of one.
    let (width, height) = (rest.u32()? >> 16, rest.u32()? >> 16);
    if width == 0 || height == 0 {
        return None;
    }
    Some(match turn {
        Turn::Quarter | Turn::ThreeQuarters => (height, width),
        Turn::None | Turn::Half => (width, height),
    })
}

/// How large the pictures in `file` are and how long it lasts, as its index says. Also for
/// one this cannot play.
#[must_use]
pub fn said(file: &[u8]) -> MediaDetails {
    let Some(movie) = Bytes(file).find(*b"moov") else {
        return MediaDetails::default();
    };
    let length = movie.find(*b"mvhd").and_then(|header| {
        let scale = scale_of(header)?;
        let (version, mut rest) = header.versioned()?;
        let wide = version == 1;
        rest.take(if wide { 20 } else { 12 })?;
        // All ones is how a file says that it does not know.
        let unknown = if wide { u64::MAX } else { u64::from(u32::MAX) };
        let lasts = rest.number(wide)?;
        time(lasts, scale).filter(|length| lasts != unknown && !length.is_zero())
    });
    let tracks = || movie.boxes().filter(|(name, _)| *name == *b"trak");
    // One written bit by bit says too little, or nothing: it lasts until its last fragment.
    let last = || {
        let last_of = |track: Bytes<'_>| {
            let scale = scale_of(track.at(&[b"mdia", b"mdhd"])?)?;
            let number = fragments::number_of(track)?;
            let mut pieces = Vec::new();
            fragments::add(&mut pieces, file, (movie, number), scale, Default::default());
            pieces.iter().map(|piece| piece.at).max()
        };
        tracks().take(MOST_TRACKS).filter_map(|(_, track)| last_of(track)).max()
    };
    MediaDetails {
        size: tracks().find_map(|(_, track)| size_of(track)),
        length: length.max(last()),
        poster: None,
    }
}

/// What the numbers of the pictures in `file` mean, if it says so.
pub fn colours(file: &[u8]) -> Option<Colours> {
    let movie = Bytes(file).find(*b"moov")?;
    let said = |track: Bytes<'_>| {
        let table = track.at(&[b"mdia", b"minf", b"stbl"])?;
        let (_, mut entry) = format_of(table)?;
        entry.take(78)?;
        let mut held = entry.find(*b"colr")?;
        let kind = held.array::<4>()?;
        let meanings = held.array::<6>()?;
        // QuickTime's own has no word on the range, which is then the narrow one.
        let full = match &kind {
            b"nclx" => held.u8()? & 0x80,
            b"nclc" => 0,
            _ => return None,
        };
        let mut colours = [0, 0, 0, 0, 0, 0, full];
        for (to, from) in colours.iter_mut().zip(meanings) {
            *to = from;
        }
        Some(Colours(colours))
    };
    let mut tracks = movie.boxes().filter(|(name, _)| *name == *b"trak");
    tracks.find_map(|(_, track)| said(track).filter(|_| size_of(track).is_some()))
}

/// When a track starts, and how much of its front is left out: its edit list, of which only
/// the start is followed.
fn starts(track: Bytes<'_>, movie_scale: u32, scale: u32) -> (Duration, Duration) {
    let read = || {
        let (version, mut rest) = track.at(&[b"edts", b"elst"])?.versioned()?;
        let wide = version == 1;
        let mut waits = Duration::ZERO;
        for _ in 0..rest.u32()? {
            let lasts = rest.number(wide)?;
            let from = rest.number(wide)?;
            rest.u32()?;
            let nothing = if wide { u64::MAX } else { u64::from(u32::MAX) };
            if from != nothing {
                return Some((waits, time(from, scale)?));
            }
            waits = waits.checked_add(time(lasts, movie_scale)?)?;
        }
        None
    };
    read().unwrap_or_default()
}

/// A list of runs, each a count and a value, read one value at a time.
struct Runs<'a> {
    rest: Option<Bytes<'a>>,
    left: u32,
    value: u32,
}

impl<'a> Runs<'a> {
    fn new(held: Option<Bytes<'a>>) -> Self {
        Self {
            rest: held.and_then(Bytes::list),
            left: 0,
            value: 0,
        }
    }

    /// The next value; the last one goes on for ever.
    fn next(&mut self) -> u32 {
        while self.left == 0 {
            let run = self.rest.as_mut().and_then(|rest| rest.u32().zip(rest.u32()));
            let Some((count, value)) = run else {
                return self.value;
            };
            (self.left, self.value) = (count, value);
        }
        self.left = self.left.saturating_sub(1);
        self.value
    }
}

/// Where each chunk of a track starts, and how many pieces it holds.
struct Chunks<'a> {
    wide: bool,
    starts: Bytes<'a>,
    /// The runs of chunks that hold equally many: the first of each, counted from 1, and how
    /// many a chunk holds.
    runs: Bytes<'a>,
    index: u32,
    holds: u32,
    next_run: Option<(u32, u32)>,
}

impl<'a> Chunks<'a> {
    fn new(table: Bytes<'a>) -> Option<Self> {
        let (wide, starts) = match table.find(*b"stco") {
            Some(starts) => (false, starts),
            None => (true, table.find(*b"co64")?),
        };
        let mut chunks = Self {
            wide,
            starts: starts.list()?,
            runs: table.find(*b"stsc")?.list()?,
            index: 0,
            holds: 0,
            next_run: None,
        };
        chunks.next_run = chunks.run();
        Some(chunks)
    }

    fn run(&mut self) -> Option<(u32, u32)> {
        let run = self.runs.u32().zip(self.runs.u32());
        self.runs.u32()?;
        run
    }

    fn next(&mut self) -> Option<(usize, u32)> {
        self.index = self.index.checked_add(1)?;
        if let Some((first, holds)) = self.next_run
            && first <= self.index
        {
            self.holds = holds;
            self.next_run = self.run();
        }
        let start = usize::try_from(self.starts.number(self.wide)?).ok()?;
        Some((start, self.holds))
    }
}

/// The pieces of a track that lie in a file of `size` bytes. `waits` is when the track
/// starts, and `skips` how much of its front is left out.
fn pieces(
    table: Bytes<'_>,
    scale: u32,
    (waits, skips): (Duration, Duration),
    size: usize,
) -> Option<Vec<Piece>> {
    let (_, mut sizes) = table.find(*b"stsz")?.versioned()?;
    let same = sizes.u32()?;
    let count = usize::try_from(sizes.u32()?).ok()?.min(MOST_PIECES);
    let mut lasts = Runs::new(table.find(*b"stts"));
    let mut shifts = Runs::new(table.find(*b"ctts"));
    let mut keys = table.find(*b"stss").and_then(Bytes::list);
    let mut next_key = keys.as_mut().and_then(Bytes::u32);
    let all_keys = keys.is_none();
    let mut chunks = Chunks::new(table)?;
    let mut read = Vec::new();
    let mut decoded_at = 0_u64;
    let mut number = 0_u32;
    while let Some((mut start, holds)) = chunks.next() {
        for _ in 0..holds {
            if read.len() >= count {
                return Some(read);
            }
            number = number.checked_add(1)?;
            let len = if same > 0 { Some(same) } else { sizes.u32() };
            let len = usize::try_from(len?).ok()?;
            let end = start.checked_add(len)?;
            if end > size {
                // Cut off while it was sent: it plays as far as it goes.
                return Some(read);
            }
            // A shift may be back in time, written as such whatever the version says.
            let shift = i64::from(i32::from_be_bytes(shifts.next().to_be_bytes()));
            let at = time(decoded_at.saturating_add_signed(shift), scale)?;
            let key = all_keys || next_key == Some(number);
            if key {
                next_key = keys.as_mut().and_then(Bytes::u32);
            }
            read.push(Piece {
                start,
                len,
                at: at.saturating_add(waits).saturating_sub(skips),
                key,
            });
            decoded_at = decoded_at.checked_add(u64::from(lasts.next()))?;
            start = end;
        }
    }
    Some(read)
}

/// The first way of packing a track's list names, and what is said about it.
fn format_of(table: Bytes<'_>) -> Option<([u8; 4], Bytes<'_>)> {
    table.find(*b"stsd")?.list()?.next_box()
}

/// What an `avc1` entry says about its H.264.
fn h264(mut entry: Bytes<'_>) -> Option<PictureCodec> {
    entry.take(78)?;
    let mut held = entry.find(*b"avcC")?;
    let [_, profile, _, _, lengths, sets] = held.array()?;
    // Baseline, main and high, which hold 8-bit pictures with halved colour. The others are
    // for studios, and the decoder has none of them.
    if !matches!(profile, 66 | 77 | 100) {
        return None;
    }
    let mut parameters = Vec::new();
    let mut read = |held: &mut Bytes<'_>, count: u8| {
        for _ in 0..count {
            let len = held.u16()?;
            parameters.extend_from_slice(&[0, 0, 0, 1]);
            parameters.extend_from_slice(held.take(usize::from(len))?);
        }
        Some(())
    };
    read(&mut held, sets & 0x1f)?;
    let count = held.u8()?;
    read(&mut held, count)?;
    Some(PictureCodec::H264 {
        parameters: parameters.into(),
        length_bytes: usize::from(lengths & 3).saturating_add(1),
    })
}

/// The next descriptor of an `esds` box: its tag and what it holds.
fn descriptor<'a>(bytes: &mut Bytes<'a>) -> Option<(u8, Bytes<'a>)> {
    let tag = bytes.u8()?;
    let mut len = 0_usize;
    for _ in 0..4 {
        let byte = bytes.u8()?;
        len = (len << 7) | usize::from(byte & 0x7f);
        if byte & 0x80 == 0 {
            break;
        }
    }
    let held = bytes.take(len.min(bytes.0.len()))?;
    Some((tag, Bytes(held)))
}

/// The rate and channels an `mp4a` entry says its AAC has. `None` for what this cannot play.
fn aac(mut entry: Bytes<'_>) -> Option<(u8, u8)> {
    let head = entry.take(28)?;
    // QuickTime adds to the entry, and puts the details a box deeper.
    entry.take(match head.get(8..10)? {
        [0, 1] => 16,
        [0, 2] => 36,
        _ => 0,
    })?;
    let details = entry.find(*b"esds").or_else(|| entry.at(&[b"wave", b"esds"]))?;
    let (_, mut rest) = details.versioned()?;
    let (3, mut stream) = descriptor(&mut rest)? else {
        return None;
    };
    let [_, _, flags] = stream.array()?;
    if flags & 0xe0 != 0 {
        return None;
    }
    let (4, mut config) = descriptor(&mut stream)? else {
        return None;
    };
    // AAC as MPEG-4 or as MPEG-2 low complexity names it.
    if !matches!(config.array::<13>()?, [0x40 | 0x67, ..]) {
        return None;
    }
    let (5, mut config) = descriptor(&mut config)? else {
        return None;
    };
    let [first, second] = config.array()?;
    // Low complexity, alone or as the ground of the high-efficiency kinds, whose highest
    // tones are then missing.
    if !matches!(first >> 3, 2 | 5 | 29) {
        return None;
    }
    let rate_index = ((first & 7) << 1) | (second >> 7);
    let channels = (second >> 3) & 0xf;
    (rate_index <= 12 && matches!(channels, 1 | 2)).then_some((rate_index, channels))
}

/// How the sound of a track that is packed as `format` has it is to be decoded.
fn sound_format(format: [u8; 4], entry: Bytes<'_>) -> Option<SoundCodec> {
    match &format {
        b"mp4a" => aac(entry).map(|(rate_index, channels)| SoundCodec::Aac {
            rate_index,
            channels,
        }),
        b"Opus" => Some(SoundCodec::Opus),
        _ => None,
    }
}

/// The video or song in `file`.
///
/// # Errors
/// [`Unreadable`] when it holds none this can play.
pub fn read(file: impl Into<Arc<Vec<u8>>>) -> Result<VideoClip, Unreadable> {
    let file = file.into();
    let movie = Bytes(&file).find(*b"moov").ok_or(Unreadable::NotMp4)?;
    let movie_scale = movie.find(*b"mvhd").and_then(scale_of).ok_or(Unreadable::Damaged)?;
    let mut pictures = None;
    let mut sound = None;
    let mut unknown = false;
    let mut unheard = false;
    let tracks = movie.boxes().filter(|(name, _)| name == b"trak");
    for (_, track) in tracks.take(MOST_TRACKS) {
        let parts = track.find(*b"mdia").and_then(|media| {
            let (_, handler) = media.find(*b"hdlr")?.versioned()?;
            let table = media.at(&[b"minf", b"stbl"])?;
            let scale = scale_of(media.find(*b"mdhd")?)?;
            let (format, entry) = format_of(table)?;
            Some((handler.0.get(4..8)?, table, scale, format, entry))
        });
        let Some((kind, table, scale, format, entry)) = parts else {
            continue;
        };
        let placed = || {
            let starts = starts(track, movie_scale, scale);
            let mut pieces = pieces(table, scale, starts, file.len())?;
            if let Some(number) = fragments::number_of(track) {
                fragments::add(&mut pieces, &file, (movie, number), scale, starts);
            }
            Some(pieces)
        };
        if kind == b"vide" && pictures.is_none() {
            let codec = (format == *b"avc1").then(|| h264(entry)).flatten();
            unknown |= codec.is_none();
            // The pieces are many: only looked for in a track that can be played.
            pictures = codec.and_then(|codec| {
                let pieces = placed().filter(|pieces| !pieces.is_empty())?;
                Some((codec, pieces, turn_of(track).unwrap_or_default()))
            });
        } else if kind == b"soun" && sound.is_none() {
            sound = sound_format(format, entry)
                .and_then(|codec| Some((codec, placed()?)))
                .map(|(codec, packets)| ClipSound {
                    packets: packets.into(),
                    codec,
                });
            unheard = sound.is_none();
            if unheard {
                tracing::info!("the sound of a video is in a format this can't play");
            }
        }
    }
    // Sound alone is a song.
    let song = (!unknown && sound.is_some()).then(|| (PictureCodec::None, Vec::new(), Turn::None));
    let Some((codec, pictures, turn)) = pictures.or(song) else {
        return Err(if unknown {
            Unreadable::UnknownFormat
        } else {
            Unreadable::Empty
        });
    };
    let packets = sound.iter().flat_map(|sound: &ClipSound| sound.packets.iter());
    let length = pictures.iter().chain(packets).map(|piece| piece.at).max();
    Ok(VideoClip {
        pictures: pictures.into(),
        codec,
        turn,
        sound,
        unheard,
        length: length.unwrap_or_default(),
        file,
    })
}

#[cfg(test)]
#[allow(clippy::expect_used, clippy::indexing_slicing)]
mod tests {
    use super::*;

    /// 1.2 seconds of 128x72 at 10 pictures a second, a key one every 6 and others shown
    /// out of order, with mono sound of 22.05 kHz. Made with ffmpeg.
    const SMALL: &[u8] = include_bytes!("../tests/data/small.mp4");
    /// The same as `QuickTime`, to be turned a quarter.
    const TURNED: &[u8] = include_bytes!("../tests/data/turned.mov");

    fn millis(pieces: &[Piece]) -> Vec<u128> {
        pieces.iter().map(|piece| piece.at.as_millis()).collect()
    }

    #[test]
    fn it_finds_every_picture_and_when_each_is_shown() {
        let clip = read(SMALL.to_vec()).expect("a video");
        let expected = [0, 300, 100, 200, 500, 400, 600, 900, 700, 800, 1100, 1000];
        assert_eq!(millis(&clip.pictures), expected);
        let keys: Vec<usize> = (0..12).filter(|&index| clip.pictures[index].key).collect();
        assert_eq!(keys, [0, 6]);
        assert_eq!((clip.pictures[1].start, clip.pictures[1].len), (1339, 54));
        assert_eq!(clip.turn, Turn::None);
        let first = clip.picture(0).expect("the first");
        // A sequence parameter set for the high profile comes first.
        assert_eq!(first.get(..6), Some(&[0, 0, 0, 1, 0x67, 100][..]));
    }

    #[test]
    fn it_finds_the_sound_and_leaves_out_what_only_warms_the_decoder() {
        let clip = read(SMALL.to_vec()).expect("a video");
        let sound = clip.sound.as_ref().expect("its sound");
        let codec = SoundCodec::Aac { rate_index: 7, channels: 1 };
        assert_eq!(sound.codec, codec);
        assert_eq!(millis(&sound.packets)[..4], [0, 0, 46, 92]);
        assert_eq!((sound.packets[1].start, sound.packets[1].len), (1550, 131));
        assert!(clip.length >= Duration::from_millis(1100));
    }

    #[test]
    fn a_video_recorded_upright_says_so() {
        let clip = read(TURNED.to_vec()).expect("a video");
        assert_eq!(clip.turn, Turn::Quarter);
        assert_eq!(clip.pictures.len(), 12);
        assert!(clip.sound.is_some());
    }

    #[test]
    fn a_format_it_does_not_know_is_told_from_a_file_that_is_no_video() {
        let mut other = SMALL.to_vec();
        let at = other
            .windows(4)
            .position(|name| name == b"avc1".as_slice())
            .expect("the format");
        // The file also names it as one it goes with.
        for at in [at, at + 4 + other[at + 4..].windows(4).position(|name| name == b"avc1").expect("again")] {
            other[at..at + 4].copy_from_slice(b"hvc1");
        }
        let error = |file: &[u8]| read(file.to_vec()).err();
        assert_eq!(error(&other), Some(Unreadable::UnknownFormat));
        assert_eq!(error(b"no video at all"), Some(Unreadable::NotMp4));
        assert_eq!(error(&[]), Some(Unreadable::NotMp4));
    }

    #[test]
    fn only_so_many_tracks_are_looked_at() {
        let moov = Bytes(SMALL).find(*b"moov").expect("the index").0;
        let boxed = |name: &[u8; 4], held: &[u8]| {
            let size = u32::try_from(held.len() + 8).expect("a small box");
            [&size.to_be_bytes()[..], name, held].concat()
        };
        let with_empty_tracks = |many: usize| {
            let held = [boxed(b"trak", &[]).repeat(many), moov.to_vec()].concat();
            // The pictures still lie where the index says: it is after them.
            let before = SMALL.len() - moov.len() - 8;
            assert_eq!(&SMALL[before + 4..before + 8], b"moov");
            read([&SMALL[..before], &boxed(b"moov", &held)].concat())
        };
        let clip = with_empty_tracks(MOST_TRACKS - 2).expect("a video");
        assert_eq!((clip.pictures.len(), clip.sound.is_some()), (12, true));
        assert_eq!(with_empty_tracks(MOST_TRACKS).err(), Some(Unreadable::Empty));
    }

    /// Whatever a file says, no piece lies outside it and reading it ends.
    #[test]
    fn no_damage_leads_outside_the_file() {
        let moov = SMALL
            .windows(4)
            .position(|name| name == b"moov")
            .expect("the index");
        let check = |file: Vec<u8>| {
            let size = file.len();
            if let Ok(clip) = read(file) {
                let sound = clip.sound.iter().flat_map(|sound| sound.packets.iter());
                for piece in clip.pictures.iter().chain(sound) {
                    assert!(piece.start + piece.len <= size);
                }
            }
        };
        for at in moov - 4..SMALL.len() {
            for value in [0, 1, 0x7f, 0xff] {
                let mut file = SMALL.to_vec();
                file[at] = value;
                check(file);
            }
            check(SMALL[..at].to_vec());
        }
    }
}
