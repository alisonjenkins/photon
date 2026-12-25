//! The lock on the window: what it covers, what still works behind it, and its card.
#![allow(clippy::expect_used, clippy::panic)]

mod support;

use std::sync::Arc;

use iced::keyboard::Modifiers;
use iced::widget::text_editor::Action;
use iced::widget::text_editor::Edit;
use iced::window;
use photon_api::RoomId;
use photon_api::app_lock::AppLockApi;
use photon_api::app_lock::AppLockVm;
use photon_api::app_lock::PinChange;
use photon_api::keymap::Key;
use photon_api::scheduled::SendAt;
use photon_api::session::Password;
use photon_api::settings;
use photon_api::settings::SettingsApi as _;
use photon_client::fake::FakeClient;
use photon_core::FakeCore;
use photon_iced::app_lock::AppLockArea;
use photon_iced::app_lock::AppLockMsg;
use photon_iced::app_lock::FORGOT;
use photon_iced::app_lock::PinField;
use photon_iced::app_lock::TITLE;
use photon_iced::app_lock::UNLOCK;
use photon_iced::asked::Ask;
use photon_iced::asked::Asks;
use photon_iced::composer::ComposerMsg;
use photon_iced::send_later::SEND_LATER;
use photon_iced::send_later::SendLaterMsg;
use photon_iced::settings::SettingsMsg;
use photon_iced::shell::Handoff;
use photon_iced::shell::Message;
use photon_iced::shell::Shell;
use photon_iced::shortcuts::Pressed;
use photon_platform::fake::FakeSecretStore;
use support::click;
use support::client;
use support::message_from_bob;
use support::room;
use support::send;
use support::settle_shows;
use support::shell;
use support::shows;
use support::sign_in;

const PIN: &str = "2468";
const ROOM: &str = "!den:example.org";
const NOON: u64 = 1_782_907_200_000;

fn type_pin(shell: &mut Shell<FakeCore>, field: PinField, pin: &str) {
    let typed = Handoff::new(Password::new(pin.to_owned()));
    send(shell, Message::AppLock(AppLockMsg::Typed(field, typed)));
}

const fn privacy(row: &'static str, action: &'static str) -> Message {
    Message::Settings(SettingsMsg::Edit {
        page: "privacy",
        row,
        edit: settings::Edit::Action(action),
    })
}

fn press(shell: &mut Shell<FakeCore>, key: Key, modifiers: Modifiers) {
    send(shell, Message::Pressed(Pressed { key, modifiers }));
}

fn unlock(shell: &mut Shell<FakeCore>) {
    type_pin(shell, PinField::Unlock, PIN);
    click(shell, UNLOCK);
}

fn den() -> FakeClient {
    client().with_room(
        room(ROOM, "Den"),
        vec![message_from_bob("$m", "a secret of ours")],
    )
}

fn open_room(shell: &mut Shell<FakeCore>) -> Option<String> {
    shell.gui().open_room_id().map(ToString::to_string)
}

/// A signed-in shell that can lock but has no PIN yet.
fn signed_in(client: FakeClient) -> Shell<FakeCore> {
    let mut shell = shell(client);
    shell
        .core()
        .use_lock_store(Arc::new(FakeSecretStore::default()));
    sign_in(&mut shell);
    shell
}

/// [`signed_in`], with [`PIN`] set through the card.
fn with_pin(client: FakeClient) -> Shell<FakeCore> {
    let mut shell = signed_in(client);
    send(&mut shell, privacy("pin", "set-pin"));
    type_pin(&mut shell, PinField::New, PIN);
    type_pin(&mut shell, PinField::Repeat, PIN);
    click(&mut shell, "Set PIN");
    assert!(shell.core().app_lock().snapshot().on, "no PIN was set");
    shell
}

