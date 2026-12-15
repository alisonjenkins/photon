//! The core's one-shot events through `EventsApi`, with no Bevy: the contract suite over the
//! fake port, plus which failures are pushed.
#![cfg(feature = "fake")]
#![allow(clippy::expect_used, clippy::panic)]

mod support;

use std::sync::Arc;

use photon_api::contract::events::{EventsSubject, Recorder, events_contract};
use photon_api::events::{Event, EventSink, EventsApi};
use photon_api::session::{
    Password, PasswordSignIn, Session, SessionApi, SessionFailure, SessionSlot,
};
use photon_core::FakeCore;
use support::{SECRET, USER, block_on, fake_client, fake_core};

struct Fake(FakeCore);

impl EventsApi for Fake {
    fn attach_events(&self, sink: Arc<dyn EventSink>) {
        self.0.attach_events(sink);
    }

    fn detach_events(&self) {
        self.0.detach_events();
    }
}

fn wrong_password() -> PasswordSignIn {
    PasswordSignIn {
        homeserver: "example.org".to_owned(),
        username: USER.to_owned(),
        password: Password::new(format!("{SECRET} but wrong")),
    }
}

impl EventsSubject for Fake {
    fn provoke(&self) -> Event {
        block_on(
            self.0
                .sign_in_password(Session::signed_out(), wrong_password()),
        )
        .expect_err("a wrong password is refused");
        Event::SignInFailed(SessionFailure::BadCredentials)
    }
}

#[test]
fn the_core_meets_the_events_contract() {
    events_contract(|| Fake(fake_core(&fake_client())))
        .unwrap_or_else(|failures| panic!("{failures}"));
}

#[test]
fn a_successful_sign_in_pushes_nothing() {
    let core = fake_core(&fake_client());
    let recorder = Arc::new(Recorder::default());
    let sink: Arc<dyn EventSink> = Arc::<Recorder>::clone(&recorder);
    core.attach_events(sink);
    let request = PasswordSignIn {
        homeserver: "example.org".to_owned(),
        username: USER.to_owned(),
        password: Password::new(SECRET.to_owned()),
    };
    block_on(core.sign_in_password(Session::signed_out(), request)).expect("the account signs in");
    assert_eq!(recorder.events(), Vec::new());
}

#[test]
fn a_fresh_device_with_nothing_to_restore_pushes_nothing() {
    let core = fake_core(&fake_client());
    let recorder = Arc::new(Recorder::default());
    let sink: Arc<dyn EventSink> = Arc::<Recorder>::clone(&recorder);
    core.attach_events(sink);
    let SessionSlot::SignedOut(_) = block_on(core.restore(Session::signed_out())) else {
        panic!("a fresh core restored a session");
    };
    assert_eq!(recorder.events(), Vec::new());
}
