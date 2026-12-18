//! The line the overlay shows while a share is on: what is shared, and what audio goes with it.
#![cfg(feature = "fake")]
#![allow(clippy::expect_used, clippy::unwrap_used)]

use elementium_platform::{AudioScope, ShareSource};
use photon_core::call::indicator::ShareIndicator;

fn monitor() -> ShareSource {
    ShareSource::Monitor {
        id: "monitor-1".to_owned(),
        name: "Screen 1".to_owned(),
    }
}

fn window() -> ShareSource {
    ShareSource::Window {
        id: "window-2".to_owned(),
        title: "Notes".to_owned(),
    }
}

#[test]
fn a_monitor_share_with_the_system_mix_says_so() {
    let line = ShareIndicator::for_share(monitor(), AudioScope::SystemMix).text();
    assert_eq!(
        line,
        "Sharing monitor \"Screen 1\", audio: all system sound"
    );
}

#[test]
fn a_window_share_with_no_audio_says_so() {
    let line = ShareIndicator::for_share(window(), AudioScope::NoAudio).text();
    assert_eq!(line, "Sharing window \"Notes\", no audio");
}

#[test]
fn a_share_with_one_application_names_it() {
    let scope = AudioScope::Application {
        name: "Player".to_owned(),
        stream: None,
    };
    let line = ShareIndicator::for_share(monitor(), scope).text();
    assert_eq!(line, "Sharing monitor \"Screen 1\", audio: only Player");
}

#[test]
fn a_stream_share_says_whose_stream_it_is() {
    let line = ShareIndicator::for_stream("OBS Studio").text();
    assert_eq!(
        line,
        "Sharing the stream from OBS Studio, audio: OBS Studio's mix"
    );
}

#[test]
fn with_audio_replaces_the_audio_half_and_keeps_the_video() {
    let line = ShareIndicator::for_stream("OBS Studio")
        .with_audio(AudioScope::NoAudio)
        .text();
    assert_eq!(line, "Sharing the stream from OBS Studio, no audio");
}

#[test]
fn without_audio_drops_the_audio_half_and_keeps_the_video() {
    let line = ShareIndicator::for_share(monitor(), AudioScope::SystemMix)
        .without_audio()
        .text();
    assert_eq!(line, "Sharing monitor \"Screen 1\", no audio");
}
