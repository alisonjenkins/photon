//! How `CallSession` publishes and restores local tracks: the codec and size a caller dictates,
//! what a reconnect republishes and reports as failed, and what an unpublish forgets. A spy wraps
//! the platform fake so codec refusals and reconnects can be scripted. Nothing opens a microphone,
//! camera, screen or network: every media call goes to the fake.
#![cfg(not(target_arch = "wasm32"))]
#![allow(
    clippy::arithmetic_side_effects,
    clippy::expect_used,
    clippy::indexing_slicing,
    clippy::unwrap_used
)]

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use photon_matrixrtc::membership_send::SendError;
use photon_matrixrtc::sfu_grant::{
    GrantRequest, Jwt, SfuGrant as GrantReply, SfuGrantError, SfuGrantProvider,
};
use photon_platform::BoxFuture;
use photon_platform::call_media::{
    CallMediaBackend, CallMediaCaps, ConnectError, FrameKey, FrameSlot, MediaSession, MediaWriter,
    ParticipantId, PublishSpec, SessionError, SfuGrant, TrackId, TrackKind, TransportStats,
};
use photon_platform::codec::VideoCodec;
use photon_platform::fake::FakeCallMedia;
use photon_core::call::session::{CallSession, CallSessionConfig, MembershipPort};
use photon_core::call::state::ReconnectPolicy;
use photon_core::call::video_quality::VideoQualityControl;

const NOW: Duration = Duration::ZERO;
const ALICE: &str = "@alice:example.org";
const BOB: &str = "@bob:example.org";

fn alice() -> ParticipantId {
    ParticipantId {
        user_id: ALICE.to_owned(),
        device_id: "DEVICE_A".to_owned(),
    }
}

fn bob() -> ParticipantId {
    ParticipantId {
        user_id: BOB.to_owned(),
        device_id: "DEVICE_B".to_owned(),
    }
}

/// What the spy saw the session push into the media, shared with the test.
#[derive(Default)]
struct Log {
    /// Each identities list the session gave the media, in order.
    identities: Mutex<Vec<Vec<(String, ParticipantId)>>>,
    /// Users the SFU reports gone; every other member is reported present.
    gone: Mutex<Vec<String>>,
}

/// The platform fake, wrapped so the media sessions it hands out report to `log`.
struct SpyBackend {
    fake: Arc<FakeCallMedia>,
    log: Arc<Log>,
}

impl CallMediaBackend for SpyBackend {
    fn capabilities(&self) -> CallMediaCaps {
        self.fake.capabilities()
    }

    fn connect(&self, sfu: SfuGrant) -> BoxFuture<'_, Result<Box<dyn MediaSession>, ConnectError>> {
        let log = Arc::clone(&self.log);
        let connecting = self.fake.connect(sfu);
        Box::pin(async move {
            let inner = connecting.await?;
            let session: Box<dyn MediaSession> = Box::new(SpySession { inner, log });
            Ok(session)
        })
    }
}

struct SpySession {
    inner: Box<dyn MediaSession>,
    log: Arc<Log>,
}

impl MediaSession for SpySession {
    fn publish(&self, track: TrackKind) -> BoxFuture<'_, Result<TrackId, SessionError>> {
        self.inner.publish(track)
    }

    fn publish_with(
        &self,
        track: TrackKind,
        spec: PublishSpec,
    ) -> BoxFuture<'_, Result<TrackId, SessionError>> {
        self.inner.publish_with(track, spec)
    }

    fn unpublish(&self, track_id: TrackId) -> BoxFuture<'_, Result<(), SessionError>> {
        self.inner.unpublish(track_id)
    }

    fn subscribe(
        &self,
        participant: ParticipantId,
        track: TrackKind,
    ) -> BoxFuture<'_, Result<TrackId, SessionError>> {
        self.inner.subscribe(participant, track)
    }

    fn set_frame_key(
        &self,
        participant: ParticipantId,
        index: u8,
        key: FrameKey,
    ) -> Result<(), SessionError> {
        self.inner.set_frame_key(participant, index, key)
    }

    fn forget_frame_keys(&self, participant: &ParticipantId) {
        self.inner.forget_frame_keys(participant);
    }

    fn stats(&self) -> TransportStats {
        self.inner.stats()
    }

    fn frame_slot(&self, track_id: &TrackId) -> Option<FrameSlot> {
        self.inner.frame_slot(track_id)
    }

    fn media_writer(&self) -> Option<Arc<dyn MediaWriter>> {
        self.inner.media_writer()
    }

    fn active_speakers(&self) -> Vec<ParticipantId> {
        self.inner.active_speakers()
    }

    fn screen_sharers(&self) -> Vec<ParticipantId> {
        self.inner.screen_sharers()
    }

    fn camera_senders(&self) -> Option<Vec<ParticipantId>> {
        self.inner.camera_senders()
    }

    fn set_volume(&self, user_id: &str, gain: f32) {
        self.inner.set_volume(user_id, gain);
    }

    fn set_share_audio_heard(&self, user_id: &str, heard: bool) {
        self.inner.set_share_audio_heard(user_id, heard);
    }

    fn set_deafened(&self, deafened: bool) {
        self.inner.set_deafened(deafened);
    }

    fn hold_share(&self, held: bool) {
        self.inner.hold_share(held);
    }

    fn set_share_volume(&self, user_id: &str, gain: f32) {
        self.inner.set_share_volume(user_id, gain);
    }

    fn on_sfu(&self, participant: &ParticipantId) -> Option<bool> {
        let gone = self.log.gone.lock().unwrap();
        Some(!gone.contains(&participant.user_id))
    }

    fn set_participant_identities(&self, identities: Vec<(String, ParticipantId)>) {
        self.log.identities.lock().unwrap().push(identities.clone());
        self.inner.set_participant_identities(identities);
    }
}

