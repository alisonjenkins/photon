//! Gives a call's echo canceller all that the computer plays, while the user wants that.

use std::sync::{Arc, Mutex, PoisonError};

use photon_core::voice::VoiceControl;
use photon_media::computer_sound::ComputerSound;

use crate::devices::synthetic_requested;

/// Follow what `voice` wants until its reference is told to follow nothing. With synthetic
/// media on, a test run hears nothing of the desktop.
pub fn follow(voice: &Arc<VoiceControl>) {
    if synthetic_requested() {
        return;
    }
    let to = Arc::downgrade(voice);
    let listening = Mutex::new(None);
    voice.played().follow_all(Some(Box::new(move |all| {
        let to = to.clone();
        let next = all.then(|| {
            ComputerSound::listen(move |frame| {
                let Some(voice) = to.upgrade() else { return };
                let played = frame.map(|frame| (&*frame.data, frame.sample_rate, frame.channels));
                voice.played().offer_all(played);
            })
        });
        *listening.lock().unwrap_or_else(PoisonError::into_inner) = next.flatten();
    })));
}
