//! Everything the speakers play, from every app, for the echo canceller.
//!
//! What Photon plays it knows already ([`crate::playback_tap`]). A game or music that comes
//! back through the microphone it can only cancel by hearing the speaker's whole mix, which
//! `PipeWire` offers as the sink's monitor.

use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;

use photon_types::AudioFrame;

use crate::pipewire_audio::PipewireAudioCapture;
use crate::speakers::picked;

/// How long nothing may come before the listener is told so. Sound comes every few
/// milliseconds while anything plays, so this only passes when nothing does.
const QUIET: Duration = Duration::from_millis(500);

/// Listening to the speakers, until dropped.
#[derive(Debug)]
pub struct ComputerSound {
    stopped: Arc<AtomicBool>,
}

impl ComputerSound {
    /// Hand all that the speakers calls play through play to `hear`, on a thread of its own.
    /// It is given `None` when nothing comes any more, until something does.
    #[must_use]
    pub fn listen(hear: impl FnMut(Option<&AudioFrame>) + Send + 'static) -> Option<Self> {
        let stopped = Arc::new(AtomicBool::new(false));
        let ended = Arc::clone(&stopped);
        let spawned = std::thread::Builder::new()
            .name("computer-sound".to_owned())
            .spawn(move || follow(&ended, hear));
        match spawned {
            Ok(_) => Some(Self { stopped }),
            Err(error) => {
                tracing::warn!(%error, "could not start the thread that hears the speakers");
                None
            }
        }
    }
}

impl Drop for ComputerSound {
    fn drop(&mut self) {
        // The thread sees it at the next buffer. It is not waited for, and hands over no more.
        self.stopped.store(true, Ordering::Release);
    }
}

/// The name of the sink that a speaker id from [`crate::speakers::list_speakers`] is for.
fn sink_of(speaker: &str) -> &str {
    speaker
        .split_once(':')
        .map_or(speaker, |(_host, name)| name)
}

/// Listens to the speaker that is picked, and to another once that is picked.
fn follow(stopped: &AtomicBool, mut hear: impl FnMut(Option<&AudioFrame>)) {
    while !stopped.load(Ordering::Acquire) {
        let speaker = picked().everything;
        let capture = match PipewireAudioCapture::start_speakers(speaker.as_deref().map(sink_of)) {
            Ok(capture) => capture,
            Err(error) => {
                tracing::warn!(%error, "what other apps play cannot be heard, so not cancelled");
                return;
            }
        };
        tracing::info!(
            picked = speaker.is_some(),
            "hearing everything the speakers play"
        );
        while picked().everything == speaker {
            let frame = capture.recv_timeout(QUIET);
            if stopped.load(Ordering::Acquire) {
                return;
            }
            hear(frame.as_ref());
            if capture.failed() {
                hear(None);
                return;
            }
        }
        hear(None);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_speakers_id_names_its_sink() {
        assert_eq!(
            sink_of("pipewire:alsa_output.usb-Speaker"),
            "alsa_output.usb-Speaker"
        );
        assert_eq!(sink_of("pipewire:a:b"), "a:b");
        assert_eq!(sink_of("plain"), "plain");
    }
}
