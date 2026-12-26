//! What `CallSession` keeps for a joined call and hands to the media: the local previews, the
//! media writer and stats, the SFU identities and playback settings, the frame keys, and the
//! remote tracks it subscribes to, watches and forgets. A spy wraps the platform fake so the test
//! can see what the session pushed into the media. Nothing opens a microphone, camera, screen or
//! network: every media call goes to the fake.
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
use photon_platform::fake::{FakeCallMedia, PlaybackChange};
use photon_core::call::remote::gain_of;
use photon_core::call::session::{CallSession, CallSessionConfig, MembershipPort};
use photon_core::call::state::ReconnectPolicy;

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

impl Log {
    fn identities(&self) -> Vec<Vec<(String, ParticipantId)>> {
        self.identities.lock().unwrap().clone()
    }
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
    log: Arc<Log>,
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
    (session, Handles { fake, log, refuse })
}

/// The users of the remote tracks the session is subscribed to, in order.
fn subscribed_users(session: &Session) -> Vec<String> {
    session
        .subscribed()
        .iter()
        .map(|(who, _, _)| who.user_id.clone())
        .collect()
}

#[tokio::test]
async fn the_local_preview_of_a_kind_is_the_last_one_given_for_it() {
    let (session, _handles) = rig(vec![TrackKind::Camera]);
    let camera_first = FrameSlot::default();
    let camera_last = FrameSlot::default();
    let mut session = session
        .with_local_preview(TrackKind::Camera, camera_first)
        .with_local_preview(TrackKind::Camera, camera_last.clone())
        .with_local_preview(TrackKind::Microphone, FrameSlot::default());
    session.join(NOW).await.unwrap();
    let camera_id = session
        .published()
        .first()
        .map(|(_, id)| id.clone())
        .expect("the camera was published by the join");

    let shown = session
        .frame_slot(&camera_id)
        .expect("the camera has a picture to show");

    assert!(
        shown.is_same_slot(&camera_last),
        "the camera shows its last preview, and a microphone preview does not replace it"
    );
}

#[tokio::test]
async fn the_media_writer_comes_from_the_media_session_once_joined() {
    let (mut session, _handles) = rig(Vec::new());
    assert!(
        session.media_writer().is_none(),
        "no writer before the join"
    );

    session.join(NOW).await.unwrap();

    assert!(
        session.media_writer().is_some(),
        "the joined media session hands out its writer"
    );
}

#[tokio::test]
async fn transport_stats_come_from_the_media_session_once_joined() {
    let (mut session, _handles) = rig(Vec::new());
    session.set_initial_frame_key(alice(), 0, FrameKey::new(vec![1; 16]));
    assert_eq!(
        session.transport_stats(),
        TransportStats::default(),
        "no stats without a media session"
    );

    session.join(NOW).await.unwrap();

    assert_eq!(
        session.transport_stats().call.keys_received,
        1,
        "the key installed on the media session is in its stats"
    );
}

#[tokio::test]
async fn identities_set_before_the_join_reach_the_media_when_it_connects() {
    let (mut session, handles) = rig(Vec::new());
    let identities = vec![(BOB.to_owned(), bob())];
    session.set_participant_identities(identities.clone());

    session.join(NOW).await.unwrap();

    assert_eq!(
        handles.log.identities(),
        vec![identities],
        "the media gets the identities once, when it connects"
    );
}

#[tokio::test]
async fn no_identities_are_pushed_to_a_media_session_that_has_none() {
    let (mut session, handles) = rig(Vec::new());

    session.join(NOW).await.unwrap();

    assert!(
        handles.log.identities().is_empty(),
        "an empty identity list is not handed over"
    );
}

#[tokio::test]
async fn playback_settings_are_given_to_the_media_when_it_connects() {
    let (mut session, handles) = rig(Vec::new());
    session.set_volume(BOB, 50);
    session.set_share_volume(BOB, 40);
    session.set_deafened(true);
    session.watch_share(BOB, true).await;
    assert!(
        handles.fake.playback_changes().is_empty(),
        "nothing reaches a media session before the join"
    );

    session.join(NOW).await.unwrap();

    assert_eq!(
        handles.fake.playback_changes(),
        vec![
            PlaybackChange::Volume {
                user_id: BOB.to_owned(),
                gain: gain_of(50),
            },
            PlaybackChange::ShareVolume {
                user_id: BOB.to_owned(),
                gain: gain_of(40),
            },
            PlaybackChange::Deafened(true),
            PlaybackChange::ShareAudioHeard {
                user_id: BOB.to_owned(),
                heard: true,
            },
        ],
        "the volumes and the watched share are restored on the new media session"
    );
}

#[tokio::test]
async fn a_call_plays_people_at_the_volumes_it_starts_with() {
    let (session, handles) = rig(Vec::new());
    let mut session = session.with_volumes(vec![(BOB.to_owned(), 50)]);

    session.join(NOW).await.unwrap();

    assert_eq!(
        handles.fake.playback_changes(),
        vec![PlaybackChange::Volume {
            user_id: BOB.to_owned(),
            gain: gain_of(50),
        }]
    );
}

