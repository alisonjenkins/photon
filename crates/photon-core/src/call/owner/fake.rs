//! The call builder over the platform fakes, for headless tests and a build with no network.

use photon_matrixrtc::call_lock::CallLock;
use photon_matrixrtc::membership_send::SendError;
use photon_matrixrtc::sfu_grant::{GrantRequest, Jwt, SfuGrant as GrantReply, SfuGrantError};
use photon_types::MediaDevice;
use photon_platform::capture::{AudioFrameSink, VideoFrameSink};
use futures_channel::mpsc::{UnboundedSender, unbounded};
use std::collections::HashMap;
use std::sync::{Arc, Mutex, PoisonError};

use photon_matrixrtc::keys::{CallKeyRing, KeySource, OsKeySource};
use photon_matrixrtc::to_device::{ToDeviceError, ToDeviceMessage, ToDevicePort};
use photon_platform::call_media::WordsHeard;
use photon_platform::call_media::InboundTrackStats;
use photon_platform::call_media::LinkQuality;
use photon_platform::call_media::PausedMedia;
use photon_platform::call_media::ResumeState;
use photon_platform::call_media::Resuming;
use photon_platform::call_media::SfuSilence;
use photon_platform::call_media::{
    CameraView,
    CallMediaBackend, CallMediaCaps, CallState, ConnectError, FrameKey, FrameSlot, MediaSession,
    MissingSfu, SessionError, SfuAddress, SfuGrant, TrackId, TransportStats, UnsupportedMedia,
};
use photon_platform::fake::{FakeAudioDevices, FakeCallMedia, FakeCamera, PlaybackChange};

use super::{CallBuilder, CallParts, run_call};
use crate::call::controls::{
    CallControlRequest, CallControls, ControlsStatus, ShareChange, ShareControl, ShareState,
};
use crate::call::door::{Door, DoorChange, DoorState, Present, changed_content};
use crate::call::keys::KeyClock;
use crate::call::keys::KeyExchange;
use crate::call::participants::{JoinEpoch, Joined, ParticipantsPort};
use crate::call::session::CallSessionConfig;
use crate::call::session::{CallSession, MembershipPort};
use crate::call::state::ReconnectPolicy;
use crate::calls::CallShared;
use photon_matrixrtc::sfu_grant::SfuGrantProvider;
use photon_matrixrtc::to_device::ReceivedToDevice;
use photon_platform::call_media::{ParticipantId, TrackKind};
use photon_platform::devices::CameraBackend;
use photon_platform::{AudioScope, BoxFuture, MaybeSend};
use futures_channel::mpsc::UnboundedReceiver;

/// The grant provider of a fake call.
pub struct FakeGrants;

impl SfuGrantProvider for FakeGrants {
    async fn grant(&self, _request: &GrantRequest) -> Result<GrantReply, SfuGrantError> {
        Ok(GrantReply {
            url: "wss://sfu.example.test".to_owned(),
            jwt: Jwt::new("fake-jwt".to_owned()),
        })
    }
}

/// How long a fake call's membership stays live, as the real builders send it.
const FAKE_MEMBERSHIP_LIFETIME_MS: u64 = 14_400_000;

/// [`MembershipPort`] that counts the renewals it is asked for.
/// The membership port of a fake call.
pub struct FakeMembership(Arc<Mutex<HarnessState>>);

impl MembershipPort for FakeMembership {
    async fn send_join(&self) -> Result<(), SendError> {
        Ok(())
    }

    async fn send_leave(&self) -> Result<(), SendError> {
        Ok(())
    }

    fn lifetime(&self) -> Option<std::time::Duration> {
        Some(std::time::Duration::from_millis(
            FAKE_MEMBERSHIP_LIFETIME_MS,
        ))
    }

    async fn send_renewal(&self) -> Result<(), SendError> {
        let renewals = &mut lock(&self.0).renewals;
        *renewals = renewals.saturating_add(1);
        Ok(())
    }
}

/// A frame key the media session was given. The bytes are here so a test can compare keys;
/// this type has no `Debug` that shows them.
#[derive(Clone, PartialEq, Eq)]
pub struct InstalledKey {
    pub participant: ParticipantId,
    pub index: u8,
    pub bytes: Vec<u8>,
}

impl std::fmt::Debug for InstalledKey {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("InstalledKey")
            .field("participant", &self.participant)
            .field("index", &self.index)
            .field("bytes", &format_args!("<{} bytes>", self.bytes.len()))
            .finish()
    }
}

