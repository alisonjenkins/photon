//! Linking another device with a QR code (parity row A6), over the fake client and its phone.
#![cfg(feature = "fake")]
#![allow(clippy::expect_used, clippy::panic)]

mod support;

use std::pin::Pin;
use std::task::{Context, Poll, Waker};

use photon_api::link_device::{LinkDeviceApi, LinkDeviceVm, LinkFailure};
use photon_api::session::{BoxFuture, Session, SessionApi, SignedIn};
use photon_client::fake::{FakeClient, LINK_PAGE, Operation};
use photon_core::FakeCore;
use support::{fake_client, signed_in_core};

/// Run `linking` until it waits. Whether it ended.
fn run(linking: &mut BoxFuture<()>) -> bool {
    let mut cx = Context::from_waker(Waker::noop());
    let linking: Pin<&mut _> = linking.as_mut();
    matches!(linking.poll(&mut cx), Poll::Ready(()))
}

fn card(core: &FakeCore) -> Option<LinkDeviceVm> {
    core.link_device().snapshot().as_ref().clone()
}

/// A card that shows its code, and the linking behind it.
fn shown(client: &FakeClient) -> (FakeCore, Session<SignedIn>, BoxFuture<()>) {
    let (core, session) = signed_in_core(client);
    let mut linking = core.start_link(&session);
    assert_eq!(card(&core), Some(LinkDeviceVm::Starting));
    assert!(!run(&mut linking), "the linking did not wait for a phone");
    assert!(matches!(card(&core), Some(LinkDeviceVm::Scan(_))));
    (core, session, linking)
}

/// A card that asks for the digits the phone shows.
fn scanned(client: &FakeClient) -> (FakeCore, Session<SignedIn>, BoxFuture<()>) {
    let (core, session, mut linking) = shown(client);
    assert!(client.scan_link_code(), "no code to scan");
    assert!(!run(&mut linking));
    assert_eq!(card(&core), Some(LinkDeviceVm::Digits));
    (core, session, linking)
}

#[test]
fn a_phone_is_linked_step_by_step() {
    let client = fake_client();
    let (core, _session, mut linking) = scanned(&client);
    assert_eq!(core.allow_link(), None, "there is no page yet");
    assert!(!core.send_link_digits("7"), "one digit is not two");
    assert_eq!(card(&core), Some(LinkDeviceVm::Digits));
    assert!(core.send_link_digits("07"));
    assert_eq!(card(&core), Some(LinkDeviceVm::Checking));
    assert!(!core.send_link_digits("07"), "the digits were sent already");
    assert!(!run(&mut linking));
    assert_eq!(card(&core), Some(LinkDeviceVm::Allow));
    assert_eq!(core.allow_link().as_deref(), Some(LINK_PAGE));
    assert_eq!(card(&core), Some(LinkDeviceVm::Allowing));
    // It can be opened again.
    assert_eq!(core.allow_link().as_deref(), Some(LINK_PAGE));
    assert!(!run(&mut linking), "nobody allowed the phone yet");
    assert!(client.allow_link_phone(), "the phone does not wait");
    assert!(run(&mut linking), "the linking did not end");
    assert_eq!(card(&core), Some(LinkDeviceVm::Done));
    assert_eq!(core.allow_link(), None);
}

#[test]
fn wrong_digits_link_nothing_and_a_new_code_can_follow() {
    let client = fake_client();
    let (core, session, mut linking) = scanned(&client);
    assert!(core.send_link_digits("08"));
    assert!(run(&mut linking));
    let wrong = LinkDeviceVm::Failed(LinkFailure::WrongDigits);
    assert_eq!(card(&core), Some(wrong));
    let mut again = core.start_link(&session);
    assert!(!run(&mut again));
    assert!(matches!(card(&core), Some(LinkDeviceVm::Scan(_))));
}

#[test]
fn closing_the_card_gives_the_linking_up() {
    let client = fake_client();
    let (core, _session, mut linking) = scanned(&client);
    core.close_link();
    assert_eq!(card(&core), None);
    assert!(run(&mut linking), "the linking goes on");
    assert_eq!(card(&core), None, "the closed card came back");
}

#[test]
fn a_new_code_replaces_the_one_on_show() {
    let client = fake_client();
    let (core, session, mut old) = shown(&client);
    let mut new = core.start_link(&session);
    assert!(run(&mut old), "the old linking goes on");
    assert_eq!(card(&core), Some(LinkDeviceVm::Starting));
    assert!(!run(&mut new));
    assert!(matches!(card(&core), Some(LinkDeviceVm::Scan(_))));
}

#[test]
fn signing_out_closes_the_card() {
    let client = fake_client();
    let (core, session, _linking) = shown(&client);
    let _ = support::block_on(core.sign_out(session));
    assert_eq!(card(&core), None);
}

#[test]
fn a_server_that_cannot_do_it_and_a_failure_are_told_apart() {
    let client = fake_client().without_link_device();
    let (core, session) = signed_in_core(&client);
    assert!(run(&mut core.start_link(&session)));
    let not_offered = LinkDeviceVm::Failed(LinkFailure::NotOffered);
    assert_eq!(card(&core), Some(not_offered));

    let client = fake_client();
    client.fail_next(Operation::LinkDevice, "no answer");
    let (core, session) = signed_in_core(&client);
    assert!(run(&mut core.start_link(&session)));
    assert_eq!(card(&core), Some(LinkDeviceVm::Failed(LinkFailure::Other)));
}
