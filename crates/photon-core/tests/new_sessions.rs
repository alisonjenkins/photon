//! Telling about a new sign-in to the account (parity row A1), over the fake client.
#![cfg(feature = "fake")]
#![allow(clippy::expect_used, clippy::panic)]

mod support;

use std::sync::Arc;
use std::sync::Mutex;
use std::sync::PoisonError;

use photon_api::DeviceId;
use photon_api::encryption::EncryptionApi;
use photon_api::events::Event;
use photon_api::events::EventSink;
use photon_api::events::EventsApi;
use photon_api::session::Session;
use photon_api::session::SessionApi;
use photon_api::session::SignedIn;
use photon_api::sessions::SessionsApi;
use photon_client::AccountDevice;
use photon_client::DeviceTrust;
use photon_client::fake::FakeClient;
use photon_core::FakeCore;
use support::block_on;
use support::fake_client;
use support::signed_in_core;

#[derive(Default)]
struct Notices(Mutex<Vec<String>>);

impl EventSink for Notices {
    fn push(&self, event: Event) {
        if let Event::NewSession(words) = event {
            self.0
                .lock()
                .unwrap_or_else(PoisonError::into_inner)
                .push(words);
        }
    }
}

impl Notices {
    fn take(&self) -> Vec<String> {
        std::mem::take(&mut *self.0.lock().unwrap_or_else(PoisonError::into_inner))
    }
}

fn watched(client: &FakeClient) -> (FakeCore, Session<SignedIn>, Arc<Notices>) {
    let (core, session) = signed_in_core(client);
    let notices = Arc::new(Notices::default());
    let sink: Arc<Notices> = Arc::clone(&notices);
    core.attach_events(sink);
    (core, session, notices)
}

fn new(core: &FakeCore) -> Vec<String> {
    core.new_sessions()
        .snapshot()
        .iter()
        .map(|session| session.name.to_string())
        .collect()
}

fn device(id: &str, trust: DeviceTrust) -> AccountDevice {
    AccountDevice {
        device_id: id.to_owned(),
        name: None,
        last_seen_ms: None,
        last_seen_ip: None,
        trust,
        current: false,
    }
}

#[test]
fn a_new_sign_in_is_told_once_and_shown_until_the_user_says_it_was_them() {
    let client = fake_client();
    let (core, session, notices) = watched(&client);
    core.poll_encryption(&session);
    assert!(new(&core).is_empty());

    client.sign_in_elsewhere("PHONE", Some("Phone"));
    core.poll_encryption(&session);
    assert_eq!(new(&core), ["Phone"]);
    let told = notices.take();
    assert!(
        matches!(told.as_slice(), [words] if words.contains("“Phone”")),
        "{told:?}"
    );

    client.sign_in_elsewhere("TABLET", None);
    core.poll_encryption(&session);
    assert_eq!(new(&core), ["Phone", "TABLET"]);
    let told = notices.take();
    assert!(
        matches!(told.as_slice(), [words] if words.contains("“TABLET”")),
        "only the second one is news: {told:?}"
    );

    // One that came after the user looked is not accepted with the others.
    core.accept_sessions(&session, &[DeviceId::new("PHONE")]);
    assert_eq!(new(&core), ["TABLET"]);
    core.poll_encryption(&session);
    assert_eq!(new(&core), ["TABLET"]);
    assert!(notices.take().is_empty());
}

#[test]
fn one_that_the_list_shows_as_gone_or_verified_is_new_no_longer() {
    let client = fake_client().with_devices(vec![
        device("VERIFIED", DeviceTrust::Verified),
        device("THERE", DeviceTrust::Unverified),
    ]);
    let (core, session, _) = watched(&client);
    for id in ["GONE", "VERIFIED", "THERE"] {
        client.sign_in_elsewhere(id, None);
    }
    core.poll_encryption(&session);
    assert_eq!(new(&core).len(), 3);
    block_on(core.open_sessions(&session));
    assert_eq!(new(&core), ["THERE"]);
}

#[test]
fn signing_out_forgets_them() {
    let client = fake_client();
    let (core, session, _) = watched(&client);
    client.sign_in_elsewhere("PHONE", None);
    core.poll_encryption(&session);
    let _ = block_on(core.sign_out(session));
    assert!(new(&core).is_empty());
}