#[tokio::test]
async fn left_sfu_names_only_the_subscribed_members_the_sfu_has_lost() {
    let (mut session, handles) = rig(Vec::new());
    session.join(NOW).await.unwrap();
    session.subscribe(alice(), TrackKind::Camera).await.unwrap();
    session.subscribe(bob(), TrackKind::Camera).await.unwrap();
    handles.log.gone.lock().unwrap().push(BOB.to_owned());

    assert_eq!(
        session.left_sfu(),
        vec![bob()],
        "alice is still on the SFU, so only bob is named"
    );
}

#[tokio::test]
async fn forgetting_a_participant_reports_only_when_something_was_dropped() {
    let (mut session, _handles) = rig(Vec::new());
    session.join(NOW).await.unwrap();
    session.subscribe(alice(), TrackKind::Camera).await.unwrap();
    session.subscribe(bob(), TrackKind::Camera).await.unwrap();

    assert!(
        session.forget(&alice()),
        "alice's track was held, so something was dropped"
    );
    assert!(!session.forget(&alice()), "alice has nothing left to drop");
    assert_eq!(
        subscribed_users(&session),
        vec![BOB.to_owned()],
        "bob's track is kept"
    );
}

#[tokio::test]
async fn a_participant_forgotten_while_reconnecting_is_not_resubscribed() {
    let (mut session, handles) = rig(Vec::new());
    session.join(NOW).await.unwrap();
    session.subscribe(alice(), TrackKind::Camera).await.unwrap();
    session.subscribe(bob(), TrackKind::Camera).await.unwrap();
    handles.refuse.store(true, Ordering::SeqCst);
    session.signalling_lost(NOW).await.unwrap();

    session.forget(&alice());
    handles.refuse.store(false, Ordering::SeqCst);
    session.network_changed(NOW).await.unwrap();

    assert_eq!(
        subscribed_users(&session),
        vec![BOB.to_owned()],
        "the reconnect brings back bob's track, not the one that was forgotten"
    );
}

#[tokio::test]
async fn forget_ended_shares_reports_a_watched_share_that_ended_once() {
    let (mut session, handles) = rig(Vec::new());
    handles.fake.set_sharers(vec![bob()]);
    session.join(NOW).await.unwrap();
    session.watch_share(BOB, true).await;
    assert_eq!(subscribed_users(&session), vec![BOB.to_owned()]);

    handles.fake.set_sharers(Vec::new());

    assert!(
        session.forget_ended_shares(),
        "the watched share ended, so something was forgotten"
    );
    assert!(
        !session.forget_ended_shares(),
        "the ended share was forgotten already"
    );
}

#[tokio::test]
async fn watching_a_share_subscribes_to_that_members_device_only() {
    let (mut session, handles) = rig(Vec::new());
    handles.fake.set_sharers(vec![alice(), bob()]);
    session.join(NOW).await.unwrap();

    session.watch_share(ALICE, true).await;

    let watched: Vec<ParticipantId> = session
        .subscribed()
        .iter()
        .map(|(who, _, _)| who.clone())
        .collect();
    assert_eq!(
        watched,
        vec![alice()],
        "watching alice subscribes to alice's share, not bob's"
    );
}

#[tokio::test]
async fn a_frame_key_replaces_the_one_for_its_participant_and_index_only() {
    let (mut session, _handles) = rig(Vec::new());
    session.set_initial_frame_key(alice(), 0, FrameKey::new(vec![1; 16]));
    session.set_initial_frame_key(alice(), 0, FrameKey::new(vec![2; 16]));
    session.set_initial_frame_key(bob(), 0, FrameKey::new(vec![3; 16]));
    session.set_initial_frame_key(alice(), 1, FrameKey::new(vec![4; 16]));

    session.join(NOW).await.unwrap();

    assert_eq!(
        session.transport_stats().call.keys_received,
        3,
        "alice's index 0 is replaced once; her index 1 and bob's index 0 are both kept"
    );
}

#[tokio::test]
async fn another_members_screen_share_does_not_stop_a_watched_share_subscribing() {
    let (mut session, handles) = rig(Vec::new());
    handles.fake.set_sharers(vec![alice()]);
    session.join(NOW).await.unwrap();
    session.subscribe(bob(), TrackKind::Screen).await.unwrap();

    session.watch_share(ALICE, true).await;
    session.watch_share(ALICE, true).await;

    assert_eq!(
        subscribed_users(&session),
        vec![BOB.to_owned(), ALICE.to_owned()],
        "alice's share is subscribed once, even though bob's screen is already held"
    );
}

fn share_volume(user_id: &str, percent: u16) -> PlaybackChange {
    PlaybackChange::ShareVolume {
        user_id: user_id.to_owned(),
        gain: gain_of(percent),
    }
}

