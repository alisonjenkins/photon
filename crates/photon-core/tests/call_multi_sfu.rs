//! T022 (spec 021): one call over the media servers of several homeservers.
#![allow(clippy::arithmetic_side_effects, clippy::expect_used)]

use std::collections::{HashMap, HashSet};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::time::Duration;

use photon_core::call::multi_sfu::{MultiSfu, RemoteSfus};
use photon_matrixrtc::sfu_grant::SfuGrantError;
use photon_platform::BoxFuture;
use photon_platform::call_media::LinkQuality;
use photon_platform::call_media::{
    CallMediaBackend, CallMediaCaps, CallState, CallStats, CameraView, ConnectError, FrameKey,
    FrameSlot, InboundTrackStats, MediaSession, MediaWriter, MissingSfu, MissingSfuReason,
    ParticipantId, SessionError, SfuAddress, SfuGrant, TrackId, TrackKind, TransportStats,
    UnsupportedMedia, UnsupportedReason, WriteError,
};
use photon_types::PlaintextMedia;

const HOME: &str = "wss://home.test";
const AWAY: &str = "wss://away.test";
const FAR: &str = "wss://far.test";

fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

fn who(user: &str) -> ParticipantId {
    ParticipantId {
        user_id: user.to_owned(),
        device_id: "DEV".to_owned(),
    }
}

fn bob() -> ParticipantId {
    who("@bob:home.test")
}

fn carol() -> ParticipantId {
    who("@carol:away.test")
}

fn dave() -> ParticipantId {
    who("@dave:far.test")
}

/// What an SFU does with a try to join it.
#[derive(Clone, Copy, Default)]
enum Answer {
    #[default]
    Join,
    Refuse,
    /// Nobody has opened the call's room on it.
    NoRoom,
    /// The try never ends.
    Hang,
}

/// What one fake SFU was told and says.
#[derive(Default)]
struct Sfu {
    /// Times someone joined it, a refused try left out.
    joins: u64,
    tries: u64,
    /// Sessions on it that have not been dropped.
    open: usize,
    answer: Answer,
    /// Sessions from an earlier epoch have ended.
    epoch: u64,
    here: HashSet<ParticipantId>,
    published: Vec<TrackKind>,
    unpublished: Vec<TrackId>,
    keys: Vec<(ParticipantId, u8, Vec<u8>)>,
    identities: Vec<(String, ParticipantId)>,
    changes: Vec<String>,
    /// Who it says is speaking, sharing and sending.
    active: Vec<ParticipantId>,
    unsupported: Vec<UnsupportedMedia>,
    slots: HashMap<TrackId, FrameSlot>,
    /// Which tracks we wrote a frame of to it.
    written: Vec<TrackKind>,
    /// Subscribing fails as it does on a session that just closed.
    closed: bool,
}

/// Every SFU there is, by URL.
#[derive(Clone, Default)]
struct World(Arc<Mutex<HashMap<String, Sfu>>>);

impl World {
    fn at<R>(&self, url: &str, change: impl FnOnce(&mut Sfu) -> R) -> R {
        change(lock(&self.0).entry(url.to_owned()).or_default())
    }

    /// A call on [`HOME`] over this world.
    async fn call(&self) -> Box<dyn MediaSession> {
        let backend = MultiSfu::new(
            Arc::new(self.clone()),
            Arc::new(self.clone()),
            "https://jwt.home.test",
            "home.test",
        );
        backend
            .connect(SfuGrant {
                url: HOME.to_owned(),
                token: "home-token".to_owned(),
            })
            .await
            .expect("home is up")
    }
}

impl RemoteSfus for World {
    fn grant<'a>(&'a self, sfu: &'a SfuAddress) -> BoxFuture<'a, Result<SfuGrant, SfuGrantError>> {
        let url = format!("wss://{}", sfu.server_name);
        Box::pin(async move {
            Ok(SfuGrant {
                url,
                token: "remote-token".to_owned(),
            })
        })
    }
}

impl CallMediaBackend for World {
    fn capabilities(&self) -> CallMediaCaps {
        CallMediaCaps {
            frame_e2ee: true,
            screen_share: true,
        }
    }

