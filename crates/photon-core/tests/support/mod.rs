//! What the signed-in core tests share: a blocking executor and the one place a test gets
//! its session token from.
#![allow(dead_code, clippy::expect_used)]

use std::future::Future;
use std::pin::pin;
use std::task::{Context, Poll, Waker};

use elementium_client::fake::FakeClient;
use photon_api::session::{Password, PasswordSignIn, Session, SessionApi, SignedIn};
use photon_core::{Core, FakeCore, FakePort};

pub const USER: &str = "@alice:example.org";
pub const PASSWORD: &str = "correct horse battery staple";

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

/// A core over `client`, signed in as [`USER`], and the session token it handed out. The one
/// place a test gets a session, so a change to how sessions are built touches one function.
pub fn signed_in_core(client: &FakeClient) -> (FakeCore, Session<SignedIn>) {
    let (core, entry) = Core::new(FakePort::new(client.clone()));
    let request = PasswordSignIn {
        homeserver: "example.org".to_owned(),
        username: USER.to_owned(),
        password: Password::new(PASSWORD.to_owned()),
    };
    let session = block_on(core.sign_in_password(entry, request)).expect("the account signs in");
    (core, session)
}
