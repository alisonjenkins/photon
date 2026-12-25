//! Joining and leaving through `CallApi`, with no Bevy, no network and no sound device: the
//! contract suite over the fake port, and what the core tells the port.
#![cfg(feature = "fake")]
#![allow(clippy::expect_used, clippy::panic)]

mod support;

use std::sync::Arc;

use photon_api::app_lock::{AppLockApi as _, PinChange, PinEntry};
use photon_api::calls::{
    Call, CallApi, CallDevice, CallFailure, CallStatus, CallVm, DeviceKind, Idle, JoinFailed, Joined,
};
use photon_api::contract::calls::{CallSubject, calls_contract};
use photon_api::contract::share::{ShareSubject, share_contract};
use photon_api::frames::FrameTarget;
use photon_api::ringing::CallKind;
use photon_api::session::{BoxFuture, Password, Session, SignedIn};
use photon_api::share::{RemoteShareVm, ShareApi};
use photon_api::share::ShareSoundVm;
use photon_api::share_cut::SharePart;
use photon_api::share_zoom::Point;
use photon_api::{Observable, RoomId, UserId, Volume};
use photon_core::call::screen_control::ControlRequest;
use photon_core::call::state::CallError;
use photon_core::{
    FAKE_CAMERAS, FAKE_MICROPHONES, FAKE_SHARE_AUDIO, FakeCallCommand, FakeCore, FakePort,
};
use photon_platform::fake::FakeSecretStore;
use support::{block_on, settle, signed_in_call_core};

struct Fake {
    core: FakeCore,
    port: FakePort,
}

impl Fake {
    fn new() -> Self {
        let (core, port, _session) = signed_in_call_core();
        Self { core, port }
    }
}

impl CallApi for Fake {
    fn call(&self) -> &Observable<CallVm> {
        self.core.call()
    }

    fn idle_call(&self) -> Call<Idle> {
        self.core.idle_call()
    }

    fn join(
        &self,
        session: &Session<SignedIn>,
        call: Call<Idle>,
        room: RoomId,
        kind: CallKind,
    ) -> BoxFuture<Result<Call<Joined>, JoinFailed>> {
        self.core.join(session, call, room, kind)
    }

    fn leave(&self, call: Call<Joined>) -> BoxFuture<Call<Idle>> {
        self.core.leave(call)
    }

    fn set_deafened(&self, call: &Call<Joined>, deafened: bool) {
        self.core.set_deafened(call, deafened);
    }

    fn set_microphone_muted(&self, call: &Call<Joined>, muted: bool) {
        self.core.set_microphone_muted(call, muted);
    }

    fn set_call_topic(&self, call: &Call<Joined>, topic: &str) {
        self.core.set_call_topic(call, topic);
    }

    fn set_camera_on(&self, call: &Call<Joined>, on: bool) {
        self.core.set_camera_on(call, on);
    }

    fn list_devices(&self, call: &Call<Joined>) {
        self.core.list_devices(call);
    }

    fn choose_device(&self, call: &Call<Joined>, kind: DeviceKind, device: Option<Arc<str>>) {
        self.core.choose_device(call, kind, device);
    }

    fn hear_first(&self, user: &UserId, first: bool) {
        self.core.hear_first(user, first);
    }

    fn set_participant_volume(&self, call: &Call<Joined>, user: &UserId, volume: Volume) {
        self.core.set_participant_volume(call, user, volume);
    }

    fn watch(&self) -> &Observable<photon_api::calls::WatchVm> {
        self.core.watch()
    }

    fn watch_activity(
        &self,
        watching: bool,
        input: bool,
        now: photon_api::Millis,
    ) -> Option<photon_api::Millis> {
        self.core.watch_activity(watching, input, now)
    }

    fn show_frames(&self, sink: &mut impl photon_api::frames::FrameSink) {
        self.core.show_frames(sink);
    }

    fn retry_paused(
        &self,
        call: &Call<Joined>,
        user: &UserId,
        track: photon_api::calls::UnsupportedTrack,
    ) {
        self.core.retry_paused(call, user, track);
    }

    fn show_tile_sights(
        &self,
        sights: &[(
            photon_api::frames::FrameTarget,
            photon_api::frames::TileSight,
        )],
    ) {
        self.core.show_tile_sights(sights);
    }

