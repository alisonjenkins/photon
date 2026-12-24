//! Which tracks are arriving now, whose they are, and what their pictures look like.

use photon_types::TrackSource;

use super::RemoteVideoRouter;
use super::is_video_source;

/// One track arriving from a participant the room knows.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RoutedTrack {
    pub mid: String,
    /// The `LiveKit` identity of its sender.
    pub identity: String,
    pub track_sid: String,
    pub source: TrackSource,
    /// Frames received on the `mid` so far.
    pub frames: u64,
    /// Video only: the size of the last picture decoded.
    pub size: Option<(u32, u32)>,
}

/// The last picture of one `mid`, and the track it came from: a `mid` outlives its track.
#[derive(Debug)]
pub(super) struct Picture {
    track_sid: String,
    size: (u32, u32),
}

impl RemoteVideoRouter {
    /// Note that `mid` now shows pictures of `size`.
    pub fn note_picture_size(&self, mid: &str, size: (u32, u32)) {
        let mut inner = self.lock();
        let Some((_, track_sid)) = inner.mids.get(mid) else {
            return;
        };
        let track_sid = track_sid.clone();
        inner
            .pictures
            .insert(mid.to_owned(), Picture { track_sid, size });
    }

    /// The tracks arriving now, sorted by `mid`. A camera or share that is off, a share nobody
    /// here watches, and a track whose sender is unknown or has stopped sending it are left out.
    #[must_use]
    pub fn routed_tracks(&self) -> Vec<RoutedTrack> {
        let inner = self.lock();
        let mut tracks: Vec<RoutedTrack> = inner
            .mids
            .iter()
            .filter_map(|(mid, (participant, track_sid))| {
                let known = inner.tracks.get(track_sid)?;
                let off = known.muted && is_video_source(known.source);
                let unwatched = inner.share_subscribed.get(track_sid) == Some(&false);
                if off || unwatched {
                    return None;
                }
                Some(RoutedTrack {
                    mid: mid.clone(),
                    identity: inner.identities.get(participant)?.clone(),
                    track_sid: track_sid.clone(),
                    source: known.source,
                    frames: inner.inbound.get(mid).map_or(0, |count| count.received),
                    size: inner
                        .pictures
                        .get(mid)
                        .filter(|picture| picture.track_sid == *track_sid)
                        .map(|picture| picture.size),
                })
            })
            .collect();
        drop(inner);
        tracks.sort_by(|a, b| a.mid.cmp(&b.mid));
        tracks
    }
}

#[cfg(test)]
mod tests {
    use super::RemoteVideoRouter;
    use super::RoutedTrack;
    use livekit_protocol::ParticipantInfo;
    use livekit_protocol::TrackInfo;
    use photon_types::TrackSource;

    fn camera(router: &RemoteVideoRouter, tracks: &[(&str, bool)]) {
        router.note_participant(&ParticipantInfo {
            sid: "PA_a".to_owned(),
            identity: "@a:x:A".to_owned(),
            tracks: tracks
                .iter()
                .map(|(sid, muted)| TrackInfo {
                    sid: (*sid).to_owned(),
                    source: i32::from(livekit_protocol::TrackSource::Camera),
                    muted: *muted,
                    ..TrackInfo::default()
                })
                .collect(),
            ..ParticipantInfo::default()
        });
    }

    fn routed(sid: &str, frames: u64, size: Option<(u32, u32)>) -> RoutedTrack {
        RoutedTrack {
            mid: "0".to_owned(),
            identity: "@a:x:A".to_owned(),
            track_sid: sid.to_owned(),
            source: TrackSource::Camera,
            frames,
            size,
        }
    }

    #[test]
    fn a_track_is_listed_with_its_sender_frames_and_picture_size() {
        let router = RemoteVideoRouter::default();
        router.note_mid("0", Some("PA_a|TR_1"));
        assert!(router.routed_tracks().is_empty(), "nobody is known yet");

        camera(&router, &[("TR_1", false)]);
        router.count_inbound("0", true, true);
        router.note_picture_size("0", (1280, 720));
        assert_eq!(
            router.routed_tracks(),
            [routed("TR_1", 1, Some((1280, 720)))]
        );

        camera(&router, &[("TR_1", false)]);
        assert_eq!(
            router.routed_tracks(),
            [routed("TR_1", 1, Some((1280, 720)))],
            "a participant update does not forget the size"
        );
    }

    #[test]
    fn a_camera_that_is_off_or_gone_is_not_listed() {
        let router = RemoteVideoRouter::default();
        router.note_mid("0", Some("PA_a|TR_1"));
        camera(&router, &[("TR_1", true)]);
        assert!(router.routed_tracks().is_empty());
        camera(&router, &[]);
        assert!(router.routed_tracks().is_empty());
    }

    #[test]
    fn a_new_track_on_an_old_mid_does_not_inherit_its_picture_size() {
        let router = RemoteVideoRouter::default();
        router.note_mid("0", Some("PA_a|TR_1"));
        camera(&router, &[("TR_1", false)]);
        router.note_picture_size("0", (1280, 720));

        router.note_mid("0", Some("PA_a|TR_2"));
        camera(&router, &[("TR_2", false)]);
        assert_eq!(router.routed_tracks(), [routed("TR_2", 0, None)]);
    }
}
