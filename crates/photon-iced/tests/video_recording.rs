//! Recording a video from the composer, over fake devices (spec 021 B80).
#![allow(clippy::expect_used)]

mod support;

use std::sync::Arc;

use photon_core::FakeCore;
use photon_core::device_check::CheckDevices;
use photon_iced::shell::Message;
use photon_iced::shell::Shell;
use photon_iced::video_recording::ATTACH;
use photon_iced::video_recording::ATTACH_ENDED;
use photon_iced::video_recording::DISCARD;
use photon_iced::video_recording::FILM;
use photon_iced::video_recording::FILM_SCREEN;
use photon_iced::voice_recording::RECORD;
use photon_iced::voice_recording::STOP;
use photon_platform::fake::FakeAudioDevices;
use photon_platform::fake::FakeCallEncoders;
use photon_platform::fake::FakeCamera;
use photon_platform::fake::FakeScreenCapture;
use support::click;
use support::client;
use support::has_button;
use support::room;
use support::send;
use support::shows;

const FILE: &str = "Video message.webm";

/// General and Random, open on General. The camera sees one picture.
fn opened() -> Shell<FakeCore> {
    let client = client()
        .with_room(room("!general:example.org", "General"), Vec::new())
        .with_room(room("!random:example.org", "Random"), Vec::new());
    let (mut shell, _port) = support::shell_with_port(client);
    shell.core().device_checks().use_devices(CheckDevices {
        audio: Arc::new(FakeAudioDevices::default()),
        camera: Arc::new(FakeCamera::default()),
        encoders: Arc::new(FakeCallEncoders::without_h264()),
    });
    support::sign_in(&mut shell);
    send(&mut shell, Message::CoreChanged);
    open(&mut shell, "General");
    shell
}

fn open(shell: &mut Shell<FakeCore>, room: &str) {
    click(shell, room);
    send(shell, Message::CoreChanged);
}

/// Whether the file waits on the draft that is shown.
fn attached(shell: &mut Shell<FakeCore>) -> bool {
    let waits = shell.gui().composer_area().attachment();
    waits.is_some_and(|waits| &*waits.filename == FILE)
}

#[test]
fn a_voice_message_just_begun_becomes_a_video_that_waits_on_the_draft() {
    let mut shell = opened();
    assert!(!shows(&shell, FILM));
    click(&mut shell, RECORD);
    click(&mut shell, FILM);
    assert!(shows(&shell, ATTACH));
    assert!(!shows(&shell, STOP), "the voice message is gone");
    assert!(!has_button(&shell, RECORD), "it would take the microphone twice");
    click(&mut shell, ATTACH);
    assert!(attached(&mut shell));
    assert!(!shows(&shell, ATTACH));
    assert!(has_button(&shell, RECORD));
}

#[test]
fn a_discarded_video_leaves_nothing() {
    let mut shell = opened();
    click(&mut shell, RECORD);
    click(&mut shell, FILM);
    click(&mut shell, DISCARD);
    assert!(!attached(&mut shell));
    assert!(has_button(&shell, RECORD));
}

#[test]
fn the_camera_stops_when_another_chat_opens_and_the_video_waits_in_its_own() {
    let mut shell = opened();
    click(&mut shell, RECORD);
    click(&mut shell, FILM);
    open(&mut shell, "Random");
    assert!(!shows(&shell, ATTACH_ENDED), "it is General's");
    open(&mut shell, "General");
    assert!(!shows(&shell, ATTACH), "no longer recording");
    click(&mut shell, ATTACH_ENDED);
    assert!(attached(&mut shell));
}

#[test]
fn a_video_begun_elsewhere_sends_the_first_to_its_own_draft() {
    let mut shell = opened();
    click(&mut shell, RECORD);
    click(&mut shell, FILM);
    open(&mut shell, "Random");
    click(&mut shell, RECORD);
    click(&mut shell, FILM);
    assert!(shows(&shell, ATTACH), "this one records");
    assert!(!attached(&mut shell));
    open(&mut shell, "General");
    assert!(attached(&mut shell), "the first was not lost");
}

#[test]
fn a_screen_is_offered_where_it_can_be_captured() {
    let mut shell = opened();
    click(&mut shell, RECORD);
    assert!(!shows(&shell, FILM_SCREEN));
    shell.core().use_screen_recording(Arc::new(FakeScreenCapture::default()));
    send(&mut shell, Message::CoreChanged);
    click(&mut shell, FILM_SCREEN);
    click(&mut shell, ATTACH);
    assert!(attached(&mut shell));
}