/// Grants an SFU connection, or refuses every grant while `refuse` is set.
struct Grants(Arc<AtomicBool>);

impl SfuGrantProvider for Grants {
    async fn grant(&self, _request: &GrantRequest) -> Result<GrantReply, SfuGrantError> {
        if self.0.load(Ordering::SeqCst) {
            return Err(SfuGrantError::OpenIdRequest {
                status: Some(500),
                reason: "refused in tests".to_owned(),
            });
        }
        Ok(GrantReply {
            url: "wss://sfu.example.test".to_owned(),
            jwt: Jwt::new("jwt-for-tests".to_owned()),
        })
    }
}

struct Membership;

impl MembershipPort for Membership {
    async fn send_join(&self) -> Result<(), SendError> {
        Ok(())
    }

    async fn send_leave(&self) -> Result<(), SendError> {
        Ok(())
    }
}

type Session = CallSession<SpyBackend, Grants, Membership>;

/// The handles a test keeps while the session owns the rest.
struct Handles {
    fake: Arc<FakeCallMedia>,
    refuse: Arc<AtomicBool>,
}

fn rig(publish: Vec<TrackKind>) -> (Session, Handles) {
    let fake = Arc::new(FakeCallMedia::default());
    let log = Arc::new(Log::default());
    let refuse = Arc::new(AtomicBool::new(false));
    let session = CallSession::new(
        SpyBackend {
            fake: Arc::clone(&fake),
            log: Arc::clone(&log),
        },
        Grants(Arc::clone(&refuse)),
        Membership,
        CallSessionConfig {
            grant_request: GrantRequest {
                room_id: "!room:example.org".to_owned(),
                device_id: "DEVICE_A".to_owned(),
            },
            publish,
            reconnect: ReconnectPolicy::default(),
        },
    );
    (session, Handles { fake, refuse })
}

#[tokio::test]
async fn a_failed_republish_is_reported_once_and_then_cleared() {
    let (mut session, handles) = rig(Vec::new());
    session.join(NOW).await.unwrap();
    session
        .publish_with(
            TrackKind::Camera,
            PublishSpec {
                codec: Some(VideoCodec::Vp8),
                size: None,
            },
        )
        .await
        .unwrap();
    handles.refuse.store(true, Ordering::SeqCst);
    session.signalling_lost(NOW).await.unwrap();
    handles.fake.allow_codecs(vec![VideoCodec::H264]);
    handles.refuse.store(false, Ordering::SeqCst);

    session.network_changed(NOW).await.unwrap();

    assert_eq!(
        session.take_republish_failed(),
        vec![TrackKind::Camera],
        "the camera's Vp8 spec is refused on the restore, and that is reported"
    );
    assert!(
        session.take_republish_failed().is_empty(),
        "the report is cleared once taken"
    );
}

#[tokio::test]
async fn a_track_waiting_for_a_reconnect_is_listed_once() {
    let (mut session, handles) = rig(Vec::new());
    session.join(NOW).await.unwrap();
    session
        .publish_with(
            TrackKind::Camera,
            PublishSpec {
                codec: Some(VideoCodec::Vp8),
                size: None,
            },
        )
        .await
        .unwrap();
    handles.refuse.store(true, Ordering::SeqCst);
    session.signalling_lost(NOW).await.unwrap();

    let first = session.publish(TrackKind::Camera).await.unwrap();
    let second = session.publish(TrackKind::Camera).await.unwrap();
    assert_eq!(first, TrackId("pending-Camera".to_owned()));
    assert_eq!(
        second, first,
        "a second publish while reconnecting waits too"
    );
    handles.fake.allow_codecs(vec![VideoCodec::H264]);
    handles.refuse.store(false, Ordering::SeqCst);

    session.network_changed(NOW).await.unwrap();

    assert_eq!(
        session.take_republish_failed(),
        vec![TrackKind::Camera],
        "the waiting camera is restored once, so its refused restore is reported once"
    );
}

