//! Signing this window in with a phone (parity row A6), over the fake client and its phone.
#![cfg(feature = "fake")]
#![allow(clippy::expect_used, clippy::panic)]

mod support;

use std::task::{Context, Poll, Waker};

use photon_api::phone_sign_in::{PhoneSignInApi, PhoneSignInVm};
use photon_api::session::{BoxFuture, Session, SessionApi, SessionFailure, SessionState};
use photon_api::session::{SignInFailed, SignedIn};
use photon_client::fake::{FakeClient, PHONE_CODE};
use photon_core::{Core, FakeCore, FakePort};
use support::fake_client;

type SigningIn = BoxFuture<Result<Session<SignedIn>, SignInFailed>>;

/// Run `signing` until it waits; its end, if it came to that.
fn run(signing: &mut SigningIn) -> Option<Result<Session<SignedIn>, SignInFailed>> {
    let mut cx = Context::from_waker(Waker::noop());
    match signing.as_mut().poll(&mut cx) {
        Poll::Ready(end) => Some(end),
        Poll::Pending => None,
    }
}

fn step(core: &FakeCore) -> Option<PhoneSignInVm> {
    core.phone_sign_in().snapshot().as_ref().clone()
}

fn state(core: &FakeCore) -> SessionState {
    core.session().snapshot().state.clone()
}

/// A sign-in whose code the phone scanned.
fn scanned(client: &FakeClient) -> (FakeCore, SigningIn) {
    let (core, session) = Core::new(FakePort::new(client.clone()));
    let mut signing = core.sign_in_with_phone(session, "https://matrix.example.org".to_owned());
    assert_eq!(step(&core), Some(PhoneSignInVm::Starting));
    assert_eq!(state(&core), SessionState::SigningIn);
    assert!(run(&mut signing).is_none());
    assert!(matches!(step(&core), Some(PhoneSignInVm::Scan(_))));
    assert!(!core.send_phone_digits("42"), "nobody asked for digits yet");
    assert!(client.sign_in_phone_goes_on(), "no code to scan");
    assert!(run(&mut signing).is_none());
    assert_eq!(step(&core), Some(PhoneSignInVm::Digits));
    (core, signing)
}

#[test]
fn the_steps_follow_the_phone_to_a_signed_in_session() {
    let client = fake_client();
    let (core, mut signing) = scanned(&client);
    assert!(!core.send_phone_digits("4"), "one digit is not two");
    assert!(core.send_phone_digits("42"));
    assert_eq!(step(&core), Some(PhoneSignInVm::Checking));
    assert!(!core.send_phone_digits("42"), "they were sent already");
    assert!(run(&mut signing).is_none());
    let allow = PhoneSignInVm::Allow {
        code: PHONE_CODE.into(),
    };
    assert_eq!(step(&core), Some(allow));
    assert!(client.sign_in_phone_goes_on(), "the phone is not asked");
    let end = run(&mut signing).expect("it goes on");
    assert!(end.is_ok(), "{end:?}");
    assert_eq!(step(&core), None);
    assert_eq!(state(&core), SessionState::SignedIn);
}

#[test]
fn giving_it_up_shows_signed_out_and_no_failure() {
    let (core, mut signing) = scanned(&fake_client());
    core.cancel_sign_in();
    assert_eq!(step(&core), None);
    let end = run(&mut signing).expect("it goes on");
    let failed = end.expect_err("signed in");
    assert_eq!(failed.failure, SessionFailure::Cancelled);
    assert_eq!(state(&core), SessionState::SignedOut);
}

#[test]
fn making_way_for_another_sign_in_never_shows_signed_out() {
    let (core, mut signing) = scanned(&fake_client());
    core.replace_sign_in();
    let end = run(&mut signing).expect("it goes on");
    assert!(end.is_err());
    assert_eq!(state(&core), SessionState::SigningIn);
}
