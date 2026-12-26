//! Notifications about reactions to the user's own messages.

use std::collections::HashMap;
use std::sync::{Mutex, PoisonError};

use photon_api::RoomId;
use photon_api::timeline::{NotificationKind, NotificationVm};
use photon_client::Reacted;
use photon_text::tr;

use crate::notifications::REACTED;

/// The message last reacted to in each room, by the room's id, so that a click on the
/// notification can go to it.
#[derive(Debug, Default)]
pub struct ReactedShared {
    newest: Mutex<HashMap<String, String>>,
}

impl ReactedShared {
    /// The notification about `reacted`, in the room called `room`.
    pub fn heard(&self, reacted: Reacted, room: &str) -> NotificationVm {
        let Reacted {
            room_id,
            event_id,
            by,
            emoji,
        } = reacted;
        let notice = NotificationVm {
            room: RoomId::new(room_id.as_str()),
            // The name goes here and not in the body, which some desktops read as markup.
            title: if by == room {
                by
            } else {
                tr!("{by} in {room}", by = by, room = room)
            },
            body: emoji.map_or_else(
                || tr(REACTED).to_owned(),
                |emoji| tr!("Reacted {emoji} to your message", emoji = emoji),
            ),
            kind: NotificationKind::Reaction,
        };
        self.newest
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .insert(room_id, event_id);
        notice
    }

    /// The message last reacted to in `room`.
    pub fn message(&self, room: &str) -> Option<String> {
        self.newest
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .get(room)
            .cloned()
    }

    /// Forget every message, so the next account starts clean.
    pub fn clear(&self) {
        self.newest
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .clear();
    }
}
