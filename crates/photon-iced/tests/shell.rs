//! The app shell over the real core and its in-memory back-end, drawn without a window.

use std::sync::Arc;

use elementium_client::fake::FakeClient;
use iced_test::simulator;
use photon_core::{Core, FakeCore, FakePort};
use photon_iced::shell::Shell;

fn shell() -> Shell<FakeCore> {
    let (core, signed_out) = Core::new(FakePort::new(FakeClient::new()));
    Shell::new(Arc::new(core), signed_out)
}

#[test]
fn the_window_names_each_area_this_gui_has_not_built() {
    let shell = shell();
    let mut ui = simulator(shell.view());

    for line in [
        "Screen share: this GUI has not built this area yet",
        "Keymap: this GUI has not built this area yet",
    ] {
        assert!(ui.find(line).is_ok(), "the window does not show {line:?}");
    }
}

#[test]
fn quit_asks_iced_to_close_the_window() {
    let mut shell = shell();

    let task = shell.update(photon_iced::shell::Message::Quit);

    assert!(task.units() > 0, "quitting must hand iced the exit task");
}

#[test]
fn closing_the_main_window_ends_the_app() {
    let mut shell = shell();

    let task = shell.update(photon_iced::shell::Message::CloseRequested(
        iced::window::Id::unique(),
    ));

    assert!(task.units() > 0, "the main window's close must exit");
}

#[test]
fn a_core_change_needs_no_follow_up_task() {
    let mut shell = shell();

    let task = shell.update(photon_iced::shell::Message::CoreChanged);

    assert_eq!(task.units(), 0, "a refresh finishes inside update");
}

const fn key_pressed(
    named: iced::keyboard::key::Named,
    modifiers: iced::keyboard::Modifiers,
) -> iced::keyboard::Event {
    iced::keyboard::Event::KeyPressed {
        key: iced::keyboard::Key::Named(named),
        modified_key: iced::keyboard::Key::Named(named),
        physical_key: iced::keyboard::key::Physical::Unidentified(
            iced::keyboard::key::NativeCode::Unidentified,
        ),
        location: iced::keyboard::Location::Standard,
        modifiers,
        text: None,
        repeat: false,
    }
}

#[test]
fn tab_moves_focus_to_the_next_field() {
    use iced::keyboard::{Modifiers, key::Named};
    use photon_iced::shell::{Message, tab_key};

    let message = tab_key(key_pressed(Named::Tab, Modifiers::empty()));

    assert_eq!(message, Some(Message::FocusNext));
}

#[test]
fn shift_tab_moves_focus_to_the_previous_field() {
    use iced::keyboard::{Modifiers, key::Named};
    use photon_iced::shell::{Message, tab_key};

    let message = tab_key(key_pressed(Named::Tab, Modifiers::SHIFT));

    assert_eq!(message, Some(Message::FocusPrevious));
}

#[test]
fn other_keys_do_not_move_focus() {
    use iced::keyboard::{Modifiers, key::Named};
    use photon_iced::shell::tab_key;

    assert_eq!(tab_key(key_pressed(Named::Enter, Modifiers::empty())), None);
    assert_eq!(tab_key(key_pressed(Named::Tab, Modifiers::CTRL)), None);
}

#[test]
fn a_focus_message_hands_iced_the_focus_operation() {
    use photon_iced::shell::Message;
    let mut shell = shell();

    for message in [Message::FocusNext, Message::FocusPrevious] {
        let task = shell.update(message.clone());

        assert!(task.units() > 0, "{message:?} must hand iced a focus task");
    }
}
