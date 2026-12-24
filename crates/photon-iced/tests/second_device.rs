//! The card that says why a second device in the call is silent (spec 021 B29).

mod support;

use photon_core::{FakeCallCommand, FakeCore, FakePort};
use photon_iced::second_device::{USE_THIS, WHY};
use photon_iced::shell::Shell;
use support::{click, client, room, settle_hides, settle_shows, shell_with_port, shows};

/// In a call that this device joined silent.
fn silent() -> (Shell<FakeCore>, FakePort) {
    let general = room("!general:example.org", "General");
    let (mut shell, port) = shell_with_port(client().with_room(general, Vec::new()));
    support::sign_in(&mut shell);
    click(&mut shell, "General");
    settle_shows(&mut shell, "Voice call");
    click(&mut shell, "Voice call");
    settle_shows(&mut shell, "In the call.");
    click(&mut shell, "Sound");
    settle_shows(&mut shell, "Deafened");
    let calls = shell.core().calls();
    let mut detail = calls.detail().1;
    detail.second_device = true;
    calls.publish_detail(detail);
    settle_shows(&mut shell, WHY);
    (shell, port)
}

#[test]
fn the_card_goes_once_read_and_the_device_stays_silent() {
    let (mut shell, port) = silent();
    click(&mut shell, "OK");
    settle_hides(&mut shell, WHY);
    assert!(shows(&shell, "Deafened"));
    assert!(!port.call_commands().contains(&FakeCallCommand::Deafen { on: false }));
}

#[test]
fn this_device_can_be_heard_after_all() {
    let (mut shell, port) = silent();
    click(&mut shell, USE_THIS);
    settle_hides(&mut shell, WHY);
    assert!(shows(&shell, "Sound"));
    assert!(port.call_commands().contains(&FakeCallCommand::Deafen { on: false }));
}