    fn place_voices(&self, places: &[(photon_api::UserId, f32)]) {
        self.core.place_voices(places);
    }
}

impl ShareApi for Fake {
    fn start_screen_share(&self, call: &Call<Joined>) {
        self.core.start_screen_share(call);
    }

    fn share_camera(&self, call: &Call<Joined>, camera: &CallDevice) {
        self.core.share_camera(call, camera);
    }

    fn start_part_share(&self, call: &Call<Joined>) {
        self.core.start_part_share(call);
    }

    fn choose_share_part(&self, call: &Call<Joined>, choosing: bool) {
        self.core.choose_share_part(call, choosing);
    }

    fn send_share_part(&self, call: &Call<Joined>, part: Option<SharePart>) {
        self.core.send_share_part(call, part);
    }

    fn start_stream_share(&self, call: &Call<Joined>) {
        self.core.start_stream_share(call);
    }

    fn list_share_sounds(&self, call: &Call<Joined>) {
        self.core.list_share_sounds(call);
    }

    fn share_sound(&self, call: &Call<Joined>, sound: &ShareSoundVm) {
        self.core.share_sound(call, sound);
    }

    fn mark_share(&self, call: &Call<Joined>, on: &FrameTarget, line: &[Point]) {
        self.core.mark_share(call, on, line);
    }

    fn stop_share(&self, call: &Call<Joined>) {
        self.core.stop_share(call);
    }

    fn next_share_audio(&self, call: &Call<Joined>) {
        self.core.next_share_audio(call);
    }

    fn watch_share(&self, call: &Call<Joined>, user: &UserId, watched: bool) {
        self.core.watch_share(call, user, watched);
    }

    fn preview_share(&self, call: &Call<Joined>, user: &UserId, on: bool) {
        self.core.preview_share(call, user, on);
    }

    fn set_follow_active_tab(&self, call: &Call<Joined>, on: bool) {
        self.core.set_follow_active_tab(call, on);
    }

    fn set_share_paused(&self, call: &Call<Joined>, paused: bool) {
        self.core.set_share_paused(call, paused);
    }
}

impl ShareSubject for Fake {}

impl CallSubject for Fake {
    fn signed_in(&self) -> Session<SignedIn> {
        signed_in_call_core().2
    }

    fn block_on<T>(&self, future: BoxFuture<T>) -> T {
        block_on(future)
    }

    fn room(&self, n: u8) -> RoomId {
        RoomId::new(format!("!call{n}:example.org"))
    }

    fn fail_next_join(&self, failure: CallFailure) {
        let reason = "scripted by the contract".to_owned();
        let error = match failure {
            CallFailure::MembershipNotSent => CallError::MembershipNotSent { reason },
            CallFailure::TokenRefused => CallError::JwtRefused { reason },
            CallFailure::ReconnectGaveUp { attempts } => CallError::ReconnectGaveUp { attempts },
            _ => CallError::SfuUnreachable { reason },
        };
        self.port.fail_next_call_join(error);
    }

    fn settle(&self) {
        settle();
    }
}

#[test]
fn the_core_passes_the_calls_contract() {
    if let Err(failures) = calls_contract(Fake::new) {
        panic!("{failures}");
    }
}

#[test]
fn the_core_passes_the_share_contract() {
    if let Err(failures) = share_contract(Fake::new) {
        panic!("{failures}");
    }
}

#[test]
fn the_port_hears_each_share_command_in_order() {
    let (core, port, session) = signed_in_call_core();
    let room = RoomId::new("!room:example.org");
    let joined =
        block_on(core.join(&session, core.idle_call(), room, CallKind::Video)).expect("the fake call joins");
    core.start_screen_share(&joined);
    settle();
    core.next_share_audio(&joined);
    settle();
    core.next_share_audio(&joined);
    core.set_follow_active_tab(&joined, true);
    core.stop_share(&joined);
    core.start_stream_share(&joined);
    let _idle = block_on(core.leave(joined));
    let shares: Vec<_> = port
        .call_commands()
        .into_iter()
        .filter(|command| {
            !matches!(
                command,
                FakeCallCommand::Join { .. } | FakeCallCommand::Leave
            )
        })
        .collect();
    let [_, player, mix] = &*FAKE_SHARE_AUDIO;
    assert_eq!(
        shares,
        vec![
            FakeCallCommand::ShareScreen,
            FakeCallCommand::ShareAudio(player.clone()),
            FakeCallCommand::ShareAudio(mix.clone()),
            FakeCallCommand::FollowActiveTab { on: true },
            FakeCallCommand::StopShare,
            FakeCallCommand::ShareStream,
        ]
    );
}

