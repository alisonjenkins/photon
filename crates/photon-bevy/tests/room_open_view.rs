//! The view shows the core's open-room state. Which answer counts (newest request, not
//! superseded) is the core's rule, tested in `photon-core`'s `room_open.rs`.
#![cfg(not(target_arch = "wasm32"))]
#![allow(clippy::arithmetic_side_effects, clippy::expect_used)]

use std::collections::VecDeque;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use bevy::prelude::*;
use photon_client::{CorrelationId, EncryptionStatus, ListDiff, RecoveryKey, RoomSummary};
use photon_platform::BoxFuture;
use photon_api::rooms::RoomsFailure;
use photon_bevy::client_bridge::{
    ClientBridgePlugin, ClientHandle, OpenRoomRequested, RoomOpenState, SessionControl,
    SessionShown,
};
use photon_bevy::client_port::{
    AccountInfo, ClientPort, ClientPortError, OpenedRoom, Password, PasswordSignIn, SsoSignIn,
    TimelineUpdate, VerificationCommand, VerificationUpdate,
};
use photon_bevy::client_port::{
    CallsPort, EncryptionPort, MessagesPort, ReceiptsPort, RoomsPort, SessionPort, ThreadsPort,
    TypingPort, ProfilesPort,
};
use photon_bevy::runtime::RuntimePlugin;
use tokio::sync::oneshot;

const ROOM: &str = "!a:example.org";

type Opened = Result<OpenedRoom, ClientPortError>;

/// A port whose `open_room` answers when the test says so. It also signs in, because only a
/// signed-in session opens rooms. Nothing else is used.
#[derive(Default)]
struct HeldOpens {
    answers: Mutex<VecDeque<oneshot::Sender<Opened>>>,
}

impl HeldOpens {
    /// Answer the oldest open that has no answer yet.
    fn answer_oldest(&self, result: Opened) {
        let sender = self
            .answers
            .lock()
            .expect("lock")
            .pop_front()
            .expect("an open waiting for its answer");
        sender.send(result).expect("the bridge still waits");
    }

    fn waiting(&self) -> usize {
        self.answers.lock().expect("lock").len()
    }
}

fn unused<T: Send + 'static>() -> BoxFuture<'static, Result<T, ClientPortError>> {
    Box::pin(async { Err(ClientPortError::NotSignedIn) })
}

impl SessionPort for HeldOpens {
    fn sign_in_password(
        &self,
        _request: PasswordSignIn,
    ) -> BoxFuture<'static, Result<AccountInfo, ClientPortError>> {
        Box::pin(async {
            Ok(AccountInfo {
                user_id: "@me:example.org".to_owned(),
                session_id: CorrelationId::new(),
            })
        })
    }

    fn sign_in_sso(
        &self,
        _request: SsoSignIn,
    ) -> BoxFuture<'static, Result<AccountInfo, ClientPortError>> {
        unused()
    }

    fn restore_session(&self) -> BoxFuture<'static, Result<AccountInfo, ClientPortError>> {
        unused()
    }
}

impl RoomsPort for HeldOpens {
    fn start_room_list(&self) -> BoxFuture<'static, Result<(), ClientPortError>> {
        unused()
    }

    fn poll_room_list(&self) -> Option<Vec<ListDiff<RoomSummary>>> {
        None
    }

    fn open_room(&self, _room_id: String) -> BoxFuture<'static, Opened> {
        let (sender, receiver) = oneshot::channel();
        self.answers.lock().expect("lock").push_back(sender);
        Box::pin(async move { receiver.await.expect("the test answers every open") })
    }
}

impl MessagesPort for HeldOpens {
    fn poll_timeline(&self) -> Option<TimelineUpdate> {
        None
    }

    fn send_text(
        &self,
        _room_id: String,
        _body: String,
    ) -> BoxFuture<'static, Result<(), ClientPortError>> {
        unused()
    }
}

impl photon_core::client_port::IdentityResetPort for HeldOpens {}

impl EncryptionPort for HeldOpens {
    fn encryption_status(&self) -> BoxFuture<'static, Result<EncryptionStatus, ClientPortError>> {
        unused()
    }

    fn start_verification(&self) -> BoxFuture<'static, Result<(), ClientPortError>> {
        unused()
    }

    fn verification_command(
        &self,
        _command: VerificationCommand,
    ) -> BoxFuture<'static, Result<(), ClientPortError>> {
        unused()
    }

    fn poll_verification(&self) -> Option<VerificationUpdate> {
        None
    }

    fn setup_recovery(
        &self,
        _passphrase: Option<RecoveryKey>,
    ) -> BoxFuture<'static, Result<RecoveryKey, ClientPortError>> {
        unused()
    }

    fn restore_recovery(
        &self,
        _key: RecoveryKey,
    ) -> BoxFuture<'static, Result<(), ClientPortError>> {
        unused()
    }
}

