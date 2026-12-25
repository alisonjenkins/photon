//! The video being recorded for a chat: which composer it is for, how it is doing, and the
//! devices that make it (spec 021 B80).

use std::sync::Arc;
use std::sync::Mutex;
use std::sync::MutexGuard;
#[cfg(not(target_arch = "wasm32"))]
use std::sync::OnceLock;
use std::sync::PoisonError;
use std::time::Duration;

use photon_api::DraftId;
use photon_api::Observable;
use photon_api::drafts::DraftAttachment;
use photon_api::frames::FrameSink;
use photon_api::strings::MessageId;
use photon_api::video_recording::FilmSource;
use photon_api::video_recording::FilmingState;
use photon_api::video_recording::VideoRecording;
use photon_api::video_recording::preview;
use photon_platform::FrameSlot;
#[cfg(not(target_arch = "wasm32"))]
use photon_platform::ScreenCaptureBackend;

use crate::call::frames::show_frame;
use crate::request_ui_wake;

#[cfg(target_arch = "wasm32")]
#[path = "video_recording/no_take.rs"]
mod take;
#[cfg(not(target_arch = "wasm32"))]
mod take;

pub use take::films_screen;
pub use take::record;
use take::Take;

#[derive(Default)]
struct Held {
    /// Which recording this is: what an earlier one still says is not heard.
    turn: u64,
    shown: Option<VideoRecording>,
    take: Option<Take>,
}

/// The one recording being made.
pub struct VideoRecorder {
    held: Mutex<Held>,
    seen: Arc<Observable<Option<VideoRecording>>>,
    /// Captures screens. Set once by the frontend; until then none is offered.
    #[cfg(not(target_arch = "wasm32"))]
    screen: OnceLock<Arc<dyn ScreenCaptureBackend>>,
    /// The newest picture.
    slot: FrameSlot,
    /// Whether the GUI holds a picture.
    drawn: Mutex<bool>,
}

impl Default for VideoRecorder {
    fn default() -> Self {
        let slot = FrameSlot::default();
        slot.share_frames();
        // The camera's effects give pixels; nothing here makes a GPU frame.
        slot.refuse_gpu_frames();
        Self {
            held: Mutex::default(),
            seen: Arc::new(Observable::new(None, request_ui_wake)),
            #[cfg(not(target_arch = "wasm32"))]
            screen: OnceLock::new(),
            slot,
            drawn: Mutex::new(false),
        }
    }
}

impl VideoRecorder {
    pub fn seen(&self) -> Arc<Observable<Option<VideoRecording>>> {
        Arc::clone(&self.seen)
    }

    /// Offer recordings of the screen with `screen`. The first one stays.
    #[cfg(not(target_arch = "wasm32"))]
    pub fn use_screen(&self, screen: Arc<dyn ScreenCaptureBackend>) {
        if self.screen.set(screen).is_err() {
            tracing::warn!("a second way to record the screen is not used");
        }
    }

    #[cfg(not(target_arch = "wasm32"))]
    pub fn screen(&self) -> Option<&Arc<dyn ScreenCaptureBackend>> {
        let can = |screen: &&Arc<dyn ScreenCaptureBackend>| {
            let can = screen.capabilities();
            can.monitors || can.windows
        };
        self.screen.get().filter(can)
    }

    fn held(&self) -> MutexGuard<'_, Held> {
        self.held.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Change what is held, and show it when it differs.
    fn change<T>(&self, change: impl FnOnce(&mut Held) -> T) -> T {
        let mut held = self.held();
        let value = change(&mut held);
        if *self.seen.snapshot() != held.shown {
            self.seen.publish(held.shown.clone());
        }
        drop(held);
        value
    }

    /// Change what is shown of the recording of `turn`, if it is still the one held.
    fn show(&self, turn: u64, change: impl FnOnce(&mut VideoRecording)) {
        self.change(|held| {
            if held.turn == turn
                && let Some(shown) = &mut held.shown
            {
                change(shown);
            }
        });
    }

    /// Begin a recording of `source` for `draft` in place of any other, and say which it is.
    fn begin(&self, draft: &DraftId, source: FilmSource) -> u64 {
        let (turn, before) = self.change(|held| {
            let next = held.turn.saturating_add(1);
            let fresh = Held {
                turn: next,
                shown: Some(VideoRecording {
                    draft: draft.clone(),
                    source,
                    state: FilmingState::Starting,
                    length: Duration::ZERO,
                    no_sound: None,
                }),
                take: None,
            };
            (next, std::mem::replace(held, fresh))
        });
        // The devices are let go of outside the lock: they may wait for what they still say.
        drop(before);
        turn
    }

    /// Let go of the devices, and keep what they gave. A recording whose camera is not open yet
    /// is given up.
    pub fn stop(&self) {
        let devices = self.change(|held| {
            let shown = held.shown.as_mut()?;
            match shown.state {
                FilmingState::Recording => shown.state = FilmingState::Ended,
                FilmingState::Starting => {
                    held.turn = held.turn.saturating_add(1);
                    held.shown = None;
                }
                _ => return None,
            }
            held.take.as_mut()?.end()
        });
        drop(devices);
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

    /// Let go of the devices, and give what was recorded with the composer it is for.
    pub async fn finish(&self) -> Option<(DraftId, DraftAttachment)> {
        let (turn, draft, source, take) = self.change(|held| {
            let shown = held.shown.as_mut()?;
            if !matches!(shown.state, FilmingState::Recording | FilmingState::Ended) {
                return None;
            }
            shown.state = FilmingState::Finishing;
            Some((held.turn, shown.draft.clone(), shown.source, held.take.take()?))
        })?;
        let Some(file) = take.recorded().await else {
            tracing::warn!("no picture came to send");
            self.show(turn, |shown| {
                shown.state = match source {
                    FilmSource::Camera => FilmingState::Failed(MessageId::CameraDidNotStart),
                    FilmSource::Screen => FilmingState::NoScreen,
                };
            });
            return None;
        };
        // Discarded while the file was written: it is not wanted any more.
        self.change(|held| (held.turn == turn).then(|| held.shown = None))?;
        tracing::info!(bytes = file.bytes.len(), "a video is recorded");
        Some((draft, file))
    }

    /// Lend the newest picture to `sink`, and take the last one away once nothing
    /// records.
    pub fn show_frames(&self, sink: &mut impl FrameSink) {
        let seen = matches!(
            self.seen.snapshot().as_ref(),
            Some(shown) if shown.state == FilmingState::Recording
        );
        let mut drawn = self.drawn.lock().unwrap_or_else(PoisonError::into_inner);
        if let Some(frame) = self.slot.take()
            && seen
        {
            match show_frame(sink, &preview(), &self.slot, frame) {
                Ok(()) => *drawn = true,
                Err(reason) => tracing::warn!(%reason, "dropped a picture of the recording"),
            }
        }
        if *drawn && !seen {
            sink.clear(&preview());
            *drawn = false;
        }
        drop(drawn);
    }
}