#[test]
fn locking_photon_takes_back_the_mouse_and_keyboard() {
    let (core, port, session) = signed_in_call_core();
    let room = RoomId::new("!room:example.org");
    let _joined = block_on(core.join(&session, core.idle_call(), room, CallKind::Video))
        .expect("the fake call joins");
    core.use_lock_store(Arc::new(FakeSecretStore::default()));
    core.ask_pin(PinChange::Set);
    let entry = PinEntry {
        current: Password::new(String::new()),
        new: Password::new("2468".to_owned()),
        repeat: Password::new("2468".to_owned()),
    };
    block_on(core.save_pin(entry).expect("the PIN is taken"));
    settle();
    let taken = FakeCallCommand::ControlScreen(ControlRequest::TakeBack);
    assert!(!port.call_commands().contains(&taken));

    assert!(core.lock_app());
    settle();
    assert!(port.call_commands().contains(&taken));
}

#[test]
fn the_port_hears_each_command_in_order() {
    let (core, port, session) = signed_in_call_core();
    let room = RoomId::new("!room:example.org");
    let joined =
        block_on(core.join(&session, core.idle_call(), room, CallKind::Video)).expect("the fake call joins");
    core.set_microphone_muted(&joined, true);
    core.set_camera_on(&joined, true);
    core.set_participant_volume(&joined, &UserId::new("@bob:example.org"), Volume::new(250));
    let _idle = block_on(core.leave(joined));
    assert_eq!(
        port.call_commands(),
        vec![
            FakeCallCommand::Join {
                room_id: "!room:example.org".to_owned()
            },
            FakeCallCommand::Microphone { muted: true },
            FakeCallCommand::Camera { on: true },
            FakeCallCommand::Volume {
                user_id: "@bob:example.org".to_owned(),
                percent: 100,
            },
            FakeCallCommand::Leave,
        ]
    );
}

#[test]
fn a_busy_join_never_reaches_the_port() {
    let (core, port, session) = signed_in_call_core();
    let _joined = block_on(core.join(&session, core.idle_call(), RoomId::new("!a:example.org"), CallKind::Video))
        .expect("the fake call joins");
    let busy = block_on(core.join(&session, core.idle_call(), RoomId::new("!b:example.org"), CallKind::Video))
        .expect_err("a second call is refused");
    assert_eq!(busy.failure, CallFailure::Busy);
    assert_eq!(port.call_commands().len(), 1, "{:?}", port.call_commands());
}

#[test]
fn the_view_model_follows_the_call_task_through_a_reconnect() {
    let (core, port, session) = signed_in_call_core();
    let joined = block_on(core.join(&session, core.idle_call(), RoomId::new("!r:example.org"), CallKind::Video))
        .expect("the fake call joins");
    assert_eq!(core.call().snapshot().status, CallStatus::Connected);

    port.lose_call_connection();
    settle();
    assert_eq!(
        core.call().snapshot().status,
        CallStatus::Reconnecting { attempt: 1 }
    );

    port.restore_call_connection();
    settle();
    assert_eq!(core.call().snapshot().status, CallStatus::Connected);

    let _idle = block_on(core.leave(joined));
    assert_eq!(core.call().snapshot().status, CallStatus::Idle);
}

#[test]
fn a_core_with_no_call_task_wired_refuses_to_join() {
    let port = FakePort::new(support::fake_client());
    let (core, entry) = photon_core::Core::new(port);
    let session = support::signed_in(&core, entry, support::USER, support::SECRET);
    let failed = block_on(core.join(&session, core.idle_call(), RoomId::new("!r:example.org"), CallKind::Video))
        .expect_err("nothing can run the call");
    assert_eq!(failed.failure, CallFailure::Unavailable);
    assert_eq!(core.call().snapshot().status, CallStatus::Idle);
}

