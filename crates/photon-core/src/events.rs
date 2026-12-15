//! The one place the core's one-shot events leave it: the frontend's sink, while one is
//! attached.

use std::fmt;
use std::sync::{Arc, Mutex, PoisonError};

use photon_api::events::{Event, EventSink};

use crate::request_ui_wake;

/// The frontend's sink, if one is attached. Shared by every part of the core that pushes.
#[derive(Default)]
pub struct Events {
    sink: Mutex<Option<Arc<dyn EventSink>>>,
}

impl fmt::Debug for Events {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Events")
            .field("attached", &self.sink().is_some())
            .finish()
    }
}

impl Events {
    pub fn attach(&self, sink: Arc<dyn EventSink>) {
        tracing::debug!("event sink attached");
        *self.sink.lock().unwrap_or_else(PoisonError::into_inner) = Some(sink);
    }

    pub fn detach(&self) {
        tracing::debug!("event sink detached");
        *self.sink.lock().unwrap_or_else(PoisonError::into_inner) = None;
    }

    /// Hand `event` to the attached sink and ask the UI for a frame to take it in; with no
    /// sink attached it is dropped.
    pub fn push(&self, event: Event) {
        let kind = kind_of(&event);
        // Pushed outside the lock, so a sink that attaches or pushes again cannot deadlock.
        let Some(sink) = self.sink() else {
            tracing::debug!(kind, "event dropped; no frontend attached");
            return;
        };
        tracing::trace!(kind, "event pushed");
        sink.push(event);
        request_ui_wake();
    }

    fn sink(&self) -> Option<Arc<dyn EventSink>> {
        self.sink
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .clone()
    }
}

/// The event's name for logs; never its contents, which can carry message text.
const fn kind_of(event: &Event) -> &'static str {
    match event {
        Event::SignInFailed(_) => "sign_in_failed",
        Event::Notify(_) => "notify",
        Event::PlaySound(_) => "play_sound",
        Event::Toast(_) => "toast",
    }
}
