//! Writes a clip with VP8 pictures as a `WebM` file (RFC 8794 and 9559).

use std::time::Duration;

use super::moments::{Clip, Piece};

/// The elements that are written, by the number the format gives them.
mod id {
    pub const HEADER: u32 = 0x1a45_dfa3;
    pub const VERSION: u32 = 0x4286;
    pub const READ_VERSION: u32 = 0x42f7;
    pub const LONGEST_ID: u32 = 0x42f2;
    pub const LONGEST_SIZE: u32 = 0x42f3;
    pub const KIND: u32 = 0x4282;
    pub const KIND_VERSION: u32 = 0x4287;
    pub const KIND_READ_VERSION: u32 = 0x4285;
    pub const SEGMENT: u32 = 0x1853_8067;
    pub const SEEK_HEAD: u32 = 0x114d_9b74;
    pub const SEEK: u32 = 0x4dbb;
    pub const SEEK_ID: u32 = 0x53ab;
    pub const SEEK_PLACE: u32 = 0x53ac;
    pub const INFO: u32 = 0x1549_a966;
    pub const TIME_SCALE: u32 = 0x2a_d7b1;
    pub const LENGTH: u32 = 0x4489;
    pub const WRITER: u32 = 0x4d80;
    pub const WRITING_APP: u32 = 0x5741;
    pub const TRACKS: u32 = 0x1654_ae6b;
    pub const TRACK: u32 = 0xae;
    pub const TRACK_NUMBER: u32 = 0xd7;
    pub const TRACK_ID: u32 = 0x73c5;
    pub const TRACK_KIND: u32 = 0x83;
    pub const CODEC: u32 = 0x86;
    pub const CODEC_DETAILS: u32 = 0x63a2;
    pub const WARMS: u32 = 0x56bb;
    pub const PICTURE: u32 = 0xe0;
    pub const WIDTH: u32 = 0xb0;
    pub const HEIGHT: u32 = 0xba;
    pub const COLOUR: u32 = 0x55b0;
    pub const MATRIX: u32 = 0x55b1;
    pub const RANGE: u32 = 0x55b9;
    pub const TRANSFER: u32 = 0x55ba;
    pub const PRIMARIES: u32 = 0x55bb;
    pub const SOUND: u32 = 0xe1;
    pub const RATE: u32 = 0xb5;
    pub const CHANNELS: u32 = 0x9f;
    pub const CLUSTER: u32 = 0x1f43_b675;
    pub const CLUSTER_TIME: u32 = 0xe7;
    pub const SIMPLE_BLOCK: u32 = 0xa3;
    pub const CUES: u32 = 0x1c53_bb6b;
    pub const CUE: u32 = 0xbb;
    pub const CUE_TIME: u32 = 0xb3;
    pub const CUE_PLACES: u32 = 0xb7;
    pub const CUE_TRACK: u32 = 0xf7;
    pub const CUE_CLUSTER: u32 = 0xf1;
}

const PICTURES: u8 = 1;
const SOUND: u8 = 2;
/// The program that wrote the file is not named: a file the user gives away says nothing of
/// how it was made.
const WRITER: &[u8] = b"clip";
/// What an Opus decoder is told: two channels at 48 kHz, nothing to skip.
const OPUS_HEAD: [u8; 19] = *b"OpusHead\x01\x02\x00\x00\x80\xbb\x00\x00\x00\x00\x00";
/// 80 ms, which the format asks a player to decode ahead of the place it goes to.
const WARMS_NANOS: u64 = 80_000_000;
/// The longest a cluster may be: its blocks say their time in 16 bits of milliseconds.
const CLUSTER_MS: u64 = 30_000;

/// The element `id` that holds `parts` one after another.
fn element(id: u32, parts: &[&[u8]]) -> Vec<u8> {
    let held = parts.iter().map(|part| part.len()).fold(0, usize::saturating_add);
    let mut out: Vec<u8> = id.to_be_bytes().into_iter().skip_while(|byte| *byte == 0).collect();
    // The length in eight bytes, of which the first says so.
    let [_, length @ ..] = u64::try_from(held).unwrap_or(u64::MAX).to_be_bytes();
    out.push(1);
    out.extend_from_slice(&length);
    for part in parts {
        out.extend_from_slice(part);
    }
    out
}

/// A number, always in eight bytes, so that how much room it takes is known before it is.
fn count(id: u32, value: u64) -> Vec<u8> {
    element(id, &[&value.to_be_bytes()])
}

fn millis(at: Duration) -> u64 {
    u64::try_from(at.as_millis()).unwrap_or(u64::MAX)
}

fn place(of: usize) -> u64 {
    u64::try_from(of).unwrap_or(u64::MAX)
}

/// `piece` of `track`, in the cluster that starts at `start`.
fn block(track: u8, piece: &Piece, start: u64) -> Vec<u8> {
    let after = i16::try_from(millis(piece.at).saturating_sub(start)).unwrap_or(i16::MAX);
    let [high, low] = after.to_be_bytes();
    let key = if piece.key { 0x80 } else { 0 };
    element(id::SIMPLE_BLOCK, &[&[0x80 | track, high, low, key], &piece.data])
}

