//! The voice choices as the browser's microphone processing (spec 020 T060).

#![cfg(target_arch = "wasm32")]

use elementium_web::devices::{MicChannels, MicProcessing};
use photon_api::voice::{InputProfile, VoicePrefs, VoiceStages};
use photon_core::voice::MicVoice;
use photon_web::voice::mic_processing;
use wasm_bindgen_test::wasm_bindgen_test;

fn profile(profile: InputProfile) -> MicVoice {
    let mut voice = MicVoice::from(&VoicePrefs::default());
    voice.stages = VoiceStages::of(profile).unwrap_or(voice.stages);
    voice
}

#[wasm_bindgen_test]
fn a_voice_call_keeps_all_the_browsers_processing_in_mono() {
    assert_eq!(
        mic_processing(profile(InputProfile::Voice)),
        MicProcessing::default()
    );
}

#[wasm_bindgen_test]
fn music_and_teaching_leaves_the_instrument_alone_in_stereo() {
    let music = mic_processing(profile(InputProfile::MusicAndTeaching));
    assert!(!music.noise_suppression && !music.auto_gain_control);
    assert_eq!(music.channels, MicChannels::Stereo);
}
