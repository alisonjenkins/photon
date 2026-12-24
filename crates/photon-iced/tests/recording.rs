//! Recording the iced call (spec 021 B8): the bar's control, its card, and what came of it.

mod support;

use std::sync::Arc;

use photon_core::FakeCore;
use photon_core::FakePort;
use photon_iced::shell::Message;
use photon_iced::shell::Shell;
use photon_platform::fake::FakeRecorder;
use support::click;
use support::client;
use support::room;
use support::send;
use support::settle_shows;
use support::shell_with_port;
use support::shows;

const GENERAL: &str = "!general:example.org";

fn in_a_call(recorder: Option<Arc<FakeRecorder>>) -> (Shell<FakeCore>, FakePort) {
    let client = client().with_room(room(GENERAL, "General"), Vec::new());
    let (mut shell, port) = shell_with_port(client);
    if let Some(recorder) = recorder {
        shell.core().use_recorder(recorder);
    }
    support::sign_in(&mut shell);
    click(&mut shell, "General");
    click(&mut shell, "Voice call");
    settle_shows(&mut shell, "In the call.");
    (shell, port)
}

#[test]
fn the_card_says_who_will_know_before_a_recording_starts() {
    let recorder = Arc::new(FakeRecorder::default());
    let (mut shell, port) = in_a_call(Some(Arc::clone(&recorder)));
    click(&mut shell, "Record");
    assert!(!recorder.is_recording() && port.told_of_calls().is_empty());
    click(&mut shell, "Start recording");
    settle_shows(&mut shell, "Stop recording");
    assert!(recorder.is_recording());
    assert_eq!(port.told_of_calls().len(), 1);

    click(&mut shell, "Stop recording");
    settle_shows(&mut shell, "Record");
    assert!(!recorder.is_recording());
    assert!(shows(&shell, "OK"));
    click(&mut shell, "OK");
    send(&mut shell, Message::CoreChanged);
    assert!(!shows(&shell, "OK"));
}

#[test]
fn a_room_that_was_not_told_is_not_recorded() {
    let recorder = Arc::new(FakeRecorder::default());
    let (mut shell, port) = in_a_call(Some(Arc::clone(&recorder)));
    port.refuse_call_reactions(true);
    click(&mut shell, "Record");
    click(&mut shell, "Start recording");
    settle_shows(
        &mut shell,
        "The call is not recorded, as the room could not be told of it. Try again.",
    );
    assert!(!recorder.is_recording());
}

#[test]
fn without_a_recorder_there_is_no_control() {
    let (shell, _port) = in_a_call(None);
    assert!(!shows(&shell, "Record"));
}
