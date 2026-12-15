//! Helpers the timeline tests share: running futures, a fake client with an account, and the
//! one place that turns a core into a signed-in session.
#![cfg(feature = "fake")]
#![allow(dead_code, clippy::expect_used)]

use std::future::Future;
use std::pin::pin;
use std::task::{Context, Poll, Waker};

use elementium_client::fake::FakeClient;
use elementium_client::{
    Decryption, EventItem, EventRef, ItemBody, ItemContent, Membership, RoomKind, RoomSummary,
    SendState, Sender, TimelineItem, UnreadCounts,
};
use photon_api::session::{Password, PasswordSignIn, Session, SessionApi, SignedIn};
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

pub fn fake_client() -> FakeClient {
    FakeClient::new().with_account(USER, SECRET)
}

pub fn fake_core(client: &FakeClient) -> FakeCore {
    Core::new(FakePort::new(client.clone())).0
}

/// The only place the timeline tests obtain a session. The tests sign in more than once per
/// core, so each sign-in starts from a fresh signed-out token rather than the core's one.
pub fn signed_in(core: &FakeCore) -> Session<SignedIn> {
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
