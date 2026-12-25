//! Asking before a call that rings someone (spec 021 B36).

mod support;

use std::sync::Arc;

use photon_api::settings::{Edit, SettingsApi as _};
use photon_client::RoomKind;
use photon_core::device_check::CheckDevices;
use photon_core::{FakeCallCommand, FakeCore, FakePort};
use photon_iced::cards::CardsMsg;
use photon_iced::shell::{Message, Shell};
use photon_platform::fake::{FakeAudioDevices, FakeCallEncoders, FakeCamera};
use support::{click, client, room, send, shell_with_port, shows, sign_in};

const GENERAL: &str = "!general:example.org";
const DM: &str = "!dm:example.org";
const RINGS: &str = "This rings Bob Smith on all their devices.";
const TITLE: &str = "Start a video call with Bob Smith?";

/// Signed in with a chat and a room, and the setting as given.
fn shell(ask: bool) -> (Shell<FakeCore>, FakePort) {
    let mut chat = room(DM, "Bob Smith");
    chat.kind = RoomKind::Direct;
    let client = client()
        .with_room(chat, Vec::new())
        .with_room(room(GENERAL, "General"), Vec::new());
    let (mut shell, port) = shell_with_port(client);
    let set = shell
        .core()
        .edit_setting("calls", "ring-ask", Edit::Toggle(ask));
    assert!(set.is_ok(), "{set:?}");
    sign_in(&mut shell);
    send(&mut shell, Message::CoreChanged);
    (shell, port)
}

fn joined(port: &FakePort) -> bool {
    port.call_commands()
        .iter()
        .any(|command| matches!(command, FakeCallCommand::Join { .. }))
}

#[test]
fn a_call_that_rings_someone_waits_for_a_yes() {
    let (mut shell, port) = shell(true);
    click(&mut shell, "@");
    click(&mut shell, "Bob Smith");
    click(&mut shell, "Video call");
    assert!(shows(&shell, TITLE) && shows(&shell, RINGS));

    click(&mut shell, "Cancel");
    assert!(!shows(&shell, TITLE));
    click(&mut shell, "Video call");
    send(&mut shell, Message::Cards(CardsMsg::Dismiss));
    assert!(!shows(&shell, TITLE), "Escape is a no");
    assert!(!joined(&port));

    click(&mut shell, "Video call");
    click(&mut shell, "Call");
    send(&mut shell, Message::CoreChanged);
    assert!(!shows(&shell, TITLE));
    assert!(joined(&port));
}

#[test]
fn a_call_in_a_room_starts_at_once() {
    let (mut shell, port) = shell(true);
    click(&mut shell, "General");
    click(&mut shell, "Video call");
    send(&mut shell, Message::CoreChanged);
    assert!(joined(&port));
}

#[test]
fn nothing_asks_until_the_setting_is_on() {
    let (mut shell, port) = shell(false);
    click(&mut shell, "@");
    click(&mut shell, "Bob Smith");
    click(&mut shell, "Video call");
    send(&mut shell, Message::CoreChanged);
    assert!(joined(&port));
}

/// One card is enough: the check says who rings, and its button is the yes.
#[test]
fn the_device_check_says_who_rings_and_nothing_else_asks() {
    let (mut shell, port) = shell(true);
    shell.core().device_checks().use_devices(CheckDevices {
        audio: Arc::new(FakeAudioDevices::default()),
        camera: Arc::new(FakeCamera::default()),
        encoders: Arc::new(FakeCallEncoders::new()),
    });
    click(&mut shell, "General");
    click(&mut shell, "Video call");
    assert!(shows(&shell, "Join now") && !shows(&shell, RINGS));
    click(&mut shell, "Cancel");

    click(&mut shell, "@");
    click(&mut shell, "Bob Smith");
    click(&mut shell, "Video call");
    assert!(shows(&shell, "Join now") && shows(&shell, RINGS));
    assert!(!shows(&shell, TITLE));
    click(&mut shell, "Join now");
    send(&mut shell, Message::CoreChanged);
    assert!(joined(&port));
}
