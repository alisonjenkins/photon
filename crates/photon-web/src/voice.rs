//! The voice choices, as the browser's own microphone processing (spec 020 T060).
//!
//! Until Photon's voice stages run in the browser (lane V7), the browser's echo
//! cancellation, noise suppression and automatic gain are the only processing a browser call
//! has. So each is asked for only when the stage it stands in for is on: Music and teaching
//! turns noise suppression and gain off, and the browser leaves the instrument alone.

use elementium_web::devices::{MicChannels, MicProcessing};
use photon_api::voice::{Encoding, NoiseSuppression};
use photon_core::voice::MicVoice;

/// The browser processing that stands in for `voice`'s stages.
#[must_use]
pub const fn mic_processing(voice: MicVoice) -> MicProcessing {
    let stages = voice.stages;
    MicProcessing {
        echo_cancellation: stages.echo_cancel,
        noise_suppression: !matches!(stages.noise, NoiseSuppression::Off),
        auto_gain_control: stages.auto_gain,
        channels: if matches!(stages.encoding, Encoding::Music) && voice.music_stereo {
            MicChannels::Stereo
        } else {
            MicChannels::Any
        },
    }
}
