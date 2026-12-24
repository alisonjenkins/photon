//! The soundboard in the call bar: its sounds go into the call, and need the microphone on.

mod support;

use photon_api::sounds::BoardSound;
use photon_core::FakeCore;
use photon_iced::shell::Shell;
use support::{click, client, room, settle_shows, shell_with_port, shows};

/// Signed in and in a call.
fn in_a_call() -> Shell<FakeCore> {
    let general = room("!general:example.org", "General");
    let (mut shell, _port) = shell_with_port(client().with_room(general, Vec::new()));
    support::sign_in(&mut shell);
    click(&mut shell, "General");
    settle_shows(&mut shell, "Voice call");
    click(&mut shell, "Voice call");
    settle_shows(&mut shell, "In the call.");
    shell
}

fn is_playing(shell: &Shell<FakeCore>) -> bool {
    shell.core().calls().voice().sounds().is_playing()
}

#[test]
fn a_press_plays_a_sound_into_the_call_and_the_board_stays_open_for_the_next() {
    let mut shell = in_a_call();
    let label = BoardSound::TaDa.label();
    assert!(!shows(&shell, label));
    click(&mut shell, "Soundboard");
    for sound in BoardSound::ALL {
        assert!(shows(&shell, sound.label()), "no {sound:?}");
    }
    assert!(!is_playing(&shell));
    click(&mut shell, label);
    assert!(is_playing(&shell));
    assert!(shows(&shell, label));
    click(&mut shell, "Soundboard");
    assert!(!shows(&shell, label), "a second press closes it");
}

#[test]
fn with_the_microphone_off_the_board_says_what_to_do() {
    let mut shell = in_a_call();
    click(&mut shell, "Mic");
    settle_shows(&mut shell, "Muted");
    click(&mut shell, "Soundboard");
    assert!(shows(&shell, "Unmute your microphone to play sounds."));
    assert!(!shows(&shell, BoardSound::TaDa.label()));
}
