//! Refusing every invite from the privacy settings of the iced window (spec 021 S9), over the
//! real core and its in-memory back-end.
#![allow(clippy::panic)]

mod support;

use photon_api::settings::{Control, Edit, SettingsApi};
use photon_client::fake::{FakeClient, Operation};
use photon_core::FakeCore;
use photon_iced::settings::SettingsMsg;
use photon_iced::shell::{Message, Shell};
use support::{client, send, shell};

fn signed_in(client: FakeClient) -> Shell<FakeCore> {
    let mut shell = shell(client);
    support::sign_in(&mut shell);
    shell
}

/// The switch's control and the line under it.
fn switch(shell: &mut Shell<FakeCore>) -> (Control, String) {
    let settings = shell.core().settings().snapshot();
    let page = settings.pages.iter().find(|page| page.info.id == "privacy");
    let rows = page.map(|page| page.rows.as_slice()).unwrap_or_default();
    let row = rows.iter().find(|row| row.id == "block-invites");
    let row = row.unwrap_or_else(|| panic!("the privacy page has no switch"));
    (row.control.clone(), row.hint.clone().unwrap_or_default())
}

fn flip(shell: &mut Shell<FakeCore>, on: bool) {
    let edit = SettingsMsg::Edit {
        page: "privacy",
        row: "block-invites",
        edit: Edit::Toggle(on),
    };
    send(shell, Message::Settings(edit));
}

#[test]
fn the_switch_refuses_invites_and_takes_them_again() {
    let mut shell = signed_in(client());
    assert_eq!(switch(&mut shell).0, Control::Toggle(false));
    for on in [true, false] {
        flip(&mut shell, on);
        assert_eq!(switch(&mut shell).0, Control::Toggle(on));
    }
}

#[test]
fn a_refused_change_puts_the_switch_back_and_says_why() {
    let client = client();
    let server = client.clone();
    let mut shell = signed_in(client);
    server.fail_next(Operation::BlockInvites, "no");
    flip(&mut shell, true);
    let (control, hint) = switch(&mut shell);
    assert_eq!(control, Control::Toggle(false));
    assert!(hint.starts_with("Changing who may invite you failed"), "{hint}");
}

#[test]
fn a_change_from_another_device_shows_as_the_settings_open() {
    let client = client();
    let server = client.clone();
    let mut shell = signed_in(client);
    drop(server.with_invites_blocked(Some(true)));
    send(&mut shell, Message::Settings(SettingsMsg::Toggle));
    assert_eq!(switch(&mut shell).0, Control::Toggle(true));
}

#[test]
fn a_homeserver_that_cannot_refuse_invites_has_no_switch() {
    let mut shell = signed_in(client().with_invites_blocked(None));
    let (control, _) = switch(&mut shell);
    assert_eq!(
        control,
        Control::Value("Not offered by your homeserver".to_owned())
    );
}
