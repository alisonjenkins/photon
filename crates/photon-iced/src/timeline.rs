//! The open room's timeline: each message's sender, time and text, oldest first.

use iced::Element;
use iced::widget::{column, row, scrollable, text};
use photon_api::UserId;
use photon_api::drafts::MentionSpan;
use photon_api::frontend::TimelineView;
use photon_api::parts::{RowActions, RowParts};
use photon_api::timeline::{Attachment, ReactionChip, RowKind, SendStatus, ThreadLink, TimelineVm};

use crate::focusable_button::focusable_button;
use crate::shell::Message;

/// The timeline as the iced GUI draws it.
#[derive(Debug, Default)]
pub struct TimelineArea {
    timeline: TimelineVm,
}

impl TimelineView for TimelineArea {
    fn show_timeline(&mut self, timeline: &TimelineVm) {
        self.timeline.clone_from(timeline);
    }
}

impl TimelineArea {
    #[must_use]
    pub fn view(&self) -> Element<'_, Message> {
        let vm = &self.timeline;
        if vm.room.is_none() {
            return text("Pick a room.").into();
        }
        let mut lines = column![].spacing(6);
        if vm.loading_older {
            lines = lines.push(text("Loading older messages…"));
        } else if vm.older_failed {
            lines = lines.push(text("Older messages could not be loaded."));
        }
        for message in vm.rows.iter() {
            let mut parts = RowLines::default();
            message.draw(&mut parts);
            lines = lines.push(column(parts.lines).spacing(2));
        }
        if !vm.typing.is_empty() {
            lines = lines.push(text(format!("{} typing…", vm.typing.join(", "))).size(12));
        }
        if let Some(failure) = vm.failure {
            lines = lines.push(text(failure.to_string()));
        }
        scrollable(lines).into()
    }
}

/// One row's pieces as lines of text, in the order the row hands them over.
#[derive(Default)]
struct RowLines<'a> {
    lines: Vec<Element<'a, Message>>,
}

impl RowParts for RowLines<'_> {
    fn row(&mut self, _id: &str, _kind: RowKind) {}

    fn day(&mut self, day: &str) {
        self.push(text(day.to_owned()).size(12));
    }

    fn header(&mut self, sender: &str, sender_id: &UserId, time: &str) {
        self.push(
            row![
                focusable_button(
                    text(sender.to_owned()).size(14),
                    Message::OpenProfile(sender_id.clone())
                ),
                text(time.to_owned()).size(12)
            ]
            .spacing(8),
        );
    }

    fn quote(&mut self, quote: &str) {
        self.push(text(quote.to_owned()).size(12));
    }

    fn body(&mut self, body: &str, _mentions: &[MentionSpan], _mentions_me: bool) {
        self.push(text(body.to_owned()));
    }

    fn attachment(&mut self, attachment: &Attachment) {
        let (Attachment::Image { name, .. } | Attachment::File { name, .. }) = attachment;
        self.push(text(name.to_string()).size(12));
    }

    fn reactions(&mut self, chips: &[ReactionChip]) {
        let labels: Vec<&str> = chips.iter().map(|chip| &*chip.label).collect();
        self.push(text(labels.join("  ")).size(12));
    }

    fn thread(&mut self, link: &ThreadLink) {
        self.push(text(link.label.to_string()).size(12));
    }

    fn status(&mut self, status: SendStatus) {
        self.push(text(status.label()).size(12));
    }

    fn edited(&mut self) {
        self.push(text("(edited)").size(12));
    }

    // Reply, edit and delete are buttons; they come with the message actions task.
    fn actions(&mut self, _actions: RowActions<'_>) {}
}

impl<'a> RowLines<'a> {
    fn push(&mut self, line: impl Into<Element<'a, Message>>) {
        self.lines.push(line.into());
    }
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;

    use iced_test::simulator;
    use photon_api::RoomId;
    use photon_api::timeline::TimelineRow;

    use super::*;

    fn row_with(quote: &str, edited: bool) -> TimelineRow {
        TimelineRow {
            id: Arc::from("a"),
            event_id: None,
            sender: Arc::from("Alice"),
            sender_id: photon_api::UserId::new("@alice:example.org"),
            time: Arc::from("09:30"),
            body: Arc::from("hello"),
            status: None,
            day: None,
            thread: None,
            quote: Some(Arc::from(quote)),
            reactions: Arc::from([]),
            edited,
            editable: false,
            redact: None,
            attachment: None,
            kind: RowKind::Message,
            mentions_me: false,
            mentions: Arc::from([]),
        }
    }

    fn shows(area: &TimelineArea, text: &str) -> bool {
        simulator(area.view()).find(text).is_ok()
    }

    #[test]
    fn a_reply_shows_its_quote_and_an_edit_says_so() {
        let mut area = TimelineArea::default();
        area.show_timeline(&TimelineVm {
            room: Some(RoomId::new("!room:example.org")),
            rows: Arc::from([row_with("Bob: lunch?", true)]),
            ..TimelineVm::default()
        });
        assert!(shows(&area, "Bob: lunch?"), "the quote is not shown");
        assert!(shows(&area, "(edited)"), "the edit mark is not shown");
        assert!(shows(&area, "hello"), "the body is not shown");
    }
}
