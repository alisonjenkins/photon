//! Shared by the integration tests: one way to run a future and one way to get a session.
#![allow(dead_code, clippy::expect_used, clippy::panic)]

use std::future::Future;
use std::pin::pin;
use std::task::{Context, Poll, Waker};

use photon_api::session::{
    Password, PasswordSignIn, Session, SessionApi, SessionSlot, SignedIn, SignedOut,
};
use photon_core::FakeCore;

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