#[tokio::test]
async fn a_publish_of_one_kind_is_not_held_back_by_another_kinds_refused_spec() {
    let (mut session, handles) = rig(Vec::new());
    handles.fake.allow_codecs(vec![VideoCodec::Vp8]);
    session.join(NOW).await.unwrap();
    let refused = session
        .publish_with(
            TrackKind::Camera,
            PublishSpec {
                codec: Some(VideoCodec::H264),
                size: None,
            },
        )
        .await;
    assert!(refused.is_err(), "the H264 camera is refused by the call");

    let microphone = session.publish(TrackKind::Microphone).await;

    assert!(
        microphone.is_ok(),
        "the microphone takes its own default spec, not the camera's refused one"
    );
}

#[tokio::test]
async fn the_codec_picked_is_asked_for_and_the_call_chooses_when_it_takes_another() {
    let (mut session, handles) = rig(Vec::new());
    let quality = Arc::new(VideoQualityControl::default());
    session.follow_quality(Arc::clone(&quality));
    session.join(NOW).await.unwrap();
    quality.set_codec(Some(VideoCodec::H264));
    session.publish(TrackKind::Camera).await.unwrap();
    let asked = |fake: &FakeCallMedia| -> Vec<_> {
        fake.publish_specs().iter().map(|(_, spec)| spec.codec).collect()
    };
    assert_eq!(asked(&handles.fake), [Some(VideoCodec::H264)]);

    session.unpublish(TrackKind::Camera).await.unwrap();
    handles.fake.allow_codecs(vec![VideoCodec::Vp8]);
    session.publish(TrackKind::Camera).await.unwrap();
    let h264 = Some(VideoCodec::H264);
    assert_eq!(asked(&handles.fake), [h264, h264, None], "the camera is sent all the same");
}

#[tokio::test]
async fn a_dictated_spec_is_kept_only_for_its_own_kind() {
    let (mut session, handles) = rig(Vec::new());
    handles.fake.allow_codecs(vec![VideoCodec::Vp8]);
    session.join(NOW).await.unwrap();
    let h264 = PublishSpec {
        codec: Some(VideoCodec::H264),
        size: None,
    };
    assert!(session.publish_with(TrackKind::Camera, h264).await.is_err());

    session
        .publish_with(TrackKind::Microphone, PublishSpec::default())
        .await
        .unwrap();

    assert!(
        session.publish(TrackKind::Camera).await.is_err(),
        "publishing the microphone does not drop the camera's dictated H264 spec"
    );
}

#[tokio::test]
async fn unpublishing_a_kind_while_reconnecting_keeps_the_other_kind_waiting() {
    let (mut session, handles) = rig(vec![TrackKind::Camera, TrackKind::Microphone]);
    session.join(NOW).await.unwrap();
    handles.refuse.store(true, Ordering::SeqCst);
    session.signalling_lost(NOW).await.unwrap();

    session.unpublish(TrackKind::Camera).await.unwrap();
    handles.refuse.store(false, Ordering::SeqCst);
    session.network_changed(NOW).await.unwrap();

    let kinds: Vec<TrackKind> = session.published().iter().map(|(kind, _)| *kind).collect();
    assert_eq!(
        kinds,
        vec![TrackKind::Microphone],
        "only the microphone comes back; the unpublished camera is not restored"
    );
}

#[tokio::test]
async fn unpublishing_a_kind_drops_only_its_own_dictated_spec() {
    let (mut session, handles) = rig(Vec::new());
    handles
        .fake
        .allow_codecs(vec![VideoCodec::Vp8, VideoCodec::H264]);
    session.join(NOW).await.unwrap();
    session
        .publish_with(
            TrackKind::Camera,
            PublishSpec {
                codec: Some(VideoCodec::Vp8),
                size: None,
            },
        )
        .await
        .unwrap();
    session
        .publish_with(
            TrackKind::Microphone,
            PublishSpec {
                codec: Some(VideoCodec::H264),
                size: None,
            },
        )
        .await
        .unwrap();
    session.unpublish(TrackKind::Camera).await.unwrap();
    handles.fake.allow_codecs(vec![VideoCodec::Vp8]);

    handles.refuse.store(false, Ordering::SeqCst);
    session.signalling_lost(NOW).await.unwrap();

    assert_eq!(
        session.take_republish_failed(),
        vec![TrackKind::Microphone],
        "the microphone keeps its H264 spec after the camera is unpublished, so its restore is refused"
    );
}

#[tokio::test]
async fn every_remote_track_is_resubscribed_after_a_reconnect() {
    let (mut session, _handles) = rig(Vec::new());
    session.join(NOW).await.unwrap();
    session.subscribe(alice(), TrackKind::Camera).await.unwrap();
    session
        .subscribe(alice(), TrackKind::Microphone)
        .await
        .unwrap();
    session.subscribe(bob(), TrackKind::Camera).await.unwrap();

    session.signalling_lost(NOW).await.unwrap();

    assert_eq!(
        session.subscribed().len(),
        3,
        "all three remote tracks come back: the owner's list does not hide one behind another"
    );
}
