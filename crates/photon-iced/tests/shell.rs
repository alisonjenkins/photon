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
        "Composer: this GUI has not built this area yet",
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
fn a_core_change_needs_no_follow_up_task() {
    let mut shell = shell();

    let task = shell.update(photon_iced::shell::Message::CoreChanged);

    assert_eq!(task.units(), 0, "a refresh finishes inside update");
}