#[derive(Default)]
struct HarnessState {
    /// Reports of media this client cannot show, not yet taken by the session.
    unsupported: Vec<UnsupportedMedia>,
    /// The tracks the media reports as paused.
    paused: Vec<PausedMedia>,
    /// How many times the membership was renewed.
    renewals: u32,
    /// How long the current media session has not heard its SFU.
    silence: SfuSilence,
    resuming: Resuming,
    /// How many times a media session was asked to resume.
    resumes: u32,
    /// How far a test moved the call's clock past real time, in milliseconds.
    clock_skip_ms: u64,
    peers: Vec<ParticipantId>,
    /// What the media sessions were asked to send to everybody.
    words: Vec<Vec<u8>>,
    /// Hears what others send so.
    words_heard: Option<WordsHeard>,
    /// The users who are not in the call's room.
    off_room: Vec<String>,
    /// How long it takes to read who is in the call, in milliseconds.
    peers_read_ms: u64,
    /// The lock on the call.
    lock: Option<CallLock>,
    /// The next change of the lock is refused.
    refuse_lock: bool,
    /// How many times each peer has joined anew since it was first listed.
    rejoins: Vec<(ParticipantId, u64)>,
    sent: Vec<ToDeviceMessage>,
    installed: Vec<InstalledKey>,
    /// Every track kind a media session was asked to publish, across reconnects.
    published: Vec<TrackKind>,
    /// How many media sessions were connected, the first join included.
    connects: u32,
    /// Bumped by [`FakeCallHarness::drop_transport`]; sessions from an older epoch report
    /// their connection as ended.
    epoch: u64,
    /// The next this-many connects are refused.
    refuse_connects: u32,
    /// The next this-many to-device sends fail.
    refuse_sends: u32,
    /// To-device sends never return.
    hang_sends: bool,
    /// Who the next media session's SFU does not have yet, set as it connects.
    off_sfu_after_connect: Option<Vec<ParticipantId>>,
    /// Who the media sessions report as speaking.
    speakers: Vec<ParticipantId>,
    /// What the media sessions report as arriving without its key.
    locked: Vec<(ParticipantId, TrackKind)>,
    /// Whose connection the media sessions report as weak.
    weak_links: Vec<(ParticipantId, LinkQuality)>,
    /// What the media sessions report of the tracks that arrive.
    inbound: Vec<InboundTrackStats>,
    /// Who the media sessions report as sharing a screen.
    sharers: Vec<ParticipantId>,
    sound_sharers: Vec<ParticipantId>,
    /// Every volume and share-audio change a media session was asked for, in order.
    playback: Vec<PlaybackChange>,
    /// Every remote track a media session was asked to subscribe to, in order.
    subscribed: Vec<(ParticipantId, TrackKind)>,
    /// Participants the SFU does not have yet: subscribing to them is refused.
    off_sfu: Vec<ParticipantId>,
    /// Participants whose camera is turned off: the media leaves them out of the camera
    /// senders.
    cameras_off: Vec<ParticipantId>,
    /// Participants whose microphone is off: the media leaves them out of the microphone
    /// senders.
    microphones_off: Vec<ParticipantId>,
    /// Where each peer's membership says they publish; nothing for one not listed.
    sfus: HashMap<ParticipantId, SfuAddress>,
    /// What the media sessions were last told about where the members publish.
    told_sfus: Vec<(ParticipantId, SfuAddress)>,
    /// What the session says of the SFUs it cannot join.
    missing_sfus: Vec<MissingSfu>,
    feed: Option<UnboundedSender<ReceivedToDevice>>,
}

fn lock<T>(mutex: &Mutex<T>) -> std::sync::MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

/// [`ParticipantsPort`] over the harness's participants, which a test can change.
struct HarnessPeers(Arc<Mutex<HarnessState>>);

impl ParticipantsPort for HarnessPeers {
    fn changed<'a>(&'a self, known: &'a [Joined]) -> BoxFuture<'a, Vec<Joined>> {
        Box::pin(async move {
            loop {
                let reading = lock(&self.0).peers_read_ms;
                if reading > 0 {
                    fake_clock().sleep(reading).await;
                }
                let now = joined_now(&lock(&self.0));
                if now != known {
                    return now;
                }
                fake_clock().sleep(FAKE_POLL_MS).await;
            }
        })
    }

