//! The recording in hand: which composer it is for, how it is doing, and the microphone that
//! hears it.

use std::sync::Arc;
use std::sync::Mutex;
use std::sync::MutexGuard;
use std::sync::PoisonError;
use std::time::Duration;

use photon_api::DraftId;
use photon_api::Observable;
use photon_api::voice_recording::RecordingState;
use photon_api::voice_recording::VoiceRecording;

use crate::request_ui_wake;

#[cfg(not(target_arch = "wasm32"))]
mod take;
#[cfg(target_arch = "wasm32")]
#[path = "voice_recording/no_take.rs"]
mod take;

pub use take::record;
use take::Take;

/// A voice message as it was recorded, ready to be sent.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Recorded {
    /// An Ogg file of Opus sound.
    pub file: Vec<u8>,
    pub length: Duration,
    /// How loud it is from start to end, each step from 0 to 1024.
    pub loudness: Vec<u16>,
}

#[derive(Default)]
struct Held {
    /// Which recording this is: what an earlier one still says is not heard.
    turn: u64,
    shown: Option<VoiceRecording>,
    take: Option<Take>,
    /// The recording once it is over.
    recorded: Option<Arc<Recorded>>,
}

/// The one recording in hand.
pub struct VoiceRecorder {
    held: Mutex<Held>,
    seen: Arc<Observable<Option<VoiceRecording>>>,
}

impl Default for VoiceRecorder {
    fn default() -> Self {
        Self {
            held: Mutex::default(),
            seen: Arc::new(Observable::new(None, request_ui_wake)),
        }
    }
}

impl VoiceRecorder {
    pub fn seen(&self) -> Arc<Observable<Option<VoiceRecording>>> {
        Arc::clone(&self.seen)
    }

    fn held(&self) -> MutexGuard<'_, Held> {
        self.held.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Change what is in hand, and show it when it differs.
    fn change<T>(&self, change: impl FnOnce(&mut Held) -> T) -> T {
        let mut held = self.held();
        let value = change(&mut held);
        if *self.seen.snapshot() != held.shown {
            self.seen.publish(held.shown.clone());
        }
        drop(held);
        value
    }

    /// Change what is shown of the recording of `turn`, if it is still in hand.
    fn show(&self, turn: u64, change: impl FnOnce(&mut VoiceRecording)) {
        self.change(|held| {
            if held.turn == turn
                && let Some(shown) = &mut held.shown
            {
                change(shown);
            }
        });
    }

    /// Begin a recording for `draft` in place of any other, and say which it is.
    fn begin(&self, draft: &DraftId) -> u64 {
        let (turn, before) = self.change(|held| {
            let next = held.turn.saturating_add(1);
            let shown = VoiceRecording {
                draft: draft.clone(),
                state: RecordingState::Starting,
                length: Duration::ZERO,
                level: 0,
            };
            let fresh = Held {
                turn: next,
                shown: Some(shown),
                take: None,
                recorded: None,
            };
            (next, std::mem::replace(held, fresh))
        });
        // The microphone is let go of outside the lock: it may wait for what it still says.
        drop(before);
        turn
    }

    /// Let go of the microphone and keep what it heard. One not open yet is given up.
    pub fn stop(&self) {
        let microphone = self.change(|held| {
            let shown = held.shown.as_mut()?;
            match shown.state {
                RecordingState::Recording => {
                    shown.state = RecordingState::Stopped;
                    shown.level = 0;
                    held.take.as_mut()?.end()
                }
                RecordingState::Starting => {
                    held.shown = None;
                    held.take.as_mut()?.end()
                }
                _ => None,
            }
        });
        drop(microphone);
    }

    /// Hold no recording.
    pub fn discard(&self) {
        let before = self.change(|held| {
            let empty = Held {
                turn: held.turn.saturating_add(1),
                ..Held::default()
            };
            std::mem::replace(held, empty)
        });
        drop(before);
    }

    /// Stop, and get the recording ready to send. `None` when there is none, or it is on its
    /// way already.
    pub async fn finish(&self) -> Option<(u64, DraftId, Arc<Recorded>)> {
        self.stop();
        let (turn, draft, ready, waited) = self.change(|held| {
            let shown = held.shown.as_mut()?;
            if !matches!(
                shown.state,
                RecordingState::Stopped | RecordingState::NotSent
            ) {
                return None;
            }
            shown.state = RecordingState::Sending;
            let waited = held.take.take().map(Take::recorded);
            Some((held.turn, shown.draft.clone(), held.recorded.clone(), waited))
        })?;
        let recorded = match (ready, waited) {
            (Some(ready), _) => Some(ready),
            (None, Some(waited)) => waited.await.map(Arc::new),
            (None, None) => None,
        };
        if let Some(recorded) = recorded {
            self.held().recorded = Some(Arc::clone(&recorded));
            return Some((turn, draft, recorded));
        }
        tracing::warn!("nothing was recorded to send");
        self.sent(turn, false);
        None
    }

    /// The recording of `turn` is on its way, or could not be sent.
    pub fn sent(&self, turn: u64, went: bool) {
        self.change(|held| {
            if held.turn != turn {
                return;
            }
            if went {
                held.shown = None;
                held.recorded = None;
            } else if let Some(shown) = &mut held.shown {
                shown.state = RecordingState::NotSent;
            }
        });
    }
}
