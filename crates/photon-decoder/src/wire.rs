//! The messages between Photon and a decoder child.
//!
//! Fixed size, no pointers and no strings. Packets, pictures and samples do not travel in
//! messages: they go through the shared buffer (see [`MediaKind::packet_room`]), and a message
//! says how much of it to read. The child may be under an attacker's control, so
//! [`Reply::from_bytes`] accepts only what this module could have written.

use thiserror::Error;

/// Bytes in a [`Request`].
pub const REQUEST_BYTES: usize = 16;
/// Bytes in a [`Reply`].
pub const REPLY_BYTES: usize = 24;

const KIB: u32 = 1024;
const MIB: u32 = 1024 * KIB;

/// Largest width or height of a picture. VP8 cannot say more than 16383.
pub const MAX_SIDE: u32 = 16_384;
/// Most samples in one decoded packet: 120 ms of stereo at 48 kHz, the most Opus allows.
pub const MAX_SAMPLES: u32 = 48 * 120 * 2;

/// What a decoder child decodes. Sound and pictures never share a child, so a crash in a
/// video decoder cannot silence anyone.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum MediaKind {
    Audio,
    Video,
}

impl MediaKind {
    /// As it follows [`crate::DECODER_ARGUMENT`].
    #[must_use]
    pub const fn as_argument(self) -> &'static str {
        match self {
            Self::Audio => "audio",
            Self::Video => "video",
        }
    }

    #[must_use]
    pub fn from_argument(argument: &str) -> Option<Self> {
        [Self::Audio, Self::Video]
            .into_iter()
            .find(|kind| kind.as_argument() == argument)
    }

    /// Bytes at the start of the shared buffer for one encoded packet, which only Photon
    /// writes and only the child reads.
    #[must_use]
    pub const fn packet_room(self) -> u32 {
        match self {
            Self::Audio => 64 * KIB,
            Self::Video => 8 * MIB,
        }
    }

    /// Bytes after [`Self::packet_room`] for what the packet decoded to: one picture of up to
    /// 8192x4320, or one packet of samples. Memory is used only once written.
    #[must_use]
    pub const fn output_room(self) -> u32 {
        match self {
            Self::Audio => 64 * KIB,
            Self::Video => 54 * MIB,
        }
    }

    /// Memory the child may add to what it started with.
    #[must_use]
    pub const fn memory_budget(self) -> u64 {
        match self {
            Self::Audio => 128 * 1024 * 1024,
            Self::Video => 1024 * 1024 * 1024,
        }
    }
}

/// The format of a track's packets.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum TrackCodec {
    Opus,
    Vp8,
    H264,
    /// The sound of a video in a file, each packet with its header (ADTS). It comes out in
    /// stereo, at the rate that header names.
    Aac,
    /// The pictures of a video in a file, one a packet.
    Vp9,
    /// A song, each packet with its header. It comes out as [`Self::Aac`] does.
    Mp3,
    /// The pictures of a video in a file. They come out in the order they are shown, at most
    /// one a packet and some packets late. After the last, each empty packet gives one more.
    H264File,
}

impl TrackCodec {
    #[must_use]
    pub const fn kind(self) -> MediaKind {
        match self {
            Self::Opus | Self::Aac | Self::Mp3 => MediaKind::Audio,
            Self::Vp8 | Self::Vp9 | Self::H264 | Self::H264File => MediaKind::Video,
        }
    }

    const fn code(self) -> u8 {
        match self {
            Self::Opus => 1,
            Self::Vp8 => 2,
            Self::H264 => 3,
            Self::Aac => 4,
            Self::H264File => 5,
            Self::Mp3 => 6,
            Self::Vp9 => 7,
        }
    }

    fn from_code(code: u8) -> Option<Self> {
        [
            Self::Opus,
            Self::Vp8,
            Self::H264,
            Self::Aac,
            Self::H264File,
            Self::Mp3,
            Self::Vp9,
        ]
        .into_iter()
        .find(|codec| codec.code() == code)
    }
}

/// What Photon asks of the child.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Request {
    /// Decode the first `len` bytes of the shared buffer for `track`, with the decoder the
    /// track already has or a new one. Answered by exactly one reply carrying `seq`.
    Decode {
        seq: u32,
        track: u32,
        codec: TrackCodec,
        len: u32,
    },
    /// Drop `track`'s decoder. Not answered.
    Forget { track: u32 },
}

/// Parts of the confinement a child can report.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct Layers(u8);