    fn connect(&self, sfu: SfuGrant) -> BoxFuture<'_, Result<Box<dyn MediaSession>, ConnectError>> {
        Box::pin(async move {
            let answer = self.at(&sfu.url, |sfu| {
                sfu.tries += 1;
                sfu.answer
            });
            match answer {
                Answer::Join => {}
                Answer::Refuse => return Err(ConnectError::TimedOut { url: sfu.url }),
                Answer::NoRoom => return Err(ConnectError::NoRoom { url: sfu.url }),
                Answer::Hang => std::future::pending().await,
            }
            let epoch = self.at(&sfu.url, |sfu| {
                sfu.joins += 1;
                sfu.open += 1;
                sfu.epoch
            });
            let session: Box<dyn MediaSession> = Box::new(Session {
                world: self.clone(),
                url: sfu.url,
                epoch,
            });
            Ok(session)
        })
    }
}

struct Session {
    world: World,
    url: String,
    epoch: u64,
}

impl Session {
    fn at<R>(&self, change: impl FnOnce(&mut Sfu) -> R) -> R {
        self.world.at(&self.url, change)
    }
}

impl Drop for Session {
    fn drop(&mut self) {
        self.at(|sfu| sfu.open -= 1);
    }
}

impl MediaSession for Session {
    fn publish(&self, track: TrackKind) -> BoxFuture<'_, Result<TrackId, SessionError>> {
        self.at(|sfu| sfu.published.push(track));
        Box::pin(async move { Ok(TrackId(format!("{track:?}"))) })
    }

    fn unpublish(&self, track_id: TrackId) -> BoxFuture<'_, Result<(), SessionError>> {
        self.at(|sfu| sfu.unpublished.push(track_id));
        Box::pin(async { Ok(()) })
    }

    fn subscribe(
        &self,
        participant: ParticipantId,
        track: TrackKind,
    ) -> BoxFuture<'_, Result<TrackId, SessionError>> {
        let result = self.at(|sfu| {
            if sfu.closed {
                return Err(SessionError::Closed);
            }
            if !sfu.here.contains(&participant) {
                return Err(SessionError::ParticipantNotFound {
                    participant: participant.clone(),
                });
            }
            let id = TrackId(format!("{}/{track:?}", participant.user_id));
            sfu.slots.entry(id.clone()).or_default();
            Ok(id)
        });
        Box::pin(async move { result })
    }

    fn set_frame_key(
        &self,
        participant: ParticipantId,
        index: u8,
        key: FrameKey,
    ) -> Result<(), SessionError> {
        self.at(|sfu| sfu.keys.push((participant, index, key.expose().to_vec())));
        Ok(())
    }

    fn forget_frame_keys(&self, participant: &ParticipantId) {
        self.at(|sfu| sfu.keys.retain(|(of, _, _)| of != participant));
    }

    fn stats(&self) -> TransportStats {
        self.at(|sfu| TransportStats {
            call: CallStats {
                state: if sfu.epoch == self.epoch {
                    CallState::Connected
                } else {
                    CallState::Ended
                },
                participants: u32::try_from(sfu.here.len()).unwrap_or(u32::MAX),
                ..CallStats::default()
            },
            inbound: sfu.here.iter().map(inbound_of).collect(),
            ..TransportStats::default()
        })
    }

    fn frame_slot(&self, track_id: &TrackId) -> Option<FrameSlot> {
        self.at(|sfu| sfu.slots.get(track_id).cloned())
    }

    fn take_unsupported_media(&self) -> Vec<UnsupportedMedia> {
        self.at(|sfu| std::mem::take(&mut sfu.unsupported))
    }

    fn media_writer(&self) -> Option<Arc<dyn MediaWriter>> {
        Some(Arc::new(Writer {
            world: self.world.clone(),
            url: self.url.clone(),
        }))
    }

    fn active_speakers(&self) -> Vec<ParticipantId> {
        self.at(|sfu| sfu.active.clone())
    }

    fn locked_media(&self) -> Vec<(ParticipantId, TrackKind)> {
        self.at(|sfu| {
            let camera = |who: &ParticipantId| (who.clone(), TrackKind::Camera);
            sfu.active.iter().map(camera).collect()
        })
    }

    fn weak_links(&self) -> Vec<(ParticipantId, LinkQuality)> {
        self.at(|sfu| {
            let poor = |who: &ParticipantId| (who.clone(), LinkQuality::Poor);
            sfu.active.iter().map(poor).collect()
        })
    }

    fn screen_sharers(&self) -> Vec<ParticipantId> {
        self.at(|sfu| sfu.active.clone())
    }

    fn sound_sharers(&self) -> Vec<ParticipantId> {
        self.at(|sfu| sfu.active.clone())
    }

    fn camera_senders(&self) -> Option<Vec<ParticipantId>> {
        Some(self.at(|sfu| sfu.active.clone()))
    }

    fn microphone_senders(&self) -> Option<Vec<ParticipantId>> {
        Some(self.at(|sfu| sfu.active.clone()))
    }

    fn set_volume(&self, user_id: &str, gain: f32) {
        self.at(|sfu| sfu.changes.push(format!("volume {user_id} {gain}")));
    }

    fn set_share_audio_heard(&self, user_id: &str, heard: bool) {
        self.at(|sfu| sfu.changes.push(format!("heard {user_id} {heard}")));
    }

    fn set_deafened(&self, deafened: bool) {
        self.at(|sfu| sfu.changes.push(format!("deafened {deafened}")));
    }

    fn set_share_volume(&self, user_id: &str, gain: f32) {
        self.at(|sfu| sfu.changes.push(format!("share {user_id} {gain}")));
    }

    fn set_camera_views(&self, views: Vec<(ParticipantId, CameraView)>) {
        self.at(|sfu| {
            let views = views
                .iter()
                .map(|(who, view)| format!("view {} {view:?}", who.user_id));
            sfu.changes.extend(views);
        });
    }

    fn on_sfu(&self, participant: &ParticipantId) -> Option<bool> {
        Some(self.at(|sfu| sfu.here.contains(participant)))
    }

    fn set_participant_identities(&self, identities: Vec<(String, ParticipantId)>) {
        self.at(|sfu| sfu.identities = identities);
    }
}

