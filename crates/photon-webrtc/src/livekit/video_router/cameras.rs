//! What the SFU is asked to send of each remote camera.
//!
//! The room joins with `auto_subscribe`, so the SFU sends every camera whole until told
//! otherwise. [`UpdateTrackSettings`] pauses one nobody can see and names the size of one
//! drawn small; the subscription stays, so a paused camera comes back with its next keyframe,
//! which the SFU asks its sender for, and with no new offer.

use std::collections::HashMap;

use livekit_protocol::{UpdateTrackSettings, VideoQuality};
use photon_platform::call_media::CameraView;
use photon_types::TrackSource;

use super::RemoteVideoRouter;

/// With more cameras than this in the call, one whose tile has not said yet what it needs is
/// asked for small. In a large call all of them would arrive whole at once on joining, and most
/// have no place on screen.
const SMALL_FIRST_ABOVE: usize = 9;

/// What is asked of such a camera: the smallest size a sender offers.
const SMALL: CameraView = CameraView::Within {
    width: 320,
    height: 180,
};

/// What is needed of each camera, and what the SFU was told.
#[derive(Debug, Default)]
pub(super) struct Cameras {
    /// `LiveKit` identity -> what is needed of its camera. One missing here is needed in full,
    /// or small first in a call of many cameras.
    needed: HashMap<String, CameraView>,
    /// Camera track sid -> what the SFU was last told of it. One missing here is sent in full.
    told: HashMap<String, CameraView>,
}

impl Cameras {
    /// Records `views`, by track sid, as what the SFU is told, and returns what is new in them.
    fn tell(&mut self, views: HashMap<String, CameraView>) -> Vec<UpdateTrackSettings> {
        let before = std::mem::replace(&mut self.told, views);
        self.told
            .iter()
            .filter(|(sid, view)| before.get(*sid).copied().unwrap_or_default() != **view)
            .map(|(sid, view)| settings_for(sid, *view))
            .collect()
    }

    /// The settings of every camera as the SFU was last told of them.
    pub(super) fn all_told(&self) -> Vec<UpdateTrackSettings> {
        self.told
            .iter()
            .map(|(sid, view)| settings_for(sid, *view))
            .collect()
    }
}

impl RemoteVideoRouter {
    /// How much of each camera is needed, by `LiveKit` identity, replacing what was set before.
    pub fn set_camera_views(&self, needed: HashMap<String, CameraView>) {
        self.lock().cameras.needed = needed;
    }

    /// The settings that make the SFU send each camera as [`Self::set_camera_views`] needs it,
    /// sorted by track sid. Each change is returned once: the caller sends it, and the next
    /// call reports only what moved since.
    pub fn camera_setting_changes(&self) -> Vec<UpdateTrackSettings> {
        let mut inner = self.lock();
        let cameras = || {
            let tracks = inner.tracks.iter();
            tracks.filter(|(_, known)| known.source == TrackSource::Camera)
        };
        // A frontend that never says what its tiles need gets every camera whole.
        let small_first =
            !inner.cameras.needed.is_empty() && cameras().nth(SMALL_FIRST_ABOVE).is_some();
        let unsaid = if small_first { SMALL } else { CameraView::Full };
        let views = cameras()
            .filter_map(|(sid, known)| {
                let identity = inner.identities.get(&known.participant)?;
                let view = inner.cameras.needed.get(identity).copied();
                Some((sid.clone(), view.unwrap_or(unsaid)))
            })
            .collect();
        let mut changes = inner.cameras.tell(views);
        drop(inner);
        changes.sort_by(|a, b| a.track_sids.cmp(&b.track_sids));
        changes
    }

    /// Whether `mid` carries a camera the SFU was told to hold back.
    #[must_use]
    pub fn holds_back(&self, mid: &str) -> bool {
        let inner = self.lock();
        inner
            .mids
            .get(mid)
            .is_some_and(|(_, sid)| inner.cameras.told.get(sid) == Some(&CameraView::Hidden))
    }

    /// How many cameras being sent to the room the SFU was told to hold back from this client.
    #[must_use]
    pub fn paused_cameras(&self) -> usize {
        let inner = self.lock();
        inner
            .cameras
            .told
            .iter()
            .filter(|(sid, view)| {
                **view == CameraView::Hidden
                    && inner.tracks.get(*sid).is_some_and(|known| !known.muted)
            })
            .count()
    }
}

fn settings_for(sid: &str, view: CameraView) -> UpdateTrackSettings {
    // With no size named the SFU goes by `quality`, whose zero is the lowest.
    let (width, height) = match view {
        CameraView::Within { width, height } => (width, height),
        CameraView::Full | CameraView::Hidden => (0, 0),
    };
    UpdateTrackSettings {
        track_sids: vec![sid.to_owned()],
        disabled: view == CameraView::Hidden,
        quality: VideoQuality::High.into(),
        width,
        height,
        ..UpdateTrackSettings::default()
    }
}

#[cfg(test)]
mod tests {
    use livekit_protocol::{ParticipantInfo, TrackInfo};

    use super::*;

