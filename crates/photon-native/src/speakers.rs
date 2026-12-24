//! The speakers of the desktop, for the core to list and choose from.

use photon_platform::speakers::{SpeakerOutput, SpeakersFound};

use crate::devices::synthetic_requested;

/// The desktop's speakers. With synthetic media on there are none and nothing is asked.
#[derive(Debug, Default, Clone, Copy)]
pub struct NativeSpeakers;

impl SpeakerOutput for NativeSpeakers {
    fn list(&self, found: SpeakersFound) {
        if synthetic_requested() {
            found(Vec::new());
            return;
        }
        let spawned = std::thread::Builder::new()
            .name("list-speakers".to_owned())
            .spawn(move || {
                let speakers = photon_media::speakers::list_speakers();
                tracing::info!(speakers = speakers.len(), "speakers listed");
                found(speakers);
            });
        if let Err(error) = spawned {
            tracing::warn!(%error, "could not start the thread that lists the speakers");
        }
    }

    fn choose(&self, speaker: Option<&str>) {
        photon_media::audio_playback::choose_speaker(speaker.map(str::to_owned));
    }

    fn choose_ringing(&self, speaker: Option<&str>) {
        photon_media::speakers::choose_ring_speaker(speaker.map(str::to_owned));
    }
}
