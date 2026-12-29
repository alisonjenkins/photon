//! Keyboard shortcuts (spec 017, T045, rows 86 and 87): the core's keymap matched against key
//! presses, each shortcut doing what its button does, and the shortcuts card that Ctrl+/ opens
//! and whose Close button Tab reaches.
#![allow(clippy::expect_used)]

mod support;

use iced::keyboard::key::{Code, NativeCode, Physical};
use iced::keyboard::{Event, Key as IcedKey, Location, Modifiers};
use photon_api::keymap::{Action, Key, KeyChord, KeymapApi, ModifierStyle};
use photon_core::FakeCore;
use photon_iced::cards::CardsMsg;
use photon_iced::shell::{Message, Shell};
use photon_iced::shortcuts::{NOTHING_FOUND, Pressed, ShortcutsMsg, action, chord, key_press};
use support::keyboard::{Key as Press, Keyboard};
use support::{client, room, send, shell, shows};

const GENERAL: &str = "!general:example.org";

const fn pressed(code: Code, modifiers: Modifiers, repeat: bool) -> Event {
    Event::KeyPressed {
        key: IcedKey::Unidentified,
        modified_key: IcedKey::Unidentified,
        physical_key: Physical::Code(code),
        location: Location::Standard,
        modifiers,
        text: None,
        repeat,
    }
}

const fn press(key: Key, modifiers: Modifiers) -> Message {
    Message::Pressed(Pressed { key, modifiers })
}

fn signed_in() -> Shell<FakeCore> {
    let mut shell = shell(client().with_room(room(GENERAL, "General"), Vec::new()));
    support::sign_in(&mut shell);
    send(&mut shell, Message::CoreChanged);
    shell
}

#[test]
fn a_key_press_is_read_by_its_physical_key() {
    assert_eq!(
        key_press(pressed(Code::KeyK, Modifiers::CTRL, false)),
        Some(press(Key::K, Modifiers::CTRL))
    );
    assert_eq!(
        key_press(pressed(Code::Slash, Modifiers::CTRL, false)),
        Some(press(Key::Slash, Modifiers::CTRL))
    );
    assert_eq!(
        key_press(pressed(Code::KeyK, Modifiers::CTRL, true)),
        None,
        "a held key fires once"
    );
    assert_eq!(
        key_press(pressed(Code::CapsLock, Modifiers::empty(), false)),
        None
    );
    let unidentified = Event::KeyPressed {
        key: IcedKey::Unidentified,
        modified_key: IcedKey::Unidentified,
        physical_key: Physical::Unidentified(NativeCode::Unidentified),
        location: Location::Standard,
        modifiers: Modifiers::CTRL,
        text: None,
        repeat: false,
    };
    assert_eq!(key_press(unidentified), None);
}

#[test]
fn every_key_of_the_keymap_has_a_physical_key() {
    // In the order of Key::ALL, one physical key each.
    let codes = [
        Code::KeyA,
        Code::KeyB,
        Code::KeyC,
        Code::KeyD,
        Code::KeyE,
        Code::KeyF,
        Code::KeyG,
        Code::KeyH,
        Code::KeyI,
        Code::KeyJ,
        Code::KeyK,
        Code::KeyL,
        Code::KeyM,
        Code::KeyN,
        Code::KeyO,
        Code::KeyP,
        Code::KeyQ,
        Code::KeyR,
        Code::KeyS,
        Code::KeyT,
        Code::KeyU,
        Code::KeyV,
        Code::KeyW,
        Code::KeyX,
        Code::KeyY,
        Code::KeyZ,
        Code::Digit0,
        Code::Digit1,
        Code::Digit2,
        Code::Digit3,
        Code::Digit4,
        Code::Digit5,
        Code::Digit6,
        Code::Digit7,
        Code::Digit8,
        Code::Digit9,
        Code::ArrowUp,
        Code::ArrowDown,
        Code::ArrowLeft,
        Code::ArrowRight,
        Code::Slash,
        Code::Period,
        Code::Comma,
        Code::Equal,
        Code::Minus,
        Code::Escape,
        Code::Enter,
        Code::Space,
        Code::Tab,
        Code::F11,
    ];
    let keys: Vec<_> = codes
        .into_iter()
        .map(photon_iced::shortcuts::key_of)
        .collect();
    let expected: Vec<_> = Key::ALL.into_iter().map(Some).collect();
    assert_eq!(keys, expected);
}

