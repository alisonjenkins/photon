//! The list of the account's sessions (parity row A1), over the fake client.
#![cfg(feature = "fake")]
#![allow(clippy::expect_used, clippy::panic)]

mod support;

use photon_api::DeviceId;
use photon_api::encryption::{EncryptionApi, VerifyWith};
use photon_api::session::{Password, Session, SessionApi, SignedIn};
use photon_api::sessions::{SessionTrust, SessionsApi, SessionsNotice, SessionsVm};
use photon_client::fake::{FakeClient, Operation, SignOutBy};
use photon_client::{AccountDevice, DeviceTrust};
use photon_core::FakeCore;
use support::{SECRET, block_on, fake_client, signed_in_core};

const PAGE: &str = "https://account.example.org/?action=org.matrix.device_delete&device_id=PHONE";

fn device(id: &str, name: Option<&str>, last_seen_ms: u64) -> AccountDevice {
    AccountDevice {
        device_id: id.to_owned(),
        name: name.map(ToOwned::to_owned),
        last_seen_ms: Some(last_seen_ms),
        last_seen_ip: None,
        trust: DeviceTrust::Verified,
        current: false,
    }
}

fn account() -> FakeClient {
    fake_client().with_devices(vec![
        AccountDevice {
            last_seen_ip: Some("192.0.2.7".to_owned()),
            trust: DeviceTrust::Unverified,
            ..device("PHONE", Some("Phone"), 1_000)
        },
        device("TABLET", None, 2_000),
        AccountDevice {
            current: true,
            ..device("HERE", Some("Photon"), 0)
        },
    ])
}

fn opened(client: &FakeClient) -> (FakeCore, Session<SignedIn>) {
    let (core, session) = signed_in_core(client);
    block_on(core.open_sessions(&session));
    (core, session)
}

fn list(core: &FakeCore) -> SessionsVm {
    core.sessions()
        .snapshot()
        .as_ref()
        .clone()
        .expect("the list is open")
}

fn names(core: &FakeCore) -> Vec<String> {
    list(core)
        .rows
        .iter()
        .map(|row| row.name.to_string())
        .collect()
}

fn phone() -> DeviceId {
    DeviceId::new("PHONE")
}

fn password(text: &str) -> Password {
    Password::new(text.to_owned())
}

#[test]
fn this_session_comes_first_then_the_one_heard_from_last() {
    let (core, session) = signed_in_core(&account());
    assert!(core.sessions().snapshot().is_none(), "it opened by itself");
    let read = core.open_sessions(&session);
    assert!(list(&core).reading);
    block_on(read);
    assert!(!list(&core).reading);
    // One without a name goes by its id.
    assert_eq!(names(&core), ["Photon", "TABLET", "Phone"]);

    let list = list(&core);
    let phone = list.rows.last().expect("three rows");
    assert_eq!(phone.trust, SessionTrust::Unverified);
    let seen = phone.last_seen.as_deref().expect("it was seen");
    assert!(seen.ends_with("days ago from 192.0.2.7"), "{seen}");
}

#[test]
fn a_read_that_fails_says_so_and_keeps_the_last_list() {
    let client = account();
    let (core, session) = opened(&client);
    client.fail_next(Operation::AccountDevices, "down");
    block_on(core.open_sessions(&session));
    assert_eq!(list(&core).notice, Some(SessionsNotice::ReadFailed));
    assert_eq!(names(&core).len(), 3);
    block_on(core.open_sessions(&session));
    assert_eq!(list(&core).notice, None);
}

#[test]
fn an_older_read_and_one_after_closing_are_dropped() {
    let client = account();
    let (core, session) = signed_in_core(&client);
    let first = core.open_sessions(&session);
    let second = core.open_sessions(&session);
    block_on(first);
    assert!(list(&core).reading, "the older read answered");
    core.close_sessions();
    block_on(second);
    assert!(
        core.sessions().snapshot().is_none(),
        "a closed list is back"
    );
}

#[test]
fn a_session_is_renamed() {
    let client = account();
    let (core, session) = opened(&client);
    let rename = core
        .rename_session(&session, &phone(), "  Work phone ")
        .expect("a new name");
    assert!(list(&core).busy);
    let again = core.rename_session(&session, &phone(), "Other");
    assert!(again.is_none(), "two at once");
    block_on(rename);
    assert!(!list(&core).busy);
    assert_eq!(names(&core), ["Photon", "TABLET", "Work phone"]);
    let kept = block_on(client.account_devices()).expect("signed in");
    assert!(
        kept.iter()
            .any(|device| device.name.as_deref() == Some("Work phone"))
    );
}

#[test]
fn an_empty_or_unchanged_name_is_not_sent_and_a_refusal_keeps_the_old_one() {
    let client = account();
    let (core, session) = opened(&client);
    for name in ["", "  ", "Phone"] {
        assert!(
            core.rename_session(&session, &phone(), name).is_none(),
            "{name:?} was sent"
        );
    }
    client.fail_next(Operation::RenameDevice, "down");
    let rename = core.rename_session(&session, &phone(), "Work phone");
    block_on(rename.expect("a new name"));
    assert_eq!(list(&core).notice, Some(SessionsNotice::RenameFailed));
    assert_eq!(names(&core), ["Photon", "TABLET", "Phone"]);
}

