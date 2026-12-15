//! Joining and leaving through `CallApi`, with no Bevy, no network and no sound device: the
//! contract suite over the fake port, and what the core tells the port.
#![cfg(feature = "fake")]
#![allow(clippy::expect_used, clippy::panic)]

mod support;

use photon_api::calls::{Call, CallApi, CallFailure, CallVm, Idle, JoinFailed, Joined};
use photon_api::contract::calls::{CallSubject, calls_contract};
use photon_api::session::{BoxFuture, Session, SignedIn};
use photon_api::{Observable, RoomId, UserId, Volume};
use photon_core::client_port::CallPortError;
use photon_core::{FakeCallCommand, FakeCore, FakePort};
use support::{block_on, signed_in_call_core};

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
    ) -> BoxFuture<Result<Call<Joined>, JoinFailed>> {
        self.core.join(session, call, room)
    }

    fn leave(&self, call: Call<Joined>) -> BoxFuture<Call<Idle>> {
        self.core.leave(call)
    }

    fn set_microphone_muted(&self, call: &Call<Joined>, muted: bool) {
        self.core.set_microphone_muted(call, muted);
    }

    fn set_camera_on(&self, call: &Call<Joined>, on: bool) {
        self.core.set_camera_on(call, on);
    }

    fn set_participant_volume(&self, call: &Call<Joined>, user: &UserId, volume: Volume) {
        self.core.set_participant_volume(call, user, volume);
    }
}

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
        let error = match failure {
            CallFailure::MembershipNotSent => CallPortError::MembershipNotSent,
            CallFailure::TokenRefused => CallPortError::TokenRefused,
            CallFailure::MediaServerUnreachable => CallPortError::MediaServerUnreachable,
            _ => CallPortError::Unsupported,
        };
        self.port.fail_next_call_join(error);
    }
}

#[test]
fn the_core_passes_the_calls_contract() {
    if let Err(failures) = calls_contract(Fake::new) {
        panic!("{failures}");
    }
}

#[test]
fn the_port_hears_each_command_in_order() {
    let (core, port, session) = signed_in_call_core();
    let room = RoomId::new("!room:example.org");
    let joined =
        block_on(core.join(&session, core.idle_call(), room)).expect("the fake call joins");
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
                percent: 100
            },
            FakeCallCommand::Leave,
        ]
    );
}

#[test]
fn a_busy_join_never_reaches_the_port() {
    let (core, port, session) = signed_in_call_core();
    let _joined = block_on(core.join(&session, core.idle_call(), RoomId::new("!a:example.org")))
        .expect("the fake call joins");
    let busy = block_on(core.join(&session, core.idle_call(), RoomId::new("!b:example.org")))
        .expect_err("a second call is refused");
    assert_eq!(busy.failure, CallFailure::Busy);
    assert_eq!(port.call_commands().len(), 1, "{:?}", port.call_commands());
}
