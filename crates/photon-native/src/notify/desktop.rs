//! [`DesktopNotifier`]: notices through the desktop's notification service (`notify-rust`).

#[cfg(all(unix, not(target_os = "macos")))]
use photon_text::tr;
use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};

use super::{Notice, Notifier, OnClick};

#[cfg(target_os = "linux")]
mod replies;
#[cfg(target_os = "linux")]
use replies::Replies;

/// Nothing can be written in a notification here.
#[cfg(not(target_os = "linux"))]
#[derive(Clone)]
struct Replies;

#[cfg(not(target_os = "linux"))]
impl Replies {
    fn new(_: OnClick) -> Self {
        Self
    }
}

/// The name the notification service shows as the sender.
const APP_NAME: &str = "Photon";

/// How long a notification stays up before the service closes it.
const SHOWN_FOR_MS: u32 = 10_000;

/// Each notification waiting for a click holds a thread until it is clicked or closed. Past
/// this many, new ones are shown with nothing to press, so a service that never reports a close
/// cannot pile threads up.
const MAX_WAITING: usize = 8;

/// How long after a notification closed what was written in it may still come.
#[cfg(target_os = "linux")]
const REPLY_IS_LATE: std::time::Duration = std::time::Duration::from_secs(1);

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
    replies: Replies,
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
        Self {
            replies: Replies::new(Arc::clone(&on_click)),
            on_click,
        }
    }
}

impl Notifier for DesktopNotifier {
    fn show(&self, notice: Notice) {
        let on_click = Arc::clone(&self.on_click);
        let replies = self.replies.clone();
        let spawned = std::thread::Builder::new()
            .name("notification".to_owned())
            .spawn(move || show_and_wait(&notice, &on_click, &replies));
        if let Err(error) = spawned {
            tracing::warn!(%error, "could not start the notification thread");
        }
    }
}

/// What a notification service says it does when it reads the body as markup.
#[cfg(all(unix, not(target_os = "macos")))]
const READS_MARKUP: &str = "body-markup";

/// `text` as the body to send, given what the notification service can do. Most desktops read
/// the body as markup, and a message is somebody else's text: its links, pictures and styling
/// are shown as typed instead of being acted on. `None`, when the service did not say, counts
/// as reading markup.
#[cfg(all(unix, not(target_os = "macos")))]
fn body_for(text: &str, capabilities: Option<&[String]>) -> String {
    if capabilities.is_some_and(|all| all.iter().all(|one| one != READS_MARKUP)) {
        return text.to_owned();
    }
    let mut escaped = String::with_capacity(text.len());
    for c in text.chars() {
        match c {
            '&' => escaped.push_str("&amp;"),
            '<' => escaped.push_str("&lt;"),
            '>' => escaped.push_str("&gt;"),
            _ => escaped.push(c),
        }
    }
    escaped
}

/// The body to send for `text`, asking the notification service what it reads.
#[cfg(all(unix, not(target_os = "macos")))]
fn body(text: &str) -> String {
    // Nothing to escape, so nothing to ask.
    if !text.contains(['&', '<', '>']) {
        return text.to_owned();
    }
    let capabilities = notify_rust::get_capabilities()
        .map_err(
            |error| tracing::debug!(%error, "the notification service did not say what it can do"),
        )
        .ok();
    body_for(text, capabilities.as_deref())
}

/// These services take plain text only.
#[cfg(not(all(unix, not(target_os = "macos"))))]
fn body(text: &str) -> String {
    text.to_owned()
}

/// Whether the notification service has a field to answer in.
#[cfg(target_os = "linux")]
fn shows_reply_fields() -> bool {
    notify_rust::get_capabilities().is_ok_and(|all| all.iter().any(|one| one == replies::REPLY))
}

fn show_and_wait(notice: &Notice, on_click: &OnClick, replies: &Replies) {
    let mut notification = notify_rust::Notification::new();
    notification
        .appname(APP_NAME)
        .summary(&notice.title)
        .body(&body(&notice.body))
        .timeout(notify_rust::Timeout::Milliseconds(SHOWN_FOR_MS));
    #[cfg(all(unix, not(target_os = "macos")))]
    {
        let waits = WAITING.fetch_add(1, Ordering::AcqRel) < MAX_WAITING;
        if waits {
            notification.action(OPEN, tr!("Open"));
            if notice.can_mark_read {
                notification.action(MARK_READ, tr!("Mark as read"));
            }
        }
        #[cfg(target_os = "linux")]
        let service = (waits && notice.can_reply && shows_reply_fields())
            .then(|| replies.ready())
            .flatten();
        #[cfg(target_os = "linux")]
        if service.is_some() {
            notification.action(replies::REPLY, tr!("Reply"));
        }
        #[cfg(not(target_os = "linux"))]
        let _ = replies;
        match notification.show() {
            Ok(handle) if waits => {
                #[cfg(target_os = "linux")]
                let asked = service.map(|service| (Some(service), handle.id()));
                #[cfg(target_os = "linux")]
                if let Some(asked) = &asked {
                    replies.open(asked.clone(), &notice.room_id);
                }
                handle.wait_for_action(|action| {
                    if let Some(pressed) = pressed(action) {
                        on_click(notice.room_id.clone(), pressed);
                    }
                });
                #[cfg(target_os = "linux")]
                if let Some(asked) = &asked {
                    // An answer closes the notification, and may be heard after that.
                    std::thread::sleep(REPLY_IS_LATE);
                    replies.close(asked);
                }
            }
            Ok(_) => {}
            Err(error) => {
                tracing::warn!(%error, room_id = %notice.room_id, "showing a notification failed");
            }
        }
        WAITING.fetch_sub(1, Ordering::AcqRel);
    }
    #[cfg(not(all(unix, not(target_os = "macos"))))]
    {
        let _ = (on_click, replies, &WAITING, MAX_WAITING, Ordering::AcqRel);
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
    fn a_body_is_shown_as_typed_whatever_the_service_reads() {
        let text = "<b>1 < 2</b> & <a href=\"https://example.test\">more</a>";
        let escaped = "&lt;b&gt;1 &lt; 2&lt;/b&gt; &amp; &lt;a href=\"https://example.test\"&gt;more&lt;/a&gt;";
        let can = |what: &[&str]| what.iter().map(|one| (*one).to_owned()).collect::<Vec<_>>();
        assert_eq!(
            body_for(text, Some(&can(&["actions", READS_MARKUP]))),
            escaped
        );
        assert_eq!(body_for(text, None), escaped);
        assert_eq!(body_for(text, Some(&can(&["actions", "body"]))), text);
    }

    #[test]
    fn a_close_is_not_a_press() {
        assert_eq!(pressed(OPEN), Some(Pressed::Open));
        assert_eq!(pressed(MARK_READ), Some(Pressed::MarkRead));
        assert_eq!(pressed("__closed"), None);
    }
}
