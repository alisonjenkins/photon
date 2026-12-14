//! Timeline, receipts, typing, unread and notifications (steps 7 and 8).

use std::fmt;
use std::sync::Arc;

use crate::capabilities::CanRedact;
use crate::ids::{EventId, RoomId};

/// What the core offers for this area. Methods arrive with the lane that moves the area.
pub trait TimelineApi {}

/// What a row is, which decides how it is drawn.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum RowKind {
    /// Something someone said, under their name.
    #[default]
    Message,
    /// A membership or profile change: one muted line, no sender header.
    State,
    /// Someone started a call: one line, with Join while the call is going.
    Call,
    /// The room was created: a [`RowKind::State`] line that a run of setup changes after it is
    /// summed up by.
    Created,
}

impl RowKind {
    /// A one-line room notice, folded with others like it.
    #[must_use]
    pub const fn is_state(self) -> bool {
        matches!(self, Self::State | Self::Created)
    }
}

/// Where one of the user's own messages stands, when it is not delivered yet.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SendStatus {
    Sending,
    NotSent,
}

impl SendStatus {
    /// The words under the message.
    #[must_use]
    pub const fn label(self) -> &'static str {
        match self {
            Self::Sending => "sending",
            Self::NotSent => "not sent",
        }
    }
}

/// A picture or file in a message. `key` names the uploaded file; a GUI that fetches the
/// bytes asks for them by that key.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Attachment {
    /// A picture to show. The sizes are what the sender said, when they said.
    Image {
        /// Its file name, or the sender's caption when there is one.
        name: Arc<str>,
        key: Arc<str>,
        width: Option<u32>,
        height: Option<u32>,
    },
    /// A file to name. Video and audio show as files until they can play.
    File {
        name: Arc<str>,
        size: Option<u64>,
        key: Arc<str>,
    },
}

/// One reaction key under a message, and how many people used it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ReactionChip {
    pub key: Arc<str>,
    /// Such as "thumbs-up 2".
    pub label: Arc<str>,
    /// This account is one of them, so pressing the chip takes the reaction back.
    pub mine: bool,
}

/// The way into a thread from its root.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ThreadLink {
    pub root: EventId,
    /// Such as "2 replies".
    pub label: Arc<str>,
}

/// One line of the conversation, formatted and ready to draw.
#[allow(
    clippy::struct_excessive_bools,
    reason = "independent facts about one row, each read on its own by a GUI"
)]
#[derive(Clone, PartialEq, Eq)]
pub struct TimelineRow {
    /// Stable while the item goes from local echo to sent.
    pub id: Arc<str>,
    /// The server's event id; `None` for a local echo.
    pub event_id: Option<EventId>,
    /// The sender's display name, or their user id when they have none.
    pub sender: Arc<str>,
    /// `HH:MM`, UTC.
    pub time: Arc<str>,
    pub body: Arc<str>,
    /// Set for the user's own messages in flight.
    pub status: Option<SendStatus>,
    /// The day this message opens, such as "Tuesday 14 November 2023" in UTC, when it is the
    /// first message after a date divider.
    pub day: Option<Arc<str>>,
    /// The thread this message starts, when it has replies.
    pub thread: Option<ThreadLink>,
    /// The message this one answers, such as "Alice: lunch?".
    pub quote: Option<Arc<str>>,
    /// In the order each was first used.
    pub reactions: Arc<[ReactionChip]>,
    pub edited: bool,
    /// This account sent it as text and the server has it, so its text can be changed.
    pub editable: bool,
    /// Present when the user may delete the message.
    pub redact: Option<CanRedact>,
    pub attachment: Option<Attachment>,
    pub kind: RowKind,
    /// Someone else's message that mentions the user.
    pub mentions_me: bool,
}

// Message text stays out of logs: a derived `Debug` would print `body` and `quote`.
impl fmt::Debug for TimelineRow {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("TimelineRow")
            .field("id", &self.id)
            .field("event_id", &self.event_id)
            .field("time", &self.time)
            .field("status", &self.status)
            .field("kind", &self.kind)
            .finish_non_exhaustive()
    }
}

/// Why the timeline cannot be trusted right now.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TimelineFailure {
    /// An update did not fit the rows, so they may be stale until the next reset.
    OutOfSync,
}

impl fmt::Display for TimelineFailure {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::OutOfSync => f.write_str("Updating the timeline failed. The log has details."),
        }
    }
}

impl std::error::Error for TimelineFailure {}

/// What the core publishes about the open room's timeline.
#[derive(Clone, PartialEq, Eq, Default)]
pub struct TimelineVm {
    /// The open room; `None` before one is open.
    pub room: Option<RoomId>,
    /// Oldest first.
    pub rows: Arc<[TimelineRow]>,
    /// Display names of the others typing, in the order the homeserver gave them.
    pub typing: Arc<[Arc<str>]>,
    /// The start of the room is loaded.
    pub at_start: bool,
    /// Older history is being loaded.
    pub loading_older: bool,
    pub failure: Option<TimelineFailure>,
}

// Names of people typing are not for logs.
impl fmt::Debug for TimelineVm {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("TimelineVm")
            .field("room", &self.room)
            .field("rows", &self.rows.len())
            .field("typing", &self.typing.len())
            .field("at_start", &self.at_start)
            .field("loading_older", &self.loading_older)
            .field("failure", &self.failure)
            .finish()
    }
}

/// Placeholder view-model; its fields arrive with the lane that moves this area.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct NotificationVm;

#[cfg(test)]
mod tests {
    use super::*;

    fn row(body: &str) -> TimelineRow {
        TimelineRow {
            id: "item-1".into(),
            event_id: Some(EventId::new("$a:example.org")),
            sender: "Alice".into(),
            time: "09:05".into(),
            body: body.into(),
            status: None,
            day: None,
            thread: None,
            quote: Some(format!("Bob: {body}").into()),
            reactions: Arc::from([]),
            edited: false,
            editable: false,
            redact: None,
            attachment: None,
            kind: RowKind::Message,
            mentions_me: false,
        }
    }

    #[test]
    fn debug_of_a_row_and_a_view_model_hides_message_text_and_names() {
        let vm = TimelineVm {
            rows: Arc::from([row("the secret plan")]),
            typing: Arc::from([Arc::<str>::from("Carol")]),
            ..TimelineVm::default()
        };
        let shown = format!("{vm:?} {:?}", row("the secret plan"));
        assert!(!shown.contains("secret plan"), "{shown}");
        assert!(!shown.contains("Carol"), "{shown}");
    }

    #[test]
    fn a_send_status_says_what_it_is() {
        assert_eq!(SendStatus::Sending.label(), "sending");
        assert_eq!(SendStatus::NotSent.label(), "not sent");
    }
}
