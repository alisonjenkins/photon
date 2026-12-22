//! The check before a call over fake devices: the card, its controls and the join after it.

mod support;

use std::sync::Arc;

use photon_core::device_check::CheckDevices;
use photon_core::{FakeCallCommand, FakePort};
use photon_iced::cards::CardsMsg;
use photon_iced::shell::{Message, Shell};
use photon_platform::fake::{FakeAudioDevices, FakeCallEncoders, FakeCamera};
use support::{click, client, room, send, shell_with_port, shows};

const GENERAL: &str = "!general:example.org";
const TITLE: &str = "Check your camera and microphone";

/// "Join call" was pressed in a room, with devices to check.
fn asked_to_join() -> (Shell<photon_core::FakeCore>, FakePort) {
    let (mut shell, port) =
        shell_with_port(client().with_room(room(GENERAL, "General"), Vec::new()));
    shell.core().device_checks().use_devices(CheckDevices {
        audio: Arc::new(FakeAudioDevices::default()),
        camera: Arc::new(FakeCamera::default()),
        encoders: Arc::new(FakeCallEncoders::new()),
    });
    support::sign_in(&mut shell);
    click(&mut shell, "General");
    click(&mut shell, "Join call");
    send(&mut shell, Message::CoreChanged);
    (shell, port)
}

fn joined(port: &FakePort) -> bool {
    port.call_commands()
        .iter()
        .any(|command| matches!(command, FakeCallCommand::Join { .. }))
}

#[test]
fn joining_a_call_shows_the_check_first() {
    let (mut shell, port) = asked_to_join();
    assert!(shows(&shell, TITLE));
    assert!(shows(&shell, "Mic on"));
    assert!(shows(&shell, "Camera on"));
    assert!(!joined(&port));

    click(&mut shell, "Mic on");
    assert!(shows(&shell, "Your microphone is off"));

    click(&mut shell, "Join now");
    send(&mut shell, Message::CoreChanged);
    assert!(!shows(&shell, TITLE));
    assert!(joined(&port));
    assert!(shows(&shell, "Devices"), "the call bar is up");
}

#[test]
fn cancel_and_escape_put_the_check_away_without_joining() {
    let (mut shell, port) = asked_to_join();
    click(&mut shell, "Cancel");
    assert!(!shows(&shell, TITLE));

    click(&mut shell, "Join call");
    assert!(shows(&shell, TITLE));
    send(&mut shell, Message::Cards(CardsMsg::Dismiss));
    assert!(!shows(&shell, TITLE));
    assert!(!joined(&port));
    assert!(shows(&shell, "Join call"));
}

#[test]
fn the_check_can_be_skipped_for_good() {
    let (mut shell, port) = asked_to_join();
    click(&mut shell, "Join, and skip this check from now on");
    send(&mut shell, Message::CoreChanged);
    assert!(joined(&port));

    send(
        &mut shell,
        Message::CallBar(photon_iced::call_bar::CallBarMsg::Leave),
    );
    send(&mut shell, Message::CoreChanged);
    click(&mut shell, "Join call");
    assert!(!shows(&shell, TITLE));
}
