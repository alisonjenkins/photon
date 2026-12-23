//! The device picker over the fake call task: no network, no sound device, no camera.

#![allow(clippy::expect_used)]

mod support;

use std::sync::{Arc, Mutex};

use photon_api::settings::SettingsApi as _;
use photon_core::{FAKE_CAMERAS, FAKE_MICROPHONES, FakeCallCommand, FakePort};
use photon_iced::shell::{Message, Shell};
use photon_iced::settings::SettingsMsg;
use photon_platform::speakers::{SpeakerOutput, SpeakersFound};
use photon_types::{MediaDevice, MediaDeviceKind};
use support::{click, client, room, send, settle_shows, shell_with_port, shows};

const GENERAL: &str = "!general:example.org";

fn in_a_call() -> (Shell<photon_core::FakeCore>, FakePort) {
    let (mut shell, port) =
        shell_with_port(client().with_room(room(GENERAL, "General"), Vec::new()));
    support::sign_in(&mut shell);
    click(&mut shell, "General");
    click(&mut shell, "Video call");
    settle_shows(&mut shell, "Devices");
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

    for device in FAKE_MICROPHONES.iter().chain(FAKE_CAMERAS.iter()) {
        settle_shows(&mut shell, &device.label);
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
    settle_shows(&mut shell, &desk_mic.label);

    click(&mut shell, &desk_mic.label);
    settle_shows(&mut shell, &format!("✓ {}", desk_mic.label));
    assert!(!shows(&shell, &format!("✓ {}", headset.label)));

    click(&mut shell, &webcam.label);
    settle_shows(&mut shell, &format!("✓ {}", webcam.label));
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

/// Speakers that are there, and the ones the core asked to play through.
#[derive(Default)]
struct FakeSpeakers {
    chosen: Mutex<Vec<Option<String>>>,
}

impl SpeakerOutput for FakeSpeakers {
    fn list(&self, found: SpeakersFound) {
        found(vec![MediaDevice {
            id: "usb".to_owned(),
            label: "USB headset".to_owned(),
            kind: MediaDeviceKind::AudioOutput,
        }]);
    }

    fn choose(&self, speaker: Option<&str>) {
        self.chosen.lock().expect("lock").push(speaker.map(str::to_owned));
    }

    fn choose_ringing(&self, _speaker: Option<&str>) {}
}

#[test]
fn a_speaker_is_picked_in_a_call_and_ticked() {
    let (mut shell, _port) = in_a_call();
    let speakers = Arc::new(FakeSpeakers::default());
    let output: Arc<dyn SpeakerOutput> = speakers.clone();
    shell.core().speakers().use_output(output);
    click(&mut shell, "Devices");
    settle_shows(&mut shell, "USB headset");

    click(&mut shell, "USB headset");
    settle_shows(&mut shell, "✓ USB headset");
    assert_eq!(*speakers.chosen.lock().expect("lock"), [None, Some("usb".to_owned())]);
}

#[test]
fn opening_the_settings_looks_for_speakers_plugged_in_since() {
    let (mut shell, _port) = in_a_call();
    shell
        .core()
        .speakers()
        .use_output(Arc::new(FakeSpeakers::default()));
    send(&mut shell, Message::Settings(SettingsMsg::Toggle));
    let pages = shell.core().settings().snapshot();
    let offered = pages
        .pages
        .iter()
        .flat_map(|page| page.rows.iter())
        .any(|row| row.id == "speaker");
    assert!(offered);
}

/// As many speakers as a PC with a few sound cards has.
struct ManySpeakers;

impl SpeakerOutput for ManySpeakers {
    fn list(&self, found: SpeakersFound) {
        found(
            (0..40)
                .map(|i| MediaDevice {
                    id: format!("speaker-{i}"),
                    label: format!("Speaker {i}"),
                    kind: MediaDeviceKind::AudioOutput,
                })
                .collect(),
        );
    }

    fn choose(&self, _speaker: Option<&str>) {}

    fn choose_ringing(&self, _speaker: Option<&str>) {}
}

#[test]
fn a_long_list_of_devices_can_still_be_closed() {
    let (mut shell, _port) = in_a_call();
    shell.core().speakers().use_output(Arc::new(ManySpeakers));
    click(&mut shell, "Devices");
    settle_shows(&mut shell, "Speaker 39");
    click(&mut shell, "Close devices");
    assert!(!shows(&shell, "Close devices"));
}
