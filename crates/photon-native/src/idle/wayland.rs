//! Idle events from a Wayland compositor (`ext-idle-notify-v1`).
//!
//! The watch opens its own connection to the compositor and reads it on its own thread,
//! which sleeps in a blocking read between events: nothing polls. The compositor sends
//! `idled` once no input arrived for the wait, and `resumed` at the next input. An idle
//! inhibitor (a video playing full screen, say) keeps the person from counting as idle.

use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;

use elementium_platform::{BoxAny, IdleSink, IdleWatch, IdleWatchError};
use wayland_client::globals::{GlobalListContents, registry_queue_init};
use wayland_client::protocol::{wl_callback, wl_registry, wl_seat};
use wayland_client::{Connection, Dispatch, EventQueue, QueueHandle};
use wayland_protocols::ext::idle_notify::v1::client::ext_idle_notification_v1::{
    self, ExtIdleNotificationV1,
};
use wayland_protocols::ext::idle_notify::v1::client::ext_idle_notifier_v1::ExtIdleNotifierV1;

/// The compositor's idle events, through `WAYLAND_DISPLAY`.
#[derive(Debug, Default, Clone, Copy)]
pub struct WaylandIdleWatch;

/// What the reading thread hands each event to.
struct Reader {
    sink: IdleSink,
    stopped: Arc<AtomicBool>,
}

/// Stops the watch: no more news reaches the sink, and the reading thread ends at its next
/// wake, which dropping asks the compositor for.
struct Guard {
    connection: Connection,
    notification: ExtIdleNotificationV1,
    queue: QueueHandle<Reader>,
    stopped: Arc<AtomicBool>,
}

impl Drop for Guard {
    fn drop(&mut self) {
        self.stopped.store(true, Ordering::Release);
        self.notification.destroy();
        // A round trip's answer wakes the reading thread so it can see it was stopped.
        let _callback = self.connection.display().sync(&self.queue, ());
        if let Err(error) = self.connection.flush() {
            tracing::debug!(%error, "idle watch: the compositor went away first");
        }
    }
}

fn unavailable(error: impl std::error::Error + Send + Sync + 'static) -> IdleWatchError {
    IdleWatchError::Unavailable(Box::new(error))
}

impl IdleWatch for WaylandIdleWatch {
    fn watch(&self, after: Duration, on_change: IdleSink) -> Result<BoxAny, IdleWatchError> {
        let connection = Connection::connect_to_env().map_err(unavailable)?;
        let (globals, queue) = registry_queue_init::<Reader>(&connection).map_err(unavailable)?;
        let handle = queue.handle();
        let seat: wl_seat::WlSeat = globals.bind(&handle, 1..=1, ()).map_err(unavailable)?;
        let notifier: ExtIdleNotifierV1 = globals.bind(&handle, 1..=1, ()).map_err(unavailable)?;
        let wait = u32::try_from(after.as_millis()).unwrap_or(u32::MAX);
        let notification = notifier.get_idle_notification(wait, &seat, &handle, ());
        connection.flush().map_err(unavailable)?;
        let stopped = Arc::new(AtomicBool::new(false));
        let reader = Reader {
            sink: on_change,
            stopped: Arc::clone(&stopped),
        };
        std::thread::Builder::new()
            .name("idle-watch".to_owned())
            .spawn(move || read(queue, reader))
            .map_err(unavailable)?;
        tracing::info!(?after, "watching the desktop for idle");
        Ok(Box::new(Guard {
            connection,
            notification,
            queue: handle,
            stopped,
        }))
    }
}

/// Hand each event on until the watch is stopped or the compositor goes away.
fn read(mut queue: EventQueue<Reader>, mut reader: Reader) {
    while !reader.stopped.load(Ordering::Acquire) {
        if let Err(error) = queue.blocking_dispatch(&mut reader) {
            tracing::warn!(%error, "idle watch: lost the compositor; presence stays as set");
            return;
        }
    }
    tracing::debug!("idle watch stopped");
}

impl Dispatch<ExtIdleNotificationV1, ()> for Reader {
    fn event(
        state: &mut Self,
        _: &ExtIdleNotificationV1,
        event: ext_idle_notification_v1::Event,
        (): &(),
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        if state.stopped.load(Ordering::Acquire) {
            return;
        }
        match event {
            ext_idle_notification_v1::Event::Idled => (state.sink)(true),
            ext_idle_notification_v1::Event::Resumed => (state.sink)(false),
            _ => {}
        }
    }
}

impl Dispatch<wl_registry::WlRegistry, GlobalListContents> for Reader {
    fn event(
        _: &mut Self,
        _: &wl_registry::WlRegistry,
        _: wl_registry::Event,
        _: &GlobalListContents,
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
    }
}

impl Dispatch<wl_seat::WlSeat, ()> for Reader {
    fn event(
        _: &mut Self,
        _: &wl_seat::WlSeat,
        _: wl_seat::Event,
        (): &(),
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
    }
}

impl Dispatch<ExtIdleNotifierV1, ()> for Reader {
    fn event(
        _: &mut Self,
        _: &ExtIdleNotifierV1,
        _: <ExtIdleNotifierV1 as wayland_client::Proxy>::Event,
        (): &(),
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
    }
}

impl Dispatch<wl_callback::WlCallback, ()> for Reader {
    fn event(
        _: &mut Self,
        _: &wl_callback::WlCallback,
        _: wl_callback::Event,
        (): &(),
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn without_a_compositor_the_watch_says_it_is_unavailable() {
        let watch = WaylandIdleWatch;
        let saved = std::env::var_os("WAYLAND_DISPLAY");
        if saved.is_some() {
            // A desktop session running the tests: nothing to prove here.
            return;
        }
        let refused = watch.watch(Duration::from_mins(10), Arc::new(|_| {}));
        assert!(matches!(refused, Err(IdleWatchError::Unavailable(_))));
    }
}
