//! Everything the speakers play, from every app, for the echo canceller.
//!
//! What Photon plays it knows already ([`crate::playback_tap`]). A game or music that comes
//! back through the microphone it can only cancel by hearing the speaker's whole mix, which
//! `PipeWire` offers as the sink's monitor and Windows as the speaker's loopback.

use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;

use photon_types::AudioFrame;

#[cfg(target_os = "linux")]
use crate::pipewire_audio::PipewireAudioCapture;
#[cfg(windows)]
use crate::speaker_loopback::SpeakerLoopback;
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
            .spawn(move || {
                let everything = || picked().everything;
                #[cfg(target_os = "linux")]
                follow(
                    &ended,
                    None,
                    everything,
                    |id| PipewireAudioCapture::start_speakers(id.map(sink_of)),
                    hear,
                );
                // Windows ends the stream when another speaker becomes the default one.
                #[cfg(windows)]
                follow(
                    &ended,
                    Some(QUIET),
                    everything,
                    SpeakerLoopback::start,
                    hear,
                );
            });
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
#[cfg(target_os = "linux")]
fn sink_of(speaker: &str) -> &str {
    speaker
        .split_once(':')
        .map_or(speaker, |(_host, name)| name)
}

/// A speaker being listened to.
trait Speaker {
    /// What it plays next, or `None` if nothing comes `within` that long.
    fn next(&self, within: Duration) -> Option<AudioFrame>;

    /// Whether nothing will come from it any more.
    fn failed(&self) -> bool;
}

#[cfg(target_os = "linux")]
impl Speaker for PipewireAudioCapture {
    fn next(&self, within: Duration) -> Option<AudioFrame> {
        self.recv_timeout(within)
    }

    fn failed(&self) -> bool {
        self.failed()
    }
}

#[cfg(windows)]
impl Speaker for SpeakerLoopback {
    fn next(&self, within: Duration) -> Option<AudioFrame> {
        self.next(within)
    }

    fn failed(&self) -> bool {
        self.failed()
    }
}

/// Listens to the speaker that is picked, and to another once that is picked. One that cannot
/// be heard, or not any more, is tried `again` after that long, or given up on.
fn follow<S: Speaker, E: std::fmt::Display>(
    stopped: &AtomicBool,
    again: Option<Duration>,
    picked: impl Fn() -> Option<String>,
    mut open: impl FnMut(Option<&str>) -> Result<S, E>,
    mut hear: impl FnMut(Option<&AudioFrame>),
) {
    let mut warned = false;
    while !stopped.load(Ordering::Acquire) {
        let speaker = picked();
        match open(speaker.as_deref()) {
            Ok(capture) => {
                warned = false;
                tracing::info!(
                    picked = speaker.is_some(),
                    "hearing everything the speakers play"
                );
                while !capture.failed() && picked() == speaker {
                    let frame = capture.next(QUIET);
                    if stopped.load(Ordering::Acquire) {
                        return;
                    }
                    hear(frame.as_ref());
                }
                hear(None);
                if !capture.failed() {
                    continue;
                }
            }
            Err(error) if warned => {
                tracing::debug!(%error, "what other apps play still cannot be heard");
            }
            Err(error) => {
                warned = true;
                tracing::warn!(%error, "what other apps play cannot be heard, so not cancelled");
            }
        }
        let Some(again) = again else { return };
        std::thread::sleep(again);
    }
}

#[cfg(test)]
mod tests {
    use std::cell::{Cell, RefCell};
    use std::collections::VecDeque;

    use super::*;

    const SOON: Option<Duration> = Some(Duration::from_millis(1));

    /// Plays a number of frames, and then is lost.
    struct Plays(Cell<u32>);

    impl Speaker for Plays {
        fn next(&self, _within: Duration) -> Option<AudioFrame> {
            let left = self.0.get().checked_sub(1)?;
            self.0.set(left);
            Some(AudioFrame {
                sample_rate: 48_000,
                channels: 2,
                data: vec![0.5; 4],
                timestamp_us: 0,
            })
        }

        fn failed(&self) -> bool {
            self.0.get() == 0
        }
    }

    /// Follows speakers that open as `openings` says, each with how many frames it plays, until
    /// those are used up. Returns which were asked for, and whether each thing told was sound.
    fn followed(
        again: Option<Duration>,
        picks: &RefCell<VecDeque<&str>>,
        openings: &[Result<u32, &'static str>],
    ) -> (Vec<Option<String>>, Vec<bool>) {
        let stopped = AtomicBool::new(false);
        let mut openings = openings.iter();
        let (mut asked, mut told) = (Vec::new(), Vec::new());
        follow(
            &stopped,
            again,
            || {
                let mut picks = picks.borrow_mut();
                let pick = picks.front().map(|&pick| pick.to_owned());
                if picks.len() > 1 {
                    picks.pop_front();
                }
                pick
            },
            |id| {
                asked.push(id.map(str::to_owned));
                let Some(opening) = openings.next() else {
                    stopped.store(true, Ordering::Release);
                    return Err("used up");
                };
                opening.map(|frames| Plays(Cell::new(frames)))
            },
            |frame| told.push(frame.is_some()),
        );
        (asked, told)
    }

    #[test]
    fn a_lost_speaker_is_told_as_quiet_and_opened_again() {
        let heard = followed(SOON, &RefCell::default(), &[Ok(1), Ok(2)]);
        assert_eq!(heard, (vec![None; 3], vec![true, false, true, true, false]));
    }

    #[test]
    fn a_speaker_that_does_not_open_is_tried_again() {
        let heard = followed(SOON, &RefCell::default(), &[Err("busy"), Err("busy"), Ok(1)]);
        assert_eq!(heard, (vec![None; 4], vec![true, false]));
    }

    #[test]
    fn without_a_time_to_try_again_it_gives_up() {
        let lost = followed(None, &RefCell::default(), &[Ok(1), Ok(1)]);
        assert_eq!(lost, (vec![None], vec![true, false]));
        let refused = followed(None, &RefCell::default(), &[Err("busy"), Ok(1)]);
        assert_eq!(refused, (vec![None], vec![]));
    }

    #[test]
    fn another_speaker_is_opened_once_it_is_picked() {
        // Asked for before opening and before each frame.
        let picks = RefCell::new(VecDeque::from(["one", "one", "two"]));
        let (asked, told) = followed(None, &picks, &[Ok(9), Ok(1)]);
        assert_eq!(asked, [Some("one".to_owned()), Some("two".to_owned())]);
        assert_eq!(told, [true, false, true, false]);
    }

    #[test]
    #[cfg(target_os = "linux")]
    fn a_speakers_id_names_its_sink() {
        assert_eq!(
            sink_of("pipewire:alsa_output.usb-Speaker"),
            "alsa_output.usb-Speaker"
        );
        assert_eq!(sink_of("pipewire:a:b"), "a:b");
        assert_eq!(sink_of("plain"), "plain");
    }
}
