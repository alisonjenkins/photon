//! The check before a call over fake devices: the card, its controls and the join after it.

mod support;

use std::sync::Arc;

use photon_api::ringing::CallKind;
use photon_core::device_check::CheckDevices;
use photon_core::{FakeCallCommand, FakePort};
use photon_iced::cards::CardsMsg;
use photon_iced::shell::{Message, Shell};
use photon_platform::capture::{AudioFrameSink, CaptureHandle};
use photon_platform::devices::{AudioDeviceError, AudioDevices, AudioDevicesCaps, AudioPlayback};
use photon_platform::fake::{FakeAudioDevices, FakeCallEncoders, FakeCamera};
use photon_platform::BoxFuture;
use photon_types::{MediaDevice, MediaDeviceKind};
use support::{click, client, room, send, settle_shows, shell_with_port, shows};

const GENERAL: &str = "!general:example.org";
const TITLE: &str = "Check your camera and microphone";

/// As many microphones as `ALSA` lists on a PC with a few sound cards.
struct ManyMicrophones(FakeAudioDevices);

impl AudioDevices for ManyMicrophones {
    fn capabilities(&self) -> AudioDevicesCaps {
        self.0.capabilities()
    }

    fn list_inputs(&self) -> BoxFuture<'_, Result<Vec<MediaDevice>, AudioDeviceError>> {
        let microphones = (0..40)
            .map(|i| MediaDevice {
                id: format!("mic-{i}"),
                label: format!("Microphone {i}"),
                kind: MediaDeviceKind::AudioInput,
            })
            .collect();
        Box::pin(std::future::ready(Ok(microphones)))
    }

    fn list_outputs(&self) -> BoxFuture<'_, Result<Vec<MediaDevice>, AudioDeviceError>> {
        self.0.list_outputs()
    }

    fn start_capture(
        &self,
        device_id: Option<String>,
        sink: AudioFrameSink,
    ) -> BoxFuture<'_, Result<CaptureHandle, AudioDeviceError>> {
        self.0.start_capture(device_id, sink)
    }

    fn start_playback(
        &self,
        device_id: Option<String>,
    ) -> BoxFuture<'_, Result<AudioPlayback, AudioDeviceError>> {
        self.0.start_playback(device_id)
    }
}

/// "Video call" was pressed in a room, with devices to check.
fn asked_to_join() -> (Shell<photon_core::FakeCore>, FakePort) {
    asked_to_join_with(Arc::new(FakeAudioDevices::default()))
}

fn asked_to_join_with(audio: Arc<dyn AudioDevices>) -> (Shell<photon_core::FakeCore>, FakePort) {
    let (mut shell, port) =
        shell_with_port(client().with_room(room(GENERAL, "General"), Vec::new()));
    shell.core().device_checks().use_devices(CheckDevices {
        audio,
        camera: Arc::new(FakeCamera::default()),
        encoders: Arc::new(FakeCallEncoders::new()),
    });
    support::sign_in(&mut shell);
    click(&mut shell, "General");
    click(&mut shell, "Video call");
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
fn a_voice_call_is_checked_with_the_camera_off() {
    let (mut shell, port) = asked_to_join();
    click(&mut shell, "Cancel");
    click(&mut shell, "Voice call");
    send(&mut shell, Message::CoreChanged);
    assert!(shows(&shell, TITLE) && shows(&shell, "Camera off"));

    click(&mut shell, "Join now");
    send(&mut shell, Message::CoreChanged);
    assert!(joined(&port));
    let start = shell.core().calls().call_start();
    assert_eq!((start.kind, start.camera_on), (CallKind::Voice, false));
}

#[test]
fn cancel_and_escape_put_the_check_away_without_joining() {
    let (mut shell, port) = asked_to_join();
    click(&mut shell, "Cancel");
    assert!(!shows(&shell, TITLE));

    click(&mut shell, "Video call");
    assert!(shows(&shell, TITLE));
    send(&mut shell, Message::Cards(CardsMsg::Dismiss));
    assert!(!shows(&shell, TITLE));
    assert!(!joined(&port));
    assert!(shows(&shell, "Video call"));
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
    click(&mut shell, "Video call");
    assert!(!shows(&shell, TITLE));
}

#[test]
fn a_long_list_of_devices_leaves_the_answers_on_the_card() {
    let (mut shell, port) =
        asked_to_join_with(Arc::new(ManyMicrophones(FakeAudioDevices::default())));
    settle_shows(&mut shell, "Microphone 39");
    click(&mut shell, "Join now");
    send(&mut shell, Message::CoreChanged);
    assert!(joined(&port));
}

#[test]
fn a_background_is_chosen_before_anyone_sees_the_camera() {
    use photon_api::camera_effects::CameraEffectsApi as _;
    use photon_api::camera_effects::CameraEffect;

    let (mut shell, port) = asked_to_join();
    assert!(shows(&shell, "Background"));
    click(&mut shell, "Blur");
    send(&mut shell, Message::CoreChanged);
    assert!(shows(&shell, "\u{2713} Blur"));
    assert_ne!(
        shell.core().camera_effects().snapshot().prefs.effect,
        CameraEffect::Off
    );
    assert!(shows(&shell, TITLE), "the check is still open");
    assert!(!joined(&port));

    click(&mut shell, "Camera on");
    assert!(!shows(&shell, "Background"), "there is no picture to put it in");
}