fn inbound_of(participant: &ParticipantId) -> InboundTrackStats {
    InboundTrackStats {
        participant: participant.clone(),
        kind: None,
        bytes_received: None,
        frames_received: 1,
        frames_decrypted: 1,
        frames_decoded: 1,
        decrypt_failures_no_key: 0,
        decrypt_failures_bad_key: 0,
        keyframe_requests_sent: 0,
        fps_shown: None,
        jitter_ms: None,
        packet_loss_pct: None,
        rtt_ms: None,
        playout_underruns: None,
    }
}

/// A member whose membership says they publish on their own homeserver's SFU.
fn on_own(participant: ParticipantId) -> (ParticipantId, SfuAddress) {
    let server_name = participant
        .user_id
        .split_once(':')
        .expect("a user id")
        .1
        .to_owned();
    let service_url = Some(format!("https://jwt.{server_name}"));
    (
        participant,
        SfuAddress {
            service_url,
            url: None,
            server_name,
        },
    )
}

/// Where our own frames go in; the tests only look at which SFU it is on.
struct Writer {
    world: World,
    url: String,
}

impl MediaWriter for Writer {
    fn write(&self, track: TrackKind, _: PlaintextMedia) -> Result<(), WriteError> {
        self.world.at(&self.url, |sfu| sfu.written.push(track));
        Ok(())
    }
}

/// A world with one person on each of the three SFUs.
fn world() -> World {
    let world = World::default();
    world.at(HOME, |sfu| sfu.here.insert(bob()));
    world.at(AWAY, |sfu| sfu.here.insert(carol()));
    world.at(FAR, |sfu| sfu.here.insert(dave()));
    world
}

fn everyone() -> Vec<(ParticipantId, SfuAddress)> {
    vec![on_own(bob()), on_own(carol()), on_own(dave())]
}

/// Lets the links' tasks run. The clock is paused, so this takes no real time.
async fn pass(time: Duration) {
    tokio::time::sleep(time).await;
}

const MOMENT: Duration = Duration::from_millis(1);

#[tokio::test(start_paused = true)]
async fn everyone_is_reached_on_their_own_server_and_we_publish_on_ours_only() {
    let world = world();
    let call = world.call().await;
    call.set_participant_sfus(everyone());
    pass(MOMENT).await;

    for (participant, url) in [(bob(), HOME), (carol(), AWAY), (dave(), FAR)] {
        assert_eq!(call.on_sfu(&participant), Some(true), "{participant:?}");
        let track = call
            .subscribe(participant.clone(), TrackKind::Camera)
            .await
            .expect("they are there");
        let theirs = world.at(url, |sfu| sfu.slots.get(&track).cloned());
        let shown = call.frame_slot(&track).expect("their pictures");
        assert!(shown.is_same_slot(&theirs.expect("their server's slot")));
    }

    let id = call.publish(TrackKind::Camera).await.expect("published");
    call.media_writer()
        .expect("our server takes frames")
        .write(TrackKind::Camera, PlaintextMedia::from_encoder(vec![1]))
        .expect("written");
    for (url, frames) in [(HOME, 1), (AWAY, 0), (FAR, 0)] {
        assert_eq!(world.at(url, |sfu| sfu.written.len()), frames, "{url}");
    }
    call.unpublish(id.clone()).await.expect("unpublished");
    assert_eq!(
        world.at(HOME, |sfu| (sfu.published.clone(), sfu.unpublished.clone())),
        (vec![TrackKind::Camera], vec![id])
    );
    for url in [AWAY, FAR] {
        assert!(world.at(url, |sfu| sfu.published.is_empty()), "{url}");
        assert_eq!(world.at(url, |sfu| sfu.joins), 1, "{url}");
    }
    let stats = call.stats();
    assert_eq!(stats.call.participants, 3);
    assert_eq!(stats.inbound.len(), 3);
}

