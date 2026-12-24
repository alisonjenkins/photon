//! The list of the account's sessions in the iced window (parity row A1), over the real core
//! and its in-memory back-end.
#![allow(clippy::panic)]

mod support;

use std::sync::{Arc, Mutex, PoisonError};

use photon_api::DeviceId;
use photon_client::fake::{FakeClient, SignOutBy};
use photon_client::{AccountDevice, DeviceTrust};
use photon_core::{FakeCore, FakePort};
use photon_iced::cards::CardsMsg;
use photon_iced::encryption::EncryptionMsg;
use photon_iced::sessions::SessionsMsg;
use photon_iced::settings::SettingsMsg;
use photon_iced::shell::{LINK_NOT_OPENED, Message, Shell};
use support::{click, client, send, shell_with_port, shows};

const PAGE: &str = "https://account.example.org/?device_id=PHONE";
const ON_WEBSITE: &str = "Finish signing out in your browser, then press Refresh.";

fn device(id: &str, name: &str, trust: DeviceTrust, current: bool) -> AccountDevice {
    AccountDevice {
        device_id: id.to_owned(),
        name: Some(name.to_owned()),
        last_seen_ms: None,
        last_seen_ip: None,
        trust,
        current,
    }
}

fn account() -> FakeClient {
    client().with_devices(vec![
        device("HERE", "Photon", DeviceTrust::Verified, true),
        device("PHONE", "Phone", DeviceTrust::Unverified, false),
    ])
}

fn opened(client: FakeClient) -> (Shell<FakeCore>, FakePort) {
    let (mut shell, port) = shell_with_port(client);
    support::sign_in(&mut shell);
    send(&mut shell, Message::CoreChanged);
    send(&mut shell, Message::Sessions(SessionsMsg::Open));
    (shell, port)
}

fn ask_about_the_phone(shell: &mut Shell<FakeCore>) {
    let ask = SessionsMsg::AskEnd(vec![DeviceId::new("PHONE")]);
    send(shell, Message::Sessions(ask));
}

const fn escape() -> Message {
    Message::Cards(CardsMsg::Dismiss)
}

#[test]
fn the_account_settings_open_the_list() {
    let (mut shell, _) = shell_with_port(account());
    support::sign_in(&mut shell);
    send(&mut shell, Message::Settings(SettingsMsg::Toggle));
    let edit = SettingsMsg::Edit {
        page: "account",
        row: "sessions",
        edit: photon_api::settings::Edit::Action("open-sessions"),
    };
    send(&mut shell, Message::Settings(edit));
    for words in [
        "Your sessions",
        "Photon",
        "This session · Verified",
        "Phone",
        "Not verified",
    ] {
        assert!(shows(&shell, words), "the list does not show {words:?}");
    }
    click(&mut shell, "Close sessions");
    assert!(shows(&shell, "Close settings"), "the settings went too");
}

#[test]
fn a_session_is_renamed_from_its_row() {
    let (mut shell, _) = opened(account());
    let rename = SessionsMsg::Rename(DeviceId::new("PHONE"));
    send(&mut shell, Message::Sessions(rename));
    let typed = SessionsMsg::Name("Work phone".to_owned());
    send(&mut shell, Message::Sessions(typed));
    click(&mut shell, "Save");
    assert!(shows(&shell, "Work phone"));
    assert!(!shows(&shell, "Save"), "the name is still being edited");
}

#[test]
fn signing_out_asks_and_takes_the_password_when_the_server_wants_it() {
    let (mut shell, _) = opened(account());
    ask_about_the_phone(&mut shell);
    assert!(!shows(&shell, "Your server wants your password for this."));
    click(&mut shell, "Sign it out");
    assert!(shows(&shell, "Your server wants your password for this."));

    let typed = photon_api::session::Password::new(support::SECRET.to_owned());
    let typed = SessionsMsg::Password(photon_iced::shell::Handoff::new(typed));
    send(&mut shell, Message::Sessions(typed));
    click(&mut shell, "Sign it out");
    assert!(!shows(&shell, "Phone"), "the session is still listed");
    assert!(shows(&shell, "Photon"));
}

