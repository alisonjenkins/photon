//! What a transport has measured of one track it receives.

use crate::call_media::ParticipantId;
use crate::call_media::TrackId;
use crate::call_media::TrackKind;

/// One received track as measured now, on the way from the SFU to us. `None` is "not
/// measured", never zero: nothing here speaks for the sender's own upload.
#[derive(Debug, Clone, PartialEq)]
pub struct TrackReading {
    pub participant: ParticipantId,
    pub kind: TrackKind,
    /// The track's own name in the call. `frames` compares only between readings that share it.
    pub track_id: TrackId,
    pub round_trip_ms: Option<f32>,
    pub loss_pct: Option<f32>,
    pub jitter_ms: Option<f32>,
    /// What arrives on the wire, packets sent again included.
    pub kbps: Option<u32>,
    /// A running count of the frames received, for the reader to turn into a rate.
    pub frames: u64,
    /// Video only: the size of the last picture decoded.
    pub size: Option<(u32, u32)>,
}