#[test]
fn another_persons_share_is_offered_and_watched_only_when_chosen() {
    let (core, port, session) = signed_in_call_core();
    let joined = block_on(core.join(&session, core.idle_call(), RoomId::new("!r:example.org"), CallKind::Video))
        .expect("the fake call joins");
    assert!(core.call().snapshot().remote_shares.is_empty());

    port.set_call_sharers(&["@bob:example.org"]);
    settle();
    let bob = UserId::new("@bob:example.org");
    assert_eq!(
        *core.call().snapshot().remote_shares,
        [RemoteShareVm {
            user: bob.clone(),
            watching: false,
            sound_only: false,
        }]
    );

    core.watch_share(&joined, &bob, true);
    settle();
    assert_eq!(
        *core.call().snapshot().remote_shares,
        [RemoteShareVm {
            user: bob,
            watching: true,
            sound_only: false,
        }]
    );

    port.set_call_sharers(&[]);
    settle();
    assert!(core.call().snapshot().remote_shares.is_empty());
    assert_eq!(
        port.call_commands().last(),
        Some(&FakeCallCommand::WatchShare {
            user_id: "@bob:example.org".to_owned(),
            watched: true
        })
    );
}

#[test]
fn listing_devices_publishes_them_without_choosing_one() {
    let [headset, _] = &*FAKE_MICROPHONES;
    let (core, port, session) = signed_in_call_core();
    let joined = block_on(core.join(&session, core.idle_call(), RoomId::new("!d:example.org"), CallKind::Video))
        .expect("the fake call joins");
    assert!(core.call().snapshot().devices.microphones.is_empty());

    core.list_devices(&joined);
    settle();

    let devices = core.call().snapshot().devices.clone();
    let ids = |list: &[photon_api::calls::CallDevice]| {
        list.iter().map(|d| d.id.to_string()).collect::<Vec<_>>()
    };
    assert_eq!(
        ids(&devices.microphones),
        FAKE_MICROPHONES
            .iter()
            .map(|d| d.id.clone())
            .collect::<Vec<_>>()
    );
    assert_eq!(
        ids(&devices.cameras),
        FAKE_CAMERAS
            .iter()
            .map(|d| d.id.clone())
            .collect::<Vec<_>>()
    );
    assert_eq!(
        devices.microphones.first().map(|d| d.label.to_string()),
        Some(headset.label.clone())
    );
    assert_eq!((devices.microphone, devices.camera), (None, None));
    let _idle = block_on(core.leave(joined));
    assert!(port.call_commands().contains(&FakeCallCommand::ListDevices));
}

#[test]
fn choosing_a_device_shows_in_the_view_model_and_reaches_the_port() {
    let [_, desk_mic] = &*FAKE_MICROPHONES;
    let [_, capture_card] = &*FAKE_CAMERAS;
    let (core, port, session) = signed_in_call_core();
    let joined = block_on(core.join(&session, core.idle_call(), RoomId::new("!d:example.org"), CallKind::Video))
        .expect("the fake call joins");
    let mic: Arc<str> = desk_mic.id.as_str().into();
    let cam: Arc<str> = capture_card.id.as_str().into();

    core.choose_device(&joined, DeviceKind::Microphone, Some(Arc::clone(&mic)));
    core.choose_device(&joined, DeviceKind::Camera, Some(Arc::clone(&cam)));
    settle();
    let devices = core.call().snapshot().devices.clone();
    assert_eq!(devices.microphone, Some(mic));
    assert_eq!(devices.camera, Some(cam));

    core.choose_device(&joined, DeviceKind::Microphone, None);
    settle();
    assert_eq!(core.call().snapshot().devices.microphone, None);
    let _idle = block_on(core.leave(joined));
    assert_eq!(
        port.call_commands()
            .into_iter()
            .filter(|c| !matches!(c, FakeCallCommand::Join { .. } | FakeCallCommand::Leave))
            .collect::<Vec<_>>(),
        vec![
            FakeCallCommand::ChooseMicrophone(Some(desk_mic.id.clone())),
            FakeCallCommand::ChooseCamera(Some(capture_card.id.clone())),
            FakeCallCommand::ChooseMicrophone(None),
        ]
    );
}
