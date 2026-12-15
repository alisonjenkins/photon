//! Shared by the core's integration tests that need a signed-in session. The one place that
//! knows how a session is obtained.
#![allow(dead_code, clippy::expect_used, clippy::panic)]

use std::future::Future;
use std::pin::pin;
use std::task::{Context, Poll, Waker};

use elementium_client::fake::FakeClient;
use photon_api::session::{Password, PasswordSignIn, Session, SessionApi, SessionSlot, SignedIn};
use photon_core::{Core, FakeCore, FakePort};

pub const USER: &str = "alice";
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
pub fn signed_in_core() -> (FakeCore, FakePort, Session<SignedIn>) {
    let port = FakePort::new(FakeClient::new().with_account(USER, SECRET));
    let (core, entry) = Core::new(port.clone());
    let SessionSlot::SignedOut(session) = block_on(core.restore(entry)) else {
        panic!("a fresh core restored a session");
    };
    let session = block_on(core.sign_in_password(
        session,
        PasswordSignIn {
            homeserver: "example.org".to_owned(),
            username: USER.to_owned(),
            password: Password::new(SECRET.to_owned()),
        },
    ))
    .expect("the account signs in");
    (core, port, session)
}
