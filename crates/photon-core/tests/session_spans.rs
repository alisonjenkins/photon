//! Constitution II for `SessionApi`: each method runs in its own span, and no password
//! reaches a span, an event or a `Debug` print.
//!
//! One test installs the global subscriber, so tracing's callsite cache cannot be filled by
//! a sibling test running with no subscriber.
#![cfg(feature = "fake")]
#![allow(clippy::expect_used, clippy::panic)]

use std::future::Future;
use std::pin::pin;
use std::task::{Context, Poll, Waker};

use photon_client::fake::FakeClient;
use photon_observability_test::LogCapture;
use photon_api::session::{
    Password, PasswordSignIn, SessionApi, SessionPoll, SessionSlot, SsoSignIn,
};
use photon_core::{Core, FakeCore, FakePort};

const SECRET: &str = "hunter2-the-secret";

fn block_on<T>(future: impl Future<Output = T>) -> T {
    let mut future = pin!(future);
    let mut cx = Context::from_waker(Waker::noop());
    loop {
        if let Poll::Ready(value) = future.as_mut().poll(&mut cx) {
            return value;
        }
        std::thread::yield_now();
    }
}

fn request() -> PasswordSignIn {
    PasswordSignIn {
        homeserver: "example.org".to_owned(),
        username: "alice".to_owned(),
        password: Password::new(SECRET.to_owned()),
    }
}

#[test]
fn every_method_runs_in_its_own_span_and_none_shows_the_password() {
    assert!(!format!("{:?}", request()).contains(SECRET));

    let capture = LogCapture::new();
    capture.install_global();
    let client = FakeClient::new().with_account("alice", SECRET);
    let (core, entry): (FakeCore, _) = Core::new(FakePort::new(client.clone()));

    let SessionSlot::SignedOut(session) = block_on(core.restore(entry)) else {
        panic!("a fresh core restored a session");
    };
    let wrong = PasswordSignIn {
        password: Password::new(format!("not {SECRET}")),
        ..request()
    };
    let session = block_on(core.sign_in_password(session, wrong))
        .expect_err("a wrong password is refused")
        .session;
    let session =
        block_on(core.sign_in_password(session, request())).expect("the account signs in");
    let session = block_on(core.sign_out(session)).session;
    let session = block_on(core.sign_in_sso(
        session,
        SsoSignIn {
            homeserver: "example.org".to_owned(),
            create_account: false,
        },
    ))
    .expect("single sign-on signs in");
    client.end_session();
    let SessionPoll::Ended(cleanup) = core.poll_session_ended(session) else {
        panic!("the session did not end");
    };
    block_on(cleanup);

    for name in [
        "session.restore",
        "session.sign_in_password",
        "session.sign_in_sso",
        "session.sign_out",
        "session.end",
    ] {
        assert!(
            capture.find_span(name).is_some(),
            "no {name} span: {:?}",
            capture.spans()
        );
    }
    for event in capture.events() {
        assert!(!format!("{event:?}").contains(SECRET), "{event:?}");
    }
    for span in capture.spans() {
        assert!(!format!("{span:?}").contains(SECRET), "{span:?}");
    }
}