#[test]
fn it_can_do_what_its_transport_can() {
    let world = World::default();
    let backend = MultiSfu::new(
        Arc::new(world.clone()),
        Arc::new(world.clone()),
        "https://jwt.home.test",
        "home.test",
    );
    assert_eq!(backend.capabilities(), world.capabilities());
    assert_eq!(
        format!("{backend:?}"),
        r#"MultiSfu { server_name: "home.test", .. }"#
    );
}

#[tokio::test(start_paused = true)]
async fn a_call_on_one_homeserver_joins_no_other_server() {
    let world = world();
    let call = world.call().await;
    call.set_participant_sfus(vec![on_own(bob())]);
    pass(Duration::from_secs(5)).await;
    assert_eq!(world.at(HOME, |sfu| sfu.joins), 1);
    assert_eq!(world.at(AWAY, |sfu| sfu.tries), 0);
}

#[tokio::test(start_paused = true)]
async fn a_server_that_is_slow_or_down_holds_nobody_else_back() {
    let world = world();
    world.at(AWAY, |sfu| sfu.answer = Answer::Hang);
    world.at(FAR, |sfu| sfu.answer = Answer::Refuse);
    let call = world.call().await;
    call.set_participant_sfus(everyone());
    pass(MOMENT).await;
    assert_eq!(call.on_sfu(&bob()), Some(true));
    for participant in [carol(), dave()] {
        assert_eq!(call.on_sfu(&participant), Some(false));
        assert!(matches!(
            call.subscribe(participant, TrackKind::Camera).await,
            Err(SessionError::ParticipantNotFound { .. })
        ));
    }

    // Both recover by themselves: the silent try is given up on, the refused one repeated.
    world.at(AWAY, |sfu| sfu.answer = Answer::Join);
    world.at(FAR, |sfu| sfu.answer = Answer::Join);
    pass(Duration::from_secs(2)).await;
    assert_eq!(call.on_sfu(&dave()), Some(true));
    pass(Duration::from_secs(32)).await;
    assert_eq!(call.on_sfu(&carol()), Some(true));
}

#[tokio::test(start_paused = true)]
async fn a_server_that_stays_down_is_tried_less_and_less() {
    let world = world();
    world.at(AWAY, |sfu| sfu.answer = Answer::Refuse);
    let call = world.call().await;
    call.set_participant_sfus(everyone());
    pass(Duration::from_secs(62)).await;
    // At 0, 1, 3, 7, 15, 31 and 61 seconds.
    assert_eq!(world.at(AWAY, |sfu| sfu.tries), 7);
    pass(Duration::from_mins(1)).await;
    assert_eq!(world.at(AWAY, |sfu| sfu.tries), 9);
}

#[tokio::test(start_paused = true)]
async fn losing_a_server_drops_only_its_people_until_it_is_back() {
    let world = world();
    let call = world.call().await;
    call.set_participant_sfus(everyone());
    pass(MOMENT).await;
    let old = call
        .subscribe(carol(), TrackKind::Camera)
        .await
        .expect("carol is there");
    // Long enough up that a loss starts the back-off over.
    pass(Duration::from_secs(40)).await;

    world.at(AWAY, |sfu| {
        sfu.epoch += 1;
        sfu.answer = Answer::Refuse;
    });
    pass(Duration::from_secs(1)).await;
    assert_eq!(call.on_sfu(&carol()), Some(false));
    assert!(call.frame_slot(&old).is_none(), "her track is dead");
    assert_eq!(call.on_sfu(&bob()), Some(true));
    assert_eq!(call.on_sfu(&dave()), Some(true));
    assert_eq!(call.stats().call.state, CallState::Connected);

    world.at(AWAY, |sfu| sfu.answer = Answer::Join);
    pass(Duration::from_secs(4)).await;
    assert_eq!(call.on_sfu(&carol()), Some(true));
    let again = call
        .subscribe(carol(), TrackKind::Camera)
        .await
        .expect("carol is back");
    assert!(call.frame_slot(&again).is_some());
    assert_eq!(world.at(HOME, |sfu| sfu.joins), 1);
    assert_eq!(world.at(FAR, |sfu| sfu.joins), 1);
}

