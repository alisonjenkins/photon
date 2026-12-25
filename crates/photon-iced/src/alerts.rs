//! Desktop notifications and sound effects (spec 017, T046).
//!
//! The core decides what notifies and which sound plays, and pushes each as an event
//! ([`Event::Notify`](photon_api::events::Event::Notify),
//! [`Event::PlaySound`](photon_api::events::Event::PlaySound)). Showing and playing them is
//! the shared native wiring's: `photon_native::wire` hands over a [`Notifier`] and a
//! [`SoundPlayer`], which the shell takes through [`Shell::with_alerts`]. Without them, notices
//! and sounds are logged and dropped.
//!
//! A click on a notification goes to the message it was about: the wiring gives the notifier
//! the handler [`Alerts::on_click`] makes, the notifier calls it with the room id from any
//! thread, and the shell opens the room at that message on its next wake. Its "Mark as read"
//! button and what is written in its reply field come back the same way, and leave the window as it is.
//!
//! [`Shell::with_alerts`]: crate::shell::Shell::with_alerts

use std::collections::HashMap;
use std::sync::{Arc, Mutex, PoisonError};

use photon_platform::ui_wake;
use photon_api::RoomId;
use photon_api::accounts::AccountId;
use photon_api::sounds::SoundId;
use photon_api::timeline::NotificationKind;
use photon_api::timeline::NotificationVm;
use photon_text::tr;
pub use photon_native::notify::{Notice, Notifier, OnClick, Pressed};
pub use photon_native::sounds::SoundPlayer;

/// Stands where a room's id does in a notice about a new sign-in. No room has such an id.
const NEW_SESSION: &str = "new-session";

/// What a notice says when an answer written in one did not go.
pub const REPLY_NOT_SENT: &str = "Your reply was not sent";

/// A notice the user pressed something on.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Clicked {
    pub pressed: Pressed,
    pub room: RoomId,
    /// What the room's last notice was about.
    pub kind: NotificationKind,
}

/// The notifier and sound player, if the wiring gave any, and the clicks not yet acted on.
#[derive(Default)]
pub struct Alerts {
    notifier: Option<Arc<dyn Notifier>>,
    sounds: Option<SoundPlayer>,
    /// Room ids of clicked notices and what was pressed, as the notifier reported them.
    clicks: Arc<Mutex<Vec<(String, Pressed)>>>,
    /// The last notice of each room, by the room's id, so a click maps back to the core's id. A
    /// GUI cannot make a `RoomId` from a string.
    notified: Mutex<HashMap<String, (RoomId, NotificationKind)>>,
    /// The rooms of accounts not in use that a notice was shown for, by what stands for the
    /// room's id in it: two accounts can be in one room.
    others: Mutex<HashMap<String, (AccountId, RoomId)>>,
}

impl std::fmt::Debug for Alerts {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct(tr!("Alerts"))
            .field("notifier", &self.notifier.is_some())
            .field("sounds", &self.sounds.is_some())
            .finish_non_exhaustive()
    }
}

impl Alerts {
    /// Show notices through `notifier` and play sounds through `sounds`. Make the notifier
    /// with [`Self::on_click`] of these alerts first, so its clicks come back here.
    #[must_use]
    pub fn with_back_ends(
        mut self,
        notifier: Option<Arc<dyn Notifier>>,
        sounds: Option<SoundPlayer>,
    ) -> Self {
        self.notifier = notifier;
        self.sounds = sounds;
        self
    }

    /// Show `notice`, or log it when there is no notifier. `can_reply` says whether one about
    /// messages may be answered where it is.
    pub fn notify(&self, notice: &NotificationVm, can_reply: bool) {
        let Some(notifier) = &self.notifier else {
            tracing::debug!(room = %notice.room, "no notifier; notice dropped");
            return;
        };
        tracing::debug!(room = %notice.room, kind = ?notice.kind, "showing a notification");
        self.notified
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .insert(
                notice.room.as_str().to_owned(),
                (notice.room.clone(), notice.kind),
            );
        let about_messages = matches!(
            notice.kind,
            NotificationKind::Mention | NotificationKind::Messages(_)
        );
        notifier.show(Notice {
            room_id: notice.room.as_str().to_owned(),
            title: notice.title.clone(),
            body: notice.body.clone(),
            can_mark_read: about_messages,
            can_reply: about_messages && can_reply,
        });
    }