#[test]
fn several_are_chosen_and_signed_out_together() {
    let two = client().with_devices(vec![
        device("HERE", "Photon", DeviceTrust::Verified, true),
        device("PHONE", "Phone", DeviceTrust::Unverified, false),
        device("TABLET", "Tablet", DeviceTrust::Unverified, false),
    ]);
    let (mut shell, _) = opened(two);
    assert!(!shows(&shell, "Sign out 1 chosen…"));
    let choose = |device: &str, chosen| {
        Message::Sessions(SessionsMsg::Choose(DeviceId::new(device), chosen))
    };
    send(&mut shell, choose("PHONE", true));
    assert!(shows(&shell, "Sign out 1 chosen…"));
    click(&mut shell, "Choose all but this one");
    send(&mut shell, choose("TABLET", false));
    send(&mut shell, choose("TABLET", true));
    click(&mut shell, "Sign out 2 chosen…");
    click(&mut shell, "Sign them out");

    let typed = photon_api::session::Password::new(support::SECRET.to_owned());
    let typed = SessionsMsg::Password(photon_iced::shell::Handoff::new(typed));
    send(&mut shell, Message::Sessions(typed));
    click(&mut shell, "Sign them out");
    assert!(!shows(&shell, "Phone") && !shows(&shell, "Tablet"));
    assert!(!shows(&shell, "Choose all but this one"), "nothing to choose");
}

#[test]
fn a_server_with_its_own_page_opens_it_in_the_browser() {
    for works in [true, false] {
        let client = account().with_device_sign_out(SignOutBy::Website(PAGE.to_owned()));
        let (mut shell, _) = shell_with_port(client);
        let pages = Arc::new(Mutex::new(Vec::new()));
        let record = Arc::clone(&pages);
        shell = shell.with_link_opener(Arc::new(move |page: &str| {
            record
                .lock()
                .unwrap_or_else(PoisonError::into_inner)
                .push(page.to_owned());
            if works {
                Ok(())
            } else {
                Err(std::io::Error::other("no browser"))
            }
        }));
        support::sign_in(&mut shell);
        send(&mut shell, Message::Sessions(SessionsMsg::Open));
        ask_about_the_phone(&mut shell);
        click(&mut shell, "Sign it out");
        assert_eq!(
            *pages.lock().unwrap_or_else(PoisonError::into_inner),
            [PAGE]
        );
        assert_eq!(shows(&shell, ON_WEBSITE), works);
        assert_eq!(shows(&shell, LINK_NOT_OPENED), !works);
    }
}

#[test]
fn this_session_is_signed_out_through_its_own_card() {
    let (mut shell, port) = opened(account());
    drop(port.take_requests());
    let ask = SessionsMsg::AskEnd(vec![DeviceId::new("HERE")]);
    send(&mut shell, Message::Sessions(ask));
    assert!(shows(&shell, "Sign out of @alice:example.org?"));
    assert!(port.take_requests().is_empty());
}

#[test]
fn verifying_shows_the_flow_over_the_list_which_is_read_again_after() {
    let (mut shell, port) = opened(account());
    click(&mut shell, "Verify");
    send(&mut shell, Message::CoreChanged);
    assert!(shows(&shell, "Waiting for your other session to accept."));
    drop(port.take_requests());
    send(&mut shell, Message::Encryption(EncryptionMsg::Toggle));
    assert!(shows(&shell, "Your sessions"), "the list went too");
    assert_eq!(port.take_requests(), ["account_devices"]);

    click(&mut shell, "Verify");
    drop(port.take_requests());
    send(&mut shell, escape());
    assert_eq!(port.take_requests(), ["account_devices"]);
}

#[test]
fn escape_stops_the_rename_then_the_question_then_closes() {
    let (mut shell, _) = opened(account());
    click(&mut shell, "Rename");
    send(&mut shell, escape());
    assert!(!shows(&shell, "Save"));
    ask_about_the_phone(&mut shell);
    assert!(shows(&shell, "Sign it out"));
    send(&mut shell, escape());
    assert!(!shows(&shell, "Sign it out"));
    assert!(shows(&shell, "Your sessions"));
    send(&mut shell, escape());
    assert!(!shows(&shell, "Your sessions"));
}