    fn door(&self) -> BoxFuture<'_, DoorState> {
        let state = lock(&self.0);
        let door = DoorState::of(state.lock.as_ref(), OWN_USER, &joined_now(&state));
        drop(state);
        Box::pin(async move { door })
    }

    fn is_in_room<'a>(&'a self, user_id: &'a str) -> BoxFuture<'a, bool> {
        let is_in_room = !lock(&self.0).off_room.iter().any(|user| user == user_id);
        Box::pin(async move { is_in_room })
    }

    fn change_door(&self, change: DoorChange) -> BoxFuture<'_, Result<(), String>> {
        let mut state = lock(&self.0);
        let refused = std::mem::take(&mut state.refuse_lock);
        if !refused {
            let users = state.peers.iter().map(|peer| peer.user_id.clone());
            let present: Vec<Present> = users
                .chain([OWN_USER.to_owned()])
                .map(|user_id| Present {
                    user_id,
                    at_ms: Some(1),
                })
                .collect();
            if let Some(content) = changed_content(change, state.lock.as_ref(), &present) {
                state.lock = CallLock::of(&content);
            }
        }
        drop(state);
        Box::pin(async move {
            if refused {
                return Err("refused by the test".to_owned());
            }
            Ok(())
        })
    }
}

/// The harness's participants, each with the join it is on.
fn joined_now(state: &HarnessState) -> Vec<Joined> {
    state
        .peers
        .iter()
        .map(|peer| Joined {
            participant: peer.clone(),
            epoch: JoinEpoch {
                created_ts_ms: state
                    .rejoins
                    .iter()
                    .find(|(who, _)| who == peer)
                    .map_or(0, |(_, count)| *count),
                member_id: None,
            },
            topic: None,
            door: Door::between(state.lock.as_ref(), OWN_USER, &peer.user_id),
            identities: Vec::new(),
            music: false,
            sfu: state.sfus.get(peer).cloned(),
        })
        .collect()
}

/// [`ToDevicePort`] that records what the exchange sends.
struct HarnessToDevice(Arc<Mutex<HarnessState>>);

impl ToDevicePort for HarnessToDevice {
    async fn send(&self, message: ToDeviceMessage) -> Result<(), ToDeviceError> {
        if lock(&self.0).hang_sends {
            return std::future::pending().await;
        }
        let mut state = lock(&self.0);
        if let Some(left) = state.refuse_sends.checked_sub(1) {
            state.refuse_sends = left;
            drop(state);
            return Err(ToDeviceError {
                reason: "refused by the test".to_owned(),
            });
        }
        state.sent.push(message);
        drop(state);
        Ok(())
    }
}

/// [`FakeCallMedia`] that also remembers the bytes of every frame key it is given.
pub struct RecordingMedia {
    inner: FakeCallMedia,
    state: Arc<Mutex<HarnessState>>,
}

impl CallMediaBackend for RecordingMedia {
    fn capabilities(&self) -> CallMediaCaps {
        self.inner.capabilities()
    }

    fn connect(&self, sfu: SfuGrant) -> BoxFuture<'_, Result<Box<dyn MediaSession>, ConnectError>> {
        let connecting = self.inner.connect(sfu);
        let state = Arc::clone(&self.state);
        Box::pin(async move {
            let epoch = {
                let mut held = lock(&state);
                if held.refuse_connects > 0 {
                    held.refuse_connects = held.refuse_connects.saturating_sub(1);
                    return Err(ConnectError::TimedOut {
                        url: "wss://sfu.example.test".to_owned(),
                    });
                }
                held.connects = held.connects.saturating_add(1);
                held.silence = SfuSilence::default();
                if held.resuming.state != ResumeState::Unsupported {
                    held.resuming.state = ResumeState::Ready;
                }
                if let Some(off_sfu) = held.off_sfu_after_connect.take() {
                    held.off_sfu = off_sfu;
                }
                held.epoch
            };
            let inner = connecting.await?;
            let session: Box<dyn MediaSession> = Box::new(RecordingSession {
                inner,
                state,
                epoch,
            });
            Ok(session)
        })
    }
}

struct RecordingSession {
    inner: Box<dyn MediaSession>,
    state: Arc<Mutex<HarnessState>>,
    epoch: u64,
}