#[test]
fn a_chord_needs_exactly_its_modifiers_and_ctrl_is_command_on_a_mac() {
    let ctrl_k = Pressed {
        key: Key::K,
        modifiers: Modifiers::CTRL,
    };
    assert_eq!(
        chord(ctrl_k, ModifierStyle::Pc),
        Some(KeyChord::ctrl(Key::K))
    );
    assert_eq!(
        chord(ctrl_k, ModifierStyle::Mac),
        None,
        "Control is not a Mac's command key"
    );
    let command_k = Pressed {
        key: Key::K,
        modifiers: Modifiers::LOGO,
    };
    assert_eq!(
        chord(command_k, ModifierStyle::Mac),
        Some(KeyChord::ctrl(Key::K))
    );
    assert_eq!(chord(command_k, ModifierStyle::Pc), None);
    let all = Pressed {
        key: Key::O,
        modifiers: Modifiers::CTRL | Modifiers::ALT | Modifiers::SHIFT,
    };
    assert_eq!(
        chord(all, ModifierStyle::Pc),
        Some(KeyChord::ctrl(Key::O).with_alt().with_shift())
    );
    let bare = Pressed {
        key: Key::K,
        modifiers: Modifiers::empty(),
    };
    assert_eq!(chord(bare, ModifierStyle::Pc), Some(KeyChord::key(Key::K)));
}

#[test]
fn the_keymap_says_which_action_a_press_fires() {
    let shell = signed_in();
    let keymap = shell.core().keymap().snapshot();
    let pc = keymap.style == ModifierStyle::Pc;
    let primary = if pc { Modifiers::CTRL } else { Modifiers::LOGO };
    let at = |key, modifiers| action(&keymap, Pressed { key, modifiers });

    assert_eq!(at(Key::Slash, primary), Some(Action::ShortcutsHelp));
    assert_eq!(at(Key::Comma, primary), Some(Action::OpenSettings));
    assert_eq!(at(Key::K, primary), Some(Action::QuickSwitcher));
    assert_eq!(
        at(Key::K, primary | Modifiers::SHIFT),
        Some(Action::StartChat),
        "Ctrl+Shift+K is not Ctrl+K"
    );
    assert_eq!(at(Key::K, primary | Modifiers::ALT), None);
}

#[test]
fn ctrl_slash_opens_the_card_with_every_section_and_escape_closes_it() {
    let mut shell = signed_in();
    let primary = primary(&shell);
    assert!(!shows(&shell, "Keyboard shortcuts"));

    send(&mut shell, press(Key::Slash, primary));

    assert!(shows(&shell, "Keyboard shortcuts"), "the card is open");
    let keymap = shell.core().keymap().snapshot();
    for section in keymap.help.iter() {
        assert!(
            shows(&shell, section.title),
            "no {:?} section",
            section.title
        );
    }
    let settings = keymap
        .label(Action::OpenSettings)
        .expect("settings is bound");
    assert!(shows(&shell, settings), "the card lists {settings}");
    assert!(shows(&shell, "Find a room"));
    let help = keymap
        .label(Action::ShortcutsHelp)
        .expect("the card is bound");
    assert!(
        shows(&shell, &format!("{help} or Esc closes this card.")),
        "the card says how it closes"
    );

    send(&mut shell, Message::Cards(CardsMsg::Dismiss));
    assert!(
        !shows(&shell, "Keyboard shortcuts"),
        "Escape closes the card"
    );
}

#[test]
fn the_card_opens_before_signing_in_too_and_its_chord_closes_it() {
    let mut shell = shell(client());
    let primary = primary(&shell);
    send(&mut shell, press(Key::Slash, primary));
    assert!(shows(&shell, "Keyboard shortcuts"));

    send(&mut shell, press(Key::Slash, primary));
    assert!(!shows(&shell, "Keyboard shortcuts"));
}

