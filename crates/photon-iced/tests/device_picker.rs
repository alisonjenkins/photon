//! The device picker over the fake call task: no network, no sound device, no camera.

mod support;

use photon_core::{FAKE_CAMERAS, FAKE_MICROPHONES, FakeCallCommand, FakePort};
use photon_iced::shell::{Message, Shell};
use support::{click, client, room, send, shell_with_port, shows};

const GENERAL: &str = "!general:example.org";

fn in_a_call() -> (Shell<photon_core::FakeCore>, FakePort) {
    let (mut shell, port) =
        shell_with_port(client().with_room(room(GENERAL, "General"), Vec::new()));
    support::sign_in(&mut shell);
    click(&mut shell, "General");
    click(&mut shell, "Join call");
    send(&mut shell, Message::CoreChanged);
    (shell, port)
}

#[test]
fn no_picker_is_offered_outside_a_call() {
    let (mut shell, _port) =
        shell_with_port(client().with_room(room(GENERAL, "General"), Vec::new()));
    support::sign_in(&mut shell);
    click(&mut shell, "General");
    send(&mut shell, Message::CoreChanged);
    assert!(!shows(&shell, "Devices"));
}

#[test]
fn opening_the_picker_lists_every_device_and_marks_the_default() {
    let (mut shell, port) = in_a_call();
    click(&mut shell, "Devices");
    send(&mut shell, Message::CoreChanged);

    for device in FAKE_MICROPHONES.iter().chain(FAKE_CAMERAS.iter()) {
        assert!(
            shows(&shell, &device.label),
            "{} is not listed",
            device.label
        );
    }
    assert!(shows(&shell, "✓ System default"));
    assert!(port.call_commands().contains(&FakeCallCommand::ListDevices));
}

#[test]
fn choosing_a_device_asks_the_core_and_moves_the_mark() {
    let [headset, desk_mic] = &*FAKE_MICROPHONES;
    let [webcam, _] = &*FAKE_CAMERAS;
    let (mut shell, port) = in_a_call();
    click(&mut shell, "Devices");
    send(&mut shell, Message::CoreChanged);

    click(&mut shell, &desk_mic.label);
    send(&mut shell, Message::CoreChanged);
    assert!(shows(&shell, &format!("✓ {}", desk_mic.label)));
    assert!(!shows(&shell, &format!("✓ {}", headset.label)));

    click(&mut shell, &webcam.label);
    send(&mut shell, Message::CoreChanged);
    assert!(shows(&shell, &format!("✓ {}", webcam.label)));
    assert!(
        port.call_commands()
            .contains(&FakeCallCommand::ChooseMicrophone(Some(
                desk_mic.id.clone()
            )))
    );
    assert!(
        port.call_commands()
            .contains(&FakeCallCommand::ChooseCamera(Some(webcam.id.clone())))
    );
}

#[test]
fn closing_the_picker_or_leaving_the_call_takes_it_away() {
    let (mut shell, _port) = in_a_call();
    click(&mut shell, "Devices");
    send(&mut shell, Message::CoreChanged);
    click(&mut shell, "Close devices");
    assert!(!shows(&shell, "Close devices"));

    click(&mut shell, "Devices");
    send(&mut shell, Message::CoreChanged);
    assert!(shows(&shell, "Close devices"));
    send(
        &mut shell,
        Message::Cards(photon_iced::cards::CardsMsg::Dismiss),
    );
    assert!(!shows(&shell, "Close devices"), "Escape closes the card");
}