fn share_heard(user_id: &str, heard: bool) -> PlaybackChange {
    PlaybackChange::ShareAudioHeard {
        user_id: user_id.to_owned(),
        heard,
    }
}

/// A joined session with alice and bob sharing, and bob's share at 40 percent.
async fn sharing_rig() -> (Session, Handles) {
    let (mut session, handles) = rig(Vec::new());
    handles.fake.set_sharers(vec![alice(), bob()]);
    session.join(NOW).await.unwrap();
    session.set_share_volume(BOB, 40);
    (session, handles)
}

#[tokio::test]
async fn a_previewed_share_is_received_in_silence_and_let_go_after_a_while() {
    let (mut session, handles) = sharing_rig().await;
    let before = handles.fake.playback_changes().len();

    session.preview_share(BOB, true, NOW).await;

    assert_eq!(
        handles.fake.playback_changes()[before..],
        [share_volume(BOB, 0), share_heard(BOB, true)],
        "silent before it is received"
    );
    assert_eq!(subscribed_users(&session), vec![BOB.to_owned()]);
    assert_eq!(session.playback().previewing(), Some(BOB));
    assert!(!session.playback().is_watching(BOB), "bob is not told");

    session.set_share_volume(BOB, 60);
    assert_eq!(
        handles.fake.playback_changes().len(),
        before + 2,
        "a new volume does not make the preview heard"
    );

    assert!(!session.end_due_preview(Duration::from_secs(14)));
    assert!(session.end_due_preview(Duration::from_secs(15)));
    assert!(!session.end_due_preview(Duration::from_secs(16)), "once");
    assert_eq!(
        handles.fake.playback_changes()[before + 2..],
        [share_heard(BOB, false), share_volume(BOB, 60)]
    );
    assert_eq!(session.playback().previewing(), None);
}

#[tokio::test]
async fn watching_a_previewed_share_makes_it_heard_and_ends_the_preview() {
    let (mut session, handles) = sharing_rig().await;
    session.preview_share(BOB, true, NOW).await;

    session.watch_share(BOB, true).await;

    let changes = handles.fake.playback_changes();
    assert_eq!(
        changes[changes.len() - 2..],
        [share_volume(BOB, 40), share_heard(BOB, true)]
    );
    assert_eq!(session.playback().previewing(), None);
    assert!(!session.end_due_preview(Duration::from_mins(1)));
    assert_eq!(subscribed_users(&session), vec![BOB.to_owned()], "subscribed once");

    session.preview_share(BOB, true, NOW).await;
    assert_eq!(
        session.playback().previewing(),
        None,
        "a watched share needs no preview"
    );
}

#[tokio::test]
async fn one_share_is_previewed_at_a_time_and_only_its_own_stop_ends_it() {
    let (mut session, handles) = sharing_rig().await;
    session.preview_share(BOB, true, NOW).await;

    session.preview_share(ALICE, true, NOW).await;
    assert_eq!(session.playback().previewing(), Some(ALICE));
    assert!(handles.fake.playback_changes().contains(&share_heard(BOB, false)));

    session.preview_share(BOB, false, NOW).await;
    assert_eq!(session.playback().previewing(), Some(ALICE));
    session.preview_share(ALICE, false, NOW).await;
    assert_eq!(session.playback().previewing(), None);
}

#[tokio::test]
async fn a_preview_ends_with_its_share() {
    let (mut session, handles) = sharing_rig().await;
    session.preview_share(BOB, true, NOW).await;

    handles.fake.set_sharers(vec![alice()]);

    assert!(session.forget_ended_shares(), "the preview ended");
    assert_eq!(session.playback().previewing(), None);
    assert!(!session.forget_ended_shares());
}

/// A browser sends the screen itself, so it has to be told; frames written to the session's
/// writer are held back there.
#[tokio::test]
async fn a_held_share_is_told_to_the_transport_once_and_to_the_next_one() {
    let (mut session, handles) = rig(Vec::new());
    session.join(NOW).await.unwrap();
    let held = || -> Vec<bool> {
        let changes = handles.fake.playback_changes();
        let held = changes.into_iter().filter_map(|change| match change {
            PlaybackChange::ShareHeld(held) => Some(held),
            _ => None,
        });
        held.collect()
    };

    session.pause_share(false);
    session.cut_share(true);
    session.pause_share(true);
    session.cut_share(false);
    assert_eq!(held(), [true], "one reason to hold it is enough");
    session.pause_share(false);
    assert_eq!(held(), [true, false]);

    session.cut_share(true);
    session.signalling_lost(NOW).await.unwrap();
    session.network_changed(NOW).await.unwrap();
    assert_eq!(
        held().last(),
        Some(&true),
        "the share is held on the new transport before it is published there"
    );
    assert!(held().len() > 3, "{:?}", held());
}
