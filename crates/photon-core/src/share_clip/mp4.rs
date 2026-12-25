//! Writes a clip with H.264 pictures as an MP4 file (ISO 14496-12 and -15, and Opus as in
//! "Encapsulation of Opus in ISO Base Media File Format").

use std::time::Duration;

use super::h264::{Parameters, with_lengths};
use photon_platform::video_player::SoundCodec;

use super::moments::{Clip, PACKET, Piece};
use super::weave::weave;

/// Units of time a second: of the file and its pictures, and of its sound.
const PICTURE_SCALE: u32 = 90_000;
const SOUND_SCALE: u32 = 48_000;

/// A box called `name` that holds `parts` one after another.
fn boxed(name: [u8; 4], parts: &[&[u8]]) -> Vec<u8> {
    let held = parts.iter().map(|part| part.len()).fold(8, usize::saturating_add);
    let mut out = Vec::with_capacity(held);
    out.extend_from_slice(&number(held).to_be_bytes());
    out.extend_from_slice(&name);
    for part in parts {
        out.extend_from_slice(part);
    }
    out
}

fn number(of: usize) -> u32 {
    u32::try_from(of).unwrap_or(u32::MAX)
}

fn words(all: &[u32]) -> Vec<u8> {
    all.iter().flat_map(|word| word.to_be_bytes()).collect()
}

/// A picture is shown as it stands: no turning, no stretching.
const UPRIGHT: [u32; 9] = [0x1_0000, 0, 0, 0, 0x1_0000, 0, 0, 0, 0x4000_0000];

/// `at` in units of which `scale` make a second.
fn units(at: Duration, scale: u32) -> u32 {
    let nanos = at.as_nanos().saturating_mul(u128::from(scale));
    u32::try_from(nanos.div_euclid(1_000_000_000)).unwrap_or(u32::MAX)
}

/// One track of the file: how its samples are packed, and where each lies.
struct Track<'a> {
    id: u32,
    scale: u32,
    size: (u32, u32),
    kind: &'a [u8; 4],
    /// What the kind of track says about itself, and how its samples are packed.
    about: Vec<u8>,
    entry: Vec<u8>,
    pieces: &'a [Piece],
    /// The length in bytes of each sample.
    sizes: Vec<u32>,
    /// When the last sample ends.
    end: Duration,
}

impl Track<'_> {
    fn times(&self) -> Vec<u32> {
        let starts = self.pieces.iter().map(|piece| piece.at);
        let all: Vec<u32> = starts
            .chain([self.end])
            .map(|at| units(at, self.scale))
            .collect();
        let pairs = all.iter().zip(all.iter().skip(1));
        pairs.map(|(from, to)| to.saturating_sub(*from)).collect()
    }

    /// The box of the whole track, whose samples lie at `places` in the file.
    fn write(&self, places: &[u32]) -> Vec<u8> {
        let times = self.times();
        let mut runs: Vec<(u32, u32)> = Vec::new();
        for time in &times {
            match runs.last_mut() {
                Some((count, same)) if same == time => *count = count.saturating_add(1),
                _ => runs.push((1, *time)),
            }
        }
        let runs: Vec<u32> = runs.into_iter().flat_map(<[u32; 2]>::from).collect();
        let count = number(self.pieces.len());
        let keys: Vec<u32> = (1_u32..)
            .zip(self.pieces)
            .filter(|(_, piece)| piece.key)
            .map(|(at, _)| at)
            .collect();
        let starts = boxed(*b"stss", &[&words(&[0, number(keys.len())]), &words(&keys)]);
        let table = boxed(
            *b"stbl",
            &[
                &boxed(*b"stsd", &[&words(&[0, 1]), &self.entry]),
                &boxed(
                    *b"stts",
                    &[&words(&[0, number(runs.len().div_euclid(2))]), &words(&runs)],
                ),
                &starts,
                // Each sample is a chunk of its own, so that sound and pictures can lie in turns.
                &boxed(*b"stsc", &[&words(&[0, 1, 1, 1, 1])]),
                &boxed(*b"stsz", &[&words(&[0, 0, count]), &words(&self.sizes)]),
                &boxed(*b"stco", &[&words(&[0, count]), &words(places)]),
            ],
        );
        let here = boxed(*b"url ", &[&words(&[1])]);
        let info = boxed(
            *b"minf",
            &[
                &self.about,
                &boxed(*b"dinf", &[&boxed(*b"dref", &[&words(&[0, 1]), &here])]),
                &table,
            ],
        );
        let lasts = times.iter().fold(0_u32, |sum, time| sum.saturating_add(*time));
        // The language is "undetermined".
        let header = boxed(*b"mdhd", &[&words(&[0, 0, 0, self.scale, lasts, 0x55c4_0000])]);
        let handler = boxed(
            *b"hdlr",
            &[&words(&[0, 0]), self.kind, &words(&[0, 0, 0]), &[0]],
        );
        let loud: u32 = if self.kind == b"soun" { 0x0100_0000 } else { 0 };
        let (width, height) = self.size;
        let track = boxed(
            *b"tkhd",
            &[
                // On, and a part of the film.
                &words(&[3, 0, 0, self.id, 0, units(self.end, PICTURE_SCALE), 0, 0, 0, loud]),
                &words(&UPRIGHT),
                &words(&[width.saturating_mul(0x1_0000), height.saturating_mul(0x1_0000)]),
            ],
        );
        let media = boxed(*b"mdia", &[&header, &handler, &info]);
        boxed(*b"trak", &[&track, &self.wait(lasts), &media])
    }

    /// Holds the track back until its first sample, as samples are only timed one from another.
    /// The track itself takes `lasts`. Nothing for a track that begins with the film.
    fn wait(&self, lasts: u32) -> Vec<u8> {
        let first = self.pieces.first().map_or(Duration::ZERO, |piece| piece.at);
        if first.is_zero() {
            return Vec::new();
        }
        let wait = units(first, PICTURE_SCALE);
        let shown = u64::from(lasts).saturating_mul(u64::from(PICTURE_SCALE));
        let shown = u32::try_from(shown.div_euclid(u64::from(self.scale))).unwrap_or(u32::MAX);
        // First nothing (a start of -1), then the track from its own start, both at full speed.
        let edits = words(&[0, 2, wait, u32::MAX, 0x1_0000, shown, 0, 0x1_0000]);
        boxed(*b"edts", &[&boxed(*b"elst", &[&edits])])
    }
}

