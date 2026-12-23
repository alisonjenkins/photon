//! [`DesktopNotifier`]: notices through the desktop's notification service (`notify-rust`).

use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};

use super::{Notice, Notifier, OnClick};

/// The name the notification service shows as the sender.
const APP_NAME: &str = "Photon";

/// How long a notification stays up before the service closes it.
const SHOWN_FOR_MS: u32 = 10_000;

/// Each notification waiting for a click holds a thread until it is clicked or closed. Past
/// this many, new ones are shown with nothing to press, so a service that never reports a close
/// cannot pile threads up.
const MAX_WAITING: usize = 8;

static WAITING: AtomicUsize = AtomicUsize::new(0);

/// The name the service has for a click on the notification itself.
#[cfg(all(unix, not(target_os = "macos")))]
const OPEN: &str = "default";
#[cfg(all(unix, not(target_os = "macos")))]
const MARK_READ: &str = "mark-read";

/// What the service's `action` means. It also reports a close as one.
#[cfg(all(unix, not(target_os = "macos")))]
fn pressed(action: &str) -> Option<super::Pressed> {
    match action {
        OPEN => Some(super::Pressed::Open),
        MARK_READ => Some(super::Pressed::MarkRead),
        _ => None,
    }
}

/// Shows notices through the desktop's notification service.
pub struct DesktopNotifier {
    on_click: OnClick,
}

impl std::fmt::Debug for DesktopNotifier {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("DesktopNotifier").finish_non_exhaustive()
    }
}

impl DesktopNotifier {
    /// A notifier that calls `on_click` with the room id when a notification is clicked, or its
    /// button is.
    #[must_use]
    pub fn new(on_click: OnClick) -> Self {
        Self { on_click }
    }
}

impl Notifier for DesktopNotifier {
    fn show(&self, notice: Notice) {
        let on_click = Arc::clone(&self.on_click);
        let spawned = std::thread::Builder::new()
            .name("notification".to_owned())
            .spawn(move || show_and_wait(&notice, &on_click));
        if let Err(error) = spawned {
            tracing::warn!(%error, "could not start the notification thread");
        }
    }
}

fn show_and_wait(notice: &Notice, on_click: &OnClick) {
    let mut notification = notify_rust::Notification::new();
    notification
        .appname(APP_NAME)
        .summary(&notice.title)
        .body(&notice.body)
        .timeout(notify_rust::Timeout::Milliseconds(SHOWN_FOR_MS));
    #[cfg(all(unix, not(target_os = "macos")))]
    {
        let waits = WAITING.fetch_add(1, Ordering::AcqRel) < MAX_WAITING;
        if waits {
            notification.action(OPEN, "Open");
            if notice.can_mark_read {
                notification.action(MARK_READ, "Mark as read");
            }
        }
        match notification.show() {
            Ok(handle) if waits => handle.wait_for_action(|action| {
                if let Some(pressed) = pressed(action) {
                    on_click(notice.room_id.clone(), pressed);
                }
            }),
            Ok(_) => {}
            Err(error) => {
                tracing::warn!(%error, room_id = %notice.room_id, "showing a notification failed");
            }
        }
        WAITING.fetch_sub(1, Ordering::AcqRel);
    }
    #[cfg(not(all(unix, not(target_os = "macos"))))]
    {
        let _ = (on_click, &WAITING, MAX_WAITING, Ordering::AcqRel);
        if let Err(error) = notification.show().map(drop) {
            tracing::warn!(%error, room_id = %notice.room_id, "showing a notification failed");
        }
    }
}

#[cfg(all(test, unix, not(target_os = "macos")))]
mod tests {
    use super::super::Pressed;
    use super::*;

    #[test]
    fn a_close_is_not_a_press() {
        assert_eq!(pressed(OPEN), Some(Pressed::Open));
        assert_eq!(pressed(MARK_READ), Some(Pressed::MarkRead));
        assert_eq!(pressed("__closed"), None);
    }
}