    fn participant(sid: &str, identity: &str, tracks: &[(&str, TrackSource)]) -> ParticipantInfo {
        let raw = |source: &TrackSource| match source {
            TrackSource::Camera => livekit_protocol::TrackSource::Camera,
            TrackSource::ScreenShare => livekit_protocol::TrackSource::ScreenShare,
            _ => livekit_protocol::TrackSource::Microphone,
        };
        ParticipantInfo {
            sid: sid.to_owned(),
            identity: identity.to_owned(),
            tracks: tracks
                .iter()
                .map(|(sid, source)| TrackInfo {
                    sid: (*sid).to_owned(),
                    source: raw(source).into(),
                    ..TrackInfo::default()
                })
                .collect(),
            ..ParticipantInfo::default()
        }
    }

    /// Two people with cameras, one of whom also has a microphone and shares a screen.
    fn router() -> RemoteVideoRouter {
        let router = RemoteVideoRouter::default();
        router.note_participant(&participant(
            "PA_a",
            "@a:x:A",
            &[
                ("TR_a", TrackSource::Camera),
                ("TR_as", TrackSource::ScreenShare),
                ("TR_am", TrackSource::Microphone),
            ],
        ));
        router.note_participant(&participant(
            "PA_b",
            "@b:x:B",
            &[("TR_b", TrackSource::Camera)],
        ));
        router
    }

    fn need(router: &RemoteVideoRouter, views: &[(&str, CameraView)]) {
        router.set_camera_views(
            views
                .iter()
                .map(|(identity, view)| ((*identity).to_owned(), *view))
                .collect(),
        );
    }

    /// (sid, disabled, width, height) of each change.
    fn changes(router: &RemoteVideoRouter) -> Vec<(String, bool, u32, u32)> {
        router
            .camera_setting_changes()
            .into_iter()
            .map(|s| {
                assert_eq!(s.quality, i32::from(VideoQuality::High));
                (s.track_sids.join(","), s.disabled, s.width, s.height)
            })
            .collect()
    }

    #[test]
    fn cameras_needed_in_full_say_nothing() {
        assert!(changes(&router()).is_empty());
    }

    #[test]
    fn a_hidden_camera_is_paused_once_and_its_sound_and_screen_are_left_alone() {
        let router = router();
        need(&router, &[("@a:x:A", CameraView::Hidden)]);
        assert_eq!(changes(&router), [("TR_a".to_owned(), true, 0, 0)]);
        assert!(changes(&router).is_empty());
        assert_eq!(router.paused_cameras(), 1);

        need(&router, &[]);
        assert_eq!(changes(&router), [("TR_a".to_owned(), false, 0, 0)]);
        assert_eq!(router.paused_cameras(), 0);
    }

    #[test]
    fn a_small_tile_asks_for_its_size() {
        let router = router();
        let small = CameraView::Within {
            width: 320,
            height: 180,
        };
        need(
            &router,
            &[("@a:x:A", small), ("@b:x:B", CameraView::Hidden)],
        );
        assert_eq!(
            changes(&router),
            [
                ("TR_a".to_owned(), false, 320, 180),
                ("TR_b".to_owned(), true, 0, 0)
            ]
        );
    }

    #[test]
    fn in_a_large_call_a_camera_is_small_until_its_tile_asks_for_more() {
        let router = RemoteVideoRouter::default();
        let join = |n: usize| {
            let identity = format!("@p{n}:x:D");
            let track = format!("TR_{n}");
            let tracks = [(track.as_str(), TrackSource::Camera)];
            router.note_participant(&participant(&format!("PA_{n}"), &identity, &tracks));
        };
        (0..SMALL_FIRST_ABOVE).for_each(join);
        need(&router, &[("@p0:x:D", CameraView::Full)]);
        assert!(changes(&router).is_empty(), "few enough to have them whole");

        join(SMALL_FIRST_ABOVE);
        let told = changes(&router);
        assert_eq!(told.len(), SMALL_FIRST_ABOVE);
        assert!(told.iter().all(|(sid, disabled, width, height)| {
            sid != "TR_0" && !disabled && (*width, *height) == (320, 180)
        }));

        need(&router, &[]);
        assert_eq!(changes(&router).len(), SMALL_FIRST_ABOVE, "nobody says what is needed");
    }

    #[test]
    fn a_camera_published_anew_is_told_again() {
        let router = router();
        need(&router, &[("@b:x:B", CameraView::Hidden)]);
        assert_eq!(changes(&router), [("TR_b".to_owned(), true, 0, 0)]);
        router.note_participant(&participant("PA_b", "@b:x:B", &[]));
        assert!(changes(&router).is_empty());
        assert_eq!(router.paused_cameras(), 0);
        router.note_participant(&participant(
            "PA_b",
            "@b:x:B",
            &[("TR_b2", TrackSource::Camera)],
        ));
        assert_eq!(changes(&router), [("TR_b2".to_owned(), true, 0, 0)]);
    }

    #[test]
    fn a_camera_turned_off_does_not_count_as_paused() {
        let router = router();
        need(&router, &[("@b:x:B", CameraView::Hidden)]);
        assert_eq!(changes(&router).len(), 1);
        let mut off = participant("PA_b", "@b:x:B", &[("TR_b", TrackSource::Camera)]);
        for track in &mut off.tracks {
            track.muted = true;
        }
        router.note_participant(&off);
        assert!(changes(&router).is_empty());
        assert_eq!(router.paused_cameras(), 0);
    }
}
