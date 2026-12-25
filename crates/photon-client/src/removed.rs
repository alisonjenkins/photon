//! Being removed from a room, or banned from it, by someone else.
//!
//! The room then leaves the list like one the account left itself. [`RemovedWatch`] tells the
//! two apart, and passes on who did it and why.

use futures_channel::mpsc::{UnboundedReceiver, UnboundedSender, unbounded};
use matrix_sdk::Room;
use matrix_sdk::event_handler::EventHandlerDropGuard;
use matrix_sdk::ruma::MilliSecondsSinceUnixEpoch;
use matrix_sdk::ruma::events::room::member::MembershipState;
use matrix_sdk::ruma::events::room::member::OriginalSyncRoomMemberEvent;
use photon_platform::ui_wake;

/// A removal older than this is history, not news: 30 days.
const NEWS_MS: u64 = 30 * 24 * 60 * 60 * 1_000;
/// The longest reason passed on, in characters.
const REASON_CHARS: usize = 300;

/// The account was removed from a room.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Removed {
    pub room_id: String,
    pub room_name: String,
    /// Tells one removal from the next.
    pub event_id: String,
    /// Who did it, by the name they have in the room, or else their user id.
    pub by: String,
    /// They banned the account, so it can't come back by itself.
    pub banned: bool,
    /// What they gave as the reason, on one line.
    pub reason: Option<String>,
}

/// The [`Removed`]s of one session. Drop it to stop listening.
pub struct RemovedWatch {
    removals: UnboundedReceiver<Removed>,
    _handler: EventHandlerDropGuard,
}

impl std::fmt::Debug for RemovedWatch {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("RemovedWatch").finish_non_exhaustive()
    }
}

impl RemovedWatch {
    /// Listen to every room of `client`. Start it before the first sync.
    #[must_use]
    pub fn start(client: &matrix_sdk::Client) -> Self {
        let (sender, removals) = unbounded();
        let handle =
            client.add_event_handler(move |event: OriginalSyncRoomMemberEvent, room: Room| {
                let sender = sender.clone();
                async move { heard(event, room, sender).await }
            });
        Self {
            removals,
            _handler: client.event_handler_drop_guard(handle),
        }
    }

    /// The next one, or `None` when nothing is waiting. Never blocks. Sync can deliver one
    /// twice, as an event of the room and as its state.
    pub fn try_next(&mut self) -> Option<Removed> {
        self.removals.try_recv().ok()
    }
}

async fn heard(event: OriginalSyncRoomMemberEvent, room: Room, sender: UnboundedSender<Removed>) {
    let me = room.own_user_id();
    if event.state_key != me || event.sender == me || !is_news(event.origin_server_ts) {
        return;
    }
    let banned = match event.content.membership {
        MembershipState::Ban => true,
        MembershipState::Leave => false,
        _ => return,
    };
    // An invite taken back, or a ban lifted, removes nobody.
    let was_in = event
        .unsigned
        .prev_content
        .as_ref()
        .is_none_or(|before| before.membership == MembershipState::Join);
    if !was_in {
        return;
    }
    let member = room.get_member_no_sync(&event.sender).await.ok().flatten();
    let name = room
        .cached_display_name()
        .map_or_else(|| room.room_id().to_string(), |name| name.to_string());
    let removed = Removed {
        room_id: room.room_id().to_string(),
        room_name: name,
        event_id: event.event_id.to_string(),
        by: member.map_or_else(
            || event.sender.to_string(),
            |member| member.name().to_owned(),
        ),
        banned,
        reason: event.content.reason.as_deref().and_then(one_line),
    };
    // The watch was dropped; its handler goes with it.
    if sender.unbounded_send(removed).is_ok() {
        ui_wake::request();
    }
}

fn is_news(sent: MilliSecondsSinceUnixEpoch) -> bool {
    let now: u64 = MilliSecondsSinceUnixEpoch::now().get().into();
    now.saturating_sub(sent.get().into()) < NEWS_MS
}

/// `reason` on one line and not too long; `None` when it says nothing.
pub fn one_line(reason: &str) -> Option<String> {
    let mut words = reason
        .split(|c: char| c.is_whitespace() || c.is_control())
        .filter(|word| !word.is_empty());
    let mut line = words.next()?.to_owned();
    for word in words {
        line.push(' ');
        line.push_str(word);
    }
    Some(line.chars().take(REASON_CHARS).collect())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_reason_is_one_line_and_short() {
        assert_eq!(
            one_line(" too\n\tmuch  spam ").as_deref(),
            Some("too much spam")
        );
        assert_eq!(one_line(" \n "), None);
        let long = one_line(&"é".repeat(1_000));
        assert_eq!(long.map(|line| line.chars().count()), Some(REASON_CHARS));
    }
}
