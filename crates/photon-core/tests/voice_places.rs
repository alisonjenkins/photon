//! The calls page turns voices coming from where people are on screen, keeps the choice, and
//! offers it only where the audio can follow it; the GUI says where that is.
#![cfg(feature = "fake")]
#![allow(clippy::expect_used, clippy::float_cmp)]

mod support;

use photon_api::UserId;
use photon_api::calls::CallApi as _;
use photon_api::settings::{Edit, SettingsApi as _};
use photon_platform::voice_places::VoicePlaces;
use support::{fake_client, fake_core};

const ROW: &str = "voice-places";
const BOB: &str = "@bob:example.org";

#[test]
fn a_voice_comes_from_where_the_gui_says_once_turned_on() {
    let core = fake_core(&fake_client());
    let audio = VoicePlaces::default();
    core.use_voice_places(audio.clone());
    core.place_voices(&[(UserId::new(BOB), -0.5)]);
    assert_eq!(audio.of(BOB), 0.0, "off until asked for");

    core.edit_setting("calls", ROW, Edit::Toggle(true))
        .expect("the calls page takes the edit");
    assert_eq!(audio.of(BOB), -0.5);
    core.place_voices(&[(UserId::new(BOB), 0.5)]);
    assert_eq!(audio.of(BOB), 0.5);

    let next = VoicePlaces::default();
    core.use_voice_places(next.clone());
    assert!(next.is_on(), "the choice is kept");
}

#[test]
fn a_platform_that_cannot_offers_no_switch_and_takes_places_in_silence() {
    let core = fake_core(&fake_client());
    core.place_voices(&[(UserId::new(BOB), 0.5)]);
    assert!(
        core.edit_setting("calls", ROW, Edit::Toggle(true))
            .is_err()
    );
}
