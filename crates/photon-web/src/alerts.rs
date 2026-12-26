//! Notifications from the page, and the browser's leave for them.

use photon_browser::notices;
use photon_core::notice_leave::Leave;
use photon_core::notice_leave::NoticeLeave;
use photon_native::notify::Notice;
use photon_native::notify::Notifier;
use photon_native::notify::OnClick;
use photon_native::notify::Pressed;
use wasm_bindgen_futures::spawn_local;

/// Shows notices as the browser's own notifications. They have no buttons and no field to
/// answer in: a page gets those only from a service worker.
pub struct PageNotifier {
    on_click: OnClick,
}

impl std::fmt::Debug for PageNotifier {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("PageNotifier").finish_non_exhaustive()
    }
}

impl PageNotifier {
    /// A notifier that calls `on_click` with the room id when a notification is clicked.
    #[must_use]
    pub const fn new(on_click: OnClick) -> Self {
        Self { on_click }
    }
}

impl Notifier for PageNotifier {
    /// The first one asks for leave when nobody has yet, and shows once it is given.
    fn show(&self, notice: Notice) {
        let on_click = OnClick::clone(&self.on_click);
        match notices::leave() {
            notices::Leave::Given => pop_up(notice, on_click),
            notices::Leave::Refused => tracing::debug!("the browser shows no notifications"),
            notices::Leave::NotAsked => spawn_local(async move {
                if ask().await == notices::Leave::Given {
                    pop_up(notice, on_click);
                }
            }),
        }
    }
}

fn pop_up(notice: Notice, on_click: OnClick) {
    let Notice {
        room_id,
        title,
        body,
        ..
    } = notice;
    let clicked = move || on_click(room_id.clone(), Pressed::Open);
    if let Err(error) = notices::show(&title, &body, clicked) {
        tracing::warn!(?error, "the browser did not show a notification");
    }
}

async fn ask() -> notices::Leave {
    notices::ask().await.unwrap_or_else(|error| {
        tracing::warn!(?error, "the browser did not ask about notifications");
        notices::leave()
    })
}

/// The leave this page has.
#[derive(Debug, Clone, Copy, Default)]
pub struct PageLeave;

impl NoticeLeave for PageLeave {
    fn now(&self) -> Leave {
        match notices::leave() {
            notices::Leave::Given => Leave::Given,
            notices::Leave::Refused => Leave::Refused,
            notices::Leave::NotAsked => Leave::NotAsked,
        }
    }

    fn ask(&self, answered: Box<dyn FnOnce() + Send>) {
        spawn_local(async move {
            let leave = ask().await;
            tracing::info!(?leave, "asked about notifications");
            answered();
        });
    }
}
