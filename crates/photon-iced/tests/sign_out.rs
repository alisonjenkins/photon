//! The sign-out card (spec 017, T046, row 84): it asks first, warns when this device holds the
//! only keys to its encrypted history, leaves a held call before signing out, and gives the
//! sign-in form back once the account is gone.
#![allow(clippy::expect_used)]

mod support;

use std::time::{Duration, Instant};

use elementium_client::CallMember;
use iced::keyboard::Modifiers;
use photon_api::keymap::Key;
use photon_api::session::SessionApi;
use photon_core::{FakeCallCommand, FakeCore};
use photon_iced::cards::CardsMsg;
use photon_iced::shell::{Message, Shell};
use photon_iced::shortcuts::Pressed;
use photon_iced::sign_out::{HISTORY_WARNING, SignOutMsg};
use support::keyboard::{Key as Press, Keyboard};
use support::{click, client, room, send, shell, shell_with_port, shows};

const GENERAL: &str = "!general:example.org";
const TITLE: &str = "Sign out of @alice:example.org?";

const fn press(key: Key, modifiers: Modifiers) -> Message {
    Message::Pressed(Pressed { key, modifiers })
}

/// Ctrl+Alt+Shift+O, the sign-out shortcut on Linux and Windows.
fn sign_out_shortcut() -> Message {
    press(Key::O, Modifiers::CTRL | Modifiers::ALT | Modifiers::SHIFT)
}

fn signed_in() -> Shell<FakeCore> {
    let mut shell = shell(client().with_room(room(GENERAL, "General"), Vec::new()));
    support::sign_in(&mut shell);
    send(&mut shell, Message::CoreChanged);
    shell
}

fn signed_out(shell: &Shell<FakeCore>) -> bool {
    shows(shell, "Sign in") && !shows(shell, TITLE)
}

#[test]
fn the_shortcut_opens_the_card_and_escape_keeps_the_session() {
    let mut shell = signed_in();

    send(&mut shell, sign_out_shortcut());
    assert!(shows(&shell, TITLE), "the shortcut did not open the card");
    assert!(shows(&shell, "Enter signs out, Escape cancels."));
    assert!(
        shows(&shell, HISTORY_WARNING),
        "with no recovery set up, the card warns that history is lost"
    );

    send(&mut shell, Message::Cards(CardsMsg::Dismiss));
    assert!(!shows(&shell, TITLE), "Escape did not close the card");
    assert!(shows(&shell, "General"), "Escape signed out");
}

#[test]
fn the_shortcut_again_closes_the_card() {
    let mut shell = signed_in();
    send(&mut shell, sign_out_shortcut());
    assert!(shows(&shell, TITLE));

    send(&mut shell, sign_out_shortcut());

    assert!(!shows(&shell, TITLE));
    assert!(shows(&shell, "General"));
}

#[test]
fn cancel_keeps_the_session() {
    let mut shell = signed_in();
    send(&mut shell, sign_out_shortcut());

    click(&mut shell, "Cancel");

    assert!(!shows(&shell, TITLE));
    assert!(shows(&shell, "General"));
}

#[test]
fn sign_out_gives_the_sign_in_form_back() {
    let mut shell = signed_in();
    send(&mut shell, sign_out_shortcut());

    click(&mut shell, "Sign out");

    assert!(signed_out(&shell), "still signed in after saying yes");
    assert!(!shows(&shell, "General"), "the rooms outlived the account");
}

#[test]
fn enter_on_the_card_signs_out() {
    let mut shell = signed_in();
    send(&mut shell, sign_out_shortcut());

    send(&mut shell, press(Key::Enter, Modifiers::empty()));

    assert!(signed_out(&shell), "Enter did not sign out");
}

#[test]
fn enter_with_no_card_open_signs_nobody_out() {
    let mut shell = signed_in();

    send(&mut shell, press(Key::Enter, Modifiers::empty()));

    assert!(shows(&shell, "General"));
    assert!(!shows(&shell, "Sign in"));
}

#[test]
fn the_shortcut_does_nothing_while_signed_out() {
    let mut shell = shell(client());

    send(&mut shell, sign_out_shortcut());

    assert!(!shows(&shell, "Sign out?"));
    assert!(!shows(&shell, TITLE));
}