impl MediaSession for RecordingSession {
    fn publish(&self, track: TrackKind) -> BoxFuture<'_, Result<TrackId, SessionError>> {
        lock(&self.state).published.push(track);
        self.inner.publish(track)
    }

    fn unpublish(&self, track_id: TrackId) -> BoxFuture<'_, Result<(), SessionError>> {
        self.inner.unpublish(track_id)
    }

    fn subscribe(
        &self,
        participant: ParticipantId,
        track: TrackKind,
    ) -> BoxFuture<'_, Result<TrackId, SessionError>> {
        let mut state = lock(&self.state);
        state.subscribed.push((participant.clone(), track));
        if state.off_sfu.contains(&participant) {
            return Box::pin(std::future::ready(Err(SessionError::ParticipantNotFound {
                participant,
            })));
        }
        drop(state);
        self.inner.subscribe(participant, track)
    }

    fn set_frame_key(
        &self,
        participant: ParticipantId,
        index: u8,
        key: FrameKey,
    ) -> Result<(), SessionError> {
        let bytes = key.expose().to_vec();
        self.inner.set_frame_key(participant.clone(), index, key)?;
        lock(&self.state).installed.push(InstalledKey {
            participant,
            index,
            bytes,
        });
        Ok(())
    }

    fn forget_frame_keys(&self, participant: &ParticipantId) {
        self.inner.forget_frame_keys(participant);
        lock(&self.state)
            .installed
            .retain(|installed| installed.participant != *participant);
    }

    fn stats(&self) -> TransportStats {
        let mut stats = self.inner.stats();
        if lock(&self.state).epoch != self.epoch {
            stats.call.state = CallState::Ended;
        }
        let held = lock(&self.state);
        stats.call.silence = held.silence;
        stats.call.resuming = held.resuming;
        drop(held);
        stats.inbound.clone_from(&lock(&self.state).inbound);
        stats
    }

    fn frame_slot(&self, track_id: &TrackId) -> Option<FrameSlot> {
        self.inner.frame_slot(track_id)
    }

    fn active_speakers(&self) -> Vec<ParticipantId> {
        lock(&self.state).speakers.clone()
    }

    fn locked_media(&self) -> Vec<(ParticipantId, TrackKind)> {
        lock(&self.state).locked.clone()
    }

    fn weak_links(&self) -> Vec<(ParticipantId, LinkQuality)> {
        lock(&self.state).weak_links.clone()
    }

    fn take_unsupported_media(&self) -> Vec<UnsupportedMedia> {
        std::mem::take(&mut lock(&self.state).unsupported)
    }

    fn paused_media(&self) -> Vec<PausedMedia> {
        lock(&self.state).paused.clone()
    }

    fn retry_paused(&self, participant: &ParticipantId, track: TrackKind) {
        lock(&self.state)
            .paused
            .retain(|paused| &paused.participant != participant || paused.track != track);
    }

    fn screen_sharers(&self) -> Vec<ParticipantId> {
        lock(&self.state).sharers.clone()
    }

    fn sound_sharers(&self) -> Vec<ParticipantId> {
        lock(&self.state).sound_sharers.clone()
    }

    fn set_participant_sfus(&self, sfus: Vec<(ParticipantId, SfuAddress)>) {
        lock(&self.state).told_sfus = sfus;
    }

    fn missing_sfus(&self) -> Vec<MissingSfu> {
        lock(&self.state).missing_sfus.clone()
    }

    fn resume(&self) {
        let mut state = lock(&self.state);
        state.resumes = state.resumes.saturating_add(1);
        state.resuming.state = ResumeState::Running;
    }

    fn on_sfu(&self, participant: &ParticipantId) -> Option<bool> {
        Some(!lock(&self.state).off_sfu.contains(participant))
    }

    fn camera_senders(&self) -> Option<Vec<ParticipantId>> {
        let state = lock(&self.state);
        Some(
            state
                .peers
                .iter()
                .filter(|peer| !state.cameras_off.contains(peer))
                .cloned()
                .collect(),
        )
    }

    fn microphone_senders(&self) -> Option<Vec<ParticipantId>> {
        let state = lock(&self.state);
        Some(
            state
                .peers
                .iter()
                .filter(|peer| !state.microphones_off.contains(peer))
                .cloned()
                .collect(),
        )
    }

    fn send_words(&self, words: &[u8]) -> bool {
        lock(&self.state).words.push(words.to_vec());
        true
    }

    fn hear_words(&self, heard: WordsHeard) {
        lock(&self.state).words_heard = Some(heard);
    }

    fn set_volume(&self, user_id: &str, gain: f32) {
        lock(&self.state).playback.push(PlaybackChange::Volume {
            user_id: user_id.to_owned(),
            gain,
        });
        self.inner.set_volume(user_id, gain);
    }

    fn set_share_audio_heard(&self, user_id: &str, heard: bool) {
        lock(&self.state)
            .playback
            .push(PlaybackChange::ShareAudioHeard {
                user_id: user_id.to_owned(),
                heard,
            });
        self.inner.set_share_audio_heard(user_id, heard);
    }

    fn set_share_volume(&self, user_id: &str, gain: f32) {
        lock(&self.state)
            .playback
            .push(PlaybackChange::ShareVolume {
                user_id: user_id.to_owned(),
                gain,
            });
        self.inner.set_share_volume(user_id, gain);
    }

    fn set_camera_views(&self, views: Vec<(ParticipantId, CameraView)>) {
        lock(&self.state)
            .playback
            .push(PlaybackChange::CameraViews(views.clone()));
        self.inner.set_camera_views(views);
    }
}

