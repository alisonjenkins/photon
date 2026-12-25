//! How the confined decoders are doing (spec 010), for the call diagnostics.

/// Counters of the decoder children for one kind of media, since the app started. Every call
/// shares the children, so these are not one call's.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct DecoderStats {
    pub media: DecodedMedia,
    /// The parts of the confinement in force in the newest child; `None` before the first.
    pub layers: Option<DecoderLayers>,
    /// Children started, the first ones included.
    pub children: u64,
    /// Children that crashed, hung or answered what they cannot have meant.
    pub crashes: u64,
    /// Packets handed over for decoding.
    pub packets: u64,
    /// Of those, the ones not decoded, whatever the reason.
    pub dropped: u64,
    /// Microseconds from handing a packet over to having what it decoded to, smoothed over
    /// about the last 64; `None` before the first.
    pub round_trip_us: Option<u64>,
}

/// What a decoder child decodes.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum DecodedMedia {
    #[default]
    Audio,
    Video,
    /// Video on the graphics card.
    VideoOnCard,
}

/// Which parts of the confinement a decoder child reported.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
#[expect(
    clippy::struct_excessive_bools,
    reason = "each part is there or not, on its own"
)]
pub struct DecoderLayers {
    /// Only the system calls decoding needs are allowed.
    pub syscalls: bool,
    /// Memory, open files and processes are capped.
    pub limits: bool,
    /// Files are out of reach.
    pub files: bool,
    /// The network is out of reach.
    pub network: bool,
}
