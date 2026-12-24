//! The readings of every received track, named by its sender.

use std::collections::HashMap;

use photon_platform::call_media::ParticipantId;
use photon_platform::call_media::TrackId;
use photon_platform::call_media::TrackKind;
use photon_platform::track_reading::TrackReading;
use photon_types::TrackSource;

use super::participant_named;
use crate::livekit::RoutedTrack;
use crate::wire_readings::WireReading;

/// Joins what the router knows of each track with what the wire says of its `mid`.
pub(super) fn name_readings(
    tracks: Vec<RoutedTrack>,
    wire: &HashMap<String, WireReading>,
    aliases: &HashMap<String, ParticipantId>,
) -> Vec<TrackReading> {
    tracks
        .into_iter()
        .map(|track| {
            let wire = wire.get(&track.mid).copied().unwrap_or_default();
            TrackReading {
                participant: participant_named(aliases, &track.identity),
                kind: kind_of(track.source),
                track_id: TrackId(track.track_sid),
                round_trip_ms: wire.round_trip.map(|time| time.as_secs_f32() * 1_000.0),
                loss_pct: wire.link.packet_loss_pct.map(narrow),
                jitter_ms: wire.link.jitter_ms.map(narrow),
                kbps: wire.kbps,
                frames: track.frames,
                size: track.size,
            }
        })
        .collect()
}

/// Percentages and milliseconds, which `f32` holds far finer than they are measured.
#[allow(clippy::as_conversions, clippy::cast_possible_truncation)]
pub(super) const fn narrow(value: f64) -> f32 {
    value as f32
}

const fn kind_of(source: TrackSource) -> TrackKind {
    match source {
        TrackSource::Microphone => TrackKind::Microphone,
        TrackSource::Camera => TrackKind::Camera,
        TrackSource::ScreenShare => TrackKind::Screen,
        TrackSource::ScreenShareAudio => TrackKind::ScreenAudio,
    }
}