const FAKE_POLL_MS: u64 = 5;

/// Time for a fake call: the target's own timer, so the browser build runs it too.
fn fake_clock() -> Arc<dyn KeyClock> {
    crate::runtime::call_clock()
}

/// The call's clock: [`fake_clock`] moved on by what a test skipped with
/// [`FakeCallHarness::advance_clock`]. A sleep still takes real time.
struct HarnessClock {
    inner: Arc<dyn KeyClock>,
    state: Arc<Mutex<HarnessState>>,
}

impl KeyClock for HarnessClock {
    fn now_ms(&self) -> u64 {
        let skipped = lock(&self.state).clock_skip_ms;
        self.inner.now_ms().saturating_add(skipped)
    }

    fn sleep(&self, ms: u64) -> BoxFuture<'static, ()> {
        self.inner.sleep(ms)
    }
}

const OWN_USER: &str = "@me:example.test";
const OWN_DEVICE: &str = "FAKEDEVICE";

/// Delay before a rotated key is used in a fake call.
///
/// Decided overnight, review: short, so a test sees a rotation switch in milliseconds; the
/// real builder uses the contract's delay.
/// Decided overnight, review: millisecond back-off so a test sees a reconnect and a
/// give-up in well under a second; the real builder keeps the policy default.
const FAKE_RECONNECT: ReconnectPolicy = ReconnectPolicy {
    base_delay: std::time::Duration::from_millis(10),
    max_delay: std::time::Duration::from_millis(40),
    max_attempts: 3,
    join_attempts: 3,
};

const FAKE_SWITCH_DELAY_MS: u64 = 100;

/// A fake call a test can watch and steer.
///
/// It shows who is in the call, what key traffic it sent and which frame keys its media
/// session holds, and it can deliver keys from peers. Cloning shares the state; use the same
/// harness for the builder and the test.
#[derive(Clone, Default)]
pub struct FakeCallHarness {
    state: Arc<Mutex<HarnessState>>,
}

impl std::fmt::Debug for FakeCallHarness {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("FakeCallHarness").finish_non_exhaustive()
    }
}

impl FakeCallHarness {
    /// A harness whose call starts with `participants` already in it.
    #[must_use]
    pub fn new(participants: Vec<ParticipantId>) -> Self {
        let harness = Self::default();
        lock(&harness.state).peers = participants;
        harness
    }

    /// The local fake device, whose own frame key shows up in [`Self::frame_keys`].
    #[must_use]
    pub fn own(&self) -> ParticipantId {
        ParticipantId {
            user_id: OWN_USER.to_owned(),
            device_id: OWN_DEVICE.to_owned(),
        }
    }

    /// Makes every reading of who is in the call take this long, as in a large call.
    pub fn set_participants_read_ms(&self, reading_ms: u64) {
        lock(&self.state).peers_read_ms = reading_ms;
    }

    /// What the call sent to everybody over the media server.
    #[must_use]
    pub fn words(&self) -> Vec<Vec<u8>> {
        lock(&self.state).words.clone()
    }

    /// Somebody else sends `words` to everybody over the media server.
    pub fn say_words(&self, words: &[u8]) {
        let heard = lock(&self.state).words_heard.clone();
        if let Some(heard) = heard {
            heard(words.to_vec());
        }
    }

    /// Says which users are not in the call's room.
    pub fn set_off_room(&self, users: Vec<String>) {
        lock(&self.state).off_room = users;
    }

    /// Replaces who else is in the call.
    pub fn set_participants(&self, participants: Vec<ParticipantId>) {
        lock(&self.state).peers = participants;
    }

    /// Makes `participant` leave and join again between two reads of the membership, as a
    /// peer who reloads does: still listed, under a new join.
    pub fn rejoin(&self, participant: &ParticipantId) {
        let mut state = lock(&self.state);
        if let Some((_, count)) = state.rejoins.iter_mut().find(|(who, _)| who == participant) {
            *count = count.wrapping_add(1);
        } else {
            state.rejoins.push((participant.clone(), 1));
        }
    }

