//! Each room-list error the port can report reaches the GUI as its own failure, not as the
//! generic "failed" text, through `RoomsApi::start_room_list`. The port is the fake one except
//! that the room list refuses with the error the test names.
#![cfg(feature = "fake")]
#![allow(clippy::expect_used, clippy::panic)]

mod support;

use photon_client::fake::FakeClient;
use photon_platform::BoxFuture;
use photon_api::rooms::{RoomsApi, RoomsFailure};
use photon_api::session::{
    Password, PasswordSignIn, Session, SessionApi, SessionSlot, SignedIn, SsoSignIn,
};
use photon_core::client_port::{AccountInfo, ClientPortError, RoomsPort, SessionPort};
use photon_core::{Core, FakePort};
use support::block_on;

const USER: &str = "@alice:example.org";
const PASSWORD: &str = "not-a-real-secret";

/// The fake port, except that the room list refuses with `refuse`.
struct Scripted {
    inner: FakePort,
    refuse: fn() -> ClientPortError,
}

impl SessionPort for Scripted {
    fn sign_in_password(
        &self,
        request: PasswordSignIn,
    ) -> BoxFuture<'static, Result<AccountInfo, ClientPortError>> {
        SessionPort::sign_in_password(&self.inner, request)
    }

    fn sign_in_sso(
        &self,
        request: SsoSignIn,
    ) -> BoxFuture<'static, Result<AccountInfo, ClientPortError>> {
        SessionPort::sign_in_sso(&self.inner, request)
    }

    fn restore_session(&self) -> BoxFuture<'static, Result<AccountInfo, ClientPortError>> {
        SessionPort::restore_session(&self.inner)
    }
}

impl photon_core::client_port::DirectFilesPort for Scripted {}

impl RoomsPort for Scripted {
    fn start_room_list(&self) -> BoxFuture<'static, Result<(), ClientPortError>> {
        let error = (self.refuse)();
        Box::pin(async move { Err(error) })
    }

    fn poll_room_list(
        &self,
    ) -> Option<Vec<photon_client::ListDiff<photon_client::RoomSummary>>> {
        RoomsPort::poll_room_list(&self.inner)
    }

    fn open_room(
        &self,
        room_id: String,
    ) -> BoxFuture<'static, Result<photon_core::client_port::OpenedRoom, ClientPortError>> {
        RoomsPort::open_room(&self.inner, room_id)
    }
}

fn signed_in(refuse: fn() -> ClientPortError) -> (photon_core::Core<Scripted>, Session<SignedIn>) {
    let client = FakeClient::new().with_account(USER, PASSWORD);
    let port = Scripted {
        inner: FakePort::new(client),
        refuse,
    };
    let (core, entry) = Core::new(port);
    let session = match block_on(core.restore(entry)) {
        SessionSlot::SignedIn(session) => session,
        SessionSlot::SignedOut(signed_out) => block_on(core.sign_in_password(
            signed_out,
            PasswordSignIn {
                homeserver: "example.org".to_owned(),
                username: USER.to_owned(),
                password: Password::new(PASSWORD.to_owned()),
            },
        ))
        .expect("the account signs in"),
    };
    (core, session)
}

fn list_refused_as(refuse: fn() -> ClientPortError) -> RoomsFailure {
    let (core, session) = signed_in(refuse);
    block_on(core.start_room_list(&session)).expect_err("the room list refuses")
}

#[test]
fn an_unknown_room_from_the_port_keeps_its_room_id() {
    assert_eq!(
        list_refused_as(|| ClientPortError::UnknownRoom {
            room_id: "!gone:example.org".to_owned(),
        }),
        RoomsFailure::UnknownRoom {
            room_id: "!gone:example.org".to_owned(),
        }
    );
}

#[test]
fn an_ended_session_from_the_port_is_its_own_failure() {
    assert_eq!(
        list_refused_as(|| ClientPortError::SessionEnded),
        RoomsFailure::SessionEnded
    );
}

#[test]
fn an_unsupported_step_keeps_the_operation_the_port_named() {
    assert_eq!(
        list_refused_as(|| ClientPortError::Unsupported {
            operation: "Scripted step",
        }),
        RoomsFailure::Unsupported {
            operation: "Scripted step",
        }
    );
}

#[test]
fn a_failed_step_keeps_the_operation_the_port_named() {
    assert_eq!(
        list_refused_as(|| ClientPortError::Failed {
            operation: "Scripted step",
            source: "boom".into(),
        }),
        RoomsFailure::Failed {
            operation: "Scripted step",
        }
    );
}
