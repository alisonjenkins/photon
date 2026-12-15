//! Shared by the integration tests: running futures, a fake client with an account, and the
//! places that turn a core into a signed-in session.
#![cfg(feature = "fake")]
#![allow(dead_code, clippy::expect_used, clippy::panic)]

use std::future::Future;
use std::pin::pin;
use std::task::{Context, Poll, Waker};

use elementium_client::fake::FakeClient;
use elementium_client::{
    Decryption, EventItem, EventRef, ItemBody, ItemContent, Membership, RoomKind, RoomSummary,
    SendState, Sender, TimelineItem, UnreadCounts,
};
use photon_api::session::{
    Password, PasswordSignIn, Session, SessionApi, SessionSlot, SignedIn, SignedOut,
};
use photon_core::{Core, FakeCore, FakePort};

pub const USER: &str = "@alice:example.org";
pub const SECRET: &str = "correct horse battery staple";

pub fn block_on<T>(future: impl Future<Output = T>) -> T {
    let mut future = pin!(future);
    let mut cx = Context::from_waker(Waker::noop());
    loop {
        if let Poll::Ready(value) = future.as_mut().poll(&mut cx) {
            return value;
        }
        std::thread::yield_now();
    }
}

/// A core, its port, and a session signed in on it.
pub fn signed_in_call_core() -> (FakeCore, FakePort, Session<SignedIn>) {
    let port = FakePort::new(fake_client());
    let (core, entry) = Core::new(port.clone());
    let session = signed_in(&core, entry, USER, SECRET);
    (core, port, session)
}

/// A core over `client`, signed in as [`USER`], and the session token it handed out. The one
/// place a test gets a session, so a change to how sessions are built touches one function.
pub fn signed_in_core(client: &FakeClient) -> (FakeCore, Session<SignedIn>) {
    let (core, entry) = Core::new(FakePort::new(client.clone()));
    let request = PasswordSignIn {
        homeserver: "example.org".to_owned(),
        username: USER.to_owned(),
        password: Password::new(SECRET.to_owned()),
    };
    let session = block_on(core.sign_in_password(entry, request)).expect("the account signs in");
    (core, session)
}

/// A signed-in session of `core`, from the entry token `Core::new` handed out with it. The
/// one place the tests obtain a session, so a change to how sessions are built touches this
/// function only.
pub fn signed_in(
    core: &FakeCore,
    entry: Session<SignedOut>,
    user: &str,
    password: &str,
) -> Session<SignedIn> {
    let SessionSlot::SignedOut(session) = block_on(core.restore(entry)) else {
        panic!("a fresh core restored a session");
    };
    let request = PasswordSignIn {
        homeserver: "example.org".to_owned(),
        username: user.to_owned(),
        password: Password::new(password.to_owned()),
    };
    block_on(core.sign_in_password(session, request))
        .unwrap_or_else(|failed| panic!("sign-in refused: {}", failed.failure))
}

pub fn fake_client() -> FakeClient {
    FakeClient::new().with_account(USER, SECRET)
}

pub fn fake_core(client: &FakeClient) -> FakeCore {
    Core::new(FakePort::new(client.clone())).0
}

/// The timeline tests' way to obtain a session. They sign in more than once per core, so each
/// sign-in starts from a fresh signed-out token rather than the entry token `Core::new` gave.
pub fn fresh_signed_in(core: &FakeCore) -> Session<SignedIn> {
    let request = PasswordSignIn {
        homeserver: "example.org".to_owned(),
        username: USER.to_owned(),
        password: Password::new(SECRET.to_owned()),
    };
    block_on(core.sign_in_password(Session::signed_out(), request)).expect("the account signs in")
}

pub fn room_summary(id: &str) -> RoomSummary {
    RoomSummary {
        call: Vec::new(),
        avatar: None,
        room_id: id.to_owned(),
        display_name: id.to_owned(),
        encrypted: false,
        unread: UnreadCounts {
            messages: 0,
            notifications: 0,
            highlights: 0,
        },
        membership: Membership::Joined,
        kind: RoomKind::Room,
    }
}

/// A text message from someone else, delivered.
pub fn message_from_other(id: &str, body: &str) -> TimelineItem {
    TimelineItem {
        id: id.to_owned(),
        body: ItemBody::Event(Box::new(EventItem {
            event_ref: EventRef::Remote {
                event_id: format!("${id}"),
            },
            sender: Sender {
                avatar: None,
                user_id: "@bob:example.org".to_owned(),
                display_name: Some("Bob".to_owned()),
            },
            timestamp_ms: 1_700_000_000_000,
            content: ItemContent::Text {
                body: body.to_owned(),
            },
            decryption: Decryption::Plain,
            send_state: None::<SendState>,
            thread_root: None,
            thread_replies: 0,
            in_reply_to: None,
            reactions: Vec::new(),
            edited: false,
            highlighted: false,
        })),
    }
}

/// A text message from the signed-in user, delivered.
pub fn own_message(id: &str, body: &str) -> TimelineItem {
    let mut item = message_from_other(id, body);
    if let ItemBody::Event(event) = &mut item.body {
        USER.clone_into(&mut event.sender.user_id);
        event.sender.display_name = None;
        event.send_state = Some(SendState::Sent);
    }
    item
}