    /// Makes `participant`'s membership name `sfu` as where they publish.
    pub fn set_sfu(&self, participant: &ParticipantId, sfu: SfuAddress) {
        lock(&self.state).sfus.insert(participant.clone(), sfu);
    }

    /// Where the call last told its media session the members publish.
    #[must_use]
    pub fn told_sfus(&self) -> Vec<(ParticipantId, SfuAddress)> {
        lock(&self.state).told_sfus.clone()
    }

    /// Makes the session say it cannot join `missing`.
    pub fn set_missing_sfus(&self, missing: Vec<MissingSfu>) {
        lock(&self.state).missing_sfus = missing;
    }

    /// Forgets what [`Self::told_sfus`] holds, to see whether the call says it again.
    pub fn forget_told_sfus(&self) {
        lock(&self.state).told_sfus.clear();
    }

    /// Replaces who is in the call but not on the SFU yet, as when a Matrix membership
    /// arrives before that device's SFU join.
    pub fn set_off_sfu(&self, participants: Vec<ParticipantId>) {
        lock(&self.state).off_sfu = participants;
    }

    /// Replaces whose camera is turned off, as when they mute or unpublish it.
    pub fn set_cameras_off(&self, participants: Vec<ParticipantId>) {
        lock(&self.state).cameras_off = participants;
    }

    /// Replaces whose microphone is off, as when they mute it or never publish one.
    pub fn set_microphones_off(&self, participants: Vec<ParticipantId>) {
        lock(&self.state).microphones_off = participants;
    }

    /// Replaces who the call's media reports as speaking.
    pub fn set_speakers(&self, speakers: Vec<ParticipantId>) {
        lock(&self.state).speakers = speakers;
    }

    /// Replaces the tracks the call's media reports as arriving without their key.
    pub fn set_locked_media(&self, locked: Vec<(ParticipantId, TrackKind)>) {
        lock(&self.state).locked = locked;
    }

    /// Replaces how the call's media rates the connections.
    pub fn set_weak_links(&self, links: Vec<(ParticipantId, LinkQuality)>) {
        lock(&self.state).weak_links = links;
    }

    /// Replaces what the call's media reports of the tracks that arrive.
    pub fn set_inbound(&self, inbound: Vec<InboundTrackStats>) {
        lock(&self.state).inbound = inbound;
    }

    /// The lock on the call, for a test to read or change as somebody else would.
    #[must_use]
    pub fn call_lock(&self) -> Option<CallLock> {
        lock(&self.state).lock.clone()
    }

    pub fn set_call_lock(&self, call_lock: Option<CallLock>) {
        lock(&self.state).lock = call_lock;
    }

    /// The homeserver refuses the next change of the lock.
    pub fn refuse_lock(&self) {
        lock(&self.state).refuse_lock = true;
    }

    /// Queue a report that `media` cannot be shown; the session hands it out once.
    pub fn report_unsupported(&self, media: UnsupportedMedia) {
        lock(&self.state).unsupported.push(media);
    }

    /// Replaces the tracks the call's media reports as paused.
    pub fn set_paused(&self, paused: Vec<PausedMedia>) {
        lock(&self.state).paused = paused;
    }

    /// Replaces who the call's media reports as sharing a screen.
    pub fn set_sharers(&self, sharers: Vec<ParticipantId>) {
        lock(&self.state).sharers = sharers;
    }

    /// The devices that share sound, with or without a picture.
    pub fn set_sound_sharers(&self, sharers: Vec<ParticipantId>) {
        lock(&self.state).sound_sharers = sharers;
    }

    /// Every volume and share-audio change the call's media was asked for, in order.
    #[must_use]
    pub fn playback_changes(&self) -> Vec<PlaybackChange> {
        lock(&self.state).playback.clone()
    }

    /// Every remote track the call's media was asked to subscribe to, in order.
    #[must_use]
    pub fn subscribed(&self) -> Vec<(ParticipantId, TrackKind)> {
        lock(&self.state).subscribed.clone()
    }

    /// Every key message the call sent, in order.
    #[must_use]
    pub fn sent(&self) -> Vec<ToDeviceMessage> {
        lock(&self.state).sent.clone()
    }

    /// Every frame key the media session was given, in order.
    #[must_use]
    pub fn frame_keys(&self) -> Vec<InstalledKey> {
        lock(&self.state).installed.clone()
    }

    /// Every track kind a media session was asked to publish, in order, across reconnects.
    #[must_use]
    pub fn published(&self) -> Vec<TrackKind> {
        lock(&self.state).published.clone()
    }

