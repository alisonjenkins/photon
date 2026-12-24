//! Notices a live microphone that has given nothing but silence since it opened: switched off
//! at the device, muted in the desktop's mixer, or the wrong one.
//!
//! A working microphone always carries some noise, so only samples that are zero count. Once
//! it gave any sound it is not suspected again until it is opened anew: from then on, silence
//! is the user's own doing.

#[cfg(target_arch = "wasm32")]
use std::rc::Rc as Shared;
use std::sync::Arc;
#[cfg(not(target_arch = "wasm32"))]
use std::sync::Arc as Shared;
use std::sync::atomic::{AtomicU8, Ordering};
use std::time::Duration;

use photon_platform::capture::AudioFrameSink;
use photon_types::AudioFrame;

/// How long a microphone may give nothing but silence before the user is told. Some give
/// a moment of it while they start.
const SILENT_FOR: Duration = Duration::from_secs(5);
/// Under half the smallest step of 16-bit sound: what conversion makes of a zero.
const ZERO: f32 = 1.0e-5;

const NOTHING: u8 = 0;
const SILENCE: u8 = 1;
const SOUND: u8 = 2;

/// Listens along with what one call's microphone gives.
#[derive(Debug, Default)]
pub struct SilentMic {
    /// The most that came since the microphone opened. No frame at all is no silence.
    heard: Arc<AtomicU8>,
    /// The device and when its silence was first seen, by the call's clock.
    since: Option<(Option<String>, Duration)>,
    silent: bool,
}

impl SilentMic {
    /// `sink`, with every frame listened to on its way.
    #[must_use]
    pub fn listening(&self, sink: AudioFrameSink) -> AudioFrameSink {
        let heard = Arc::clone(&self.heard);
        Shared::new(move |frame: AudioFrame| {
            // One look at a number per frame once the microphone proved to work.
            if heard.load(Ordering::Relaxed) != SOUND && !frame.data.is_empty() {
                let sound = frame.data.iter().any(|sample| sample.abs() > ZERO);
                heard.fetch_max(if sound { SOUND } else { SILENCE }, Ordering::Relaxed);
            }
            sink(frame);
        })
    }

    /// Whether the user is to be told that `device` gives only silence.
    #[must_use]
    pub fn is_silent(&self, device: Option<&String>) -> bool {
        self.silent && self.since.as_ref().is_some_and(|(of, _)| of.as_ref() == device)
    }

    /// One look, on the call's tick: `live` is the device of the running microphone, `None`
    /// while it is muted. Returns whether [`Self::is_silent`] changed.
    pub fn look(&mut self, live: Option<Option<String>>, now: Duration) -> bool {
        let before = self.silent;
        let same = matches!((&self.since, &live), (Some((was, _)), Some(is)) if was == is);
        if !same {
            self.heard.store(NOTHING, Ordering::Relaxed);
            self.silent = false;
            self.since = live.map(|device| (device, now));
            return before;
        }
        let long = self
            .since
            .as_ref()
            .is_some_and(|(_, since)| now.saturating_sub(*since) >= SILENT_FOR);
        self.silent = long && self.heard.load(Ordering::Relaxed) == SILENCE;
        self.silent != before
    }
}

#[cfg(test)]
mod tests {
    use std::sync::atomic::AtomicUsize;

    use super::*;

    /// A microphone listened to, and how many of its frames went on.
    struct Rig {
        mic: SilentMic,
        sink: AudioFrameSink,
        passed: Arc<AtomicUsize>,
    }

    impl Rig {
        fn new() -> Self {
            let mic = SilentMic::default();
            let passed = Arc::new(AtomicUsize::new(0));
            let count = Arc::clone(&passed);
            let sink = mic.listening(Arc::new(move |_: AudioFrame| {
                count.fetch_add(1, Ordering::Relaxed);
            }));
            Self { mic, sink, passed }
        }

        fn give(&self, data: Vec<f32>) {
            (self.sink)(AudioFrame {
                sample_rate: 48_000,
                channels: 1,
                data,
                timestamp_us: 0,
            });
        }

        /// A look at `second`, with the microphone named `device` live.
        fn look(&mut self, device: &str, second: u64) -> bool {
            let device = Some(device.to_owned());
            self.mic.look(Some(device.clone()), Duration::from_secs(second));
            self.mic.is_silent(device.as_ref())
        }
    }

    #[test]
    fn only_silence_for_a_while_is_told_and_any_sound_ends_it() {
        let mut rig = Rig::new();
        assert!(!rig.look("usb", 1));
        rig.give(vec![0.0; 480]);
        assert!(!rig.look("usb", 5));
        assert!(rig.look("usb", 6));
        rig.give(vec![0.0, 0.001]);
        assert!(!rig.look("usb", 7));
        rig.give(vec![0.0; 480]);
        assert!(!rig.look("usb", 60), "it works; silence now is the user's own");
        assert_eq!(rig.passed.load(Ordering::Relaxed), 3, "every frame goes on");
    }

    #[test]
    fn a_microphone_that_gives_no_frames_is_not_called_silent() {
        let mut rig = Rig::new();
        rig.look("usb", 0);
        rig.give(Vec::new());
        assert!(!rig.look("usb", 60));
    }

    #[test]
    fn another_microphone_or_an_unmute_starts_anew() {
        let mut rig = Rig::new();
        rig.look("usb", 0);
        rig.give(vec![0.0; 480]);
        assert!(rig.look("usb", 10));
        assert!(!rig.mic.is_silent(Some(&"desk".to_owned())), "before the next look too");
        assert!(!rig.look("desk", 11));
        rig.give(vec![0.0; 480]);
        assert!(rig.look("desk", 16));
        assert!(rig.mic.look(None, Duration::from_secs(17)), "muted: it changed");
        assert!(!rig.look("desk", 18));
        assert!(!rig.look("desk", 30), "nothing came since");
    }
}
