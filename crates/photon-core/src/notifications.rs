//! Which room list changes notify.
//!
//! The homeserver already decides which events notify: its push rules cover mentions, direct
//! messages, keywords and muted rooms. So the room list's unread counts are the signal. When a
//! room's count goes up, and the user is not reading it, [`NotificationWatch::observe`] returns a
//! [`NotificationVm`] for it. The first list after sign-in only sets the baseline, so start-up
//! does not replay rooms that were already unread.
//!
//! Room names and counts only: no message text passes through here.

use std::collections::HashMap;

use photon_client::{Membership, RoomKind, RoomSummary, UnreadCounts};
use photon_api::RoomId;
use photon_api::timeline::{NotificationKind, NotificationVm};
use photon_text::tr;
use photon_text::trn;

/// The body when someone mentions the user.
pub const MENTIONED: &str = "Mentioned you";
/// The body when the user is invited to a room.
pub const INVITED: &str = "Invited you";
/// The body when someone starts a call.
pub const CALLED: &str = "Started a call";
/// What a reminder says. The message's own words stay out of it, as notifications may show on a
/// locked screen.
pub const REMINDED: &str = "You asked to be reminded of a message here";

/// The body when someone the user waited for comes online.
pub const CAME_ONLINE: &str = "Is online now";
/// The body when someone reacts with something that is not shown.
pub const REACTED: &str = "Reacted to your message";
/// The body for one unread message.
pub const ONE_MESSAGE: &str = "New message";

/// What a room looked like the last time the list was seen.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct Seen {
    unread: UnreadCounts,
    membership: Membership,
}

impl Seen {
    const fn of(room: &RoomSummary) -> Self {
        Self {
            unread: room.unread,
            membership: room.membership,
        }
    }
}

/// The rooms as last seen, to tell what is new.
#[derive(Debug, Default)]
pub struct NotificationWatch {
    seen: HashMap<String, Seen>,
    /// The list has been seen once since the last reset, so the baseline is set.
    primed: bool,
}

impl NotificationWatch {
    /// The list has been seen once since the last reset, so the baseline is set.
    #[must_use]
    pub const fn is_primed(&self) -> bool {
        self.primed
    }

    /// Forget everything seen: the next list only sets the baseline again. For sign-out.
    pub fn reset(&mut self) {
        *self = Self::default();
    }

    /// What is new in `rooms` since the last call, leaving out the room the user is `reading`.
    /// Every room's counts become the baseline for the next call, the one being read included.
    pub fn observe(&mut self, rooms: &[RoomSummary], reading: Option<&str>) -> Vec<NotificationVm> {
        let mut notices = Vec::new();
        let mut seen = HashMap::with_capacity(rooms.len());
        for room in rooms {
            let before = self.seen.get(&room.room_id).copied();
            if self.primed
                && reading != Some(room.room_id.as_str())
                && let Some(kind) = notice(before, room)
            {
                tracing::debug!(room_id = %room.room_id, ?kind, "notifying");
                notices.push(NotificationVm {
                    room: RoomId::new(room.room_id.as_str()),
                    title: room.display_name.clone(),
                    body: body_of(kind),
                    kind,
                });
            }
            seen.insert(room.room_id.clone(), Seen::of(room));
        }
        self.seen = seen;
        self.primed = true;
        notices
    }
}

/// What is new in `room`, given how it looked `before`; `None` when nothing needs a notification.
fn notice(before: Option<Seen>, room: &RoomSummary) -> Option<NotificationKind> {
    if matches!(room.kind, RoomKind::Space { .. }) {
        return None;
    }
    match room.membership {
        Membership::Invited => {
            let was_invited = before.is_some_and(|seen| seen.membership == Membership::Invited);
            (!was_invited).then_some(NotificationKind::Invite)
        }
        Membership::Left => None,
        Membership::Joined => {
            let earlier = before
                .filter(|seen| seen.membership == Membership::Joined)
                .map(|seen| seen.unread)
                .unwrap_or_default();
            let now = room.unread;
            if now.highlights > earlier.highlights {
                Some(NotificationKind::Mention)
            } else if now.notifications > earlier.notifications {
                Some(NotificationKind::Messages(now.notifications))
            } else {
                None
            }
        }
    }
}

/// The words for `kind`.
fn body_of(kind: NotificationKind) -> String {
    match kind {
        NotificationKind::Mention => tr(MENTIONED).to_owned(),
        NotificationKind::Invite => tr(INVITED).to_owned(),
        NotificationKind::Messages(count) => unread_line(count),
        // Announced by `crate::ringing`, which knows the caller; the room list never says it.
        NotificationKind::Call => tr(CALLED).to_owned(),
        // Announced by the wait for them; the room list never says it.
        NotificationKind::Online => tr(CAME_ONLINE).to_owned(),
        // Told by the offer itself; the room list never says it.
        NotificationKind::File => tr(crate::direct_files::OFFERED).to_owned(),
        NotificationKind::Reaction => tr(REACTED).to_owned(),
        // Given by `crate::reminders`; the room list never says it.
        NotificationKind::Reminder => tr(REMINDED).to_owned(),
        // Told by who removed the user; the room list never says it.
        NotificationKind::Removed => tr(crate::removed::REMOVED).to_owned(),
    }
}

/// "New message", or how many are unread.
#[must_use]
pub fn unread_line(count: u64) -> String {
    if count == 1 {
        tr(ONE_MESSAGE).to_owned()
    } else {
        trn!(count, "1 unread message", "{n} unread messages")
    }
}