/// What the numbers of a picture mean: see [`Clip::colours`].
fn colours(colours: [u8; 7]) -> Vec<u8> {
    boxed(*b"colr", &[b"nclx", &colours])
}

/// How the pictures are packed.
fn h264_entry(size: (u32, u32), parameters: &Parameters, meaning: [u8; 7]) -> Vec<u8> {
    let short = |of: usize| u16::try_from(of).unwrap_or(u16::MAX).to_be_bytes();
    let pixels = |of: u32| u16::try_from(of).unwrap_or(u16::MAX).to_be_bytes();
    // The profile, what it is limited to, and the level, as the sequence says them.
    let profile = parameters.sequence.get(1..4).unwrap_or_default();
    let configuration = boxed(
        *b"avcC",
        &[
            &[1],
            profile,
            // Lengths take four bytes, and there is one sequence.
            &[0xff, 0xe1],
            &short(parameters.sequence.len()),
            &parameters.sequence,
            &[1],
            &short(parameters.picture.len()),
            &parameters.picture,
        ],
    );
    boxed(
        *b"avc1",
        &[
            &[0, 0, 0, 0, 0, 0, 0, 1],
            &[0; 16],
            &pixels(size.0),
            &pixels(size.1),
            // 72 dots an inch, both ways, and one picture a sample.
            &words(&[0x0048_0000, 0x0048_0000, 0]),
            &[0, 1],
            &[0; 32],
            &[0, 24, 0xff, 0xff],
            &configuration,
            &colours(meaning),
        ],
    )
}

/// How the sound is packed: Opus for two channels, and nothing of it to be skipped.
fn opus_entry() -> Vec<u8> {
    let [a, b, c, d] = SOUND_SCALE.to_be_bytes();
    let details = boxed(*b"dOps", &[&[0, 2, 0, 0, a, b, c, d, 0, 0, 0]]);
    boxed(
        *b"Opus",
        &[
            &[0, 0, 0, 0, 0, 0, 0, 1],
            &[0; 8],
            &[0, 2, 0, 16, 0, 0, 0, 0],
            &words(&[SOUND_SCALE.saturating_mul(0x1_0000)]),
            &details,
        ],
    )
}

