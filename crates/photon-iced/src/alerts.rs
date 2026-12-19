//! Desktop notifications and sound effects (spec 017, T046).
//!
//! The core decides what notifies and which sound plays, and pushes each as an event
//! ([`Event::Notify`](photon_api::events::Event::Notify),
//! [`Event::PlaySound`](photon_api::events::Event::PlaySound)). Showing and playing them is the
//! platform's: the native wiring hands the shell a [`Notifier`] and a [`SoundPlayer`]. Without
//! them, notices and sounds are logged and dropped.
//!
//! A click on a notification opens its room: the notifier calls the handler
//! [`Alerts::on_click`] made (the shape `photon_native::wire`'s `DesktopNotifier` takes) with
//! the room id, from any thread, and the shell opens the room on its next wake.

use std::collections::HashMap;
use std::sync::{Arc, Mutex, PoisonError};

use elementium_platform::ui_wake;
use photon_api::RoomId;
use photon_api::sounds::SoundId;
use photon_api::timeline::NotificationVm;

/// Shows notices on the desktop. A click on one is reported through the handler
/// [`Alerts::on_click`] gives, which the wiring hands the notifier when it makes it.
pub trait Notifier: Send + Sync {
    /// Show `notice`. Returns at once.
    fn show(&self, notice: &NotificationVm);
}

/// Plays the core's sound effects.
pub trait SoundPlayer: Send + Sync {
    /// Play `sound` at `volume` percent (0 to 100) of its loudness as made. Returns at once.
    fn play(&self, sound: SoundId, volume: u8);
}

/// What a notifier calls, from any thread, with the room id of the notice the user clicked.
pub type OnClick = Arc<dyn Fn(String) + Send + Sync>;

/// The platform's notifier and sound player, if it gave any, and the clicks not yet acted on.
#[derive(Default)]
pub struct Alerts {
    notifier: Option<Arc<dyn Notifier>>,
    sounds: Option<Arc<dyn SoundPlayer>>,
    /// Room ids of clicked notices, as the notifier reported them.
    opened: Arc<Mutex<Vec<String>>>,
    /// Each room a notice was shown for, by its id, so a click maps back to the core's id. A
    /// GUI cannot make a `RoomId` from a string.
    notified: Mutex<HashMap<String, RoomId>>,
}

impl std::fmt::Debug for Alerts {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Alerts")
            .field("notifier", &self.notifier.is_some())
            .field("sounds", &self.sounds.is_some())
            .finish_non_exhaustive()
    }
}

impl Alerts {
    /// Alerts that show notices through `notifier` and play sounds through `sounds`.
    #[must_use]
    pub fn new(notifier: Option<Arc<dyn Notifier>>, sounds: Option<Arc<dyn SoundPlayer>>) -> Self {
        Self {
            notifier,
            sounds,
            opened: Arc::default(),
            notified: Mutex::default(),
        }
    }

    /// Show `notice`, or log it when the platform shows none.
    pub fn notify(&self, notice: &NotificationVm) {
        let Some(notifier) = &self.notifier else {
            tracing::debug!(room = %notice.room, "no notifier; notice dropped");
            return;
        };
        tracing::debug!(room = %notice.room, kind = ?notice.kind, "showing a notification");
        self.notified
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .insert(notice.room.as_str().to_owned(), notice.room.clone());
        notifier.show(notice);
    }

    /// The click handler for the notifier: each call opens that room on the shell's next
    /// wake, and wakes it.
    #[must_use]
    pub fn on_click(&self) -> OnClick {
        let opened = Arc::clone(&self.opened);
        Arc::new(move |room: String| {
            tracing::info!(%room, "notification clicked");
            opened
                .lock()
                .unwrap_or_else(PoisonError::into_inner)
                .push(room);
            ui_wake::request();
        })
    }

    /// Play `sound`, or log it when the platform plays none.
    pub fn play(&self, sound: SoundId, volume: u8) {
        let Some(sounds) = &self.sounds else {
            tracing::debug!(?sound, "no sound player; sound dropped");
            return;
        };
        sounds.play(sound, volume);
    }

    /// The rooms whose notices were clicked since the last take, oldest first. A click on a
    /// room no notice was shown for is dropped.
    pub fn take_clicked(&self) -> Vec<RoomId> {
        let clicked =
            std::mem::take(&mut *self.opened.lock().unwrap_or_else(PoisonError::into_inner));
        let notified = self.notified.lock().unwrap_or_else(PoisonError::into_inner);
        clicked
            .into_iter()
            .filter_map(|room| {
                let known = notified.get(&room).cloned();
                if known.is_none() {
                    tracing::warn!(%room, "click on a notice never shown; ignored");
                }
                known
            })
            .collect()
    }
}

/// The iced GUI's notification view: notices come in as events and go to the [`Notifier`];
/// this only says the GUI shows them.
#[derive(Debug, Default, Clone, Copy)]
pub struct NoticesArea;

impl photon_api::frontend::NotificationView for NoticesArea {}
