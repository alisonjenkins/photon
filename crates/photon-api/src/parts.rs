//! The pieces of a row a GUI draws separately (spec 017, plan section 2).
//!
//! A view that gets a whole [`TimelineRow`] can ignore a field and still compile. A GUI that
//! implements [`RowParts`] cannot: [`TimelineRow::draw`] destructures the row without `..`, so
//! a new field breaks `draw`, whose author adds a method here, which breaks every GUI.

use crate::capabilities::CanRedact;
use crate::drafts::MentionSpan;
use crate::ids::EventId;
use crate::timeline::{Attachment, ReactionChip, RowKind, SendStatus, ThreadLink, TimelineRow};

/// What the user may do to a message.
#[derive(Debug, Clone, Copy)]
pub struct RowActions<'a> {
    /// The server's event id; `None` for a local echo, which nothing can act on yet.
    pub event_id: Option<&'a EventId>,
    /// The text can be changed.
    pub editable: bool,
    /// Present when the message can be deleted.
    pub redact: Option<&'a CanRedact>,
}

/// Every piece of a [`TimelineRow`]. No method has a default: a GUI draws each or says why not.
pub trait RowParts {
    /// First call: which row this is, and whether it is a message or a room notice.
    fn row(&mut self, id: &str, kind: RowKind);
    /// The day this row opens, when it follows a date divider.
    fn day(&mut self, day: &str);
    fn header(&mut self, sender: &str, time: &str);
    fn quote(&mut self, quote: &str);
    /// The text, with the byte ranges of it that `mentions` people or `@room`, to draw as pills.
    fn body(&mut self, body: &str, mentions: &[MentionSpan], mentions_me: bool);
    fn attachment(&mut self, attachment: &Attachment);
    fn reactions(&mut self, chips: &[ReactionChip]);
    fn thread(&mut self, link: &ThreadLink);
    fn status(&mut self, status: SendStatus);
    /// The sender changed the text after sending it.
    fn edited(&mut self);
    fn actions(&mut self, actions: RowActions<'_>);
}

impl TimelineRow {
    /// Hand each piece of this row that is present to `parts`.
    pub fn draw(&self, parts: &mut impl RowParts) {
        let Self {
            id,
            event_id,
            sender,
            time,
            body,
            status,
            day,
            thread,
            quote,
            reactions,
            edited,
            editable,
            redact,
            attachment,
            kind,
            mentions_me,
            mentions,
        } = self;
        parts.row(id, *kind);
        if let Some(day) = day {
            parts.day(day);
        }
        parts.header(sender, time);
        if let Some(quote) = quote {
            parts.quote(quote);
        }
        parts.body(body, mentions, *mentions_me);
        if let Some(attachment) = attachment {
            parts.attachment(attachment);
        }
        if !reactions.is_empty() {
            parts.reactions(reactions);
        }
        if let Some(thread) = thread {
            parts.thread(thread);
        }
        if let Some(status) = status {
            parts.status(*status);
        }
        if *edited {
            parts.edited();
        }
        parts.actions(RowActions {
            event_id: event_id.as_ref(),
            editable: *editable,
            redact: redact.as_ref(),
        });
    }
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;

    use super::*;
    use crate::drafts::MentionTarget;

    /// Records each call by name.
    #[derive(Default)]
    struct Calls(Vec<String>);

    impl RowParts for Calls {
        fn row(&mut self, id: &str, kind: RowKind) {
            self.0.push(format!("row {id} {kind:?}"));
        }
        fn day(&mut self, day: &str) {
            self.0.push(format!("day {day}"));
        }
        fn header(&mut self, sender: &str, time: &str) {
            self.0.push(format!("header {sender} {time}"));
        }
        fn quote(&mut self, quote: &str) {
            self.0.push(format!("quote {quote}"));
        }
        fn body(&mut self, body: &str, mentions: &[MentionSpan], mentions_me: bool) {
            let pills: Vec<_> = mentions
                .iter()
                .map(|m| format!("{}..{}", m.start, m.end))
                .collect();
            self.0
                .push(format!("body {body} [{}] {mentions_me}", pills.join(" ")));
        }
        fn attachment(&mut self, attachment: &Attachment) {
            let name = match attachment {
                Attachment::Image { name, .. } | Attachment::File { name, .. } => name,
            };
            self.0.push(format!("attachment {name}"));
        }
        fn reactions(&mut self, chips: &[ReactionChip]) {
            self.0.push(format!("reactions {}", chips.len()));
        }
        fn thread(&mut self, link: &ThreadLink) {
            self.0.push(format!("thread {}", link.label));
        }
        fn status(&mut self, status: SendStatus) {
            self.0.push(format!("status {}", status.label()));
        }
        fn edited(&mut self) {
            self.0.push("edited".to_owned());
        }
        fn actions(&mut self, actions: RowActions<'_>) {
            self.0.push(format!(
                "actions event={} editable={} redact={}",
                actions.event_id.is_some(),
                actions.editable,
                actions.redact.is_some()
            ));
        }
    }

    fn plain() -> TimelineRow {
        TimelineRow {
            id: Arc::from("a"),
            event_id: None,
            sender: Arc::from("Alice"),
            time: Arc::from("09:30"),
            body: Arc::from("hello"),
            status: None,
            day: None,
            thread: None,
            quote: None,
            reactions: Arc::from([]),
            edited: false,
            editable: false,
            redact: None,
            attachment: None,
            kind: RowKind::Message,
            mentions_me: false,
            mentions: Arc::from([]),
        }
    }

    fn calls(row: &TimelineRow) -> Vec<String> {
        let mut calls = Calls::default();
        row.draw(&mut calls);
        calls.0
    }

    #[test]
    fn a_plain_row_draws_only_what_it_has() {
        assert_eq!(
            calls(&plain()),
            [
                "row a Message",
                "header Alice 09:30",
                "body hello [] false",
                "actions event=false editable=false redact=false",
            ]
        );
    }

    #[test]
    fn a_full_row_draws_every_part() {
        let row = TimelineRow {
            event_id: Some(EventId::new("$e:example.org")),
            status: Some(SendStatus::Sending),
            day: Some(Arc::from("Tuesday")),
            thread: Some(ThreadLink {
                root: EventId::new("$r:example.org"),
                label: Arc::from("2 replies"),
            }),
            quote: Some(Arc::from("Bob: lunch?")),
            reactions: Arc::from([ReactionChip {
                key: Arc::from("+"),
                label: Arc::from("plus 1"),
                mine: true,
            }]),
            edited: true,
            editable: true,
            redact: Some(CanRedact::granted()),
            attachment: Some(Attachment::File {
                name: Arc::from("a.txt"),
                size: None,
                key: Arc::from("k"),
            }),
            mentions_me: true,
            mentions: Arc::from([MentionSpan {
                start: 0,
                end: 5,
                target: MentionTarget::Room,
            }]),
            ..plain()
        };
        assert_eq!(
            calls(&row),
            [
                "row a Message",
                "day Tuesday",
                "header Alice 09:30",
                "quote Bob: lunch?",
                "body hello [0..5] true",
                "attachment a.txt",
                "reactions 1",
                "thread 2 replies",
                "status sending",
                "edited",
                "actions event=true editable=true redact=true",
            ]
        );
    }
}
