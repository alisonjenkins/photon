//! Recording a voice message from the composer, over fake devices.
#![allow(clippy::expect_used)]

mod support;

use std::sync::Arc;

use photon_api::strings::MessageId;
use photon_api::voice_recording::VoiceRecordingApi as _;
use photon_core::FakeCore;
use photon_core::device_check::CheckDevices;
use photon_iced::shell::Message;
use photon_iced::shell::Shell;
use photon_iced::voice_recording::CLOSE;
use photon_iced::voice_recording::DISCARD;
use photon_iced::voice_recording::ELSEWHERE;
use photon_iced::voice_recording::KEEP;
use photon_iced::voice_recording::RECORD;
use photon_iced::voice_recording::SEND;
use photon_iced::voice_recording::START_OVER;
use photon_iced::voice_recording::STOP;
use photon_platform::devices::AudioDeviceError;
use photon_platform::fake::FakeAudioDevices;
use photon_platform::fake::FakeCallEncoders;
use photon_platform::fake::FakeCamera;
use support::click;
use support::client;
use support::has_button;
use support::room;
use support::send;
use support::shows;

/// General and Random, open on General, with `audio` to record with.
fn opened(audio: Option<FakeAudioDevices>) -> Shell<FakeCore> {
    let client = client()
        .with_room(room("!general:example.org", "General"), Vec::new())
        .with_room(room("!random:example.org", "Random"), Vec::new());
    let (mut shell, _port) = support::shell_with_port(client);
    if let Some(audio) = audio {
        shell.core().device_checks().use_devices(CheckDevices {
            audio: Arc::new(audio),
            camera: Arc::new(FakeCamera::default()),
            encoders: Arc::new(FakeCallEncoders::new()),
        });
    }
    support::sign_in(&mut shell);
    send(&mut shell, Message::CoreChanged);
    open(&mut shell, "General");
    shell
}

fn open(shell: &mut Shell<FakeCore>, room: &str) {
    click(shell, room);
    send(shell, Message::CoreChanged);
}

#[test]
fn record_stop_and_send() {
    let mut shell = opened(Some(FakeAudioDevices::default()));
    click(&mut shell, RECORD);
    assert!(shows(&shell, STOP));
    assert!(!has_button(&shell, RECORD), "it would throw this one away");
    click(&mut shell, STOP);
    assert!(!shows(&shell, STOP));
    click(&mut shell, SEND);
    assert!(!shows(&shell, SEND));
    assert!(has_button(&shell, RECORD));
    // No player here, so it is drawn as the file it is.
    assert!(shows(&shell, "Voice message.ogg"));
}

#[test]
fn discard_leaves_nothing() {
    let mut shell = opened(Some(FakeAudioDevices::default()));
    click(&mut shell, RECORD);
    click(&mut shell, DISCARD);
    assert!(!shows(&shell, SEND));
    assert!(has_button(&shell, RECORD));
}

#[test]
fn one_waiting_in_another_room_is_not_thrown_away_unasked() {
    let mut shell = opened(Some(FakeAudioDevices::default()));
    click(&mut shell, RECORD);
    open(&mut shell, "Random");
    assert!(!shows(&shell, SEND), "it is General's");
    click(&mut shell, RECORD);
    assert!(shows(&shell, ELSEWHERE));
    click(&mut shell, KEEP);
    assert!(!shows(&shell, ELSEWHERE));
    open(&mut shell, "General");
    assert!(shows(&shell, SEND), "it is still here");
    assert!(!shows(&shell, STOP), "but no longer recording");
    open(&mut shell, "Random");
    click(&mut shell, RECORD);
    click(&mut shell, START_OVER);
    assert!(shows(&shell, STOP), "this room records now");
    assert!(!shows(&shell, ELSEWHERE));
    open(&mut shell, "General");
    assert!(!shows(&shell, SEND), "the other one is gone");
}

#[test]
fn a_microphone_that_is_refused_says_why() {
    let audio = FakeAudioDevices::default();
    audio.capture.set(AudioDeviceError::PermissionDenied);
    let mut shell = opened(Some(audio));
    click(&mut shell, RECORD);
    let why = <FakeCore as photon_api::strings::StringsApi>::text(MessageId::MicrophoneNotAllowed);
    assert!(shows(&shell, why));
    click(&mut shell, CLOSE);
    assert!(!shows(&shell, why));
    assert!(has_button(&shell, RECORD));
}

#[test]
fn nothing_is_offered_without_a_microphone_to_ask_for() {
    let shell = opened(None);
    assert!(!shell.core().records_voice());
    assert!(!has_button(&shell, RECORD));
}
