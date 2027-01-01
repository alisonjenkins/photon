//! Ignoring people in the iced window (spec 021 S9), over the real core and its in-memory
//! back-end.
#![allow(clippy::panic)]

mod support;

use photon_api::UserId;
use photon_api::ignore::IgnoreApi;
use photon_api::settings::Edit;
use photon_client::SyncStatus;
use photon_client::fake::{FakeClient, Operation};
use photon_core::FakeCore;
use photon_iced::cards::CardsMsg;
use photon_iced::settings::SettingsMsg;
use photon_iced::shell::{Message, Shell};
use support::{USER, click, client, send, shell, shows};

const BOB: &str = "@bob:example.org";
const STOP: &str = "Stop ignoring";

fn signed_in(client: FakeClient) -> Shell<FakeCore> {
    let mut shell = shell(client);
    support::sign_in(&mut shell);
    shell
}

fn open_profile(shell: &mut Shell<FakeCore>, user: &str) {
    send(shell, Message::OpenProfile(UserId::new(user)));
}

fn ignored(shell: &Shell<FakeCore>) -> usize {
    let shown = shell.core().ignored().snapshot();
    shown.people.as_ref().map_or(0, |people| people.len())
}

#[test]
fn someone_is_ignored_and_heard_again_from_their_profile() {
    let mut shell = signed_in(client());
    open_profile(&mut shell, BOB);
    click(&mut shell, "Ignore");
    assert_eq!(ignored(&shell), 1);
    click(&mut shell, STOP);
    assert_eq!(ignored(&shell), 0);
    assert!(shows(&shell, "Ignore"));
}

#[test]
fn ones_own_card_does_not_offer_it() {
    let mut shell = signed_in(client());
    open_profile(&mut shell, USER);
    assert!(shows(&shell, "This is you"));
    assert!(!shows(&shell, "Ignore"));
}

#[test]
fn a_refusal_says_why_and_can_be_tried_again() {
    let client = client();
    let server = client.clone();
    let mut shell = signed_in(client);
    open_profile(&mut shell, BOB);
    server.fail_next(Operation::SetIgnored, "the server is down");
    click(&mut shell, "Ignore");
    let why = "Changing who you ignore failed. The log has details.";
    assert!(shows(&shell, why), "the card does not say why");
    click(&mut shell, "Ignore");
    assert!(shows(&shell, STOP));
    assert!(!shows(&shell, why));
}

#[test]
fn settings_list_who_is_ignored_and_undo_it() {
    let mut shell = signed_in(client().with_ignored(BOB));
    let open = SettingsMsg::Edit {
        page: "privacy",
        row: "ignored",
        edit: Edit::Action("open-ignored"),
    };
    send(&mut shell, Message::Settings(open));
    assert!(shows(&shell, "Ignored people"), "the card did not open");
    assert!(shows(&shell, BOB));
    click(&mut shell, STOP);
    assert!(shows(&shell, "You are not ignoring anyone."));
    send(&mut shell, Message::Cards(CardsMsg::Dismiss));
    assert!(!shows(&shell, "You are not ignoring anyone."));
}

#[test]
fn a_list_not_read_at_sign_in_is_read_when_the_homeserver_is_back() {
    let client = client().with_ignored(BOB);
    client.fail_next(Operation::Ignored, "no network yet");
    let mut shell = signed_in(client.clone());
    assert_eq!(ignored(&shell), 0);

    client.set_sync_status(SyncStatus::Offline);
    send(&mut shell, Message::CoreChanged);
    assert_eq!(ignored(&shell), 0, "still away");

    client.set_sync_status(SyncStatus::Running);
    send(&mut shell, Message::CoreChanged);
    assert_eq!(ignored(&shell), 1);
}