/// How the sound is packed: AAC-LC (ISO 14496-3), as the file it was taken from has it.
fn aac_entry(rate_index: u8, channels: u8, rate: u32) -> Vec<u8> {
    let [first, second] =
        ((2_u16 << 11) | (u16::from(rate_index) << 7) | (u16::from(channels) << 3)).to_be_bytes();
    // Descriptors, each a tag and a length before what it holds: the stream, its decoder (audio,
    // of no said bitrate), what the decoder reads first, and how packets are timed.
    let details = [
        &[3, 25, 0, 0, 0, 4, 17, 0x40, 0x15][..],
        &[0; 11],
        &[5, 2, first, second, 6, 1, 2],
    ]
    .concat();
    // The field holds rates that 16 bits hold; players take the rate from the descriptor.
    let rate = u16::try_from(rate).map_or(0, |rate| u32::from(rate) << 16);
    boxed(
        *b"mp4a",
        &[
            &[0, 0, 0, 0, 0, 0, 0, 1],
            &[0; 8],
            &[0, channels, 0, 16, 0, 0, 0, 0],
            &words(&[rate]),
            &boxed(*b"esds", &[&words(&[0]), &details]),
        ],
    )
}

/// The file of `clip`, whose pictures `parameters` belong to.
#[must_use]
pub fn write(clip: &Clip, parameters: &Parameters) -> Vec<u8> {
    let pictures: Vec<Vec<u8>> = clip.pictures.iter().map(|piece| with_lengths(&piece.data)).collect();
    let mut tracks = vec![Track {
        id: 1,
        scale: PICTURE_SCALE,
        size: clip.size,
        kind: b"vide",
        about: boxed(*b"vmhd", &[&words(&[1, 0, 0])]),
        entry: h264_entry(clip.size, parameters, clip.colours),
        pieces: &clip.pictures,
        sizes: pictures.iter().map(|data| number(data.len())).collect(),
        end: clip.length,
    }];
    if let Some(last) = clip.sound.last() {
        let (entry, scale, packet) = match clip.sound_codec {
            SoundCodec::Aac {
                rate_index,
                channels,
            } => {
                let rate = clip.sound_codec.rate();
                let packet = Duration::from_secs(1_024).checked_div(rate);
                (aac_entry(rate_index, channels, rate), rate, packet.unwrap_or(PACKET))
            }
            // Nothing makes a clip with any other.
            SoundCodec::Opus
            | SoundCodec::Mp3 { .. }
            | SoundCodec::Flac { .. }
            | SoundCodec::Vorbis { .. }
            | SoundCodec::Plain { .. } => (opus_entry(), SOUND_SCALE, PACKET),
        };
        tracks.push(Track {
            id: 2,
            scale,
            size: (0, 0),
            kind: b"soun",
            about: boxed(*b"smhd", &[&words(&[0, 0])]),
            entry,
            pieces: &clip.sound,
            sizes: clip.sound.iter().map(|piece| number(piece.data.len())).collect(),
            end: last.at.saturating_add(packet),
        });
    }

    let kind = boxed(*b"ftyp", &[b"isom", &words(&[0x200]), b"isomiso2avc1mp41"]);
    // Where each sample lies is written before the samples, and takes as much room whatever it
    // says. So the index is written once to measure it.
    let nowhere = |pieces: &[Piece]| vec![0; pieces.len()];
    let index = movie(&tracks, &[nowhere(&clip.pictures), nowhere(&clip.sound)]);
    let mut at = kind.len().saturating_add(index.len()).saturating_add(8);
    let mut data = Vec::new();
    let mut places = [Vec::new(), Vec::new()];
    for (sound, sample) in weave(clip, &pictures) {
        let [of_pictures, of_sound] = &mut places;
        let of_track = if sound { of_sound } else { of_pictures };
        of_track.push(number(at));
        at = at.saturating_add(sample.len());
        data.extend_from_slice(sample);
    }
    let mut file = kind;
    file.extend(movie(&tracks, &places));
    file.extend(boxed(*b"mdat", &[&data]));
    file
}

/// The index of the file, with the places of the samples of each track.
fn movie(tracks: &[Track<'_>], places: &[Vec<u32>; 2]) -> Vec<u8> {
    let end = tracks.iter().map(|track| track.end).max().unwrap_or_default();
    let next = number(tracks.len()).saturating_add(1);
    let header = boxed(
        *b"mvhd",
        &[
            &words(&[0, 0, 0, PICTURE_SCALE, units(end, PICTURE_SCALE)]),
            // At its own speed, and as loud as it is.
            &words(&[0x1_0000, 0x0100_0000, 0, 0]),
            &words(&UPRIGHT),
            &words(&[0, 0, 0, 0, 0, 0, next]),
        ],
    );
    let written: Vec<Vec<u8>> = tracks
        .iter()
        .zip(places)
        .map(|(track, places)| track.write(places))
        .collect();
    let parts: Vec<&[u8]> = std::iter::once(header.as_slice())
        .chain(written.iter().map(Vec::as_slice))
        .collect();
    boxed(*b"moov", &parts)
}