#[test]
fn the_close_button_is_reached_with_tab_and_closes_the_card() {
    let mut shell = signed_in();
    send(&mut shell, Message::Shortcuts(ShortcutsMsg::Toggle));
    let mut keys = Keyboard::new();

    // The search field comes first.
    let _ = keys.press(shell.view(), Press::Tab);
    let _ = keys.press(shell.view(), Press::Tab);
    let sent = keys.press(shell.view(), Press::Enter);

    assert_eq!(sent, [Message::Shortcuts(ShortcutsMsg::Toggle)]);
    for message in sent {
        send(&mut shell, message);
    }
    assert!(!shows(&shell, "Keyboard shortcuts"));
}

#[test]
fn typing_on_the_card_finds_shortcuts_and_opening_it_again_starts_over() {
    let mut shell = signed_in();
    let toggle = || Message::Shortcuts(ShortcutsMsg::Toggle);
    let search = |typed: &str| Message::Shortcuts(ShortcutsMsg::Search(typed.to_owned()));
    send(&mut shell, toggle());
    assert!(shows(&shell, "Mute or unmute") && shows(&shell, "Find a room"));

    send(&mut shell, search("mute"));
    assert!(shows(&shell, "Mute or unmute"));
    assert!(!shows(&shell, "Find a room") && !shows(&shell, "Navigation"));

    send(&mut shell, search("mute zebra"));
    assert!(shows(&shell, NOTHING_FOUND));

    send(&mut shell, toggle());
    send(&mut shell, toggle());
    assert!(shows(&shell, "Find a room"), "the old search is still there");
}

/// Whether resting the pointer on the button labelled `label` shows `keys`: alone, or after the
/// name of a button that has only an icon.
fn hover_shows(shell: &Shell<FakeCore>, label: &str, keys: &str) -> bool {
    use iced::mouse;
    let mut ui = iced_test::simulator(shell.view());
    let words = ui.find(label).map(|words| words.bounds().center());
    let position = words
        .ok()
        .or_else(|| support::named_button(shell.view(), label))
        .expect("the button");
    ui.point_at(position);
    let _ = ui.simulate([iced::Event::Mouse(mouse::Event::CursorMoved { position })]);
    ui.find(keys).is_ok() || ui.find(format!("{label} ({keys})").as_str()).is_ok()
}

#[test]
fn a_button_with_a_shortcut_shows_its_keys_on_hover() {
    let mut shell = signed_in();
    support::click(&mut shell, "General");
    send(&mut shell, Message::CoreChanged);
    for (button, action) in [
        ("Settings", Action::OpenSettings),
        ("Search", Action::SearchMessages),
    ] {
        let keymap = shell.core().keymap().snapshot();
        let keys = keymap.label(action).expect("it is bound").to_owned();
        assert!(!shows(&shell, &keys), "{keys} shows without a pointer");
        assert!(hover_shows(&shell, button, &keys), "{button} hides {keys}");
    }

    shell
        .core()
        .rebind(Action::OpenSettings, Some(KeyChord::ctrl(Key::J)))
        .expect("Ctrl+J is free");
    send(&mut shell, Message::CoreChanged);
    let keymap = shell.core().keymap().snapshot();
    let keys = keymap.label(Action::OpenSettings).expect("it is bound");
    assert!(hover_shows(&shell, "Settings", keys), "the tip is out of date");
}

#[test]
fn the_menu_that_makes_rooms_has_the_keys_beside_its_lines() {
    let mut shell = signed_in();
    support::click(&mut shell, "Add or find a room");
    let keymap = shell.core().keymap().snapshot();
    for action in [Action::CreateRoom, Action::StartChat] {
        assert!(shows(&shell, keymap.label(action).expect("it is bound")), "{action:?}");
    }
}

#[test]
fn a_shortcut_does_what_its_button_does() {
    let mut shell = signed_in();
    let primary = primary(&shell);
    assert!(!shows(&shell, "Close settings"));

    send(&mut shell, press(Key::Comma, primary));
    assert!(shows(&shell, "Close settings"), "Ctrl+, opens settings");

    send(&mut shell, Message::Cards(CardsMsg::Dismiss));
    send(&mut shell, press(Key::N, primary | Modifiers::SHIFT));
    assert!(
        shows(&shell, "Create a room"),
        "Ctrl+Shift+N opens the create-room dialog"
    );
}

