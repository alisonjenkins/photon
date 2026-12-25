//! A copy of what each person in the call says, before the voices are mixed, for the captions
//! (spec 021 B16).
//!
//! The thread that decodes hands each voice to the tap set here, as it was sent: before its
//! volume, loudness and place. That thread feeds the speakers, so it never waits for the tap:
//! while the tap is being set it is skipped for that frame.

use std::sync::{Arc, Mutex, PoisonError};

use photon_types::AudioFrame;

/// Takes what somebody just said, with their Matrix user id. It must not block.
pub type VoiceTap = Arc<dyn Fn(&str, &AudioFrame) + Send + Sync>;

static TAP: Mutex<Option<VoiceTap>> = Mutex::new(None);

/// Hand each voice to `tap` from the next frame on, or to nothing with `None`.
pub fn set(tap: Option<VoiceTap>) {
    *TAP.lock().unwrap_or_else(PoisonError::into_inner) = tap;
}

/// One `frame` of a track. `speaker` says whose voice it is, or `None` for any other sound;
/// it is asked only while there is a tap.
pub fn offer(speaker: impl FnOnce() -> Option<String>, frame: &AudioFrame) {
    let Ok(tap) = TAP.try_lock() else {
        return;
    };
    if let Some(tap) = tap.as_ref()
        && let Some(speaker) = speaker()
    {
        tap(&speaker, frame);
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used, reason = "a test that panics is a failing test")]
mod tests {
    use super::*;

    #[test]
    fn a_voice_reaches_the_tap_until_it_is_taken_away() {
        let frame = AudioFrame {
            sample_rate: 48_000,
            channels: 1,
            data: vec![0.5; 4],
            timestamp_us: 0,
        };
        let heard = Arc::new(Mutex::new(Vec::new()));
        let writes = Arc::clone(&heard);
        set(Some(Arc::new(move |user, frame| {
            writes
                .lock()
                .unwrap()
                .push((user.to_owned(), frame.data.len()));
        })));
        offer(|| Some("@a:x".to_owned()), &frame);
        offer(|| None, &frame);
        set(None);
        offer(|| Some("@b:x".to_owned()), &frame);
        assert_eq!(*heard.lock().unwrap(), [("@a:x".to_owned(), 4)]);
    }
}