#[test]
fn signing_out_asks_first_then_wants_the_password() {
    let client = account();
    let (core, session) = opened(&client);
    assert!(core.end_session(&session, None).is_none(), "nothing asked");
    core.ask_end_session(&[phone()]);
    let end = core.end_session(&session, None).expect("it was asked");
    assert_eq!(block_on(end), None);
    let ending = list(&core).ending.expect("it asks again");
    assert!(ending.needs_password);
    assert!(core.end_session(&session, None).is_none(), "no password");

    let wrong = core.end_session(&session, Some(password("wrong")));
    block_on(wrong.expect("a password"));
    assert_eq!(list(&core).notice, Some(SessionsNotice::WrongPassword));
    assert_eq!(names(&core).len(), 3);

    let right = core.end_session(&session, Some(password(SECRET)));
    block_on(right.expect("a password"));
    assert_eq!(list(&core).ending, None);
    assert_eq!(list(&core).notice, None);
    assert_eq!(names(&core), ["Photon", "TABLET"]);
}

#[test]
fn several_sign_out_together_but_never_this_one() {
    let client = account();
    let (core, session) = opened(&client);
    core.ask_end_session(&[
        phone(),
        DeviceId::new("HERE"),
        DeviceId::new("TABLET"),
        DeviceId::new("NOBODY"),
    ]);
    let asked = list(&core).ending.expect("it asks");
    assert_eq!(&*asked.devices, [DeviceId::new("TABLET"), phone()]);

    block_on(core.end_session(&session, None).expect("it was asked"));
    let ending = list(&core).ending.expect("it asks again");
    assert_eq!(ending.devices, asked.devices, "the password is for others");
    let end = core.end_session(&session, Some(password(SECRET)));
    block_on(end.expect("a password"));
    assert_eq!(names(&core), ["Photon"]);
}

#[test]
fn one_signed_out_elsewhere_meanwhile_is_asked_about_no_longer() {
    let client = account();
    let (core, session) = opened(&client);
    core.ask_end_session(&[phone(), DeviceId::new("TABLET")]);
    let tablet = ["TABLET".to_owned()];
    let end = client.sign_out_devices(&tablet, Some(SECRET));
    block_on(end).expect("signed out");
    block_on(core.open_sessions(&session));
    let ending = list(&core).ending.expect("it still asks");
    assert_eq!(&*ending.devices, [phone()]);
}

#[test]
fn no_asks_nothing_and_this_session_is_never_asked_about() {
    let (core, _) = opened(&account());
    core.ask_end_session(&[phone()]);
    core.keep_other_session();
    assert_eq!(list(&core).ending, None);
    core.ask_end_session(&[DeviceId::new("HERE")]);
    assert_eq!(list(&core).ending, None);
    core.ask_end_session(&[DeviceId::new("NOBODY")]);
    assert_eq!(list(&core).ending, None);
}

#[test]
fn a_server_with_its_own_page_gives_the_page_to_open() {
    let client = account().with_device_sign_out(SignOutBy::Website(PAGE.to_owned()));
    let (core, session) = opened(&client);
    core.ask_end_session(&[phone()]);
    let end = core.end_session(&session, None).expect("it was asked");
    assert_eq!(block_on(end).as_deref(), Some(PAGE));
    assert_eq!(list(&core).notice, Some(SessionsNotice::OnWebsite));
    assert_eq!(list(&core).ending, None);
    assert_eq!(names(&core).len(), 3, "it is not signed out yet");
}

#[test]
fn a_page_that_is_no_web_address_is_not_opened() {
    for by in [
        SignOutBy::Website("file:///etc/passwd".to_owned()),
        SignOutBy::Other,
    ] {
        let (core, session) = opened(&account().with_device_sign_out(by));
        core.ask_end_session(&[phone()]);
        let end = core.end_session(&session, None).expect("it was asked");
        assert_eq!(block_on(end), None);
        assert_eq!(list(&core).notice, Some(SessionsNotice::SignOutNotOffered));
    }
}

#[test]
fn a_failed_sign_out_can_be_tried_again() {
    let client = account();
    let (core, session) = opened(&client);
    core.ask_end_session(&[phone()]);
    client.fail_next(Operation::SignOutDevice, "down");
    block_on(core.end_session(&session, None).expect("it was asked"));
    assert_eq!(list(&core).notice, Some(SessionsNotice::SignOutFailed));
    assert!(core.end_session(&session, None).is_some(), "no second try");
}

#[test]
fn what_a_closed_list_asked_for_does_not_touch_the_next_one() {
    let (core, session) = opened(&account());
    core.ask_end_session(&[phone()]);
    let end = core.end_session(&session, None).expect("it was asked");
    core.close_sessions();
    block_on(core.open_sessions(&session));
    block_on(end);
    assert_eq!(list(&core).ending, None, "the old answer asked again");
}

#[test]
fn verifying_one_session_starts_a_flow_with_our_own() {
    let (core, session) = opened(&account());
    block_on(core.start_verification(&session, VerifyWith::OneSession(phone())));
    core.poll_encryption(&session);
    let flow = core.encryption().snapshot().verification.session.clone();
    assert!(flow.expect("a flow runs").is_self);
}

#[test]
fn signing_out_closes_the_list() {
    let (core, session) = opened(&account());
    drop(core.sign_out(session));
    assert!(core.sessions().snapshot().is_none());
}