#[test]
fn the_card_sets_a_pin_and_says_what_is_wrong_with_one() {
    let mut shell = signed_in(client());
    send(&mut shell, privacy("pin", "set-pin"));
    assert!(shows(&shell, "Set a PIN"));

    type_pin(&mut shell, PinField::New, PIN);
    type_pin(&mut shell, PinField::Repeat, "2469");
    click(&mut shell, "Set PIN");
    assert!(shows(&shell, "The two PINs are not the same."));

    type_pin(&mut shell, PinField::Repeat, PIN);
    click(&mut shell, "Set PIN");
    assert!(!shows(&shell, "Set a PIN"));
    assert!(shell.core().app_lock().snapshot().on);
}

#[test]
fn the_privacy_page_offers_the_lock_beside_its_other_rows() {
    let mut shell = signed_in(client());
    send(&mut shell, Message::Settings(SettingsMsg::Toggle));

    let settings = shell.core().settings().snapshot();
    let page = settings.pages.iter().find(|page| page.info.id == "privacy");
    let rows: Vec<_> = page.expect("the page").rows.iter().map(|row| row.id).collect();
    assert!(rows.contains(&"pin"), "{rows:?}");
    assert!(rows.contains(&"show-media"), "{rows:?}");
}

#[test]
fn the_field_takes_the_keyboard_once_the_lock_covers_the_window() {
    let mut area = AppLockArea::default();
    area.show(Arc::new(AppLockVm {
        on: true,
        locked: true,
        ..AppLockVm::default()
    }));

    // At a start Photon is locked before the account is back, with nothing to type into yet.
    assert_eq!(area.take_focus(false), None);
    assert_eq!(area.take_focus(true), Some(PinField::Unlock));
    assert_eq!(area.take_focus(true), None);
}

#[test]
fn escape_closes_the_card() {
    let mut shell = signed_in(client());
    send(
        &mut shell,
        Message::AppLock(AppLockMsg::Ask(PinChange::Set)),
    );

    send(&mut shell, Message::Escape(window::Id::unique()));

    assert_eq!(shell.core().app_lock().snapshot().card, None);
}

#[test]
fn a_locked_window_shows_nothing_of_the_account_and_the_pin_brings_it_back() {
    let mut shell = with_pin(den());
    assert!(shows(&shell, "Den"));

    press(&mut shell, Key::L, Modifiers::CTRL | Modifiers::SHIFT);
    assert!(shows(&shell, TITLE));
    assert!(!shows(&shell, "Den"));

    type_pin(&mut shell, PinField::Unlock, "1357");
    click(&mut shell, UNLOCK);
    assert!(shows(&shell, "That PIN is wrong."));
    assert!(!shows(&shell, "Den"));

    type_pin(&mut shell, PinField::Unlock, PIN);
    click(&mut shell, UNLOCK);
    assert!(!shows(&shell, TITLE));
    assert!(shows(&shell, "Den"));
}

#[test]
fn a_link_from_another_app_waits_until_photon_is_unlocked() {
    let asks = Asks::default();
    let two = den().with_room(room("!attic:example.org", "Attic"), Vec::new());
    let mut shell = with_pin(two).with_asks(asks.clone());
    let before = open_room(&mut shell);
    assert_ne!(before.as_deref(), Some(ROOM));
    press(&mut shell, Key::L, Modifiers::CTRL | Modifiers::SHIFT);

    asks.ask(Ask::Open("matrix:roomid/den:example.org".to_owned()));
    send(&mut shell, Message::CoreChanged);
    assert_eq!(open_room(&mut shell), before);

    type_pin(&mut shell, PinField::Unlock, PIN);
    click(&mut shell, UNLOCK);
    send(&mut shell, Message::CoreChanged);
    assert_eq!(open_room(&mut shell).as_deref(), Some(ROOM));
}

#[test]
fn a_window_popped_out_is_covered_too() {
    let mut shell = with_pin(den());
    send(&mut shell, Message::AppLock(AppLockMsg::Lock));

    let id = window::Id::unique();
    let mut ui = iced_test::simulator(shell.view_of(id));
    assert!(ui.find(TITLE).is_ok());
    drop(ui);
    assert_eq!(shell.title(id), "Photon (iced)");
}