#[tokio::test(start_paused = true)]
async fn someone_whose_server_came_back_unseen_reads_as_gone_once() {
    let world = world();
    let call = world.call().await;
    call.set_participant_sfus(everyone());
    pass(MOMENT).await;
    call.subscribe(carol(), TrackKind::Camera)
        .await
        .expect("carol is there");
    world.at(AWAY, |sfu| sfu.epoch += 1);
    pass(Duration::from_secs(4)).await;
    assert_eq!(world.at(AWAY, |sfu| sfu.joins), 2, "it is back already");
    // Her old track shows nothing, so she has to be dropped and subscribed to again.
    assert_eq!(call.on_sfu(&carol()), Some(false));
    assert_eq!(call.on_sfu(&carol()), Some(true));
}

#[tokio::test(start_paused = true)]
async fn a_server_nobody_is_on_any_more_is_left() {
    let world = world();
    let call = world.call().await;
    call.set_participant_sfus(everyone());
    pass(MOMENT).await;
    call.set_participant_sfus(vec![on_own(bob()), on_own(dave())]);
    assert_eq!(world.at(AWAY, |sfu| sfu.open), 0);
    assert_eq!(world.at(FAR, |sfu| sfu.open), 1);
    pass(Duration::from_secs(5)).await;
    assert_eq!(world.at(AWAY, |sfu| sfu.joins), 1, "not joined again");
    drop(call);
    assert_eq!(world.at(FAR, |sfu| sfu.open), 0);
    assert_eq!(world.at(HOME, |sfu| sfu.open), 0);
}

#[tokio::test(start_paused = true)]
async fn leaving_while_a_server_is_being_joined_stops_that() {
    let world = world();
    world.at(AWAY, |sfu| sfu.answer = Answer::Refuse);
    let call = world.call().await;
    call.set_participant_sfus(everyone());
    pass(MOMENT).await;
    drop(call);
    pass(Duration::from_mins(1)).await;
    assert_eq!(world.at(AWAY, |sfu| sfu.tries), 1);
}

#[tokio::test(start_paused = true)]
async fn each_server_gets_the_keys_and_names_of_its_own_people_only() {
    let world = world();
    let call = world.call().await;
    let key = |byte: u8| FrameKey::new(vec![byte; 16]);
    // Set before anyone is known to be anywhere, as a key may outrun a membership.
    call.set_frame_key(carol(), 0, key(1)).expect("taken");
    call.set_frame_key(bob(), 0, key(2)).expect("taken");
    let names = vec![
        ("bobs-hash".to_owned(), bob()),
        ("carols-hash".to_owned(), carol()),
    ];
    call.set_participant_identities(names.clone());
    call.set_participant_sfus(everyone());
    pass(MOMENT).await;
    let of_carol = vec![("carols-hash".to_owned(), carol())];
    assert_eq!(world.at(AWAY, |sfu| sfu.identities.clone()), of_carol);
    assert_eq!(
        world.at(AWAY, |sfu| sfu.keys.clone()),
        vec![(carol(), 0, vec![1; 16])]
    );
    assert_eq!(world.at(HOME, |sfu| sfu.identities.clone()), names);

    // Rotated while the link is up, then the link drops: only the latest key is given again.
    call.set_frame_key(carol(), 0, key(3)).expect("taken");
    call.set_frame_key(carol(), 1, key(4)).expect("taken");
    call.set_frame_key(bob(), 1, key(5)).expect("taken");
    world.at(AWAY, |sfu| {
        assert_eq!(
            sfu.keys.split_off(1),
            vec![(carol(), 0, vec![3; 16]), (carol(), 1, vec![4; 16])]
        );
        sfu.keys.clear();
        sfu.epoch += 1;
    });
    pass(Duration::from_secs(4)).await;
    assert_eq!(
        world.at(AWAY, |sfu| sfu.keys.clone()),
        vec![(carol(), 0, vec![3; 16]), (carol(), 1, vec![4; 16])]
    );
    assert!(world.at(FAR, |sfu| sfu.keys.is_empty()));

    // Out of the call: no server keeps their keys, nor is given them when it comes back.
    call.forget_frame_keys(&carol());
    world.at(AWAY, |sfu| {
        assert!(sfu.keys.is_empty());
        sfu.epoch += 1;
    });
    pass(Duration::from_secs(4)).await;
    assert!(world.at(AWAY, |sfu| sfu.keys.is_empty()));
    assert!(world.at(HOME, |sfu| sfu.keys.iter().all(|(of, _, _)| *of == bob())));
}

