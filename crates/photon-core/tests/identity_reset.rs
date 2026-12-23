//! Resetting the account's identity through `IdentityResetApi`.
#![cfg(feature = "fake")]
#![allow(clippy::expect_used, clippy::panic)]

mod support;

use photon_api::encryption::EncryptionApi;
use photon_api::identity_reset::{
    IdentityResetApi, IdentityResetVm, ResetAnswer, ResetAsk, ResetNotice,
};
use photon_api::session::{Password, Session, SessionApi, SignedIn};
use photon_client::fake::{FakeClient, Operation, ResetBy};
use photon_core::{Core, FakeCore, FakePort};
use support::{block_on, signed_in_core};

const PAGE: &str = "https://account.example.org/reset";

fn client(by: ResetBy) -> FakeClient {
    FakeClient::new()
        .with_account(support::USER, support::SECRET)
        .with_recovery_key("EsTj lost")
        .with_identity_reset(by)
}

fn website(approves: bool) -> ResetBy {
    ResetBy::Website {
        page: PAGE.to_owned(),
        approves,
    }
}

fn card(core: &FakeCore) -> Option<IdentityResetVm> {
    core.identity_reset().snapshot().as_ref().clone()
}

fn yes(core: &FakeCore, token: &Session<SignedIn>, password: Option<&str>) -> ResetAnswer {
    let password = password.map(|text| Password::new(text.to_owned()));
    let step = core.confirm_identity_reset(token, password);
    block_on(step.expect("the card takes a yes"))
}

#[allow(
    clippy::unnecessary_wraps,
    reason = "it is compared with the open card, which is an `Option`"
)]
const fn shown(ask: ResetAsk, notice: Option<ResetNotice>) -> Option<IdentityResetVm> {
    Some(IdentityResetVm {
        ask,
        busy: false,
        notice,
    })
}

#[test]
fn nothing_is_asked_of_the_homeserver_before_the_first_yes() {
    let client = client(ResetBy::Nothing);
    client.fail_next(Operation::ResetIdentity, "asked too early");
    let (core, token) = signed_in_core(&client);
    assert!(core.confirm_identity_reset(&token, None).is_none());
    core.ask_identity_reset();
    assert_eq!(card(&core), shown(ResetAsk::Sure, None));
    block_on(core.cancel_identity_reset());
    assert_eq!(card(&core), None);
}

#[test]
fn a_right_password_ends_with_a_new_key_that_works() {
    let (core, token) = signed_in_core(&client(ResetBy::Password));
    core.ask_identity_reset();
    assert!(matches!(yes(&core, &token, None), ResetAnswer::Shown));
    assert_eq!(card(&core), shown(ResetAsk::Password, None));
    assert!(core.confirm_identity_reset(&token, None).is_none());

    assert!(matches!(yes(&core, &token, Some("no")), ResetAnswer::Shown));
    let wrong = Some(ResetNotice::WrongPassword);
    assert_eq!(card(&core), shown(ResetAsk::Password, wrong));

    let ResetAnswer::NewKey(key) = yes(&core, &token, Some(support::SECRET)) else {
        panic!("no new key");
    };
    assert_eq!(card(&core), None);
    block_on(core.restore_recovery(&token, key)).expect("the new key works");
}

#[test]
fn a_website_is_opened_and_then_waited_for() {
    let (core, token) = signed_in_core(&client(website(true)));
    core.ask_identity_reset();
    let ResetAnswer::Approve(page) = yes(&core, &token, None) else {
        panic!("no page to open");
    };
    assert_eq!(&*page, PAGE);
    let wait = core.confirm_identity_reset(&token, None).expect("waits");
    assert!(card(&core).is_some_and(|card| card.busy && card.can_cancel()));
    assert!(matches!(block_on(wait), ResetAnswer::NewKey(_)));
}

#[test]
fn a_reset_not_approved_changes_nothing_and_can_be_tried_again() {
    let client = client(website(false));
    client.fail_next(Operation::RenewRecovery, "the backup must not be touched");
    let (core, token) = signed_in_core(&client);
    core.ask_identity_reset();
    let _ = yes(&core, &token, None);
    assert!(matches!(yes(&core, &token, None), ResetAnswer::Shown));
    let notice = Some(ResetNotice::NotApproved);
    assert_eq!(card(&core), shown(ResetAsk::Sure, notice));
}

#[test]
fn a_page_that_is_no_web_address_is_never_opened() {
    let by = ResetBy::Website {
        page: "file:///etc/passwd".to_owned(),
        approves: true,
    };
    let (core, token) = signed_in_core(&client(by));
    core.ask_identity_reset();
    assert!(matches!(yes(&core, &token, None), ResetAnswer::Shown));
    let notice = Some(ResetNotice::NotOffered);
    assert_eq!(card(&core), shown(ResetAsk::Sure, notice));
}

#[test]
fn closing_the_card_gives_up_on_the_website_and_tells_the_client() {
    let port = FakePort::new(client(website(false)));
    let (core, signed_out) = Core::new(port.clone());
    let token = support::signed_in(&core, signed_out, support::USER, support::SECRET);
    core.ask_identity_reset();
    let _ = yes(&core, &token, None);
    let wait = core.confirm_identity_reset(&token, None).expect("waits");
    block_on(core.cancel_identity_reset());
    assert!(matches!(block_on(wait), ResetAnswer::Shown));
    assert_eq!(card(&core), None);
    let requests = port.requests();
    assert!(requests.contains(&"cancel_identity_reset"), "{requests:?}");
    assert!(!requests.contains(&"renew_recovery"), "{requests:?}");
}

#[test]
fn a_new_identity_without_a_new_key_says_what_is_left_to_do() {
    let client = client(ResetBy::Nothing);
    client.fail_next(Operation::RenewRecovery, "no backup");
    let (core, token) = signed_in_core(&client);
    core.ask_identity_reset();
    assert!(matches!(yes(&core, &token, None), ResetAnswer::Shown));
    let notice = Some(ResetNotice::NoNewKey);
    assert_eq!(card(&core), shown(ResetAsk::Nothing, notice));
    assert!(core.confirm_identity_reset(&token, None).is_none());
}

#[test]
fn a_failure_says_so_without_its_internals() {
    let client = client(ResetBy::Password);
    client.fail_next(Operation::ResetIdentity, "secret-internal-detail");
    let (core, token) = signed_in_core(&client);
    core.ask_identity_reset();
    let _ = yes(&core, &token, None);
    let notice = Some(ResetNotice::Failed);
    assert_eq!(card(&core), shown(ResetAsk::Sure, notice));
}

#[test]
fn signing_out_closes_the_card() {
    let (core, token) = signed_in_core(&client(ResetBy::Password));
    core.ask_identity_reset();
    drop(block_on(core.sign_out(token)));
    assert_eq!(card(&core), None);
}
