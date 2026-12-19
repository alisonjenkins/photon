//! Desktop notifications for any front end.
//!
//! A front end hands each notice the core pushed to a [`Notifier`]; when the user clicks
//! one, the room it names comes back through the click callback so the front end can open it.
//! `notify-rust` stays in here: the iced and Bevy sides see only the trait and the closure.

use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};

/// The name the notification service shows as the sender.
const APP_NAME: &str = "Photon";

/// How long a notification stays up before the service closes it.
const SHOWN_FOR_MS: u32 = 10_000;

/// Each notification waiting for a click holds a thread until it is clicked or closed. Past
/// this many, new ones are shown without waiting, so a service that never reports a close
/// cannot pile threads up.
const MAX_WAITING: usize = 8;

static WAITING: AtomicUsize = AtomicUsize::new(0);

/// One notification to show.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Notice {
    /// The room to open when the notification is clicked.
    pub room_id: String,
    pub title: String,
    pub body: String,
}

/// Shows notices. A front end takes one by injection and never names the service behind it.
pub trait Notifier: Send + Sync {
    /// Show `notice`; returns at once.
    fn show(&self, notice: Notice);
}

/// Called with the room id of a clicked notification, from a background thread.
pub type OnClick = Arc<dyn Fn(String) + Send + Sync>;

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
    /// A notifier that calls `on_click` with the room id when a notification is clicked.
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
        notification.action("default", "Open");
        let handle = match notification.show() {
            Ok(handle) => handle,
            Err(error) => {
                tracing::warn!(%error, room_id = %notice.room_id, "showing a notification failed");
                return;
            }
        };
        if WAITING.fetch_add(1, Ordering::AcqRel) >= MAX_WAITING {
            WAITING.fetch_sub(1, Ordering::AcqRel);
            return;
        }
        handle.wait_for_action(|action| {
            if action == "default" {
                on_click(notice.room_id.clone());
            }
        });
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