#[tokio::test(start_paused = true)]
async fn someone_who_joins_a_server_already_joined_brings_their_key_and_name() {
    let world = world();
    let erin = who("@erin:away.test");
    let call = world.call().await;
    call.set_frame_key(carol(), 0, FrameKey::new(vec![1; 16]))
        .expect("taken");
    call.set_frame_key(erin.clone(), 0, FrameKey::new(vec![2; 16]))
        .expect("taken");
    call.set_participant_sfus(everyone());
    pass(MOMENT).await;
    call.set_participant_identities(vec![("erins-hash".to_owned(), erin.clone())]);
    assert!(world.at(AWAY, |sfu| sfu.identities.is_empty()));
    let mut members = everyone();
    members.push(on_own(erin.clone()));
    call.set_participant_sfus(members);
    assert_eq!(
        world.at(AWAY, |sfu| (sfu.keys.clone(), sfu.identities.clone())),
        (
            vec![(carol(), 0, vec![1; 16]), (erin.clone(), 0, vec![2; 16])],
            vec![("erins-hash".to_owned(), erin)]
        )
    );
    assert_eq!(world.at(AWAY, |sfu| sfu.joins), 1);
}

#[tokio::test(start_paused = true)]
async fn how_people_play_reaches_every_server_now_and_later() {
    let world = world();
    let call = world.call().await;
    call.set_participant_sfus(vec![on_own(bob()), on_own(carol())]);
    pass(MOMENT).await;
    call.set_volume("@u:x", 0.5);
    call.set_share_volume("@u:x", 0.25);
    call.set_share_audio_heard("@u:x", true);
    call.set_deafened(true);
    call.set_camera_views(vec![(who("@u:x"), CameraView::Hidden)]);
    call.set_participant_sfus(everyone());
    pass(MOMENT).await;
    for url in [HOME, AWAY, FAR] {
        let mut changes = world.at(url, |sfu| sfu.changes.clone());
        changes.sort();
        assert_eq!(
            changes,
            [
                "deafened true",
                "heard @u:x true",
                "share @u:x 0.25",
                "view @u:x Hidden",
                "volume @u:x 0.5"
            ],
            "{url}"
        );
    }
}

#[tokio::test(start_paused = true)]
async fn a_server_is_believed_about_its_own_people_only() {
    let world = world();
    let call = world.call().await;
    call.set_participant_sfus(everyone());
    pass(MOMENT).await;
    let cannot_show = |participant| UnsupportedMedia {
        participant,
        track: TrackKind::Camera,
        reason: UnsupportedReason::Codec {
            codec: "AV2".to_owned(),
        },
    };
    world.at(HOME, |sfu| {
        sfu.active = vec![bob(), who("@me:home.test")];
        sfu.unsupported = vec![cannot_show(bob())];
    });
    world.at(AWAY, |sfu| {
        sfu.active = vec![carol(), bob(), dave(), who("@stranger:away.test")];
        sfu.unsupported = vec![cannot_show(bob()), cannot_show(carol())];
    });
    let believed = vec![bob(), who("@me:home.test"), carol()];
    assert_eq!(call.active_speakers(), believed);
    assert_eq!(call.screen_sharers(), believed);
    assert_eq!(call.sound_sharers(), believed);
    let weak: Vec<ParticipantId> = call.weak_links().into_iter().map(|(who, _)| who).collect();
    assert_eq!(weak, believed);
    let locked: Vec<ParticipantId> = call
        .locked_media()
        .into_iter()
        .map(|(who, _)| who)
        .collect();
    assert_eq!(locked, believed);
    assert_eq!(call.camera_senders(), Some(believed.clone()));
    assert_eq!(call.microphone_senders(), Some(believed));
    assert_eq!(
        call.take_unsupported_media(),
        vec![cannot_show(bob()), cannot_show(carol())]
    );
}