    /// How many times the call renewed its membership.
    #[must_use]
    pub fn renewals(&self) -> u32 {
        lock(&self.state).renewals
    }

    /// Moves the call's clock on by `skip` at once, as hours of a call would.
    pub fn advance_clock(&self, skip: std::time::Duration) {
        let skip_ms = u64::try_from(skip.as_millis()).unwrap_or(u64::MAX);
        let mut state = lock(&self.state);
        state.clock_skip_ms = state.clock_skip_ms.saturating_add(skip_ms);
    }

    /// How many media sessions the call connected, the first join included.
    #[must_use]
    pub fn connects(&self) -> u32 {
        lock(&self.state).connects
    }

    /// Makes the current media session report its SFU connection as ended, as a dropped
    /// transport does.
    pub fn drop_transport(&self) {
        let mut state = lock(&self.state);
        state.epoch = state.epoch.wrapping_add(1);
    }

    /// Makes the current media session say that it has not heard its SFU for `silence`.
    pub fn silence_sfu(&self, silence: SfuSilence) {
        lock(&self.state).silence = silence;
    }

    /// Makes the media sessions say that taking their connection up again goes like this.
    pub fn set_resuming(&self, resuming: Resuming) {
        lock(&self.state).resuming = resuming;
    }

    /// How many times a media session was asked to take its connection up again.
    #[must_use]
    pub fn resumes(&self) -> u32 {
        lock(&self.state).resumes
    }

    /// Refuses the next `count` connects, to fail reconnect attempts.
    pub fn refuse_connects(&self, count: u32) {
        lock(&self.state).refuse_connects = count;
    }

    /// Makes the next `count` to-device sends fail, as a device the SDK has not learned
    /// yet or a transport error does. A failed send is not in [`Self::sent`].
    pub fn refuse_sends(&self, count: u32) {
        lock(&self.state).refuse_sends = count;
    }

    /// Makes every to-device send from now on never return, as a homeserver that accepts
    /// the request and does not answer does.
    pub fn hang_sends(&self) {
        lock(&self.state).hang_sends = true;
    }

    /// Lets the sends from now on through again. Those that hang do so still.
    pub fn answer_sends(&self) {
        lock(&self.state).hang_sends = false;
    }

    /// Drops the transport, as [`Self::drop_transport`], and makes the SFU the call
    /// reconnects to lack `participants` until [`Self::set_off_sfu`] says otherwise: an SFU
    /// that restarted, which Photon reaches before those peers do.
    pub fn restart_sfu_without(&self, participants: Vec<ParticipantId>) {
        let mut state = lock(&self.state);
        state.off_sfu_after_connect = Some(participants);
        state.epoch = state.epoch.wrapping_add(1);
    }

    /// Hands the running call a key event as if a peer had sent it. `false` when no call is
    /// running.
    #[must_use]
    pub fn deliver(&self, event: ReceivedToDevice) -> bool {
        lock(&self.state)
            .feed
            .as_ref()
            .is_some_and(|feed| feed.unbounded_send(event).is_ok())
    }
}

/// The screen share of a fake call that has none: the controls report no share and a request
/// to start one fails. A front end that has a share passes its own to
/// [`FakeCallHarness::run_with`].
#[derive(Debug, Default)]
pub struct NoShare;

/// Why [`NoShare`] cannot start a share.
#[derive(Debug, thiserror::Error)]
#[error("this fake call has no screen share")]
pub struct NoShareError;

impl ShareState for NoShare {
    type Error = NoShareError;

    fn fill_status(&self, _status: &mut ControlsStatus) {}

    fn set_error(&mut self, _error: Option<String>) {}

    fn set_follow_active_tab(&mut self, _on: bool) {}

    async fn list_sounds(&mut self) {}

    async fn follow_audio(&mut self, _now: std::time::Duration) -> bool {
        false
    }
}

