//! The owner of the call session in the running app (US1, T107 driver).
//!
//! [`CallOwnerPlugin`] reads [`CallJoinRequested`] and [`CallControlMsg`] and hands each to
//! the core's call service, [`CallShared`], which runs each call as one task on the
//! [`AsyncBridge`] executor. The task itself, [`run_call`], lives in the core; Bevy talks to
//! it by message passing only: controls go in through the service, and the service carries
//! [`CallStatus`] and [`ControlsStatus`] out. `publish_status` only mirrors what the core
//! published into Bevy resources.
//!
//! What each call is built from is a [`CallBuilder`]. The real one needs a homeserver HTTP
//! adapter and a room-membership feed that the client does not expose yet, so the app runs
//! [`UnwiredCallBuilder`], which fails the call with a logged reason; under the `fake` feature
//! [`fake::FakeCallBuilder`] runs the same task over the platform fakes.

use std::sync::Arc;

use bevy::prelude::*;
use photon_api::Frontend;
use photon_api::calls::CallFailure;
use photon_api::frontend::CallView;

use super::controls::{CallControlMsg, ControlsPlugin, ControlsStatus};
use super::members::{CallMembersRes, SpeakingRes};
use super::mic_muted::MicMutedRes;
pub use super::participants::{JoinEpoch, Joined, ParticipantsPort};
use super::remote::RemoteMediaRes;
use super::tiles::TileRoster;
use super::{CallJoinRequested, CallPlugin, CallStatus, CoreCallStatus};
use crate::client_bridge::ClientHandle;
use crate::frontend::BevyFrontend;
use crate::runtime::AsyncBridge;
pub use photon_core::CallShared;
pub use photon_core::call::owner::{
    CallBuilder, CallParts, UnwiredCallBuilder, fail_until_left, joining, run_call,
};

/// The Bevy side of the call owner: the builder of each call task and the call service that
/// runs it.
///
/// Once the app has a [`ClientHandle`], that service is the core's own, so a call started
/// here and one started through the core's `CallApi` are the same call.
#[derive(Resource)]
pub struct CallOwner {
    builder: Arc<dyn CallBuilder>,
    status: Arc<CallShared>,
}

impl CallOwner {
    #[must_use]
    pub fn new(builder: Arc<dyn CallBuilder>) -> Self {
        Self {
            builder,
            status: Arc::new(CallShared::new()),
        }
    }

    /// Where the call stands, read from the core's service: the one copy of it.
    #[must_use]
    pub fn call(&self) -> CoreCallStatus {
        self.status.detail().1.call
    }

    /// The core's call service this owner hands requests to.
    #[must_use]
    pub const fn shared(&self) -> &Arc<CallShared> {
        &self.status
    }
}

/// Registers [`CallOwner`] and the systems that feed it. Add [`crate::runtime::RuntimePlugin`]
/// too: without the async bridge a join request is refused with a warning.
pub struct CallOwnerPlugin {
    builder: Arc<dyn CallBuilder>,
}

impl CallOwnerPlugin {
    #[must_use]
    pub fn new(builder: impl CallBuilder) -> Self {
        Self {
            builder: Arc::new(builder),
        }
    }
}

impl Plugin for CallOwnerPlugin {
    fn build(&self, app: &mut App) {
        if !app.is_plugin_added::<CallPlugin>() {
            app.add_plugins(CallPlugin);
        }
        if !app.is_plugin_added::<ControlsPlugin>() {
            app.add_plugins(ControlsPlugin);
        }
        app.init_resource::<TileRoster>()
            .init_resource::<CallMembersRes>()
            .init_resource::<SpeakingRes>()
            .init_resource::<MicMutedRes>()
            .init_resource::<RemoteMediaRes>()
            .init_resource::<BevyFrontend>()
            .insert_resource(CallOwner::new(Arc::clone(&self.builder)))
            .add_systems(
                Update,
                (
                    wire_calls,
                    start_calls,
                    forward_requests,
                    publish_status,
                    show_call,
                )
                    .chain(),
            );
    }
}