#[test]
fn the_small_call_window_is_covered_too() {
    let mut shell = with_pin(den());
    click(&mut shell, "Den");
    settle_shows(&mut shell, "Video call");
    click(&mut shell, "Video call");
    settle_shows(&mut shell, "In the call.");
    let _ = shell.gui().call_area().toggle_call_window();
    let id = shell.gui().call_area().windows().call();
    let id = id.expect("the window is open");
    let covered = |shell: &Shell<FakeCore>| {
        iced_test::simulator(shell.view_of(id)).find(TITLE).is_ok()
    };
    assert!(!covered(&shell));

    send(&mut shell, Message::AppLock(AppLockMsg::Lock));
    let area = shell.gui().call_area();
    assert_eq!(area.windows().call(), Some(id), "the call goes on");
    assert!(covered(&shell));
}

/// How many things the shell listens to.
fn listens_to(shell: &Shell<FakeCore>) -> usize {
    iced::advanced::subscription::into_recipes(shell.subscription()).len()
}

#[test]
fn a_message_to_be_sent_later_still_goes_at_its_time_behind_the_lock() {
    let mut shell = with_pin(den());
    shell.core().set_wall_clock(|| NOON);
    send(&mut shell, Message::OpenRoom(RoomId::new(ROOM)));
    send(&mut shell, Message::CoreChanged);
    let edit = Action::Edit(Edit::Insert('x'));
    send(&mut shell, Message::Composer(ComposerMsg::Edit(edit)));
    // The draft is still to be kept, both now and once it is put aside.
    send(&mut shell, Message::AppLock(AppLockMsg::Lock));
    let without = listens_to(&shell);
    unlock(&mut shell);

    click(&mut shell, SEND_LATER);
    let later = SendLaterMsg::Pick(SendAt::At(NOON.saturating_add(60 * 60 * 1000)));
    send(&mut shell, Message::SendLater(later));
    send(&mut shell, Message::AppLock(AppLockMsg::Lock));
    assert!(shell.is_covered());
    assert_eq!(listens_to(&shell), without.saturating_add(1));
}

#[test]
fn shortcuts_do_nothing_behind_the_lock() {
    let mut shell = with_pin(den());
    send(&mut shell, Message::AppLock(AppLockMsg::Lock));

    press(&mut shell, Key::K, Modifiers::CTRL);
    press(&mut shell, Key::Slash, Modifiers::CTRL);
    press(
        &mut shell,
        Key::O,
        Modifiers::CTRL | Modifiers::SHIFT | Modifiers::ALT,
    );

    assert!(!shell.gui().has_card(), "a card opened behind the lock");
}

#[test]
fn a_forgotten_pin_is_answered_by_signing_out() {
    let mut shell = with_pin(den());
    send(&mut shell, Message::AppLock(AppLockMsg::Lock));

    click(&mut shell, FORGOT);
    send(&mut shell, Message::Escape(window::Id::unique()));
    assert!(shows(&shell, TITLE), "Escape goes back to the lock");

    click(&mut shell, FORGOT);
    click(&mut shell, "Sign out");
    assert!(!shows(&shell, TITLE));
    assert!(shows(&shell, "Sign in"));
    assert!(!shell.core().app_lock().snapshot().on);
}

#[test]
fn a_forgotten_pin_does_not_open_another_account() {
    let mut shell = with_pin(den().with_other_account("@work:example.org"));
    send(&mut shell, Message::AppLock(AppLockMsg::Lock));

    click(&mut shell, FORGOT);
    click(&mut shell, "Sign out");
    click(&mut shell, "Use @work:example.org");

    assert!(shell.is_covered(), "signing out took the other account's lock");
    click(&mut shell, FORGOT);
    click(&mut shell, "Sign out");
    support::sign_in(&mut shell);
    assert!(!shell.is_covered(), "the lock outlived the last account");
}

#[test]
fn locking_without_a_pin_says_where_to_set_one() {
    let mut shell = signed_in(client());

    press(&mut shell, Key::L, Modifiers::CTRL | Modifiers::SHIFT);

    assert!(!shell.is_covered());
    assert!(shows(&shell, "Set a PIN first: Settings, Privacy."));
}