#[tokio::test(start_paused = true)]
async fn someone_who_moves_to_another_server_is_followed() {
    let world = world();
    let call = world.call().await;
    call.set_participant_sfus(everyone());
    pass(MOMENT).await;
    call.subscribe(carol(), TrackKind::Camera)
        .await
        .expect("carol is there");
    world.at(FAR, |sfu| sfu.here.insert(carol()));
    let at_far = (carol(), on_own(dave()).1);
    call.set_participant_sfus(vec![on_own(bob()), at_far, on_own(dave())]);
    let track = call
        .subscribe(carol(), TrackKind::Camera)
        .await
        .expect("carol moved");
    let far = world.at(FAR, |sfu| sfu.slots.get(&track).cloned());
    let shown = call.frame_slot(&track).expect("her pictures");
    assert!(shown.is_same_slot(&far.expect("the new server's slot")));
    assert_eq!(call.on_sfu(&carol()), Some(true));

    world.at(HOME, |sfu| sfu.here.insert(carol()));
    call.set_participant_sfus(vec![on_own(bob()), on_own(dave())]);
    let track = call
        .subscribe(carol(), TrackKind::Camera)
        .await
        .expect("carol came to our server");
    let home = world.at(HOME, |sfu| sfu.slots.get(&track).cloned());
    let shown = call.frame_slot(&track).expect("her pictures");
    assert!(shown.is_same_slot(&home.expect("our server's slot")));
}

#[tokio::test(start_paused = true)]
async fn a_server_that_closed_a_moment_ago_is_worth_another_try() {
    let world = world();
    let call = world.call().await;
    call.set_participant_sfus(everyone());
    pass(MOMENT).await;
    world.at(AWAY, |sfu| sfu.closed = true);
    assert!(matches!(
        call.subscribe(carol(), TrackKind::Camera).await,
        Err(SessionError::ParticipantNotFound { .. })
    ));
    world.at(HOME, |sfu| sfu.closed = true);
    assert!(matches!(
        call.subscribe(bob(), TrackKind::Camera).await,
        Err(SessionError::Closed)
    ));
}

fn missing(
    server_name: &str,
    reason: MissingSfuReason,
    participants: Vec<ParticipantId>,
) -> MissingSfu {
    MissingSfu {
        server_name: server_name.to_owned(),
        reason,
        participants,
    }
}

#[tokio::test(start_paused = true)]
async fn a_server_that_never_answers_is_missing_after_three_tries() {
    let world = world();
    world.at(AWAY, |sfu| sfu.answer = Answer::Refuse);
    let call = world.call().await;
    let erin = who("@erin:away.test");
    call.set_participant_sfus([everyone(), vec![on_own(erin.clone())]].concat());
    // Tries at 0 and 1 seconds.
    pass(Duration::from_secs(2)).await;
    assert_eq!(call.missing_sfus(), []);
    pass(Duration::from_secs(2)).await;
    let gone = missing(
        "away.test",
        MissingSfuReason::Unreachable,
        vec![carol(), erin],
    );
    assert_eq!(call.missing_sfus(), [gone]);

    world.at(AWAY, |sfu| sfu.answer = Answer::Join);
    pass(Duration::from_secs(5)).await;
    assert_eq!(call.missing_sfus(), []);
}

#[tokio::test(start_paused = true)]
async fn a_server_that_was_up_is_missing_as_soon_as_it_is_lost() {
    let world = world();
    let call = world.call().await;
    call.set_participant_sfus(everyone());
    pass(MOMENT).await;
    assert_eq!(call.missing_sfus(), []);
    world.at(AWAY, |sfu| {
        sfu.epoch += 1;
        sfu.answer = Answer::Refuse;
    });
    pass(Duration::from_secs(1)).await;
    let gone = missing("away.test", MissingSfuReason::Unreachable, vec![carol()]);
    assert_eq!(call.missing_sfus(), [gone]);
    // Its last person left the call, so nobody is missed.
    call.set_participant_sfus(vec![on_own(bob()), on_own(dave())]);
    assert_eq!(call.missing_sfus(), []);
}

#[tokio::test(start_paused = true)]
async fn a_server_nobody_has_joined_yet_is_not_missing() {
    let world = world();
    world.at(AWAY, |sfu| sfu.answer = Answer::NoRoom);
    let call = world.call().await;
    call.set_participant_sfus(everyone());
    pass(Duration::from_mins(5)).await;
    assert_eq!(call.missing_sfus(), []);
}