    /// Say that what was written in a notice of `room` was not sent. A click goes to the room.
    pub fn notify_not_sent(&self, room: &RoomId) {
        if let Some(notifier) = &self.notifier {
            notifier.show(Notice {
                room_id: room.as_str().to_owned(),
                title: tr(REPLY_NOT_SENT).to_owned(),
                body: tr!("It is in the message box of its room.").to_owned(),
                can_mark_read: false,
                can_reply: false,
            });
        }
    }

    /// Show `notice` for a room of `account`, which is not in use, or log it when there is no
    /// notifier.
    pub fn notify_other(&self, account: AccountId, notice: NotificationVm) {
        let Some(notifier) = &self.notifier else {
            tracing::debug!("no notifier; notice for another account dropped");
            return;
        };
        let id = format!("account-{} {}", account.get(), notice.room);
        self.others
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .insert(id.clone(), (account, notice.room));
        notifier.show(Notice {
            room_id: id,
            title: notice.title,
            body: notice.body,
            can_mark_read: false,
            can_reply: false,
        });
    }

    /// The room last clicked, since the last call, in a notice for an account that was not in
    /// use, and that account.
    pub fn take_other_clicked(&self) -> Option<(AccountId, RoomId)> {
        let others = self.others.lock().unwrap_or_else(PoisonError::into_inner);
        let mut last = None;
        self.clicks
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .retain(|(id, _)| {
                let clicked = others.get(id).cloned();
                let keep = clicked.is_none();
                last = clicked.or_else(|| last.take());
                keep
            });
        drop(others);
        last
    }

    /// Show `words` about a new sign-in to the account, or log that there is no notifier.
    pub fn notify_new_session(&self, words: String) {
        let Some(notifier) = &self.notifier else {
            tracing::debug!("no notifier; notice of a new sign-in dropped");
            return;
        };
        notifier.show(Notice {
            room_id: NEW_SESSION.to_owned(),
            title: tr!("New sign-in").to_owned(),
            body: words,
            can_mark_read: false,
            can_reply: false,
        });
    }

    /// Whether a notice about a new sign-in was clicked since the last call.
    pub fn take_new_session_clicked(&self) -> bool {
        let mut clicks = self.clicks.lock().unwrap_or_else(PoisonError::into_inner);
        let before = clicks.len();
        clicks.retain(|(room, _)| room != NEW_SESSION);
        clicks.len() != before
    }

    /// Play `sound`, or log it when there is no player.
    pub fn play(&self, sound: SoundId, volume: u8) {
        let Some(sounds) = &self.sounds else {
            tracing::debug!(?sound, "no sound player; sound dropped");
            return;
        };
        sounds.play(sound, volume);
    }

    /// The click handler for the notifier: each call opens that room, or marks it read, on
    /// the shell's next wake, and wakes it.
    #[must_use]
    pub fn on_click(&self) -> OnClick {
        let clicks = Arc::clone(&self.clicks);
        Arc::new(move |room: String, pressed: Pressed| {
            tracing::info!(%room, ?pressed, "notification clicked");
            clicks
                .lock()
                .unwrap_or_else(PoisonError::into_inner)
                .push((room, pressed));
            ui_wake::request();
        })
    }

    /// The notices clicked since the last take, oldest first. A click on a
    /// room no notice was shown for is dropped.
    pub fn take_clicked(&self) -> Vec<Clicked> {
        let clicked =
            std::mem::take(&mut *self.clicks.lock().unwrap_or_else(PoisonError::into_inner));
        let notified = self.notified.lock().unwrap_or_else(PoisonError::into_inner);
        clicked
            .into_iter()
            .filter_map(|(id, pressed)| {
                let Some((room, kind)) = notified.get(&id).cloned() else {
                    tracing::warn!(room = %id, "click on a notice never shown; ignored");
                    return None;
                };
                Some(Clicked {
                    pressed,
                    room,
                    kind,
                })
            })
            .collect()
    }
}

/// The iced GUI's notification view: notices come in as events and go to the [`Notifier`];
/// this only says the GUI shows them.
#[derive(Debug, Default, Clone, Copy)]
pub struct NoticesArea;

impl photon_api::frontend::NotificationView for NoticesArea {}