impl<M, G, S> ShareControl<M, G, S> for NoShare
where
    M: CallMediaBackend,
    G: SfuGrantProvider + MaybeSend,
    S: MembershipPort + MaybeSend,
{
    async fn end_if_not_restored(&mut self, _session: &mut CallSession<M, G, S>) -> ShareChange {
        ShareChange::Unchanged
    }

    async fn end_if_gone(&mut self, _session: &mut CallSession<M, G, S>) -> ShareChange {
        ShareChange::Unchanged
    }

    async fn start_screen(
        &mut self,
        _session: &mut CallSession<M, G, S>,
    ) -> Result<(), NoShareError> {
        Err(NoShareError)
    }

    async fn start_camera<C: CameraBackend>(
        &mut self,
        _session: &mut CallSession<M, G, S>,
        _cameras: &C,
        _device: &MediaDevice,
    ) -> Result<(), NoShareError> {
        Err(NoShareError)
    }

    async fn start_sound(
        &mut self,
        _session: &mut CallSession<M, G, S>,
        _scope: AudioScope,
    ) -> Result<(), NoShareError> {
        Err(NoShareError)
    }

    async fn start_stream(&mut self) -> Result<(), NoShareError> {
        Err(NoShareError)
    }

    async fn start_stream_if_ready(&mut self, _session: &mut CallSession<M, G, S>) -> bool {
        false
    }

    async fn set_audio(
        &mut self,
        _session: &mut CallSession<M, G, S>,
        _scope: AudioScope,
    ) -> Result<(), NoShareError> {
        Err(NoShareError)
    }

    async fn stop(&mut self, _session: &mut CallSession<M, G, S>) {}

    async fn leave(&mut self, _session: &mut CallSession<M, G, S>) {}
}

impl CallBuilder for FakeCallHarness {
    fn run(
        &self,
        room_id: String,
        requests: UnboundedReceiver<CallControlRequest>,
        status: Arc<CallShared>,
    ) -> BoxFuture<'static, ()> {
        self.run_with::<NoShare>(room_id, requests, status)
    }
}

impl FakeCallHarness {
    /// A harness whose call starts with one fake remote participant, as [`FakeCallBuilder`] runs.
    #[must_use]
    pub fn with_default_peer() -> Self {
        Self::new(vec![ParticipantId {
            user_id: "@peer:example.test".to_owned(),
            device_id: "PEERDEVICE".to_owned(),
        }])
    }

    /// The call's task, with `X` as its screen share.
    pub fn run_with<X>(
        &self,
        room_id: String,
        requests: UnboundedReceiver<CallControlRequest>,
        status: Arc<CallShared>,
    ) -> BoxFuture<'static, ()>
    where
        X: Default + ShareControl<RecordingMedia, FakeGrants, FakeMembership> + 'static,
    {
        let audio_sink: AudioFrameSink = std::sync::Arc::new(|_frame| {});
        let video_sink: VideoFrameSink = std::sync::Arc::new(|_frame| {});
        let (feed, incoming) = unbounded();
        lock(&self.state).feed = Some(feed);
        let own = self.own();
        let source: Box<dyn KeySource> = Box::new(OsKeySource);
        let ring = CallKeyRing::new(
            &room_id,
            &own.user_id,
            &own.device_id,
            source,
            FAKE_SWITCH_DELAY_MS,
        );
        let parts = CallParts {
            session: CallSession::new(
                RecordingMedia {
                    inner: FakeCallMedia::default(),
                    state: Arc::clone(&self.state),
                },
                FakeGrants,
                FakeMembership(Arc::clone(&self.state)),
                CallSessionConfig {
                    grant_request: GrantRequest {
                        room_id: room_id.clone(),
                        device_id: OWN_DEVICE.to_owned(),
                    },
                    publish: vec![TrackKind::Camera, TrackKind::Microphone],
                    reconnect: FAKE_RECONNECT,
                },
            ),
            controls: CallControls::<_, _, X>::new(
                FakeAudioDevices::default(),
                FakeCamera::default(),
                audio_sink,
                video_sink,
            ),
            participants: HarnessPeers(Arc::clone(&self.state)),
            keys: KeyExchange {
                port: Arc::new(HarnessToDevice(Arc::clone(&self.state))),
                incoming,
                ring,
                own,
                clock: Arc::new(HarnessClock {
                    inner: fake_clock(),
                    state: Arc::clone(&self.state),
                }),
                hold: None,
            },
            keep_alive: Box::pin(std::future::pending()),
        };
        Box::pin(run_call(parts, room_id, requests, status))
    }
}

/// Runs each call over [`FakeCallMedia`] and the fake devices, with one fake remote
/// participant. Opens no device and no socket.
#[derive(Debug, Clone, Copy, Default)]
pub struct FakeCallBuilder;

impl CallBuilder for FakeCallBuilder {
    fn run(
        &self,
        room_id: String,
        requests: UnboundedReceiver<CallControlRequest>,
        status: Arc<CallShared>,
    ) -> BoxFuture<'static, ()> {
        FakeCallHarness::with_default_peer().run(room_id, requests, status)
    }
}