fn header() -> Vec<u8> {
    element(
        id::HEADER,
        &[
            &count(id::VERSION, 1),
            &count(id::READ_VERSION, 1),
            &count(id::LONGEST_ID, 4),
            &count(id::LONGEST_SIZE, 8),
            &element(id::KIND, &[b"webm"]),
            &count(id::KIND_VERSION, 4),
            &count(id::KIND_READ_VERSION, 2),
        ],
    )
}

fn tracks(clip: &Clip) -> Vec<u8> {
    let (width, height) = clip.size;
    let pictures = element(
        id::TRACK,
        &[
            &count(id::TRACK_NUMBER, u64::from(PICTURES)),
            &count(id::TRACK_ID, u64::from(PICTURES)),
            &count(id::TRACK_KIND, 1),
            &element(id::CODEC, &[b"V_VP8"]),
            &element(
                id::PICTURE,
                &[
                    &count(id::WIDTH, u64::from(width)),
                    &count(id::HEIGHT, u64::from(height)),
                    // As in the MP4 file: sRGB, turned as BT.601 says, over the range
                    // of television.
                    &element(
                        id::COLOUR,
                        &[
                            &count(id::MATRIX, 6),
                            &count(id::RANGE, 1),
                            &count(id::TRANSFER, 13),
                            &count(id::PRIMARIES, 1),
                        ],
                    ),
                ],
            ),
        ],
    );
    if clip.sound.is_empty() {
        return element(id::TRACKS, &[&pictures]);
    }
    let sound = element(
        id::TRACK,
        &[
            &count(id::TRACK_NUMBER, u64::from(SOUND)),
            &count(id::TRACK_ID, u64::from(SOUND)),
            &count(id::TRACK_KIND, 2),
            &element(id::CODEC, &[b"A_OPUS"]),
            &element(id::CODEC_DETAILS, &[&OPUS_HEAD]),
            &count(id::WARMS, WARMS_NANOS),
            &element(
                id::SOUND,
                &[
                    &element(id::RATE, &[&48_000_f64.to_be_bytes()]),
                    &count(id::CHANNELS, 2),
                ],
            ),
        ],
    );
    element(id::TRACKS, &[&pictures, &sound])
}

/// The pictures and the sound in clusters that each start at a key picture, with when each
/// starts.
fn clusters(clip: &Clip) -> Vec<(u64, Vec<u8>)> {
    let pictures = clip.pictures.iter().map(|piece| (PICTURES, piece));
    let sound = clip.sound.iter().map(|piece| (SOUND, piece));
    let mut all: Vec<(u8, &Piece)> = pictures.chain(sound).collect();
    // A picture goes before the sound of the same time.
    all.sort_by_key(|(track, piece)| (piece.at, *track));
    let mut made: Vec<(u64, Vec<u8>)> = Vec::new();
    for (track, piece) in all {
        let at = millis(piece.at);
        let starts = track == PICTURES && piece.key;
        match made.last_mut() {
            Some((start, blocks)) if !starts && at.saturating_sub(*start) < CLUSTER_MS => {
                blocks.extend(block(track, piece, *start));
            }
            _ => made.push((at, block(track, piece, at))),
        }
    }
    made.into_iter()
        .map(|(at, blocks)| {
            let cluster = element(id::CLUSTER, &[&count(id::CLUSTER_TIME, at), &blocks]);
            (at, cluster)
        })
        .collect()
}

/// Where the index at the end of the file is, `at` bytes into the segment.
fn seek_head(at: u64) -> Vec<u8> {
    let cues = element(
        id::SEEK,
        &[
            &element(id::SEEK_ID, &[&id::CUES.to_be_bytes()]),
            &count(id::SEEK_PLACE, at),
        ],
    );
    element(id::SEEK_HEAD, &[&cues])
}

/// The file of `clip`.
#[allow(
    clippy::cast_precision_loss,
    clippy::as_conversions,
    reason = "a clip is some minutes long, and the format wants its length as a float"
)]
pub fn write(clip: &Clip) -> Vec<u8> {
    let info = element(
        id::INFO,
        &[
            // A millisecond.
            &count(id::TIME_SCALE, 1_000_000),
            &element(id::LENGTH, &[&(millis(clip.length) as f64).to_be_bytes()]),
            &element(id::WRITER, &[WRITER]),
            &element(id::WRITING_APP, &[WRITER]),
        ],
    );
    let tracks = tracks(clip);
    let mut at = [seek_head(0).len(), info.len(), tracks.len()]
        .into_iter()
        .fold(0, usize::saturating_add);
    let mut body = Vec::new();
    let mut cues = Vec::new();
    for (time, cluster) in clusters(clip) {
        cues.extend(element(
            id::CUE,
            &[
                &count(id::CUE_TIME, time),
                &element(
                    id::CUE_PLACES,
                    &[
                        &count(id::CUE_TRACK, u64::from(PICTURES)),
                        &count(id::CUE_CLUSTER, place(at)),
                    ],
                ),
            ],
        ));
        at = at.saturating_add(cluster.len());
        body.extend(cluster);
    }
    let segment = element(
        id::SEGMENT,
        &[
            &seek_head(place(at)),
            &info,
            &tracks,
            &body,
            &element(id::CUES, &[&cues]),
        ],
    );
    let mut file = header();
    file.extend(segment);
    file
}