/// Adopt the core's call service once the app has a client, and wire whichever service the
/// owner holds to run call tasks on the async bridge. An app with no client, as in headless
/// call tests, keeps a service of its own.
#[allow(clippy::needless_pass_by_value)]
fn wire_calls(
    mut owner: ResMut<CallOwner>,
    bridge: Option<Res<AsyncBridge>>,
    client: Option<Res<ClientHandle>>,
) {
    if let Some(client) = client
        && !Arc::ptr_eq(&owner.status, client.core().calls())
    {
        tracing::debug!("the call owner adopts the core's call service");
        owner.status = Arc::clone(client.core().calls());
    }
    if owner.status.is_wired() {
        return;
    }
    let Some(bridge) = bridge else {
        return;
    };
    let spawner = bridge.spawner();
    owner.status.wire(
        Arc::clone(&owner.builder),
        Arc::new(move |task| spawner.spawn(task)),
    );
}

#[allow(clippy::needless_pass_by_value)]
fn start_calls(mut joins: MessageReader<CallJoinRequested>, owner: Res<CallOwner>) {
    for join in joins.read() {
        match owner.status.start(&join.room_id) {
            Ok(()) => {}
            Err(CallFailure::Busy) => {
                tracing::warn!(room_id = %join.room_id, "ignoring join: a call is already held; leave it first");
            }
            Err(failure) => {
                tracing::warn!(room_id = %join.room_id, %failure, "ignoring join");
            }
        }
    }
}

#[allow(clippy::needless_pass_by_value)]
fn forward_requests(mut requests: MessageReader<CallControlMsg>, owner: Res<CallOwner>) {
    for request in requests.read() {
        owner.status.send(request.0.clone());
    }
}

#[allow(clippy::needless_pass_by_value, clippy::too_many_arguments)]
fn publish_status(
    owner: Res<CallOwner>,
    mut call: ResMut<CallStatus>,
    mut controls: ResMut<ControlsStatus>,
    mut roster: ResMut<TileRoster>,
    mut members: ResMut<CallMembersRes>,
    mut speaking: ResMut<SpeakingRes>,
    mut mic_muted: ResMut<MicMutedRes>,
    mut remote: ResMut<RemoteMediaRes>,
    mut seen: Local<(usize, u64)>,
) {
    let (revision, detail) = owner.status.detail();
    // The service changes once, when the owner adopts the core's; its revisions start over.
    let seen_now = (Arc::as_ptr(&owner.status).addr(), revision);
    if seen_now == *seen {
        return;
    }
    *seen = seen_now;
    *call = CallStatus(detail.call);
    *controls = detail.controls.into();
    if members.0 != detail.members {
        members.0 = detail.members;
    }
    if speaking.0 != detail.speaking {
        speaking.0 = detail.speaking;
    }
    mic_muted.set_if_neq(MicMutedRes(detail.mic_muted));
    if remote.0 != detail.remote {
        remote.0 = detail.remote;
    }
    // `set` marks the roster changed, so it runs only when the tracks differ.
    if !roster.matches(&detail.tiles) {
        roster.set(detail.tiles);
    }
}

/// Shows the Bevy GUI each call view model the core publishes, once.
#[allow(clippy::needless_pass_by_value)]
fn show_call(
    owner: Res<CallOwner>,
    mut gui: ResMut<BevyFrontend>,
    mut seen: Local<Option<(usize, u64)>>,
) {
    let vm = owner.status.vm();
    // The service changes once, when the owner adopts the core's; its versions start over.
    let seen_now = Some((Arc::as_ptr(&owner.status).addr(), vm.version()));
    if seen_now == *seen {
        return;
    }
    *seen = seen_now;
    let shown = vm.snapshot();
    tracing::debug!(status = ?shown.status, "showing the call");
    gui.call().show_call(&shown);
}

/// The call builder over the platform fakes, for headless tests and a build with no network.
#[cfg(feature = "fake")]
pub mod fake {
    use elementium_matrixrtc::membership_send::SendError;
    use elementium_matrixrtc::sfu_grant::{
        GrantRequest, Jwt, SfuGrant as GrantReply, SfuGrantError,
    };
    use elementium_platform::capture::{AudioFrameSink, VideoFrameSink};
    use futures_channel::mpsc::{UnboundedSender, unbounded};
    use std::sync::{Arc, Mutex, PoisonError};

