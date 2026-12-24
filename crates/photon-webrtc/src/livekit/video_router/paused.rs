//! The streams nothing is received of for a while, because their packets kept crashing the
//! decoder (spec 010, "Failure and recovery"). The decoder decides which and for how long;
//! this keeps the SFU from sending them meanwhile.

use std::collections::HashMap;
use std::fmt;
use std::time::Instant;

use photon_codec::Pause;
use photon_types::TrackSource;

use super::RemoteVideoRouter;

/// What one device sends from one source, whichever track carries it now.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct Stream {
    /// The device's `LiveKit` identity.
    pub identity: String,
    pub source: TrackSource,
}

/// The name decoders remember it by.
impl fmt::Display for Stream {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{:?} of {}", self.source, self.identity)
    }
}

#[derive(Debug, Default)]
pub(super) struct PausedStreams(HashMap<Stream, Pause>);

impl PausedStreams {
    pub(super) fn holds(&self, identity: &str, source: TrackSource) -> bool {
        self.0
            .keys()
            .any(|stream| stream.source == source && stream.identity == identity)
    }
}

impl RemoteVideoRouter {
    /// The stream `mid` carries, once its owner is known.
    #[must_use]
    pub fn stream_of(&self, mid: &str) -> Option<Stream> {
        let inner = self.lock();
        let (participant, track) = inner.mids.get(mid)?;
        Some(Stream {
            identity: inner.identities.get(participant)?.clone(),
            source: inner.tracks.get(track)?.source,
        })
    }

    /// Receive nothing of `stream` until `pause` is over. Returns whether that is news.
    pub fn pause(&self, stream: Stream, pause: Pause) -> bool {
        self.lock().paused.0.insert(stream, pause) != Some(pause)
    }

    /// Receive `stream` again.
    pub fn resume(&self, stream: &Stream) {
        self.lock().paused.0.remove(stream);
    }

    /// Receive the streams again whose pause is over by `now`. Returns whether there were any.
    pub fn resume_due(&self, now: Instant) -> bool {
        let paused = &mut self.lock().paused.0;
        let before = paused.len();
        paused.retain(|_, pause| pause.retry_at.is_none_or(|at| at > now));
        paused.len() != before
    }

    /// The paused streams, in no set order.
    #[must_use]
    pub fn paused_streams(&self) -> Vec<(Stream, Pause)> {
        let inner = self.lock();
        inner
            .paused
            .0
            .iter()
            .map(|(stream, pause)| (stream.clone(), *pause))
            .collect()
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use std::time::Duration;

    use livekit_protocol::{ParticipantInfo, TrackInfo};

    use super::*;

    /// `@a:x:A` publishing a camera as `track`.
    fn camera(track: &str) -> ParticipantInfo {
        ParticipantInfo {
            sid: "PA_a".to_owned(),
            identity: "@a:x:A".to_owned(),
            tracks: vec![TrackInfo {
                sid: track.to_owned(),
                source: livekit_protocol::TrackSource::Camera.into(),
                ..TrackInfo::default()
            }],
            ..ParticipantInfo::default()
        }
    }

    fn changes(router: &RemoteVideoRouter) -> Vec<(bool, Vec<String>)> {
        router
            .subscription_changes()
            .into_iter()
            .map(|update| (update.subscribe, update.track_sids))
            .collect()
    }

    #[test]
    fn a_paused_camera_is_not_sent_until_its_pause_is_over() {
        let router = RemoteVideoRouter::default();
        router.note_participant(&camera("TR_1"));
        router.note_mid("0", Some("PA_a|TR_1"));
        assert_eq!(changes(&router), []);

        let now = Instant::now();
        let over = now.checked_add(Duration::from_secs(30)).unwrap();
        let pause = Pause {
            retry_at: Some(over),
        };
        let stream = router.stream_of("0").unwrap();
        assert!(router.pause(stream.clone(), pause));
        assert!(!router.pause(stream, pause), "no news");
        assert_eq!(changes(&router), [(false, vec!["TR_1".to_owned()])]);
        assert_eq!(changes(&router), []);

        router.note_participant(&camera("TR_2"));
        assert_eq!(
            changes(&router),
            [(false, vec!["TR_2".to_owned()])],
            "publishing again does not get round it"
        );

        assert!(!router.resume_due(now));
        assert!(router.resume_due(over));
        assert_eq!(changes(&router), [(true, vec!["TR_2".to_owned()])]);
        assert_eq!(router.paused_streams(), []);
    }

    #[test]
    fn a_pause_for_good_ends_only_when_told() {
        let router = RemoteVideoRouter::default();
        router.note_participant(&camera("TR_1"));
        router.note_mid("0", Some("PA_a|TR_1"));
        let stream = router.stream_of("0").unwrap();
        router.pause(stream.clone(), Pause { retry_at: None });
        let later = Instant::now().checked_add(Duration::from_hours(24));
        assert!(!router.resume_due(later.unwrap()));
        router.resume(&stream);
        assert_eq!(router.paused_streams(), []);
    }
}
