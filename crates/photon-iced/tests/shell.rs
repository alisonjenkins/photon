//! The app shell over the real core and its in-memory back-end, drawn without a window.

use std::sync::Arc;

use elementium_client::fake::FakeClient;
use iced_test::simulator;
use photon_core::{Core, FakeCore, FakePort};
use photon_iced::shell::Shell;

fn shell() -> Shell<FakeCore> {
    let (core, _signed_out) = Core::new(FakePort::new(FakeClient::new()));
    Shell::new(Arc::new(core))
}

#[test]
fn the_window_names_each_area_this_gui_has_not_built() {
    let shell = shell();
    let mut ui = simulator(shell.view());

    for line in [
        "Sign in: this GUI has not built this area yet",
        "Call: this GUI has not built this area yet",
        "Keymap: this GUI has not built this area yet",
    ] {
        assert!(ui.find(line).is_ok(), "the window does not show {line:?}");
    }
}
