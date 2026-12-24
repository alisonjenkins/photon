//! The calls page turns the switch the call audio follows, keeps the choice, and offers it
//! only where the audio can follow it.
#![cfg(feature = "fake")]
#![allow(clippy::expect_used, clippy::unwrap_used)]

mod support;

use photon_api::settings::{Edit, SettingsApi as _};
use photon_platform::loudness::EvenLoudness;
use support::{fake_client, fake_core};

const ROW: &str = "even-loudness";

#[test]
fn the_switch_reaches_the_call_audio_at_once() {
    let core = fake_core(&fake_client());
    let audio = EvenLoudness::default();
    core.use_even_loudness(audio.clone());
    assert!(!audio.is_on(), "off until asked for");

    core.edit_setting("calls", ROW, Edit::Toggle(true))
        .expect("the calls page takes the edit");
    assert!(audio.is_on());

    let next_call = EvenLoudness::default();
    core.use_even_loudness(next_call.clone());
    assert!(next_call.is_on(), "the choice is kept");

    core.edit_setting("calls", ROW, Edit::Toggle(false))
        .expect("the calls page takes the edit");
    assert!(!next_call.is_on());
}

#[test]
fn a_platform_that_cannot_offers_no_switch() {
    let core = fake_core(&fake_client());
    assert!(
        core.edit_setting("calls", ROW, Edit::Toggle(true))
            .is_err()
    );
}