    use elementium_matrixrtc::keys::{CallKeyRing, KeySource, OsKeySource};
    use elementium_matrixrtc::to_device::{ToDeviceError, ToDeviceMessage, ToDevicePort};
    use elementium_platform::call_media::{
        CallMediaBackend, CallMediaCaps, CallState, ConnectError, FrameKey, FrameSlot,
        MediaSession, SessionError, SfuGrant, TrackId, TransportStats,
    };
    use elementium_platform::fake::{FakeAudioDevices, FakeCallMedia, FakeCamera, PlaybackChange};

    use super::{
        CallBuilder, CallParts, CallShared, JoinEpoch, Joined, ParticipantsPort, run_call,
    };
    use crate::call::controls::CallControlRequest;
    use crate::call::keys::KeyClock;
    use crate::call::keys::KeyExchange;
    use crate::call::session::CallSessionConfig;
    use crate::call::session::{CallSession, MembershipPort};
    use crate::call::state::ReconnectPolicy;
    use elementium_matrixrtc::sfu_grant::SfuGrantProvider;
    use elementium_matrixrtc::to_device::ReceivedToDevice;
    use elementium_platform::BoxFuture;
    use elementium_platform::call_media::{ParticipantId, TrackKind};
    use futures_channel::mpsc::UnboundedReceiver;

    struct FakeGrants;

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
    struct FakeMembership(Arc<Mutex<HarnessState>>);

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
        /// How many times the membership was renewed.
        renewals: u32,
        /// How far a test moved the call's clock past real time, in milliseconds.
        clock_skip_ms: u64,
        peers: Vec<ParticipantId>,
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
        /// Who the media sessions report as sharing a screen.
        sharers: Vec<ParticipantId>,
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
                    let now = joined_now(&lock(&self.0));
                    if now != known {
                        return now;
                    }
                    fake_clock().sleep(FAKE_POLL_MS).await;
                }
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
                identities: Vec::new(),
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
    struct RecordingMedia {
        inner: FakeCallMedia,
        state: Arc<Mutex<HarnessState>>,
    }

    impl CallMediaBackend for RecordingMedia {
        fn capabilities(&self) -> CallMediaCaps {
            self.inner.capabilities()
        }

        fn connect(
            &self,
            sfu: SfuGrant,
        ) -> BoxFuture<'_, Result<Box<dyn MediaSession>, ConnectError>> {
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

        fn stats(&self) -> TransportStats {
            let mut stats = self.inner.stats();
            if lock(&self.state).epoch != self.epoch {
                stats.call.state = CallState::Ended;
            }
            stats
        }

        fn frame_slot(&self, track_id: &TrackId) -> Option<FrameSlot> {
            self.inner.frame_slot(track_id)
        }

        fn active_speakers(&self) -> Vec<ParticipantId> {
            lock(&self.state).speakers.clone()
        }

        fn screen_sharers(&self) -> Vec<ParticipantId> {
            lock(&self.state).sharers.clone()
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
    }

    const FAKE_POLL_MS: u64 = 5;

    /// Time for a fake call: the target's own timer, so the browser build runs it too.
    fn fake_clock() -> Arc<dyn KeyClock> {
        crate::platform::call_clock()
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

        /// Replaces who the call's media reports as sharing a screen.
        pub fn set_sharers(&self, sharers: Vec<ParticipantId>) {
            lock(&self.state).sharers = sharers;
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

    impl CallBuilder for FakeCallHarness {
        fn run(
            &self,
            room_id: String,
            requests: UnboundedReceiver<CallControlRequest>,
            status: Arc<CallShared>,
        ) -> BoxFuture<'static, ()> {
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
                controls: crate::call::controls::CallControls::new(
                    FakeAudioDevices::default(),
                    FakeCamera::default(),
                    audio_sink,
                    video_sink,
                ),
                participants: HarnessPeers(Arc::clone(&self.state)),
                keys: KeyExchange {
                    port: HarnessToDevice(Arc::clone(&self.state)),
                    incoming,
                    ring,
                    own,
                    clock: Arc::new(HarnessClock {
                        inner: fake_clock(),
                        state: Arc::clone(&self.state),
                    }),
                    hold: None,
                },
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
            FakeCallHarness::new(vec![ParticipantId {
                user_id: "@peer:example.test".to_owned(),
                device_id: "PEERDEVICE".to_owned(),
            }])
            .run(room_id, requests, status)
        }
    }
}