impl Layers {
    /// Only the system calls decoding needs are allowed.
    pub const SYSCALLS: Self = Self(1);
    /// Memory, open files and processes are capped.
    pub const LIMITS: Self = Self(2);
    /// Landlock denies every path.
    pub const FILES: Self = Self(4);
    /// Landlock denies the network.
    pub const NETWORK: Self = Self(8);

    const ALL: u8 = 15;

    pub(crate) const fn bits(self) -> u8 {
        self.0
    }

    /// Of [`Self::bits`].
    pub(crate) const fn from_bits(bits: u8) -> Self {
        Self(bits & Self::ALL)
    }

    #[must_use]
    pub const fn with(self, other: Self) -> Self {
        Self(self.0 | other.0)
    }

    #[must_use]
    pub const fn has(self, other: Self) -> bool {
        self.0 & other.0 == other.0
    }
}

/// The step of the confinement that failed.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SetupStep {
    Descriptors,
    Privileges,
    SingleThread,
    Landlock,
    Limits,
    Syscalls,
}

impl SetupStep {
    const ALL: [Self; 6] = [
        Self::Descriptors,
        Self::Privileges,
        Self::SingleThread,
        Self::Landlock,
        Self::Limits,
        Self::Syscalls,
    ];

    const fn code(self) -> u8 {
        match self {
            Self::Descriptors => 1,
            Self::Privileges => 2,
            Self::SingleThread => 3,
            Self::Landlock => 4,
            Self::Limits => 5,
            Self::Syscalls => 6,
        }
    }
}

/// Why the decoder did not take a packet. An ordinary answer: the child is fine.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Refusal {
    /// The decoder did not start.
    Start,
    /// The decoder says the packet is broken.
    Packet,
    /// The picture is larger than the shared buffer has room for.
    TooLarge,
}

impl Refusal {
    const ALL: [Self; 3] = [Self::Start, Self::Packet, Self::TooLarge];

    const fn code(self) -> u8 {
        match self {
            Self::Start => 1,
            Self::Packet => 2,
            Self::TooLarge => 3,
        }
    }
}

/// What the child answers.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Reply {
    /// Confined, and waiting for packets.
    Ready { layers: Layers },
    /// Could not be confined, and is about to exit.
    SetupFailed { step: SetupStep, errno: u32 },
    /// The packet completed this picture, now in the shared buffer: Y, U, then V.
    Picture {
        seq: u32,
        width: u32,
        height: u32,
        y_stride: u32,
        uv_stride: u32,
    },
    /// The packet held `samples` interleaved stereo `f32`s, now in the shared buffer.
    Samples { seq: u32, samples: u32 },
    /// The packet was taken and completed nothing.
    Nothing { seq: u32 },
    /// The packet was not taken.
    Refused { seq: u32, refusal: Refusal },
}

/// A message this module could not have written.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Error)]
pub enum WireError {
    #[error("a message of {got} bytes where {expected} are due")]
    Length { got: usize, expected: usize },
    #[error("unknown message kind {0}")]
    Kind(u8),
    #[error("a value in the message is not one it can have")]
    Value,
}

const DECODE: u8 = 1;
const FORGET: u8 = 2;

const READY: u8 = 1;
const SETUP_FAILED: u8 = 2;
const PICTURE: u8 = 3;
const SAMPLES: u8 = 4;
const NOTHING: u8 = 5;
const REFUSED: u8 = 6;

/// `[tag, detail, 0, 0]` followed by little-endian words. `N` is 4 more than the words' bytes.
fn pack<const N: usize>(tag: u8, detail: u8, words: &[u32]) -> [u8; N] {
    let mut bytes = [0; N];
    let head = [tag, detail, 0, 0];
    let body = words.iter().flat_map(|word| word.to_le_bytes());
    for (to, from) in bytes.iter_mut().zip(head.into_iter().chain(body)) {
        *to = from;
    }
    bytes
}

/// The tag, the detail and the words [`pack`] wrote.
fn unpack<const N: usize, const WORDS: usize>(
    bytes: &[u8],
) -> Result<(u8, u8, [u32; WORDS]), WireError> {
    let wrong_length = WireError::Length {
        got: bytes.len(),
        expected: N,
    };
    if bytes.len() != N {
        return Err(wrong_length);
    }
    let Some((&[tag, detail, 0, 0], body)) = bytes.split_first_chunk::<4>() else {
        return Err(WireError::Value);
    };
    let mut words = [0; WORDS];
    for (word, four) in words.iter_mut().zip(body.as_chunks::<4>().0) {
        *word = u32::from_le_bytes(*four);
    }
    Ok((tag, detail, words))
}