#[test]
fn the_room_list_shortcut_follows_the_keymap() {
    let mut shell = signed_in();
    let primary = primary(&shell);
    send(
        &mut shell,
        Message::Panels(photon_iced::panels::PanelMsg::Resized(iced::Size::new(
            1280.0, 800.0,
        ))),
    );
    support::click(&mut shell, "General");
    send(&mut shell, Message::CoreChanged);
    assert!(shows(&shell, "Hide rooms"));

    send(&mut shell, press(Key::B, primary | Modifiers::SHIFT));
    assert!(
        shows(&shell, "Show rooms"),
        "Ctrl+Shift+B hides the room list"
    );

    shell
        .core()
        .rebind(Action::ToggleRoomList, Some(KeyChord::ctrl(Key::J)))
        .expect("Ctrl+J is free");
    send(&mut shell, Message::CoreChanged);
    send(&mut shell, press(Key::B, primary | Modifiers::SHIFT));
    assert!(shows(&shell, "Show rooms"), "the old chord still toggles");
    send(&mut shell, press(Key::J, primary));
    assert!(shows(&shell, "Hide rooms"), "the new chord does not toggle");
}

#[test]
fn shortcuts_wait_while_a_card_is_open_or_nobody_is_signed_in() {
    let mut shell = shell(client());
    let primary = primary(&shell);
    send(&mut shell, press(Key::Comma, primary));
    assert!(
        !shows(&shell, "Close settings"),
        "signed out: nothing to set"
    );

    let mut shell = signed_in();
    send(
        &mut shell,
        Message::Dialog(photon_iced::dialogs::DialogMsg::OpenStartDm),
    );
    send(&mut shell, press(Key::Comma, primary));
    // The dialog is on top either way; once it closes, nothing opened behind it.
    send(&mut shell, Message::Cards(CardsMsg::Dismiss));
    assert!(
        !shows(&shell, "Close settings"),
        "settings does not open over another card"
    );
}

/// What the shell's subscriptions send for `event`, the window's own key press. The core's
/// wake stream never ends, so each stream is read only while it answers at once.
fn subscribed(shell: &Shell<FakeCore>, event: Event) -> Vec<Message> {
    use iced::advanced::subscription::{self, into_recipes};
    use iced::futures::{FutureExt as _, StreamExt as _, stream};
    let interaction = subscription::Event::Interaction {
        window: iced::window::Id::unique(),
        event: iced::Event::Keyboard(event),
        status: iced::event::Status::Ignored,
    };
    let mut messages = Vec::new();
    for recipe in into_recipes(shell.subscription()) {
        let mut output = recipe.stream(stream::iter([interaction.clone()]).boxed());
        while let Some(Some(message)) = output.next().now_or_never() {
            messages.push(message);
        }
    }
    messages
}

#[test]
fn the_window_listens_for_shortcut_keys() {
    let shell = signed_in();
    let primary = primary(&shell);

    let messages = subscribed(&shell, pressed(Code::Slash, primary, false));

    assert!(
        messages.contains(&press(Key::Slash, primary)),
        "the key press never reached the shell: {messages:?}"
    );
}

#[test]
fn a_rebind_in_the_core_moves_the_shortcut() {
    let mut shell = signed_in();
    let primary = primary(&shell);
    shell
        .core()
        .rebind(Action::ShortcutsHelp, Some(KeyChord::ctrl(Key::H)))
        .expect("Ctrl+H is free");
    send(&mut shell, Message::CoreChanged);

    send(&mut shell, press(Key::Slash, primary));
    assert!(
        !shows(&shell, "Keyboard shortcuts"),
        "the old chord is gone"
    );
    send(&mut shell, press(Key::H, primary));
    assert!(shows(&shell, "Keyboard shortcuts"));
}

fn primary(shell: &Shell<FakeCore>) -> Modifiers {
    if shell.core().keymap().snapshot().style == ModifierStyle::Pc {
        Modifiers::CTRL
    } else {
        Modifiers::LOGO
    }
}
