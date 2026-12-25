//! Reactions to the account's own messages, as they come.
//!
//! The homeserver's push rules leave reactions out, so the unread counts never show one.
//! [`ReactedWatch`] hears them all and passes on those by others to a message of this account
//! that this device keeps: whose an older one is could only be asked of the homeserver, once for
//! each reaction in every room. A room or a person the user muted stays quiet.

use futures_channel::mpsc::{UnboundedReceiver, UnboundedSender, unbounded};
use matrix_sdk::Room;
use matrix_sdk::event_handler::EventHandlerDropGuard;
use matrix_sdk::notification_settings::RoomNotificationMode;
use matrix_sdk::ruma::EventId;
use matrix_sdk::ruma::MilliSecondsSinceUnixEpoch;
use matrix_sdk::ruma::events::reaction::OriginalSyncReactionEvent;
use matrix_sdk_base::event_cache::store::EventCacheStoreLockState;
use photon_platform::ui_wake;

use crate::PushRules;
use crate::account_notify::HandlerRules;
use crate::notified::MESSAGE_TYPES;

/// A reaction older than this is history from before a gap in the connection, not news.
const FRESH_MS: u64 = 60_000;
/// The longest emoji there is, in bytes, with room to spare.
const EMOJI_BYTES: usize = 64;

/// Someone's reaction to a message of this account.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Reacted {
    pub room_id: String,
    /// The message reacted to.
    pub event_id: String,
    /// Who reacted, by the name they have in the room, or else their user id.
    pub by: String,
    /// What they reacted with. `None` when it is a picture, or nothing to show as text.
    pub emoji: Option<String>,
}

/// The [`Reacted`]s of one session. Drop it to stop listening.
pub struct ReactedWatch {
    reactions: UnboundedReceiver<Reacted>,
    _handler: EventHandlerDropGuard,
}

impl std::fmt::Debug for ReactedWatch {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("ReactedWatch").finish_non_exhaustive()
    }
}

impl ReactedWatch {
    /// Listen to every room of `client`, whose push rules are `rules`. Start it before the first
    /// sync.
    #[must_use]
    pub fn start(client: &matrix_sdk::Client, rules: &PushRules) -> Self {
        let rules = rules.for_handler();
        let (sender, reactions) = unbounded();
        let handle =
            client.add_event_handler(move |event: OriginalSyncReactionEvent, room: Room| {
                let sender = sender.clone();
                let rules = rules.clone();
                async move { heard(event, room, &rules, sender).await }
            });
        Self {
            reactions,
            _handler: client.event_handler_drop_guard(handle),
        }
    }

    /// The next one, or `None` when nothing is waiting. Never blocks.
    pub fn try_next(&mut self) -> Option<Reacted> {
        self.reactions.try_recv().ok()
    }
}

async fn heard(
    event: OriginalSyncReactionEvent,
    room: Room,
    rules: &HandlerRules,
    sender: UnboundedSender<Reacted>,
) {
    // What costs nothing to tell comes first: most reactions are not to this account.
    if event.sender == room.own_user_id()
        || !is_fresh(event.origin_server_ts)
        || room.cached_user_defined_notification_mode() == Some(RoomNotificationMode::Mute)
    {
        return;
    }
    let to = &event.content.relates_to;
    if !is_own_message(&room, &to.event_id).await
        || room.client().is_user_ignored(&event.sender).await
        || rules.mute(&room.client(), event.sender.as_str()).await
    {
        return;
    }
    let member = room.get_member_no_sync(&event.sender).await.ok().flatten();
    let reacted = Reacted {
        room_id: room.room_id().to_string(),
        event_id: to.event_id.to_string(),
        by: member.map_or_else(
            || event.sender.to_string(),
            |member| member.name().to_owned(),
        ),
        emoji: shown(&to.key),
    };
    // The watch was dropped; its handler goes with it.
    if sender.unbounded_send(reacted).is_ok() {
        ui_wake::request();
    }
}

fn is_fresh(sent: MilliSecondsSinceUnixEpoch) -> bool {
    let now: u64 = MilliSecondsSinceUnixEpoch::now().get().into();
    now.saturating_sub(sent.get().into()) < FRESH_MS
}

/// Whether `event_id` is a message of this account, among the events kept on this device.
async fn is_own_message(room: &Room, event_id: &EventId) -> bool {
    let client = room.client();
    let store = match client.event_cache_store().lock().await {
        Ok(EventCacheStoreLockState::Clean(store) | EventCacheStoreLockState::Dirty(store)) => {
            store
        }
        Err(error) => {
            tracing::debug!(%error, "whose message was reacted to is not known");
            return false;
        }
    };
    let kept = store
        .find_event(room.room_id(), event_id)
        .await
        .ok()
        .flatten();
    kept.is_some_and(|event| {
        let raw = event.raw();
        let text = |field| raw.get_field::<String>(field).ok().flatten();
        text("sender").is_some_and(|sender| sender == room.own_user_id().as_str())
            && text("type").is_some_and(|kind| MESSAGE_TYPES.contains(&kind.as_str()))
    })
}

/// `key` as a notification may show it. Anyone can react with any text, and some desktops read
/// a notification's text as markup.
fn shown(key: &str) -> Option<String> {
    let odd = |c: char| c.is_control() || matches!(c, '<' | '>' | '&');
    let key = key.trim();
    let fine = !key.is_empty()
        && key.len() <= EMOJI_BYTES
        && !key.starts_with("mxc://")
        && !key.contains(odd);
    fine.then(|| key.to_owned())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_an_emoji_or_a_short_text_is_shown() {
        for fine in ["👍", "1️⃣", "👩‍👩‍👧‍👦", "lol"] {
            assert_eq!(shown(fine).as_deref(), Some(fine));
        }
        let long = "👍".repeat(40);
        for not in ["", " ", "mxc://example.org/cat", "<b>hi</b>", "a\nb", &long] {
            assert_eq!(shown(not), None, "{not:?}");
        }
    }
}
