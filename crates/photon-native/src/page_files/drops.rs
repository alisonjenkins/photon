//! Files dropped on the page.
//!
//! Left to itself the browser opens a dropped file or link in place of the page, so the page
//! takes every drop, and lets go of what is not a file.

use std::path::PathBuf;
use std::pin::Pin;
use std::task::Context;
use std::task::Poll;

use futures_channel::mpsc::UnboundedReceiver;
use futures_channel::mpsc::unbounded;
use futures_util::Stream;
use wasm_bindgen::JsCast as _;
use wasm_bindgen::prelude::Closure;
use web_sys::DragEvent;
use web_sys::EventTarget;

use super::keep_all;

/// The files dropped on the page, each by the path to read it from, for as long as this is
/// kept.
#[must_use]
pub struct Drops {
    paths: UnboundedReceiver<PathBuf>,
    _listeners: Vec<Listener>,
}

impl Drops {
    /// Start listening. Without a page nothing is ever dropped.
    pub fn listen() -> Self {
        let (dropped, paths) = unbounded();
        // The browser drops only where something over it has said that it may.
        let over = |event: DragEvent| event.prevent_default();
        let drop = move |event: DragEvent| {
            event.prevent_default();
            let files = event.data_transfer().and_then(|data| data.files());
            for path in files.map(keep_all).unwrap_or_default() {
                // Fails only when nobody listens any more.
                let _ = dropped.unbounded_send(path);
            }
        };
        let listeners = web_sys::window().map_or_else(Vec::new, |page| {
            vec![
                Listener::new(page.clone().into(), "dragover", over),
                Listener::new(page.into(), "drop", drop),
            ]
        });
        Self {
            paths,
            _listeners: listeners,
        }
    }
}

impl Stream for Drops {
    type Item = PathBuf;

    fn poll_next(mut self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<Option<PathBuf>> {
        Pin::new(&mut self.paths).poll_next(cx)
    }
}

/// Something the page listens for, until this is dropped.
struct Listener {
    target: EventTarget,
    event: &'static str,
    heard: Closure<dyn FnMut(DragEvent)>,
}

impl Listener {
    fn new(
        target: EventTarget,
        event: &'static str,
        hear: impl FnMut(DragEvent) + 'static,
    ) -> Self {
        let heard = Closure::new(hear);
        if let Err(why) =
            target.add_event_listener_with_callback(event, heard.as_ref().unchecked_ref())
        {
            tracing::warn!(event, ?why, "files cannot be dropped on the page");
        }
        Self {
            target,
            event,
            heard,
        }
    }
}

impl Drop for Listener {
    fn drop(&mut self) {
        // Refused only for a listener that is not there.
        self.target
            .remove_event_listener_with_callback(self.event, self.heard.as_ref().unchecked_ref())
            .ok();
    }
}