#[tokio::test(start_paused = true)]
async fn someone_who_joins_a_server_being_waited_for_has_it_tried_at_once() {
    let world = world();
    world.at(AWAY, |sfu| sfu.answer = Answer::NoRoom);
    let call = world.call().await;
    call.set_participant_sfus(everyone());
    pass(Duration::from_secs(62)).await;
    // The next try would be 29 seconds away.
    world.at(AWAY, |sfu| sfu.answer = Answer::Join);
    let erin = on_own(who("@erin:away.test"));
    call.set_participant_sfus([everyone(), vec![erin]].concat());
    pass(MOMENT).await;
    assert_eq!(call.on_sfu(&carol()), Some(true));
    assert_eq!(world.at(AWAY, |sfu| (sfu.joins, sfu.open)), (1, 1));
}

#[tokio::test(start_paused = true)]
async fn someone_new_does_not_make_a_broken_server_look_well() {
    let world = world();
    world.at(AWAY, |sfu| sfu.answer = Answer::Refuse);
    let call = world.call().await;
    call.set_participant_sfus(everyone());
    pass(Duration::from_secs(4)).await;
    let erin = who("@erin:away.test");
    call.set_participant_sfus([everyone(), vec![on_own(erin.clone())]].concat());
    pass(MOMENT).await;
    let gone = missing(
        "away.test",
        MissingSfuReason::Unreachable,
        vec![carol(), erin],
    );
    assert_eq!(call.missing_sfus(), [gone]);
}

#[tokio::test(start_paused = true)]
async fn a_server_with_no_secure_address_is_missing_at_once() {
    let world = world();
    let call = world.call().await;
    let (carol, mut sfu) = on_own(carol());
    sfu.service_url = Some("http://jwt.away.test".to_owned());
    call.set_participant_sfus(vec![on_own(bob()), (carol.clone(), sfu)]);
    let gone = missing("away.test", MissingSfuReason::Insecure, vec![carol]);
    assert_eq!(call.missing_sfus(), [gone]);
}

#[tokio::test(start_paused = true)]
async fn a_new_track_takes_no_live_one_away() {
    let world = world();
    let call = world.call().await;
    call.set_participant_sfus(everyone());
    pass(MOMENT).await;
    let mut tracks = Vec::new();
    for (who, kind) in [
        (carol(), TrackKind::Camera),
        (carol(), TrackKind::Screen),
        (dave(), TrackKind::Camera),
    ] {
        tracks.push(call.subscribe(who, kind).await.expect("they are there"));
    }
    for track in &tracks {
        assert!(call.frame_slot(track).is_some(), "{track:?}");
    }
}

/// How many seconds after [`AWAY`] is lost it is joined again, when it had been up for `up`
/// after a minute of refusing us.
async fn back_after(up: Duration) -> u64 {
    let world = world();
    world.at(AWAY, |sfu| sfu.answer = Answer::Refuse);
    let call = world.call().await;
    call.set_participant_sfus(everyone());
    pass(Duration::from_secs(62)).await;
    world.at(AWAY, |sfu| sfu.answer = Answer::Join);
    while world.at(AWAY, |sfu| sfu.joins) == 0 {
        pass(Duration::from_secs(1)).await;
    }
    pass(up).await;
    world.at(AWAY, |sfu| sfu.epoch += 1);
    let mut seconds = 0;
    while world.at(AWAY, |sfu| sfu.joins) == 1 {
        pass(Duration::from_secs(1)).await;
        seconds += 1;
    }
    seconds
}

#[tokio::test(start_paused = true)]
async fn only_a_server_that_stayed_up_is_joined_again_soon() {
    let steady = back_after(Duration::from_secs(40)).await;
    assert!(steady <= 3, "{steady} s after a long time up");
    let flapping = back_after(Duration::from_secs(5)).await;
    assert!(flapping >= 29, "{flapping} s after a short time up");
}

#[tokio::test(start_paused = true)]
async fn someone_who_joins_elsewhere_does_not_hurry_a_server_being_waited_for() {
    let world = world();
    world.at(AWAY, |sfu| sfu.answer = Answer::NoRoom);
    let call = world.call().await;
    call.set_participant_sfus(everyone());
    pass(Duration::from_secs(62)).await;
    let tries = world.at(AWAY, |sfu| sfu.tries);
    let erin = on_own(who("@erin:far.test"));
    call.set_participant_sfus([everyone(), vec![erin]].concat());
    pass(MOMENT).await;
    assert_eq!(world.at(AWAY, |sfu| sfu.tries), tries);
}
