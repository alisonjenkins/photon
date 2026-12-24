//! The soundboard in the call bar: its sounds go into the call, and need the microphone on.

mod support;

use std::path::PathBuf;
use std::sync::Arc;

use photon_api::settings::{Edit, SettingsApi};
use photon_api::sounds::{BoardSound, SoundId};
use photon_core::FakeCore;
use photon_core::sounds::own::{OnChosen, OnLoaded, SoundFiles};
use photon_iced::shell::Shell;
use photon_platform::sound::SoundClip;
use photon_platform::voice::STAGE_RATE;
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

/// A desktop where the user picks the same sound each time.
struct Picks;

impl SoundFiles for Picks {
    fn choose(&self, chosen: OnChosen) {
        chosen(Ok(Some("/music/gong.wav".into())));
    }

    fn load(&self, _: SoundId, _: PathBuf, loaded: OnLoaded) {
        loaded(Ok(SoundClip {
            sample_rate: STAGE_RATE,
            samples: vec![0.5; 48_000].into(),
        }));
    }

    fn use_built_in(&self, _: SoundId) {}
}

#[test]
fn a_sound_of_the_users_own_is_on_the_board_under_its_files_name() {
    let mut shell = in_a_call();
    shell.core().use_sound_files(Arc::new(Picks));
    let chosen = shell
        .core()
        .edit_setting("sounds", "own-board-1", Edit::Action("choose"));
    assert_eq!(chosen, Ok(()));
    click(&mut shell, "Soundboard");
    settle_shows(&mut shell, "gong");
    click(&mut shell, "gong");
    assert!(is_playing(&shell));
}