impl photon_core::client_port::DevicesPort for HeldOpens {}
impl photon_core::client_port::SavedPort for HeldOpens {}
impl photon_core::client_port::DraftsPort for HeldOpens {}
impl photon_core::client_port::ServerPagePort for HeldOpens {}
impl photon_core::client_port::ImagePacksPort for HeldOpens {}
impl photon_core::client_port::DirectFilesPort for HeldOpens {}
impl photon_core::client_port::RemindersPort for HeldOpens {}
impl photon_core::client_port::ScheduledPort for HeldOpens {}
impl photon_core::client_port::SearchPort for HeldOpens {}
impl TypingPort for HeldOpens {}
impl ProfilesPort for HeldOpens {}
impl ReceiptsPort for HeldOpens {}
impl ThreadsPort for HeldOpens {}
impl CallsPort for HeldOpens {}

fn run_until(app: &mut App, done: impl Fn(&World) -> bool) -> bool {
    let deadline = Instant::now() + Duration::from_secs(5);
    while !done(app.world()) {
        if Instant::now() >= deadline {
            return false;
        }
        app.update();
        std::thread::sleep(Duration::from_millis(2));
    }
    true
}

fn sign_in(app: &mut App) {
    SessionControl::apply(app.world_mut(), |control| {
        control.sign_in_password(PasswordSignIn {
            homeserver: "https://example.org".to_owned(),
            username: "me".to_owned(),
            password: Password::new("not-a-real-password".to_owned()),
        });
    })
    .expect("the bridge resources");
    assert!(
        run_until(app, |world| world.resource::<SessionShown>().is_signed_in()),
        "the session signed in"
    );
}

fn ask_for_room(app: &mut App, port: &HeldOpens, opens_so_far: usize) {
    app.world_mut().write_message(OpenRoomRequested {
        room_id: ROOM.to_owned(),
    });
    assert!(
        run_until(app, |_| port.waiting() == opens_so_far + 1),
        "the bridge asked the port for the room"
    );
}

fn app_with(port: &Arc<HeldOpens>) -> App {
    let handle: Arc<dyn ClientPort + Send + Sync> = port.clone();
    let mut app = App::new();
    app.add_plugins((MinimalPlugins, RuntimePlugin, ClientBridgePlugin))
        .insert_resource(ClientHandle::new(handle));
    sign_in(&mut app);
    app
}

fn room_state(app: &App) -> &RoomOpenState {
    app.world().resource::<RoomOpenState>()
}

#[test]
fn the_view_shows_the_room_opening_and_then_open() {
    let port = Arc::new(HeldOpens::default());
    let mut app = app_with(&port);
    ask_for_room(&mut app, &port, 0);
    assert!(
        run_until(&mut app, |world| matches!(
            world.resource::<RoomOpenState>(),
            RoomOpenState::Opening { room_id } if room_id == ROOM
        )),
        "opening, not {:?}",
        room_state(&app)
    );

    port.answer_oldest(Ok(OpenedRoom {
        room_id: ROOM.to_owned(),
    }));
    assert!(
        run_until(&mut app, |world| matches!(
            world.resource::<RoomOpenState>(),
            RoomOpenState::Open(opened) if opened.room_id == ROOM
        )),
        "open, not {:?}",
        room_state(&app)
    );
}

#[test]
fn the_view_shows_why_the_room_did_not_open() {
    let port = Arc::new(HeldOpens::default());
    let mut app = app_with(&port);
    ask_for_room(&mut app, &port, 0);

    port.answer_oldest(Err(ClientPortError::NotSignedIn));
    assert!(
        run_until(&mut app, |world| matches!(
            world.resource::<RoomOpenState>(),
            RoomOpenState::Failed { room_id, error: RoomsFailure::NotSignedIn } if room_id == ROOM
        )),
        "failed, not {:?}",
        room_state(&app)
    );
}

#[test]
fn text_that_is_no_room_id_shows_as_failed() {
    let port = Arc::new(HeldOpens::default());
    let mut app = app_with(&port);
    app.world_mut().write_message(OpenRoomRequested {
        room_id: "not a room".to_owned(),
    });
    assert!(
        run_until(&mut app, |world| matches!(
            world.resource::<RoomOpenState>(),
            RoomOpenState::Failed { room_id, error: RoomsFailure::UnknownRoom { .. } }
                if room_id == "not a room"
        )),
        "failed, not {:?}",
        room_state(&app)
    );
    assert_eq!(port.waiting(), 0, "the port was not asked");
}