#[test]
fn the_shortcut_does_not_open_the_card_over_another_card() {
    let mut shell = signed_in();
    send(
        &mut shell,
        Message::Settings(photon_iced::settings::SettingsMsg::Toggle),
    );

    send(&mut shell, sign_out_shortcut());

    assert!(!shows(&shell, TITLE));
}

#[test]
fn a_deadline_while_asking_starts_nothing() {
    let mut shell = signed_in();
    send(&mut shell, sign_out_shortcut());

    send(&mut shell, Message::SignOut(SignOutMsg::Deadline));

    assert!(shows(&shell, TITLE), "the card should still be asking");
    assert!(
        shows(&shell, "Enter signs out, Escape cancels."),
        "the deadline moved the card on"
    );
}

#[test]
fn tab_reaches_both_buttons_and_enter_on_cancel_keeps_the_session() {
    let mut shell = signed_in();
    send(&mut shell, sign_out_shortcut());
    let mut keys = Keyboard::new();

    // Only the card takes focus: Sign out first, then Cancel.
    let _ = keys.press(shell.view(), Press::Tab);
    let _ = keys.press(shell.view(), Press::Tab);
    for message in keys.press(shell.view(), Press::Enter) {
        send(&mut shell, message);
    }

    assert!(
        !shows(&shell, TITLE),
        "Enter on Cancel did not close the card"
    );
    assert!(shows(&shell, "General"), "Enter on Cancel signed out");
}

/// A shell signed in and joined to the call in General, and the port the call task reports to.
fn in_a_call() -> (Shell<FakeCore>, photon_core::FakePort) {
    let busy = elementium_client::RoomSummary {
        call: vec![CallMember {
            user_id: "@bob:example.org".to_owned(),
            display_name: Some("Bob".to_owned()),
            avatar: None,
        }],
        ..room(GENERAL, "General")
    };
    let (mut shell, port) = shell_with_port(client().with_room(busy, Vec::new()));
    support::sign_in(&mut shell);
    click(&mut shell, "General");
    send(&mut shell, Message::CoreChanged);
    click(&mut shell, "Join call");
    send(&mut shell, Message::CoreChanged);
    assert!(shows(&shell, "In the call."));
    (shell, port)
}

#[test]
fn in_a_call_the_call_is_left_before_signing_out() {
    let (mut shell, port) = in_a_call();

    send(&mut shell, sign_out_shortcut());
    click(&mut shell, "Sign out");

    // The call task answers on its own runtime; the core's wake reaches the shell after.
    let deadline = Instant::now() + Duration::from_secs(10);
    while !signed_out(&shell) && Instant::now() < deadline {
        std::thread::sleep(Duration::from_millis(20));
        send(&mut shell, Message::CoreChanged);
    }
    assert_eq!(port.call_commands().last(), Some(&FakeCallCommand::Leave));
    assert!(signed_out(&shell), "the sign-out never finished");
}

#[test]
fn the_card_closes_once_the_account_is_gone() {
    let mut shell = signed_in();
    send(&mut shell, sign_out_shortcut());
    click(&mut shell, "Sign out");

    assert!(signed_out(&shell));
    assert_eq!(
        *SessionApi::sign_out_card(shell.core().as_ref()).snapshot(),
        None
    );
}

#[test]
fn only_a_bare_enter_says_yes() {
    let mut shell = signed_in();
    send(&mut shell, sign_out_shortcut());

    send(&mut shell, press(Key::A, Modifiers::empty()));
    send(&mut shell, press(Key::Enter, Modifiers::SHIFT));

    assert!(shows(&shell, TITLE), "another key moved the card on");
    assert!(!shows(&shell, "Sign in"));
}

#[test]
fn enter_under_the_shortcuts_card_signs_nobody_out() {
    let mut shell = signed_in();
    send(&mut shell, sign_out_shortcut());
    send(&mut shell, press(Key::Slash, Modifiers::CTRL));
    assert!(shows(&shell, "Keyboard shortcuts"));

    send(&mut shell, press(Key::Enter, Modifiers::empty()));
    send(&mut shell, Message::Cards(CardsMsg::Dismiss));

    assert!(
        shows(&shell, TITLE),
        "Enter reached the card under the shortcuts"
    );
}