impl Request {
    #[must_use]
    pub fn to_bytes(self) -> [u8; REQUEST_BYTES] {
        match self {
            Self::Decode {
                seq,
                track,
                codec,
                len,
            } => pack(DECODE, codec.code(), &[seq, track, len]),
            Self::Forget { track } => pack(FORGET, 0, &[0, track, 0]),
        }
    }

    /// # Errors
    ///
    /// [`WireError`] when the bytes are not a request.
    pub fn from_bytes(bytes: &[u8]) -> Result<Self, WireError> {
        let (tag, detail, [seq, track, len]) = unpack::<REQUEST_BYTES, 3>(bytes)?;
        let request = match tag {
            DECODE => Self::Decode {
                seq,
                track,
                codec: TrackCodec::from_code(detail).ok_or(WireError::Value)?,
                len,
            },
            FORGET => Self::Forget { track },
            other => return Err(WireError::Kind(other)),
        };
        // Anything set that the message has no use for.
        if request.to_bytes() != bytes {
            return Err(WireError::Value);
        }
        Ok(request)
    }
}

impl Reply {
    #[must_use]
    pub fn to_bytes(self) -> [u8; REPLY_BYTES] {
        match self {
            Self::Ready { layers } => pack(READY, layers.0, &[]),
            Self::SetupFailed { step, errno } => pack(SETUP_FAILED, step.code(), &[errno]),
            Self::Picture {
                seq,
                width,
                height,
                y_stride,
                uv_stride,
            } => pack(PICTURE, 0, &[seq, width, height, y_stride, uv_stride]),
            Self::Samples { seq, samples } => pack(SAMPLES, 0, &[seq, samples]),
            Self::Nothing { seq } => pack(NOTHING, 0, &[seq]),
            Self::Refused { seq, refusal } => pack(REFUSED, refusal.code(), &[seq]),
        }
    }

    /// # Errors
    ///
    /// [`WireError`] when the bytes are not a reply. The child that sent them can no longer
    /// be trusted.
    pub fn from_bytes(bytes: &[u8]) -> Result<Self, WireError> {
        let (tag, detail, [first, second, third, fourth, fifth]) = unpack::<REPLY_BYTES, 5>(bytes)?;
        let reply = match tag {
            READY if detail <= Layers::ALL => Self::Ready {
                layers: Layers(detail),
            },
            SETUP_FAILED => Self::SetupFailed {
                step: SetupStep::ALL
                    .into_iter()
                    .find(|step| step.code() == detail)
                    .ok_or(WireError::Value)?,
                errno: first,
            },
            PICTURE => Self::Picture {
                seq: first,
                width: second,
                height: third,
                y_stride: fourth,
                uv_stride: fifth,
            },
            SAMPLES => Self::Samples {
                seq: first,
                samples: second,
            },
            NOTHING => Self::Nothing { seq: first },
            REFUSED => Self::Refused {
                seq: first,
                refusal: Refusal::ALL
                    .into_iter()
                    .find(|refusal| refusal.code() == detail)
                    .ok_or(WireError::Value)?,
            },
            READY => return Err(WireError::Value),
            other => return Err(WireError::Kind(other)),
        };
        if reply.to_bytes() != bytes {
            return Err(WireError::Value);
        }
        Ok(reply)
    }
}

/// Bytes a picture of this shape takes, or `None` when no real picture has it or it does not
/// fit `room`.
#[must_use]
pub fn picture_bytes(
    width: u32,
    height: u32,
    y_stride: u32,
    uv_stride: u32,
    room: u32,
) -> Option<u32> {
    let sides = 1..=MAX_SIDE;
    if !sides.contains(&width)
        || !sides.contains(&height)
        || y_stride < width
        || uv_stride < width.div_ceil(2)
    {
        return None;
    }
    let luma = y_stride.checked_mul(height)?;
    let chroma = uv_stride
        .checked_mul(height.div_ceil(2))?
        .checked_mul(2)?;
    luma.checked_add(chroma).filter(|&bytes| bytes <= room)
}

#[cfg(test)]
#[allow(clippy::indexing_slicing)]
mod tests {
    use super::{
        Layers, MediaKind, REPLY_BYTES, REQUEST_BYTES, Refusal, Reply, Request, SetupStep,
        TrackCodec, WireError, picture_bytes,
    };

    #[test]
    fn requests_survive_the_trip() {
        let mut requests = vec![Request::Forget { track: 9 }];
        for codec in [
            TrackCodec::Opus,
            TrackCodec::Vp8,
            TrackCodec::H264,
            TrackCodec::Aac,
            TrackCodec::H264File,
            TrackCodec::Mp3,
            TrackCodec::Vp9,
        ] {
            requests.push(Request::Decode {
                seq: 1,
                track: 2,
                codec,
                len: u32::MAX,
            });
        }
        for request in requests {
            assert_eq!(Request::from_bytes(&request.to_bytes()), Ok(request));
        }
    }

    #[test]
    fn replies_survive_the_trip() {
        let mut replies = vec![
            Reply::Ready {
                layers: Layers::SYSCALLS.with(Layers::NETWORK),
            },
            Reply::Picture {
                seq: 1,
                width: 2,
                height: 3,
                y_stride: 4,
                uv_stride: u32::MAX,
            },
            Reply::Samples { seq: 5, samples: 6 },
            Reply::Nothing { seq: 7 },
        ];
        replies.extend(SetupStep::ALL.map(|step| Reply::SetupFailed { step, errno: 13 }));
        replies.extend(Refusal::ALL.map(|refusal| Reply::Refused { seq: 8, refusal }));
        for reply in replies {
            assert_eq!(Reply::from_bytes(&reply.to_bytes()), Ok(reply));
        }
    }

    #[test]
    fn a_reply_of_another_length_is_refused() {
        for got in [0, REPLY_BYTES - 1, REPLY_BYTES + 1] {
            assert_eq!(
                Reply::from_bytes(&vec![5; got]),
                Err(WireError::Length {
                    got,
                    expected: REPLY_BYTES
                })
            );
        }
        assert!(Request::from_bytes(&[1; REQUEST_BYTES + 1]).is_err());
    }

    /// Whatever parses is exactly what this module writes, so nothing can hide in a field a
    /// message does not use.
    #[test]
    fn every_byte_of_a_reply_counts() {
        let good = Reply::Nothing { seq: 7 }.to_bytes();
        for at in 0..REPLY_BYTES {
            let mut bad = good;
            bad[at] ^= 0x80;
            let parsed = Reply::from_bytes(&bad);
            let is_the_seq = (4..8).contains(&at);
            assert_eq!(parsed.is_ok(), is_the_seq, "byte {at}: {parsed:?}");
        }
    }

    #[test]
    fn unknown_layers_kinds_and_reasons_are_refused() {
        for (tag, detail, error) in [
            (0, 0, WireError::Kind(0)),
            (7, 0, WireError::Kind(7)),
            (1, 16, WireError::Value),
            (2, 0, WireError::Value),
            (2, 7, WireError::Value),
            (6, 4, WireError::Value),
        ] {
            let mut bytes = [0; REPLY_BYTES];
            bytes[0] = tag;
            bytes[1] = detail;
            assert_eq!(Reply::from_bytes(&bytes), Err(error), "{tag} {detail}");
        }
    }

    #[test]
    fn a_picture_must_be_possible_and_fit() {
        let room = MediaKind::Video.output_room();
        assert_eq!(picture_bytes(4, 2, 4, 2, room), Some(12));
        assert_eq!(picture_bytes(3, 3, 3, 2, room), Some(17), "odd sides");
        assert_eq!(picture_bytes(4, 2, 4, 2, 12), Some(12), "fits exactly");
        assert_eq!(picture_bytes(4, 2, 4, 2, 11), None, "one byte short");
        assert_eq!(picture_bytes(0, 2, 4, 2, room), None);
        assert_eq!(picture_bytes(4, 0, 4, 2, room), None);
        assert_eq!(picture_bytes(4, 2, 3, 2, room), None, "rows overlap");
        assert_eq!(picture_bytes(4, 2, 4, 1, room), None, "colour rows overlap");
        assert_eq!(picture_bytes(16_385, 1, 16_385, 8_193, room), None);
        assert_eq!(picture_bytes(1, 16_385, 1, 1, room), None);
        assert_eq!(picture_bytes(4, 16_384, u32::MAX, 2, u32::MAX), None);
        assert_eq!(picture_bytes(4, 2, 4, u32::MAX, u32::MAX), None);
        assert!(picture_bytes(8_192, 4_320, 8_192, 4_096, room).is_some());
    }

    #[test]
    fn a_whole_opus_packet_fits() {
        assert!(super::MAX_SAMPLES * 4 <= MediaKind::Audio.output_room());
    }
}
